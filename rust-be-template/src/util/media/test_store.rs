//! A media object store for unit tests that records every call in order.

use std::{path::PathBuf, sync::Arc};

use tokio::sync::{Mutex, Notify};

use super::object_store::{MediaObjectStore, MediaObjectStoreFuture, ObjectLocation};

/// One observable step of a media write, by object key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MediaEvent {
    Upload(String),
    Delete(String),
    /// Recorded by a test's metadata commit, between the uploads and any cleanup.
    Commit,
}

/// Records every upload and deletion, and signals after each upload so a test can
/// act at the moment objects are in the bucket and their metadata is not yet stored.
pub(crate) struct RecordingStore {
    pub(crate) events: Arc<Mutex<Vec<MediaEvent>>>,
    pub(crate) uploaded: Arc<Notify>,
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
                .push(MediaEvent::Upload(location.key().to_owned()));
            self.uploaded.notify_one();
            Ok(())
        })
    }

    fn delete<'a>(&'a self, location: ObjectLocation) -> MediaObjectStoreFuture<'a> {
        Box::pin(async move {
            self.events
                .lock()
                .await
                .push(MediaEvent::Delete(location.key().to_owned()));
            Ok(())
        })
    }
}
