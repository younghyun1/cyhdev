//! Database-current Younghyun authority checks for privileged account work.

use diesel::{ExpressionMethods, QueryDsl, dsl::exists};
use diesel_async::RunQueryDsl;
use uuid::Uuid;

use crate::{
    features::accounts::{
        authorization_error::AuthorizationError, domain::role::RoleType, error::AccountError,
        repository::lifecycle_state::not_deleted,
    },
    persistence::active_user::{ActiveUserWriteError, lock_active_superuser},
    schema::{user_roles, users},
};

#[derive(Clone, Debug)]
pub(super) struct LockedYounghyun {
    pub(super) user_id: Uuid,
}

pub(super) async fn ensure_current_younghyun(
    connection: &mut diesel_async::AsyncPgConnection,
    actor_user_id: Uuid,
) -> Result<(), AuthorizationError> {
    let current = user_roles::table
        .inner_join(users::table)
        .filter(user_roles::user_id.eq(actor_user_id))
        .filter(user_roles::role_id.eq(RoleType::Younghyun.id()))
        .filter(not_deleted());
    let allowed = diesel::select(exists(current))
        .get_result::<bool>(&mut *connection)
        .await?;
    if allowed {
        Ok(())
    } else {
        Err(AuthorizationError::Unauthorized)
    }
}

/// Rechecks, inside the caller's transaction, that the requester is an active owner now.
///
/// The RAM session role that admitted the request may be stale. The requester's account
/// and role rows are share-locked, which is enough to hold that authority until commit:
/// deletion and demotion both need `FOR UPDATE` on the same rows and therefore wait.
/// Share locks do not conflict with each other or with the key-share lock an insert
/// referencing the requester takes, so an administrative read does not block the
/// requester's own writes.
pub(super) async fn lock_current_owner(
    connection: &mut diesel_async::AsyncPgConnection,
    requester_id: Uuid,
) -> Result<(), AccountError> {
    match lock_active_superuser(connection, requester_id).await {
        Ok(()) => Ok(()),
        Err(ActiveUserWriteError::Database(error)) => Err(AccountError::Mutation(error)),
        Err(ActiveUserWriteError::Inactive | ActiveUserWriteError::Denied) => {
            Err(AccountError::HardPurgeRequesterUnauthorized)
        }
    }
}

/// Locks every active Younghyun assignment in stable order before a change.
/// Competing demotions therefore serialize and re-evaluate the same authority set.
pub(super) async fn lock_active_younghyun_authority(
    connection: &mut diesel_async::AsyncPgConnection,
    actor_user_id: Uuid,
) -> Result<(LockedYounghyun, usize), AuthorizationError> {
    let owners = lock_active_younghyun_assignments(connection).await?;
    let owner_count = owners.len();
    match owners.into_iter().find(|user_id| *user_id == actor_user_id) {
        Some(user_id) => Ok((LockedYounghyun { user_id }, owner_count)),
        None => Err(AuthorizationError::Unauthorized),
    }
}

/// Locks the owner set before any target account row in a destructive mutation.
///
/// Deletion and role changes share this order so each observes the owner set left
/// by the previous commit, even when separate processes issue the mutations.
///
/// `FOR UPDATE` without `OF` locks every table of a joined row in `FROM` order, so
/// `users` is named first. Each owner's `users` row is then locked before its
/// `user_roles` row, the order every content write and administrative check takes them
/// in `crate::persistence::active_user`. In the other order, an owner whose own write
/// held its `users` row while a role, permission, or deletion change locked the owner
/// set would wait for the change while the change waited for it, and PostgreSQL would
/// abort one of them as a deadlock.
pub(super) async fn lock_active_younghyun_assignments(
    connection: &mut diesel_async::AsyncPgConnection,
) -> Result<Vec<Uuid>, diesel::result::Error> {
    users::table
        .inner_join(user_roles::table)
        .filter(user_roles::role_id.eq(RoleType::Younghyun.id()))
        .filter(not_deleted())
        .order(users::user_id.asc())
        .select(users::user_id)
        .for_update()
        .load::<Uuid>(&mut *connection)
        .await
}
