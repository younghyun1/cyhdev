//! A system actor is never a login candidate and never receives a password-reset capability.

use diesel::{ExpressionMethods, QueryDsl};
use diesel_async::RunQueryDsl;
use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use rust_be_template::{
    features::accounts::{
        domain::{capability_token::CapabilityToken, lifecycle::SYSTEM_ACTOR_USER_ID},
        error::AccountError,
    },
    schema::{password_reset_tokens, users},
};

use crate::support::{
    database::{
        BoxError, DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test,
    },
    fixtures::{AccountTestContext, VALID_PASSWORD, account_test_context, seed_account},
};

const AUTOMATION_EMAIL: &str = "automation@example.test";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn system_actors_cannot_sign_in_or_reset_a_password() -> TestResult {
    run_database_test(system_actor_case).await
}

fn system_actor_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let mut connection = context.pool.get().await?;
        let seeded_email = users::table
            .find(SYSTEM_ACTOR_USER_ID)
            .select(users::user_email)
            .first::<String>(&mut connection)
            .await?;
        drop(connection);
        require_no_credential_path(&context, SYSTEM_ACTOR_USER_ID, &seeded_email).await?;

        // The seeded actor's address is also refused by email validation. A second actor
        // with a deliverable address shows the repository filter is what protects it.
        let geography = seed_account(&context, "SystemActorGeography").await?;
        let mut connection = context.pool.get().await?;
        let automation = diesel::insert_into(users::table)
            .values((
                users::user_name.eq("automation"),
                users::user_email.eq(AUTOMATION_EMAIL),
                users::user_password_hash.eq("not-a-password-hash"),
                users::user_is_email_verified.eq(true),
                users::user_country.eq(geography.country),
                users::user_language.eq(geography.language),
                users::user_is_system_actor.eq(true),
            ))
            .returning(users::user_id)
            .get_result::<Uuid>(&mut connection)
            .await?;
        drop(connection);
        require_no_credential_path(&context, automation, AUTOMATION_EMAIL).await?;

        // A system actor takes the same path as an unknown email: one rejection, no
        // verification fault from its unparseable stored hash.
        match context
            .accounts
            .login(AUTOMATION_EMAIL, VALID_PASSWORD, None)
            .await
        {
            Err(AccountError::InvalidCredentials) => {}
            Err(error) => return Err(Box::new(error) as BoxError),
            Ok(_) => return require(false, "a system actor received a session"),
        }
        context
            .accounts
            .request_password_reset(AUTOMATION_EMAIL)
            .await?;
        require(
            reset_tokens_for(&context, automation).await? == 0,
            "a reset request stored a token for a system actor",
        )
    })
}

async fn require_no_credential_path(
    context: &AccountTestContext,
    user_id: Uuid,
    email: &str,
) -> TestResult {
    require(
        context
            .repository
            .login_account_by_email(email)
            .await?
            .is_none(),
        "a system actor was returned as a login candidate",
    )?;
    let (_token, digest) = CapabilityToken::generate()?;
    let now = Timestamp::now();
    let receipt = context
        .repository
        .issue_password_reset_token(email, &digest, now, now + SignedDuration::from_mins(30))
        .await?;
    require(
        receipt.is_none(),
        "a system actor received a password-reset receipt",
    )?;
    require(
        reset_tokens_for(context, user_id).await? == 0,
        "a reset token was stored for a system actor",
    )
}

async fn reset_tokens_for(context: &AccountTestContext, user_id: Uuid) -> TestResult<i64> {
    let mut connection = context.pool.get().await?;
    Ok(password_reset_tokens::table
        .filter(password_reset_tokens::user_id.eq(user_id))
        .count()
        .get_result::<i64>(&mut connection)
        .await?)
}
