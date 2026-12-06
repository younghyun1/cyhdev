//! A recording object store and ledger for media-write ordering tests.

use std::{collections::HashSet, path::PathBuf, sync::Arc};

use rust_be_template::util::media::{
    object_store::{
        MediaObjectStore, MediaObjectStoreFuture, ObjectLocation, ObjectStoreError,
        ObjectStoreOperation,
    },
    pending_uploads::{PendingUploadFuture, PendingUploadLedger, PendingUploads},
    persistence::PendingMediaObject,
};
use tokio::sync::Mutex;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Register,
    Upload(String),
    Persist,
    Delete(String),
    Release(usize),
}

/// These writes have no database: nothing is registered before their uploads.
pub async fn unregistered<E>() -> Result<PendingUploads, E> {
    Ok(PendingUploads::none())
}

/// A ledger that records which registered rows a failed write hands to cleanup.
pub struct RecordingLedger {
    pub events: Arc<Mutex<Vec<Event>>>,
}

impl PendingUploadLedger for RecordingLedger {
    fn release<'a>(&'a self, cleanup_ids: &'a [Uuid]) -> PendingUploadFuture<'a> {
        Box::pin(async move {
            self.events
                .lock()
                .await
                .push(Event::Release(cleanup_ids.len()));
        })
    }
}

pub struct RecordingStore {
    pub events: Arc<Mutex<Vec<Event>>>,
    pub failed_uploads: HashSet<String>,
    pub failed_deletes: HashSet<String>,
}

impl MediaObjectStore for RecordingStore {
    fn put_file<'a>(
        &'a self,
        location: ObjectLocation,
        _content_type: String,
        _source: PathBuf,
    ) -> MediaObjectStoreFuture<'a> {
        Box::pin(async move {
            self.events
                .lock()
                .await
                .push(Event::Upload(location.key().to_string()));
            if self.failed_uploads.contains(location.key()) {
                return Err(ObjectStoreError::new(
                    ObjectStoreOperation::Upload,
                    "injected upload failure",
                    true,
                ));
            }
            Ok(())
        })
    }

    fn delete<'a>(&'a self, location: ObjectLocation) -> MediaObjectStoreFuture<'a> {
        Box::pin(async move {
            self.events
                .lock()
                .await
                .push(Event::Delete(location.key().to_string()));
            if self.failed_deletes.contains(location.key()) {
                return Err(ObjectStoreError::new(
                    ObjectStoreOperation::Delete,
                    "injected delete failure",
                    true,
                ));
            }
            Ok(())
        })
    }
}

pub fn location(key: &str) -> ObjectLocation {
    ObjectLocation::new("test-bucket", key)
}

pub fn pending(key: &str) -> PendingMediaObject {
    PendingMediaObject {
        location: location(key),
        content_type: "image/avif".to_string(),
        source: "unused-by-recording-store".into(),
    }
}
