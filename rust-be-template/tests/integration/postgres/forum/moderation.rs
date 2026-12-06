//! Database-current moderation authority, append-only audit, and optimistic revisions.

use diesel::{ExpressionMethods, QueryDsl};
use diesel_async::RunQueryDsl;
use uuid::Uuid;

use rust_be_template::{
    features::forum::{
        domain::{enums::ForumModerationAction, models::ForumMutationReceipt},
        error::ForumError,
        service::forum_service::ForumService,
    },
    schema::forum_moderation_audit_events,
};

use super::retention::Participants;
use crate::support::{
    database::{TestResult, require},
    fixtures::AccountTestContext,
};

/// Only the moderator may hide and restore a reply, the audit rows that record it cannot
/// be rewritten, and an edit against an old revision conflicts.
pub(super) async fn moderation_and_stale_edits(
    context: &AccountTestContext,
    forum: &ForumService,
    people: &Participants,
    first_reply: &ForumMutationReceipt,
    second_reply: &ForumMutationReceipt,
) -> TestResult {
    let forbidden = forum
        .moderate_reply(
            people.subscriber,
            first_reply.item_id,
            ForumModerationAction::ReplyHidden,
            "Hide content after a documented moderation review".to_owned(),
            first_reply.revision,
            None,
        )
        .await;
    require(
        matches!(forbidden, Err(ForumError::ModerationForbidden)),
        "ordinary account received forum moderation authority",
    )?;
    let hidden = forum
        .moderate_reply(
            people.moderator,
            first_reply.item_id,
            ForumModerationAction::ReplyHidden,
            "Hide content after a documented moderation review".to_owned(),
            first_reply.revision,
            Some(Uuid::now_v7()),
        )
        .await?;
    let restored = forum
        .moderate_reply(
            people.moderator,
            first_reply.item_id,
            ForumModerationAction::ReplyRestored,
            "Restore content after completing moderation review".to_owned(),
            hidden.revision,
            None,
        )
        .await?;
    require(
        restored.revision == hidden.revision + 1,
        "moderation revision did not advance",
    )?;
    let mut audit_connection = context.pool.get().await?;
    let audit_update = diesel::update(forum_moderation_audit_events::table.filter(
        forum_moderation_audit_events::forum_moderation_audit_event_id.eq(hidden.audit_event_id),
    ))
    .set(
        forum_moderation_audit_events::forum_moderation_audit_event_reason
            .eq("Attempt to rewrite immutable audit history"),
    )
    .execute(&mut audit_connection)
    .await;
    let audit_delete = diesel::delete(forum_moderation_audit_events::table.filter(
        forum_moderation_audit_events::forum_moderation_audit_event_id.eq(hidden.audit_event_id),
    ))
    .execute(&mut audit_connection)
    .await;
    require(
        audit_update.is_err() && audit_delete.is_err(),
        "append-only forum audit accepted mutation",
    )?;
    drop(audit_connection);
    let stale = forum
        .update_reply(
            people.author,
            second_reply.item_id,
            "stale update".to_owned(),
            second_reply.revision + 1,
        )
        .await;
    require(
        matches!(stale, Err(ForumError::RevisionConflict)),
        "stale reply edit did not conflict",
    )?;
    Ok(())
}
