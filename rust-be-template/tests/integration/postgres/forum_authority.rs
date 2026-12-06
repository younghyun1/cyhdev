//! A forum authority lease excludes permission-binding changes until it is released.

use std::{sync::Arc, time::Duration};

use rust_be_template::features::accounts::{
    domain::role::RoleType, repository::forum_authority::FORUM_MODERATE_PERMISSION,
};

use crate::support::{
    database::{DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test},
    fixtures::{account_test_context, seed_verified_account},
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn permission_revocation_waits_for_an_active_forum_lease() -> TestResult {
    run_database_test(lease_case).await
}

fn lease_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let owner = seed_verified_account(&context, "ForumLeaseOwner").await?;
        let moderator = seed_verified_account(&context, "ForumLeaseModerator").await?;
        context
            .accounts
            .assign_role(owner.user_id, RoleType::Younghyun)
            .await?;
        context
            .accounts
            .assign_role(moderator.user_id, RoleType::Moderator)
            .await?;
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
        context
            .accounts
            .set_role_permission_as_administrator(
                owner.user_id,
                RoleType::Moderator.id(),
                permission_id,
                true,
                "Grant forum moderation".to_owned(),
                None,
            )
            .await?;

        let lease = context
            .accounts
            .acquire_forum_authority(moderator.user_id)
            .await?;
        require(
            lease.authority().can_moderate,
            "the lease did not see the granted moderation permission",
        )?;
        let accounts = Arc::clone(&context.accounts);
        let actor_user_id = owner.user_id;
        let mut revocation = tokio::spawn(async move {
            accounts
                .set_role_permission_as_administrator(
                    actor_user_id,
                    RoleType::Moderator.id(),
                    permission_id,
                    false,
                    "Revoke forum moderation".to_owned(),
                    None,
                )
                .await
        });
        require(
            tokio::time::timeout(Duration::from_millis(100), &mut revocation)
                .await
                .is_err(),
            "permission revocation committed under an active forum lease",
        )?;
        // The moderation this lease authorized would still commit against a current grant.
        require(
            context
                .accounts
                .has_current_permission(moderator.user_id, FORUM_MODERATE_PERMISSION)
                .await?,
            "the permission was revoked while the lease was held",
        )?;
        drop(lease);
        revocation.await??;

        let fresh = context
            .accounts
            .acquire_forum_authority(moderator.user_id)
            .await?;
        require(
            !fresh.authority().can_moderate,
            "a lease taken after the revocation still allowed moderation",
        )
    })
}
