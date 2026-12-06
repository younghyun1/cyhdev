//! Forum retention, authority, notification fanout, and keyset paging over one topic.

use jiff_diesel::ToDiesel;
use std::sync::Arc;

use diesel::{ExpressionMethods, QueryDsl};
use diesel_async::RunQueryDsl;
use uuid::Uuid;

use rust_be_template::{
    features::{
        accounts::domain::role::RoleType,
        forum::{
            error::ForumError, repository::forum_repository::ForumRepository,
            service::forum_service::ForumService,
        },
    },
    schema::forum_replies,
};

use super::{lifecycle::expiry_and_account_deletion, moderation::moderation_and_stale_edits};
use crate::support::{
    database::{
        BoxError, DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test,
    },
    fixtures::{account_test_context, seed_account},
    roles::seed_role,
};

/// The three accounts of the case: one writes, one subscribes, one moderates.
pub(super) struct Participants {
    pub(super) author: Uuid,
    pub(super) subscriber: Uuid,
    pub(super) moderator: Uuid,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn forum_enforces_retention_authority_fanout_and_keysets() -> TestResult {
    run_database_test(forum_case).await
}

fn forum_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let author = seed_account(&context, "ForumAuthor").await?;
        let subscriber = seed_account(&context, "ForumSubscriber").await?;
        let moderator = seed_account(&context, "ForumModerator").await?;
        for token in [
            author.verification_token,
            subscriber.verification_token,
            moderator.verification_token,
        ] {
            context.accounts.verify_email(token).await?;
        }
        seed_role(&context.pool, moderator.user_id, RoleType::Younghyun).await?;
        let repository = Arc::new(ForumRepository::new(context.pool.clone()));
        let forum = ForumService::new(Arc::clone(&repository), Arc::clone(&context.accounts));

        let topic = forum
            .create_topic(
                author.user_id,
                "A retained forum topic".to_owned(),
                "Plain text opening body".to_owned(),
            )
            .await?;
        let search_hit = forum
            .topics(Some("retained".to_owned()), None, None, None, Some(10))
            .await?;
        let search_miss = forum
            .topics(
                Some("definitely-no-match".to_owned()),
                None,
                None,
                None,
                Some(10),
            )
            .await?;
        require(
            search_hit
                .items
                .iter()
                .any(|item| item.topic.topic_id == topic.item_id),
            "full-text search missed a visible topic",
        )?;
        require(
            search_miss.items.is_empty(),
            "full-text search returned a nonmatching topic",
        )?;
        require(
            forum
                .set_subscription(subscriber.user_id, topic.item_id, true)
                .await?,
            "subscriber was not subscribed",
        )?;
        let first_reply = forum
            .create_reply(
                author.user_id,
                topic.item_id,
                "First retained reply".to_owned(),
            )
            .await?;
        let second_reply = forum
            .create_reply(
                author.user_id,
                topic.item_id,
                "Second retained reply".to_owned(),
            )
            .await?;

        let tied_at = jiff::Timestamp::now();
        let mut tie_connection = context.pool.get().await?;
        diesel::update(forum_replies::table.filter(
            forum_replies::forum_reply_id.eq_any([first_reply.item_id, second_reply.item_id]),
        ))
        .set((
            forum_replies::forum_reply_created_at.eq(tied_at.to_diesel()),
            forum_replies::forum_reply_updated_at.eq(tied_at.to_diesel()),
        ))
        .execute(&mut tie_connection)
        .await?;
        drop(tie_connection);
        let first_page = forum
            .topic(topic.item_id, None, None, None, Some(1))
            .await?;
        let cursor = first_page
            .replies
            .next_cursor
            .ok_or_else(|| Box::new(ForumError::InvalidCursor) as BoxError)?;
        let second_page = forum
            .topic(
                topic.item_id,
                None,
                Some(cursor.created_at),
                Some(cursor.reply_id),
                Some(1),
            )
            .await?;
        require(
            first_page.replies.items[0].reply.reply_id
                != second_page.replies.items[0].reply.reply_id,
            "reply keyset duplicated a tied timestamp row",
        )?;

        let detail = forum
            .topic(topic.item_id, Some(author.user_id), None, None, Some(100))
            .await?;
        require(
            detail.topic.topic.reply_count == 2,
            "retained reply count did not increment transactionally",
        )?;
        require(
            detail.replies.items.len() == 2,
            "reply page did not return both retained rows",
        )?;
        require(
            detail
                .replies
                .items
                .iter()
                .all(|item| !item.author.is_deleted()),
            "repeated author projection was consumed after its first use",
        )?;

        let inbox = forum
            .notifications(subscriber.user_id, None, None, Some(100))
            .await?;
        require(
            inbox.items.len() == 2,
            "reply fanout did not create exactly one notification per reply",
        )?;
        require(
            inbox
                .items
                .iter()
                .all(|item| item.notification.actor_user_id == author.user_id),
            "notification actor attribution changed",
        )?;
        let read_at = forum
            .mark_notification_read(
                subscriber.user_id,
                inbox.items[0].notification.notification_id,
            )
            .await?;
        require(
            read_at <= jiff::Timestamp::now(),
            "notification read timestamp is in the future",
        )?;

        let people = Participants {
            author: author.user_id,
            subscriber: subscriber.user_id,
            moderator: moderator.user_id,
        };
        moderation_and_stale_edits(&context, &forum, &people, &first_reply, &second_reply).await?;
        expiry_and_account_deletion(&context, &forum, &people, topic.item_id).await
    })
}
