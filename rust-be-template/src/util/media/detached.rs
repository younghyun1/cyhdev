//! Media writes that must outlive the request that started them.
//!
//! An upload puts objects in the public bucket and then commits their
//! metadata; the compensation that deletes those objects after a failed
//! commit runs in the same future. Axum drops a handler's future when the
//! client disconnects or the request deadline passes. Dropped between the
//! first upload and the commit, that future would leave public objects with
//! no row and no cleanup-ledger entry pointing at them, and nothing lists the
//! bucket to find them again.

use std::future::Future;

use tokio::task::JoinError;

/// Runs `work` on its own task and waits for it.
///
/// Dropping the returned future cancels only the wait. The task still runs
/// the write through to its commit or its compensation, bounded by the
/// object-store and database timeouts rather than by the request deadline.
pub async fn run_detached<T, F>(work: F) -> Result<T, JoinError>
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    tokio::spawn(work).await
}

#[cfg(test)]
mod tests {
    use std::{future::Future, path::PathBuf, sync::Arc, time::Duration};

    use tokio::sync::{Mutex, Notify};

    use super::run_detached;
    use crate::util::media::{
        object_store::{MediaObjectStore, MediaObjectStoreFuture, ObjectLocation},
        persistence::{PendingMediaObject, PersistedMedia, persist_media_objects},
    };

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Event {
        Upload(String),
        Delete(String),
    }

    /// Records every call and signals after each upload.
    struct RecordingStore {
        events: Arc<Mutex<Vec<Event>>>,
        uploaded: Arc<Notify>,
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
                    .push(Event::Upload(location.key().to_owned()));
                self.uploaded.notify_one();
                Ok(())
            })
        }

        fn delete<'a>(&'a self, location: ObjectLocation) -> MediaObjectStoreFuture<'a> {
            Box::pin(async move {
                self.events
                    .lock()
                    .await
                    .push(Event::Delete(location.key().to_owned()));
                Ok(())
            })
        }
    }

    struct Probe {
        events: Arc<Mutex<Vec<Event>>>,
        uploaded: Arc<Notify>,
        release: Arc<Notify>,
        finished: Arc<Notify>,
    }

    /// An upload of two objects whose metadata commit waits for `release`
    /// and then fails, which must delete both objects again.
    fn failing_upload(probe: &Probe) -> impl Future<Output = ()> + Send + 'static {
        let store = RecordingStore {
            events: Arc::clone(&probe.events),
            uploaded: Arc::clone(&probe.uploaded),
        };
        let release = Arc::clone(&probe.release);
        let finished = Arc::clone(&probe.finished);
        async move {
            let pending = ["images/a.avif", "thumbnails/a.avif"].map(|key| PendingMediaObject {
                location: ObjectLocation::new("test-bucket", key),
                content_type: "image/avif".to_owned(),
                source: PathBuf::from(key),
            });
            let _ = persist_media_objects(&store, &pending, async {
                release.notified().await;
                Err::<PersistedMedia<()>, _>("database rejected the metadata")
            })
            .await;
            finished.notify_one();
        }
    }

    fn probe() -> Probe {
        Probe {
            events: Arc::new(Mutex::new(Vec::new())),
            uploaded: Arc::new(Notify::new()),
            release: Arc::new(Notify::new()),
            finished: Arc::new(Notify::new()),
        }
    }

    #[tokio::test]
    async fn a_dropped_waiter_still_deletes_every_object_it_uploaded() -> Result<(), String> {
        let probe = probe();
        let mut waiter = Box::pin(run_detached(failing_upload(&probe)));
        tokio::select! {
            _ = &mut waiter => return Err("the upload finished before it was released".to_owned()),
            () = probe.uploaded.notified() => {}
        }
        // The client goes away once objects are stored and before the commit.
        drop(waiter);
        probe.release.notify_one();
        if tokio::time::timeout(Duration::from_secs(10), probe.finished.notified())
            .await
            .is_err()
        {
            return Err("the detached upload never finished".to_owned());
        }
        assert_eq!(
            *probe.events.lock().await,
            vec![
                Event::Upload("images/a.avif".to_owned()),
                Event::Upload("thumbnails/a.avif".to_owned()),
                Event::Delete("thumbnails/a.avif".to_owned()),
                Event::Delete("images/a.avif".to_owned()),
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn the_same_upload_awaited_in_place_is_abandoned_with_its_objects() -> Result<(), String>
    {
        let probe = probe();
        let mut in_place = Box::pin(failing_upload(&probe));
        tokio::select! {
            () = &mut in_place => return Err("the upload finished before it was released".to_owned()),
            () = probe.uploaded.notified() => {}
        }
        drop(in_place);
        probe.release.notify_one();
        tokio::task::yield_now().await;
        // Nothing is left to run the compensation: both objects stay behind.
        assert_eq!(
            *probe.events.lock().await,
            vec![
                Event::Upload("images/a.avif".to_owned()),
                Event::Upload("thumbnails/a.avif".to_owned()),
            ]
        );
        Ok(())
    }
}
