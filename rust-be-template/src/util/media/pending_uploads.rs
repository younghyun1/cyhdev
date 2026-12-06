//! Ledger rows that name the objects a media write is about to upload.
//!
//! A write registers its object keys in the cleanup ledger, and commits that
//! registration, before it uploads anything; the transaction that commits the
//! metadata removes the rows again (`persistence::media_cleanup::settle_pending_uploads`).
//! A process that exits between the two leaves rows that the retry job turns
//! into ordinary cleanup work once they are older than
//! [`PENDING_UPLOAD_GRACE`](super::cleanup::PENDING_UPLOAD_GRACE), so no
//! uploaded object is ever left without a row naming it.

use std::{future::Future, pin::Pin, sync::Arc};

use uuid::Uuid;

/// Boxed future returned across the ledger boundary.
pub type PendingUploadFuture<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

/// The owner of the cleanup ledger, as a media write needs it after registration.
pub trait PendingUploadLedger: Send + Sync {
    /// Hands the rows of a write that will not commit to the retry job at once,
    /// instead of after the grace period. Failures are logged, not returned: the
    /// rows then wait out the grace period.
    fn release<'a>(&'a self, cleanup_ids: &'a [Uuid]) -> PendingUploadFuture<'a>;
}

/// The ledger rows registered for one write's objects.
#[derive(Clone)]
pub struct PendingUploads {
    cleanup_ids: Vec<Uuid>,
    ledger: Option<Arc<dyn PendingUploadLedger>>,
}

impl PendingUploads {
    /// Rows the ledger committed for this write.
    pub fn registered(cleanup_ids: Vec<Uuid>, ledger: Arc<dyn PendingUploadLedger>) -> Self {
        Self {
            cleanup_ids,
            ledger: Some(ledger),
        }
    }

    /// No rows: for a write that uploads nothing, and for tests without a database.
    pub fn none() -> Self {
        Self {
            cleanup_ids: Vec::new(),
            ledger: None,
        }
    }

    pub fn cleanup_ids(&self) -> &[Uuid] {
        &self.cleanup_ids
    }

    /// Hands the rows to the retry job after the write failed.
    pub async fn release(&self) {
        if let Some(ledger) = &self.ledger
            && !self.cleanup_ids.is_empty()
        {
            ledger.release(&self.cleanup_ids).await;
        }
    }
}
