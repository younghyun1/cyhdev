//! Post-commit session refresh reads the stored role and repairs a row that has none.

use diesel::{ExpressionMethods, OptionalExtension, QueryDsl};
use diesel_async::RunQueryDsl;
use uuid::Uuid;

use rust_be_template::{
    features::accounts::domain::{account::ProfileUpdateCommand, role::RoleType},
    schema::user_roles,
};

use crate::support::{
    database::{DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test},
    fixtures::{
        AccountFixture, AccountTestContext, VALID_PASSWORD, account_test_context,
        seed_verified_account,
    },
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn session_refresh_uses_the_stored_role_and_defaults_a_legacy_row() -> TestResult {
    run_database_test(refresh_role_case).await
}

fn refresh_role_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let account = seed_verified_account(&context, "RefreshRole").await?;
        let login = context
            .accounts
            .login(&account.email, VALID_PASSWORD, None)
            .await?;

        // Written past the service on purpose: the next refresh has only PostgreSQL to
        // learn the role from.
        let mut connection = context.pool.get().await?;
        diesel::update(user_roles::table.filter(user_roles::user_id.eq(account.user_id)))
            .set(user_roles::role_id.eq(RoleType::Moderator.id()))
            .execute(&mut connection)
            .await?;
        drop(connection);
        rename(&context, &account, "RefreshRoleStored").await?;
        let session = context.sessions.lookup(login.session_token.expose()).await;
        require(
            matches!(&session, Some(session) if session.role_type == RoleType::Moderator
                && session.user_name.as_ref() == "RefreshRoleStored"),
            "refresh did not publish the stored role with the committed profile",
        )?;

        // An account that predates role assignment has no row; refresh gives it the default.
        let mut connection = context.pool.get().await?;
        diesel::delete(user_roles::table.filter(user_roles::user_id.eq(account.user_id)))
            .execute(&mut connection)
            .await?;
        drop(connection);
        rename(&context, &account, "RefreshRoleLegacy").await?;
        let session = context.sessions.lookup(login.session_token.expose()).await;
        require(
            matches!(&session, Some(session) if session.role_type == RoleType::User
                && session.user_name.as_ref() == "RefreshRoleLegacy"),
            "refresh did not default the role of a row without an assignment",
        )?;
        require(
            stored_role_id(&context, account.user_id).await? == Some(RoleType::User.id()),
            "the default role was not persisted for the legacy row",
        )
    })
}

/// A committed profile change, which refreshes every session of the account.
async fn rename(
    context: &AccountTestContext,
    account: &AccountFixture,
    user_name: &str,
) -> TestResult {
    context
        .accounts
        .update_profile(
            account.user_id,
            VALID_PASSWORD,
            ProfileUpdateCommand {
                user_name: user_name.to_owned(),
                country: account.country,
                language: account.language,
                subdivision: None,
            },
        )
        .await?;
    Ok(())
}

async fn stored_role_id(context: &AccountTestContext, user_id: Uuid) -> TestResult<Option<Uuid>> {
    let mut connection = context.pool.get().await?;
    Ok(user_roles::table
        .filter(user_roles::user_id.eq(user_id))
        .select(user_roles::role_id)
        .first::<Uuid>(&mut connection)
        .await
        .optional()?)
}
