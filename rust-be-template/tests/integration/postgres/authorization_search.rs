//! Authorization user search matches a prefix without letter case and without wildcards.

use rust_be_template::features::accounts::domain::role::RoleType;

use crate::support::{
    database::{DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test},
    fixtures::{
        AccountFixture, AccountTestContext, VALID_PASSWORD, account_test_context, seed_account,
        signup_command,
    },
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn user_search_ignores_letter_case_and_keeps_wildcards_literal() -> TestResult {
    run_database_test(search_case).await
}

fn search_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let actor = seed_account(&context, "SearchActor").await?;
        context
            .accounts
            .assign_role(actor.user_id, RoleType::Younghyun)
            .await?;
        for (user_name, email) in [
            ("MixedCaseSearch", "casefold@example.test"),
            ("UnderscoreOwner", "under_score@example.test"),
            ("UnderscoreDecoy", "underxscore@example.test"),
            ("PercentOwner", "per%cent@example.test"),
            ("PercentDecoy", "perxcent@example.test"),
        ] {
            context
                .accounts
                .signup(signup_command(user_name, email, VALID_PASSWORD, &actor))
                .await?;
        }

        for term in ["mixedcase", "MIXEDCASE", "MixedCase", "CASEFOLD@EXAMPLE"] {
            require(
                found(&context, &actor, term).await? == ["MixedCaseSearch"],
                "a prefix differing only in letter case did not match",
            )?;
        }
        require(
            found(&context, &actor, "Under_S").await? == ["UnderscoreOwner"],
            "an underscore in the term matched as a wildcard",
        )?;
        require(
            found(&context, &actor, "PER%").await? == ["PercentOwner"],
            "a percent sign in the term matched as a wildcard",
        )?;
        require(
            found(&context, &actor, "xedcase").await?.is_empty(),
            "the search matched inside a name instead of at its start",
        )
    })
}

/// User names returned for one search term, in the page's order.
async fn found(
    context: &AccountTestContext,
    actor: &AccountFixture,
    term: &str,
) -> TestResult<Vec<String>> {
    let page = context
        .accounts
        .authorization_users(actor.user_id, Some(term.to_owned()), None, Some(100))
        .await?;
    Ok(page.items.into_iter().map(|user| user.user_name).collect())
}
