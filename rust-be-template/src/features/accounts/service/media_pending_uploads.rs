//! Registration of media objects in the cleanup ledger before they are uploaded.

use std::sync::Arc;

use jiff::Timestamp;
use tracing::error;
use uuid::Uuid;

use crate::{
    features::accounts::{error::AccountError, service::account_service::AccountService},
    util::media::{
        cleanup::PENDING_UPLOAD_GRACE,
        pending_uploads::{PendingUploadFuture, PendingUploadLedger, PendingUploads},
        persistence::PendingMediaObject,
    },
};

impl AccountService {
    /// Commits a ledger row for each object a write is about to upload; see
    /// `util::media::pending_uploads`. A write that uploads nothing registers
    /// nothing and makes no database call.
    pub async fn register_pending_uploads(
        self: &Arc<Self>,
        source_id: Uuid,
        objects: &[PendingMediaObject],
    ) -> Result<PendingUploads, AccountError> {
        if objects.is_empty() {
            return Ok(PendingUploads::none());
        }
        let rows = objects
            .iter()
            .map(|object| {
                let url = object.location.public_s3_url(&self.media_region);
                (object.location.clone(), url)
            })
            .collect::<Vec<_>>();
        let cleanup_ids = self
            .repository
            .register_pending_uploads(source_id, &rows)
            .await?;
        let ledger: Arc<dyn PendingUploadLedger> = Arc::clone(self) as Arc<dyn PendingUploadLedger>;
        Ok(PendingUploads::registered(cleanup_ids, ledger))
    }

    /// Hands pending uploads older than the grace period to the retry job: their
    /// process exited before the metadata commit, so nothing names the objects.
    pub async fn release_abandoned_uploads(&self, now: Timestamp) -> Result<usize, AccountError> {
        let Ok(cutoff) = now.checked_sub(PENDING_UPLOAD_GRACE) else {
            // No representable time lies a full grace period before `now`, so no
            // row can be stale.
            return Ok(0);
        };
        self.repository.release_stale_pending_uploads(cutoff).await
    }
}

impl PendingUploadLedger for AccountService {
    fn release<'a>(&'a self, cleanup_ids: &'a [Uuid]) -> PendingUploadFuture<'a> {
        Box::pin(async move {
            if let Err(source) = self.repository.release_pending_uploads(cleanup_ids).await {
                error!(
                    error = %source,
                    cleanup_count = cleanup_ids.len(),
                    "Failed to hand a failed write's uploads to cleanup; they wait out the grace period"
                );
            }
        })
    }
}
