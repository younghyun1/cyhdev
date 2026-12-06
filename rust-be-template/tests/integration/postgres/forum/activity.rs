//! Reply activity never moves backward, and topic deletion removes its subscriptions.

use std::sync::Arc;

use diesel::{ExpressionMethods, QueryDsl, dsl::count_star};
use diesel_async::RunQueryDsl;

use rust_be_template::{
    features::forum::{
        domain::validation::ForumBody, error::ForumError,
        repository::forum_repository::ForumRepository, service::forum_service::ForumService,
    },
    schema::forum_topic_subscriptions,
};

use crate::support::{
    database::{DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test},
    fixtures::{account_test_context, seed_account},
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn forum_reply_activity_is_monotonic_and_topic_deletion_cleans_subscriptions() -> TestResult {
    run_database_test(forum_activity_and_cleanup_case).await
}

fn forum_activity_and_cleanup_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let author = seed_account(&context, "ForumActivityAuthor").await?;
        context
            .accounts
            .verify_email(author.verification_token)
            .await?;
        let repository = Arc::new(ForumRepository::new(context.pool.clone()));
        let forum = ForumService::new(Arc::clone(&repository), Arc::clone(&context.accounts));
        let topic = forum
            .create_topic(
                author.user_id,
                "Monotonic reply activity".to_owned(),
                "Opening body".to_owned(),
            )
            .await?;
        let later = jiff::Timestamp::from_second(jiff::Timestamp::now().as_second() + 7_200)
            .map_err(|_| ForumError::CountOverflow)?;
        let earlier = later - jiff::SignedDuration::from_hours(1);
        let body = ForumBody::try_new("A retained reply".to_owned())
            .map_err(|_| ForumError::InvalidBody)?;
        repository
            .create_reply(author.user_id, topic.item_id, &body, later)
            .await?;
        repository
            .create_reply(author.user_id, topic.item_id, &body, earlier)
            .await?;

        let detail = forum
            .topic(topic.item_id, Some(author.user_id), None, None, Some(10))
            .await?;
        require(
            detail.topic.topic.last_activity_at == later && detail.topic.topic.updated_at == later,
            "an older reply timestamp moved topic activity backward",
        )?;
        repository
            .delete_topic(
                author.user_id,
                topic.item_id,
                detail.topic.topic.revision,
                later + jiff::SignedDuration::from_hours(1),
            )
            .await?;
        let mut connection = context.pool.get().await?;
        let subscriptions = forum_topic_subscriptions::table
            .filter(forum_topic_subscriptions::forum_topic_subscription_topic_id.eq(topic.item_id))
            .select(count_star())
            .first::<i64>(&mut connection)
            .await?;
        require(
            subscriptions == 0,
            "topic deletion retained unusable subscriptions",
        )
    })
}
