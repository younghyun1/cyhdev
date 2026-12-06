//! The forum down migration refuses to run while forum content exists.

use std::sync::Arc;

use diesel::{Connection, pg::PgConnection};
use diesel_migrations::MigrationHarness;

use rust_be_template::{
    features::forum::{
        repository::forum_repository::ForumRepository, service::forum_service::ForumService,
    },
    init::db_migrations::MIGRATIONS,
};

use crate::support::{
    database::{DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test},
    fixtures::{account_test_context, seed_account},
    migrations::rewind_to_migration,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn forum_down_migration_refuses_existing_content() -> TestResult {
    run_database_test(forum_down_guard_case).await
}

fn forum_down_guard_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let author = seed_account(&context, "ForumDownGuard").await?;
        context
            .accounts
            .verify_email(author.verification_token)
            .await?;
        let repository = Arc::new(ForumRepository::new(context.pool.clone()));
        let forum = ForumService::new(repository, Arc::clone(&context.accounts));
        forum
            .create_topic(
                author.user_id,
                "Rollback guard topic".to_owned(),
                "Retained forum content".to_owned(),
            )
            .await?;
        let database_url = database.database_url().to_owned();
        let refused = tokio::task::spawn_blocking(move || -> TestResult<bool> {
            let mut connection = PgConnection::establish(&database_url)?;
            rewind_to_migration(&mut connection, "202608300600000000")?;
            Ok(connection.revert_last_migration(MIGRATIONS).is_err())
        })
        .await??;
        require(refused, "forum down migration accepted existing content")
    })
}
