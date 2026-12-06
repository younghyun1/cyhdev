//! Account deletion, retention, and permanent tombstone values.

use jiff::Timestamp;
use uuid::Uuid;

/// The protected actor used for system-owned records and neutral ISO defaults.
pub const SYSTEM_ACTOR_USER_ID: Uuid = Uuid::from_u128(0);
/// Grace period before an administrator may irreversibly purge retained identity.
pub const ACCOUNT_RETENTION_DAYS: i64 = 30;
/// Maximum profile cleanup ledger rows processed by one admin request.
pub const PROFILE_CLEANUP_BATCH_SIZE: i64 = 256;
/// Maximum unresolved cleanup records exposed by one reconciliation request.
pub const MEDIA_CLEANUP_RECONCILIATION_LIMIT: i64 = 100;

/// Where an account row stands in its one-way lifecycle.
///
/// The `users` row stores this as a system-actor flag and three nullable timestamps. The
/// table's CHECK constraints admit exactly these four combinations, and the only moves are
/// `Active` to `Retained` (soft deletion) and `Retained` to `HardPurged` (purge after the
/// retention period). `SystemActor` never changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccountLifecycle {
    /// The protected actor that owns system records and supplies neutral defaults.
    SystemActor,
    /// A live account that can authenticate.
    Active,
    /// Soft-deleted: private identity is retained until `purge_after`.
    Retained {
        deleted_at: Timestamp,
        purge_after: Timestamp,
    },
    /// Retained identity is gone; only the authored-content tombstone remains.
    HardPurged {
        deleted_at: Timestamp,
        purge_after: Timestamp,
        hard_purged_at: Timestamp,
    },
}

impl AccountLifecycle {
    /// Decodes the four stored facts, or `None` for a combination the constraints forbid.
    pub fn from_stored(
        is_system_actor: bool,
        deleted_at: Option<Timestamp>,
        purge_after: Option<Timestamp>,
        hard_purged_at: Option<Timestamp>,
    ) -> Option<Self> {
        match (is_system_actor, deleted_at, purge_after, hard_purged_at) {
            (true, None, None, None) => Some(Self::SystemActor),
            (false, None, None, None) => Some(Self::Active),
            (false, Some(deleted_at), Some(purge_after), None) => Some(Self::Retained {
                deleted_at,
                purge_after,
            }),
            (false, Some(deleted_at), Some(purge_after), Some(hard_purged_at)) => {
                Some(Self::HardPurged {
                    deleted_at,
                    purge_after,
                    hard_purged_at,
                })
            }
            _ => None,
        }
    }
}

/// Private identity retained only for grace-period notification and lifecycle policy.
pub(crate) struct RetainedAccountIdentity {
    pub(crate) user_id: Uuid,
    pub(crate) user_name: String,
    pub(crate) email: String,
    pub(crate) country: i32,
    pub(crate) language: i32,
    pub(crate) subdivision: Option<i32>,
}

/// Receipt proving that an active account became a permanent authored-content tombstone.
#[derive(Debug, Clone)]
pub struct SoftDeleteAccountReceipt {
    pub user_id: Uuid,
    pub deleted_at: Timestamp,
    pub purge_after: Timestamp,
}

/// Receipt for the irreversible private-data purge.
#[derive(Debug, Clone)]
pub struct HardPurgeAccountReceipt {
    pub user_id: Uuid,
    pub hard_purged_at: Timestamp,
    /// Remote objects still backed by profile metadata until cleanup succeeds.
    pub profile_objects: Vec<ProfileObjectCleanup>,
    pub profile_metadata_deleted: usize,
}

/// Full hard-purge result after bounded remote profile cleanup and metadata finalization.
pub struct HardPurgeAccountOutcome {
    pub user_id: Uuid,
    pub hard_purged_at: Timestamp,
    pub profile_objects_deleted: usize,
    pub profile_metadata_deleted: usize,
    pub profile_cleanup_remaining: usize,
    pub profile_cleanup_failures: Vec<ProfileObjectCleanupFailure>,
}

/// Profile object which remains represented by retained metadata for a later retry.
pub struct ProfileObjectCleanupFailure {
    pub profile_picture_id: Uuid,
    pub object_url: Option<String>,
    pub reason: String,
    pub retryable: bool,
}

/// Idempotent object-store cleanup item retained in PostgreSQL until finalization.
#[derive(Debug, Clone)]
pub struct ProfileObjectCleanup {
    pub profile_picture_id: Uuid,
    pub object_url: Option<String>,
}

/// Repository plan used to finalize non-cloud metadata without losing cloud cleanup work.
pub struct HardPurgeAccountPlan {
    pub user_id: Uuid,
    pub hard_purged_at: Timestamp,
    pub profile_objects: Vec<ProfileObjectCleanup>,
    pub non_cloud_profile_ids: Vec<Uuid>,
}

/// Exact profile cleanup state after an idempotent metadata finalization.
#[derive(Debug, Clone, Copy)]
pub struct ProfileCleanupFinalization {
    pub metadata_deleted: usize,
    pub metadata_remaining: usize,
}

/// Unresolved durable cleanup record exposed to an authorized reconciler.
#[derive(Debug, Clone)]
pub struct UnresolvedMediaCleanup {
    pub cleanup_id: Uuid,
    pub original_url: String,
    pub reason: String,
    pub source_id: Uuid,
    pub created_at: Timestamp,
}

/// Durable cleanup record after its object address has been reconciled.
#[derive(Debug, Clone)]
pub struct ResolvedMediaCleanup {
    pub cleanup_id: Uuid,
    pub bucket: String,
    pub key: String,
    pub original_url: String,
}

/// Unique values that cannot authenticate and do not expose retained identity.
pub(crate) struct TombstoneIdentity {
    pub(crate) user_name: String,
    pub(crate) email: String,
    pub(crate) password_hash: String,
}

impl TombstoneIdentity {
    pub(crate) fn for_retention_id(retention_id: Uuid) -> Self {
        let identifier = retention_id.simple();
        Self {
            user_name: format!("deleted-{identifier}"),
            email: format!("deleted+{identifier}@account.invalid"),
            // This deliberately is not a password-hash encoding, so it is never a credential.
            password_hash: format!("!deleted:{identifier}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TombstoneIdentity;
    use uuid::Uuid;

    #[test]
    fn tombstone_values_are_unique_and_not_password_hashes() {
        let first = TombstoneIdentity::for_retention_id(Uuid::from_u128(1));
        let second = TombstoneIdentity::for_retention_id(Uuid::from_u128(2));

        assert_ne!(first.user_name, second.user_name);
        assert_ne!(first.email, second.email);
        assert_ne!(first.password_hash, second.password_hash);
        assert!(first.password_hash.starts_with("!deleted:"));
        assert!(!first.password_hash.starts_with("$argon2"));
    }
}
