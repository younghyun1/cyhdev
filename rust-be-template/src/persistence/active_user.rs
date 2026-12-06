//! Transaction-local account authority for authenticated content writes.
//!
//! Two predicates exist and each caller keeps the one it had. Photograph
//! writes, live-chat moderation, and account administration require only
//! that the account is not deleted ([`lock_active_user`],
//! [`lock_active_superuser`]). Blog and WebAssembly writes also require a
//! verified, non-system account that has not been hard purged
//! ([`lock_verified_user_role`]). Merging the two would change which accounts
//! may write photograph comments and votes, so they stay separate here.
//!
//! Every lock here takes the account's `users` row before its `user_roles`
//! row. The owner-set lock that role, permission, and deletion changes take
//! locks each owner's rows in the same order; the opposite order would let an
//! owner's own write and such a change deadlock.

use diesel::{ExpressionMethods, OptionalExtension, QueryDsl};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use uuid::Uuid;

use crate::{
    features::accounts::domain::role::RoleType,
    schema::{user_roles, users},
};

#[derive(Debug, thiserror::Error)]
pub enum ActiveUserWriteError {
    #[error("authenticated account is no longer active")]
    Inactive,
    #[error("authenticated account cannot mutate this content")]
    Denied,
    #[error("content write failed: {0}")]
    Database(#[from] diesel::result::Error),
}

/// Lock the authoritative account row before an authenticated content mutation.
///
/// Callers take this lock before any content row, so every content write uses
/// the same user-then-content order. `FOR SHARE` suffices because the check
/// only asserts the actor is active: lifecycle deletion takes `FOR UPDATE` on
/// the same row, which conflicts with a share lock. Keeping this guard and the
/// write in one transaction means the write either commits before deletion, or
/// waits for it, re-evaluates `user_deleted_at` against the committed row, and
/// fails without mutating retained content. Share locks do not conflict with
/// each other, so one account's concurrent writes no longer queue on its row.
pub async fn lock_active_user(
    conn: &mut AsyncPgConnection,
    user_id: Uuid,
) -> Result<(), ActiveUserWriteError> {
    let active_user_id = users::table
        .filter(users::user_id.eq(user_id))
        .filter(users::user_deleted_at.is_null())
        .select(users::user_id)
        .for_share()
        .first::<Uuid>(conn)
        .await
        .optional()?;
    match active_user_id {
        Some(_) => Ok(()),
        None => Err(ActiveUserWriteError::Inactive),
    }
}

/// Lock and recheck both active account state and current superuser authority.
pub async fn lock_active_superuser(
    conn: &mut AsyncPgConnection,
    user_id: Uuid,
) -> Result<(), ActiveUserWriteError> {
    lock_active_user(conn, user_id).await?;
    match lock_current_role(conn, user_id).await? {
        Some(role) if role.is_superuser() => Ok(()),
        _ => Err(ActiveUserWriteError::Denied),
    }
}

/// Lock an account that may write blog or WebAssembly content and return its
/// current role.
///
/// The account must be active, verified, not a system actor, and not hard
/// purged; otherwise the result is `Inactive`. An account without a known
/// role is `Denied`. The locks and their order are those of
/// [`lock_active_user`] followed by the role row, so the same reasoning
/// holds: deletion, purge, and role assignment wait for the caller's write
/// to commit, or the caller waits and then fails against the committed rows.
pub async fn lock_verified_user_role(
    conn: &mut AsyncPgConnection,
    user_id: Uuid,
) -> Result<RoleType, ActiveUserWriteError> {
    let active_user_id = users::table
        .filter(users::user_id.eq(user_id))
        .filter(users::user_deleted_at.is_null())
        .filter(users::user_hard_purged_at.is_null())
        .filter(users::user_is_email_verified.eq(true))
        .filter(users::user_is_system_actor.eq(false))
        .select(users::user_id)
        .for_share()
        .first::<Uuid>(conn)
        .await
        .optional()?;
    if active_user_id.is_none() {
        return Err(ActiveUserWriteError::Inactive);
    }
    match lock_current_role(conn, user_id).await? {
        Some(role) => Ok(role),
        None => Err(ActiveUserWriteError::Denied),
    }
}

/// Share-locks the account's role assignment and returns the role it names.
///
/// Role assignment updates the `user_roles` row, which conflicts with this
/// share lock, so the role cannot change before the caller's write commits.
async fn lock_current_role(
    conn: &mut AsyncPgConnection,
    user_id: Uuid,
) -> Result<Option<RoleType>, diesel::result::Error> {
    let role_id = user_roles::table
        .filter(user_roles::user_id.eq(user_id))
        .select(user_roles::role_id)
        .for_share()
        .first::<Uuid>(conn)
        .await
        .optional()?;
    Ok(role_id.and_then(RoleType::from_uuid))
}
