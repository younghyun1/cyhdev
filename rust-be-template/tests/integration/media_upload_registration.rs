//! The ledger registration that precedes every media upload.

use std::{collections::HashSet, sync::Arc};

use rust_be_template::util::media::{
    pending_uploads::{PendingUploadLedger, PendingUploads},
    persistence::{MediaWriteError, PersistedMedia, persist_media_objects},
};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::support::recording_media::{Event, RecordingLedger, RecordingStore, pending};

#[tokio::test]
async fn registration_precedes_uploads_and_a_failed_commit_releases_the_rows() -> Result<(), String>
{
    let events = Arc::new(Mutex::new(Vec::new()));
    let store = RecordingStore {
        events: Arc::clone(&events),
        failed_uploads: HashSet::new(),
        failed_deletes: HashSet::new(),
    };
    let ledger: Arc<dyn PendingUploadLedger> = Arc::new(RecordingLedger {
        events: Arc::clone(&events),
    });
    let pending = [pending("photograph.avif"), pending("thumbnail.avif")];
    let recorded = &events;
    let register = async move {
        recorded.lock().await.push(Event::Register);
        Ok(PendingUploads::registered(
            vec![Uuid::now_v7(), Uuid::now_v7()],
            Arc::clone(&ledger),
        ))
    };
    let result = persist_media_objects(&store, &pending, register, move |uploads| async move {
        // The metadata transaction receives the rows it must settle.
        recorded.lock().await.push(Event::Persist);
        assert_eq!(uploads.cleanup_ids().len(), 2);
        Err::<PersistedMedia<()>, _>("database rejected metadata")
    })
    .await;

    assert!(matches!(result, Err(MediaWriteError::Persistence { .. })));
    assert_eq!(
        *events.lock().await,
        vec![
            Event::Register,
            Event::Upload("photograph.avif".to_string()),
            Event::Upload("thumbnail.avif".to_string()),
            Event::Persist,
            Event::Delete("thumbnail.avif".to_string()),
            Event::Delete("photograph.avif".to_string()),
            Event::Release(2),
        ]
    );
    Ok(())
}

#[tokio::test]
async fn a_failed_registration_uploads_nothing() -> Result<(), String> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let store = RecordingStore {
        events: Arc::clone(&events),
        failed_uploads: HashSet::new(),
        failed_deletes: HashSet::new(),
    };
    let pending = [pending("photograph.avif")];
    let result = persist_media_objects(
        &store,
        &pending,
        async { Err::<PendingUploads, _>("ledger unavailable") },
        |_| async { Ok::<_, &'static str>(PersistedMedia::new((), Vec::new())) },
    )
    .await;

    match result {
        Err(MediaWriteError::Persistence {
            source,
            compensation_failures,
        }) => {
            assert_eq!(source, "ledger unavailable");
            assert!(compensation_failures.is_empty());
        }
        _ => return Err("expected a registration failure".to_string()),
    }
    assert!(events.lock().await.is_empty());
    Ok(())
}
