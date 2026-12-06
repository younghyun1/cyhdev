//! Account locks taken at the start of every photograph write transaction.

use diesel_async::AsyncPgConnection;
use uuid::Uuid;

use crate::{
    features::photography::error::PhotographyError,
    persistence::active_user::{ActiveUserWriteError, lock_active_superuser, lock_active_user},
};

/// Locks the acting account, which must not be deleted, before any content row.
pub(super) async fn lock_actor(
    connection: &mut AsyncPgConnection,
    user_id: Uuid,
) -> Result<(), PhotographyError> {
    map_authority(lock_active_user(connection, user_id).await)
}

/// Locks the acting account and its role, which must be a superuser's.
pub(super) async fn lock_superuser(
    connection: &mut AsyncPgConnection,
    user_id: Uuid,
) -> Result<(), PhotographyError> {
    map_authority(lock_active_superuser(connection, user_id).await)
}

fn map_authority(result: Result<(), ActiveUserWriteError>) -> Result<(), PhotographyError> {
    match result {
        Ok(()) => Ok(()),
        Err(ActiveUserWriteError::Inactive) => Err(PhotographyError::InactiveAccount),
        // The account locks never report a missing target, so it has no
        // outcome of its own here and is answered like any other refusal.
        Err(ActiveUserWriteError::Denied | ActiveUserWriteError::TargetNotFound) => {
            Err(PhotographyError::Forbidden)
        }
        Err(ActiveUserWriteError::Database(error)) => Err(PhotographyError::Query(error)),
    }
}
