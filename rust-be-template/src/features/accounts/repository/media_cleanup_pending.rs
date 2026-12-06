//! Ledger rows for objects registered before their upload.

use diesel::{ExpressionMethods, QueryDsl};
use diesel_async::RunQueryDsl;
use jiff::Timestamp;
use jiff_diesel::ToDiesel;
use uuid::Uuid;

use crate::{
    features::accounts::{error::AccountError, repository::account_repository::AccountRepository},
    schema::media_object_cleanup,
    util::media::{
        cleanup::{
            MEDIA_CLEANUP_ENQUEUE_LIMIT, MEDIA_CLEANUP_RETRY_SCAN_LIMIT, REASON_ABANDONED_UPLOAD,
            REASON_PENDING_UPLOAD,
        },
        object_store::ObjectLocation,
    },
};

#[derive(diesel::Insertable)]
#[diesel(table_name = media_object_cleanup)]
struct NewPendingUpload<'a> {
    media_object_cleanup_bucket: &'a str,
    media_object_cleanup_key: &'a str,
    media_object_cleanup_original_url: &'a str,
    media_object_cleanup_reason: &'a str,
    media_object_cleanup_source_id: Uuid,
}

impl AccountRepository {
    /// Commits one pending-upload row per object and returns their ids. Keys are
    /// new for every write, so a conflict with an existing row is an error.
    pub async fn register_pending_uploads(
        &self,
        source_id: Uuid,
        objects: &[(ObjectLocation, String)],
    ) -> Result<Vec<Uuid>, AccountError> {
        if objects.len() > MEDIA_CLEANUP_ENQUEUE_LIMIT {
            return Err(AccountError::MediaCleanupBatchTooLarge {
                max_items: MEDIA_CLEANUP_ENQUEUE_LIMIT,
            });
        }
        if objects.is_empty() {
            return Ok(Vec::new());
        }
        let rows = objects
            .iter()
            .map(|(location, original_url)| NewPendingUpload {
                media_object_cleanup_bucket: location.bucket(),
                media_object_cleanup_key: location.key(),
                media_object_cleanup_original_url: original_url,
                media_object_cleanup_reason: REASON_PENDING_UPLOAD,
                media_object_cleanup_source_id: source_id,
            })
            .collect::<Vec<_>>();
        let mut connection = self.connection().await?;
        diesel::insert_into(media_object_cleanup::table)
            .values(&rows)
            .returning(media_object_cleanup::media_object_cleanup_id)
            .get_results::<Uuid>(&mut connection)
            .await
            .map_err(AccountError::Mutation)
    }

    /// Hands the still-pending rows among `cleanup_ids` to the retry job.
    pub async fn release_pending_uploads(
        &self,
        cleanup_ids: &[Uuid],
    ) -> Result<usize, AccountError> {
        if cleanup_ids.is_empty() {
            return Ok(0);
        }
        let mut connection = self.connection().await?;
        diesel::update(
            media_object_cleanup::table
                .filter(media_object_cleanup::media_object_cleanup_id.eq_any(cleanup_ids))
                .filter(
                    media_object_cleanup::media_object_cleanup_reason.eq(REASON_PENDING_UPLOAD),
                ),
        )
        .set(media_object_cleanup::media_object_cleanup_reason.eq(REASON_ABANDONED_UPLOAD))
        .execute(&mut connection)
        .await
        .map_err(AccountError::Mutation)
    }

    /// Hands at most one scan's worth of pending rows created before `cutoff` to
    /// the retry job, oldest first. The ledger holds only outstanding work, so
    /// the scan reads a small table.
    ///
    /// The update repeats the pending and age conditions: a write that settles
    /// its rows in the meantime keeps them, and once a row is handed over its
    /// write can no longer settle it.
    pub async fn release_stale_pending_uploads(
        &self,
        cutoff: Timestamp,
    ) -> Result<usize, AccountError> {
        let mut connection = self.connection().await?;
        let stale = media_object_cleanup::table
            .filter(media_object_cleanup::media_object_cleanup_reason.eq(REASON_PENDING_UPLOAD))
            .filter(media_object_cleanup::media_object_cleanup_created_at.lt(cutoff.to_diesel()))
            .order((
                media_object_cleanup::media_object_cleanup_created_at.asc(),
                media_object_cleanup::media_object_cleanup_id.asc(),
            ))
            .limit(MEDIA_CLEANUP_RETRY_SCAN_LIMIT)
            .select(media_object_cleanup::media_object_cleanup_id)
            .load::<Uuid>(&mut connection)
            .await
            .map_err(AccountError::Query)?;
        if stale.is_empty() {
            return Ok(0);
        }
        diesel::update(
            media_object_cleanup::table
                .filter(media_object_cleanup::media_object_cleanup_id.eq_any(&stale))
                .filter(media_object_cleanup::media_object_cleanup_reason.eq(REASON_PENDING_UPLOAD))
                .filter(
                    media_object_cleanup::media_object_cleanup_created_at.lt(cutoff.to_diesel()),
                ),
        )
        .set(media_object_cleanup::media_object_cleanup_reason.eq(REASON_ABANDONED_UPLOAD))
        .execute(&mut connection)
        .await
        .map_err(AccountError::Mutation)
    }
}
