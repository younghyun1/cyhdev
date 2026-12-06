use diesel::{ExpressionMethods, QueryDsl};
use diesel_async::RunQueryDsl;
use zeroize::Zeroizing;

use rust_be_template::{
    features::accounts::{
        domain::account::{SignupCommand, SignupOutcome},
        error::AccountError,
    },
    schema::{iso_country, iso_country_subdivision, users},
};

use crate::support::{
    database::{
        BoxError, DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test,
    },
    fixtures::{
        AccountTestContext, VALID_PASSWORD, account_test_context, seed_account,
        seed_verified_account, signup_command,
    },
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn concurrent_signup_maps_named_identity_constraints() -> TestResult {
    run_database_test(concurrent_identity_case).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn identities_are_unique_and_matched_without_letter_case() -> TestResult {
    run_database_test(case_insensitive_case).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn signup_refuses_invalid_geography_whether_or_not_the_email_exists() -> TestResult {
    run_database_test(geography_case).await
}

fn concurrent_identity_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let fixture = seed_account(&context, "IdentitySeed").await?;

        let email_a = context.accounts.signup(signup_command(
            "ConcurrentEmailA",
            "concurrent@example.test",
            VALID_PASSWORD,
            &fixture,
        ));
        let email_b = context.accounts.signup(signup_command(
            "ConcurrentEmailB",
            "concurrent@example.test",
            VALID_PASSWORD,
            &fixture,
        ));
        let (email_a, email_b) = tokio::join!(email_a, email_b);
        require(
            matches!(
                (&email_a, &email_b),
                (
                    Ok(SignupOutcome::Registered(_)),
                    Ok(SignupOutcome::ReplacedUnverified(_))
                ) | (
                    Ok(SignupOutcome::ReplacedUnverified(_)),
                    Ok(SignupOutcome::Registered(_))
                )
            ),
            "concurrent email signup did not register once and replace once",
        )?;
        require(
            accounts_with_email(&context, "concurrent@example.test").await? == 1,
            "concurrent email signup created more than one account",
        )?;

        let name_a = context.accounts.signup(signup_command(
            "ConcurrentName",
            "concurrent-name-a@example.test",
            VALID_PASSWORD,
            &fixture,
        ));
        let name_b = context.accounts.signup(signup_command(
            "ConcurrentName",
            "concurrent-name-b@example.test",
            VALID_PASSWORD,
            &fixture,
        ));
        let (name_a, name_b) = tokio::join!(name_a, name_b);
        require(
            matches!(
                (&name_a, &name_b),
                (Ok(_), Err(AccountError::DuplicateUserName(_)))
                    | (Err(AccountError::DuplicateUserName(_)), Ok(_))
            ),
            "concurrent username signup did not yield one success and one username conflict",
        )?;

        let public_account = context.accounts.public_account(&fixture.user_name).await?;
        require(
            public_account.user_id == fixture.user_id,
            "public account lookup returned the wrong unique account",
        )
    })
}

fn case_insensitive_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let fixture = seed_verified_account(&context, "CaseOwner").await?;
        let login = context
            .accounts
            .login(&fixture.email.to_uppercase(), VALID_PASSWORD, None)
            .await?;
        require(
            login.user_id == fixture.user_id,
            "email lookup depended on letter case",
        )?;
        match context
            .accounts
            .signup(signup_command(
                &fixture.user_name.to_uppercase(),
                "case-other@example.test",
                VALID_PASSWORD,
                &fixture,
            ))
            .await
        {
            Err(AccountError::DuplicateUserName(_)) => {}
            Err(error) => return Err(Box::new(error) as BoxError),
            Ok(_) => return require(false, "user names differing by case were both accepted"),
        }
        let mixed = context
            .accounts
            .signup(signup_command(
                "MixedCaseName",
                "Mixed.Case@Example.TEST",
                VALID_PASSWORD,
                &fixture,
            ))
            .await?;
        require(
            matches!(mixed, SignupOutcome::Registered(ref receipt)
                if receipt.user_email == "mixed.case@example.test"),
            "signup did not store the email in lowercase",
        )?;
        let public = context.accounts.public_account("mixedcasename").await?;
        require(
            public.user_name == "MixedCaseName",
            "user name did not keep its display case",
        )
    })
}

fn geography_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let verified = seed_verified_account(&context, "GeographyVerified").await?;
        let pending = seed_account(&context, "GeographyPending").await?;
        let mut connection = context.pool.get().await?;
        let non_country = iso_country::table
            .filter(iso_country::is_country.eq(false))
            .order(iso_country::country_code.asc())
            .select(iso_country::country_code)
            .first::<i32>(&mut connection)
            .await?;
        let (subdivision_country, subdivision) = iso_country_subdivision::table
            .inner_join(iso_country::table)
            .filter(iso_country::is_country.eq(true))
            .order(iso_country_subdivision::subdivision_id.asc())
            .select((
                iso_country_subdivision::country_code,
                iso_country_subdivision::subdivision_id,
            ))
            .first::<(i32, i32)>(&mut connection)
            .await?;
        let other_country = iso_country::table
            .filter(iso_country::is_country.eq(true))
            .filter(iso_country::country_code.ne(subdivision_country))
            .order(iso_country::country_code.asc())
            .select(iso_country::country_code)
            .first::<i32>(&mut connection)
            .await?;
        drop(connection);

        let language = verified.language;
        let invalid = [
            (i32::MAX, language, None),
            (non_country, language, None),
            (verified.country, i32::MAX, None),
            (other_country, language, Some(subdivision)),
            (verified.country, language, Some(i32::MAX)),
        ];
        // A new address, an unverified registration, and a verified one must all be refused
        // the same way, so the answer says nothing about which of them the email is.
        let emails = [
            "geography-new@example.test",
            pending.email.as_str(),
            verified.email.as_str(),
        ];
        for (country, language, subdivision) in invalid {
            for email in emails {
                let outcome = context
                    .accounts
                    .signup(SignupCommand {
                        user_name: "GeographyAttempt".to_owned(),
                        user_email: email.to_owned(),
                        password: Zeroizing::new(VALID_PASSWORD.to_owned()),
                        country,
                        language,
                        subdivision,
                    })
                    .await;
                match outcome {
                    Err(AccountError::InvalidAccountGeography) => {}
                    Err(error) => return Err(Box::new(error) as BoxError),
                    Ok(_) => return require(false, "signup accepted invalid geography"),
                }
            }
        }
        require(
            accounts_with_email(&context, "geography-new@example.test").await? == 0,
            "a refused signup still created an account",
        )?;
        let mut connection = context.pool.get().await?;
        let pending_name = users::table
            .find(pending.user_id)
            .select(users::user_name)
            .first::<String>(&mut connection)
            .await?;
        drop(connection);
        require(
            pending_name == pending.user_name,
            "a refused signup still replaced the unverified registration",
        )?;

        let accepted = context
            .accounts
            .signup(SignupCommand {
                user_name: "GeographyAccepted".to_owned(),
                user_email: "geography-new@example.test".to_owned(),
                password: Zeroizing::new(VALID_PASSWORD.to_owned()),
                country: subdivision_country,
                language,
                subdivision: Some(subdivision),
            })
            .await?;
        require(
            matches!(accepted, SignupOutcome::Registered(_)),
            "a subdivision of the selected country was refused",
        )
    })
}

async fn accounts_with_email(context: &AccountTestContext, email: &str) -> TestResult<i64> {
    let mut connection = context.pool.get().await?;
    Ok(users::table
        .filter(users::user_email.eq(email))
        .count()
        .get_result::<i64>(&mut connection)
        .await?)
}
