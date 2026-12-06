//! An owner's content write and a change that locks the owner set take account rows in
//! one order.
//!
//! Content writes share-lock the writer's `users` row and then its `user_roles` row. Role,
//! permission, and deletion changes first lock every active owner's rows. When that lock
//! took an owner's `user_roles` row before the `users` row, an owner writing content while
//! a permission change ran waited for the change, the change waited for the writer, and
//! PostgreSQL aborted one of them as a deadlock.

use std::{sync::Arc, time::Duration};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Integer},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use tokio::sync::oneshot;

use rust_be_template::{
    features::accounts::{
        domain::role::RoleType, repository::forum_authority::FORUM_MODERATE_PERMISSION,
    },
    persistence::active_user::{ActiveUserWriteError, lock_active_superuser, lock_active_user},
};

use crate::support::{
    database::{DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test},
    fixtures::{account_test_context, seed_verified_account},
    roles::seed_role,
};

/// How long the probe waits for the change to queue behind the writer.
const QUEUE_WAIT: Duration = Duration::from_secs(10);
/// Longer than PostgreSQL's default one-second deadlock check, so a deadlock is reported.
const SETTLE_WAIT: Duration = Duration::from_secs(10);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn an_owner_content_write_and_a_permission_change_do_not_deadlock() -> TestResult {
    run_database_test(lock_order_case).await
}

#[derive(QueryableByName)]
struct BackendPid {
    #[diesel(sql_type = Integer)]
    pid: i32,
}

#[derive(QueryableByName)]
struct BlockedSessions {
    #[diesel(sql_type = BigInt)]
    blocked: i64,
}

fn lock_order_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let owner = seed_verified_account(&context, "LockOrderOwner").await?;
        seed_role(&context.pool, owner.user_id, RoleType::Younghyun).await?;
        let permission = context
            .accounts
            .authorization_permissions(owner.user_id)
            .await?
            .into_iter()
            .find(|permission| permission.permission_name.as_ref() == FORUM_MODERATE_PERMISSION);
        let permission_id = match permission {
            Some(permission) => permission.permission_id,
            None => return require(false, "seeded forum moderation permission was not present"),
        };
        let owner_id = owner.user_id;

        // The owner's content write, split where a concurrent change can interleave: the
        // `users` row now, the `user_roles` row once released.
        let (locked_tx, locked_rx) = oneshot::channel::<i32>();
        let (release_tx, release_rx) = oneshot::channel::<()>();
        let writer_pool = context.pool.clone();
        let writer = tokio::spawn(async move {
            let mut connection = writer_pool.get().await?;
            connection
                .transaction::<(), ActiveUserWriteError, _>(async |connection| {
                    let backend = sql_query("SELECT pg_backend_pid() AS pid")
                        .get_result::<BackendPid>(&mut *connection)
                        .await?;
                    lock_active_user(&mut *connection, owner_id).await?;
                    let _ = locked_tx.send(backend.pid);
                    release_rx.await.map_err(|_| ActiveUserWriteError::Denied)?;
                    lock_active_superuser(&mut *connection, owner_id).await
                })
                .await?;
            Ok(()) as TestResult
        });
        let writer_pid = locked_rx.await?;

        let accounts = Arc::clone(&context.accounts);
        let change = tokio::spawn(async move {
            accounts
                .set_role_permission_as_administrator(
                    owner_id,
                    RoleType::Moderator.id(),
                    permission_id,
                    true,
                    "Grant forum moderation".to_owned(),
                    None,
                )
                .await
        });

        // The writer resumes only once the change waits on one of its row locks, so the
        // change already holds whatever it locked before that row.
        let mut probe = context.pool.get().await?;
        let mut waited = Duration::ZERO;
        loop {
            let sessions = sql_query(
                "SELECT count(*) AS blocked FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid))",
            )
            .bind::<Integer, _>(writer_pid)
            .get_result::<BlockedSessions>(&mut probe)
            .await?;
            if sessions.blocked > 0 {
                break;
            }
            if waited >= QUEUE_WAIT {
                return require(
                    false,
                    "the permission change never waited for the content write",
                );
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            waited += Duration::from_millis(10);
        }
        drop(probe);
        let _ = release_tx.send(());

        match tokio::time::timeout(SETTLE_WAIT, writer).await {
            Ok(joined) => joined??,
            Err(_) => return require(false, "the owner's content write never finished"),
        }
        match tokio::time::timeout(SETTLE_WAIT, change).await {
            Ok(joined) => {
                joined??;
            }
            Err(_) => return require(false, "the permission change never finished"),
        }
        Ok(())
    })
}
