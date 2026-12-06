//! The account lifecycle as PostgreSQL stores it: one decoder and the shared row predicates.

use diesel::{
    BoolExpressionMethods, ExpressionMethods, OptionalExtension, QueryDsl, Queryable, Selectable,
    SelectableHelper,
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use jiff::Timestamp;
use uuid::Uuid;

use crate::{
    features::accounts::{domain::lifecycle::AccountLifecycle, error::AccountError},
    schema::users,
};

/// The four `users` columns that together encode an [`AccountLifecycle`].
#[derive(Queryable, Selectable)]
#[diesel(table_name = users)]
#[diesel(check_for_backend(diesel::pg::Pg))]
pub(super) struct AccountLifecycleRecord {
    user_is_system_actor: bool,
    #[diesel(deserialize_as = jiff_diesel::NullableTimestamp)]
    user_deleted_at: Option<Timestamp>,
    #[diesel(deserialize_as = jiff_diesel::NullableTimestamp)]
    user_purge_after: Option<Timestamp>,
    #[diesel(deserialize_as = jiff_diesel::NullableTimestamp)]
    user_hard_purged_at: Option<Timestamp>,
}

impl AccountLifecycleRecord {
    /// Decodes the stored columns into the state they describe.
    ///
    /// The table's CHECK constraints make every other combination unreachable, so a
    /// failure here means the schema and this decoder have diverged.
    pub(super) fn decode(self) -> Result<AccountLifecycle, AccountError> {
        match AccountLifecycle::from_stored(
            self.user_is_system_actor,
            self.user_deleted_at,
            self.user_purge_after,
            self.user_hard_purged_at,
        ) {
            Some(lifecycle) => Ok(lifecycle),
            None => Err(AccountError::InvalidLifecycleState),
        }
    }
}

/// Locks one account row for a lifecycle or authority change and returns its columns.
///
/// `None` means no such row. The error stays a Diesel error so each caller keeps its own
/// mapping for a failed read.
pub(super) async fn lock_lifecycle_record(
    connection: &mut AsyncPgConnection,
    user_id: Uuid,
) -> Result<Option<AccountLifecycleRecord>, diesel::result::Error> {
    users::table
        .filter(users::user_id.eq(user_id))
        .select(AccountLifecycleRecord::as_select())
        .for_update()
        .first::<AccountLifecycleRecord>(connection)
        .await
        .optional()
}

/// Rows that were never soft-deleted: `Active` accounts and the system actor.
///
/// `users_hard_purge_requires_deletion` lets only a deleted row carry a hard-purge time, so
/// a separate `user_hard_purged_at IS NULL` filter would add nothing.
#[diesel::dsl::auto_type]
pub(super) fn not_deleted() -> _ {
    users::user_deleted_at.is_null()
}

/// Rows that are `Retained` at `now`: soft-deleted, not hard-purged, and still inside the
/// retention period, so their private identity may still be used.
#[diesel::dsl::auto_type]
pub(super) fn retained_at(now: jiff_diesel::Timestamp) -> _ {
    users::user_deleted_at
        .is_not_null()
        .and(users::user_hard_purged_at.is_null())
        .and(users::user_purge_after.gt(now))
}

#[cfg(test)]
mod tests {
    use jiff::{SignedDuration, Timestamp};

    use super::AccountLifecycleRecord;
    use crate::features::accounts::{domain::lifecycle::AccountLifecycle, error::AccountError};

    #[test]
    fn only_the_four_constrained_combinations_decode() {
        let deleted_at = Timestamp::UNIX_EPOCH + SignedDuration::from_hours(1);
        let purge_after = Timestamp::UNIX_EPOCH + SignedDuration::from_hours(2);
        let hard_purged_at = Timestamp::UNIX_EPOCH + SignedDuration::from_hours(3);
        // (system actor, deleted, purge scheduled, hard-purged) and the state it encodes.
        let legal = [
            ((false, false, false, false), AccountLifecycle::Active),
            ((true, false, false, false), AccountLifecycle::SystemActor),
            (
                (false, true, true, false),
                AccountLifecycle::Retained {
                    deleted_at,
                    purge_after,
                },
            ),
            (
                (false, true, true, true),
                AccountLifecycle::HardPurged {
                    deleted_at,
                    purge_after,
                    hard_purged_at,
                },
            ),
        ];
        let mut decoded_states = 0_usize;
        for bits in 0_u8..16 {
            let stored = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0);
            let record = AccountLifecycleRecord {
                user_is_system_actor: stored.0,
                user_deleted_at: stored.1.then_some(deleted_at),
                user_purge_after: stored.2.then_some(purge_after),
                user_hard_purged_at: stored.3.then_some(hard_purged_at),
            };
            let expected = legal
                .iter()
                .find(|(combination, _)| *combination == stored)
                .map(|(_, lifecycle)| *lifecycle);
            match (record.decode(), expected) {
                (Ok(lifecycle), Some(expected)) => {
                    assert_eq!(lifecycle, expected);
                    decoded_states += 1;
                }
                (Err(AccountError::InvalidLifecycleState), None) => {}
                (decoded, expected) => {
                    panic!("columns {stored:?} decoded to {decoded:?}, expected {expected:?}")
                }
            }
        }
        assert_eq!(decoded_states, legal.len());
    }
}
