//! Notification expiry and the forum state that account deletion keeps or removes.

use jiff_diesel::ToDiesel;

use diesel::{ExpressionMethods, QueryDsl, dsl::count_star};
use diesel_async::RunQueryDsl;
use uuid::Uuid;

use rust_be_template::{
    features::forum::service::forum_service::ForumService,
    schema::{forum_notifications, forum_topic_subscriptions, forum_topics},
};

use super::retention::Participants;
use crate::support::{
    database::{TestResult, require},
    fixtures::{AccountTestContext, VALID_PASSWORD},
};

/// Expired notifications are pruned in bounds; deleting the author masks their content,
/// and deleting the subscriber removes their private inbox and subscriptions while the
/// authored topic stays.
pub(super) async fn expiry_and_account_deletion(
    context: &AccountTestContext,
    forum: &ForumService,
    people: &Participants,
    topic_id: Uuid,
) -> TestResult {
    let expired_created_at = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(24 * 91);
    let mut expiry_connection = context.pool.get().await?;
    diesel::update(
        forum_notifications::table.filter(
            forum_notifications::forum_notification_recipient_user_id.eq(people.subscriber),
        ),
    )
    .set((
        forum_notifications::forum_notification_created_at.eq(expired_created_at.to_diesel()),
        forum_notifications::forum_notification_expires_at
            .eq((expired_created_at + jiff::SignedDuration::from_hours(24 * 90)).to_diesel()),
    ))
    .execute(&mut expiry_connection)
    .await?;
    drop(expiry_connection);
    let pruned = forum.prune_notifications().await?;
    require(
        pruned.deleted == 2 && !pruned.remaining_expired,
        "bounded notification expiry did not remove the due inbox",
    )?;
    forum
        .create_reply(
            people.author,
            topic_id,
            "Notification retained until recipient deletion".to_owned(),
        )
        .await?;
    let recreated_inbox = forum
        .notifications(people.subscriber, None, None, Some(100))
        .await?;
    require(
        recreated_inbox.items.len() == 1,
        "notification inbox was not repopulated before lifecycle cleanup",
    )?;

    context
        .accounts
        .soft_delete_account(people.author, VALID_PASSWORD)
        .await?;
    let retained = forum.topic(topic_id, None, None, None, Some(100)).await?;
    require(
        retained.topic.author.is_deleted(),
        "deleted topic author was not masked",
    )?;
    require(
        retained
            .replies
            .items
            .iter()
            .all(|item| item.author.is_deleted()),
        "deleted repeated reply author was not masked",
    )?;

    context
        .accounts
        .soft_delete_account(people.subscriber, VALID_PASSWORD)
        .await?;
    let mut connection = context.pool.get().await?;
    let subscriptions = forum_topic_subscriptions::table
        .filter(forum_topic_subscriptions::forum_topic_subscription_user_id.eq(people.subscriber))
        .select(count_star())
        .first::<i64>(&mut connection)
        .await?;
    let notifications = forum_notifications::table
        .filter(forum_notifications::forum_notification_recipient_user_id.eq(people.subscriber))
        .select(count_star())
        .first::<i64>(&mut connection)
        .await?;
    let retained_topics = forum_topics::table
        .filter(forum_topics::forum_topic_id.eq(topic_id))
        .select(count_star())
        .first::<i64>(&mut connection)
        .await?;
    require(
        subscriptions == 0 && notifications == 0,
        "soft deletion retained private forum inbox state",
    )?;
    require(
        retained_topics == 1,
        "soft deletion removed authored forum content",
    )
}
