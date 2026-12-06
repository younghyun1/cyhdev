//! Behavioral coverage for media persistence ordering and compensation.

use std::{collections::HashSet, sync::Arc};

use rust_be_template::util::media::{
    object_store::{ObjectStoreError, ObjectStoreOperation},
    persistence::{
        MAX_CLEANUP_ERROR_CHARS, MediaWriteError, PersistedMedia, bounded_cleanup_error,
        persist_media_objects,
    },
};
use tokio::sync::Mutex;

use crate::support::recording_media::{Event, RecordingStore, location, pending, unregistered};

#[tokio::test]
async fn database_failure_deletes_new_object_after_persistence_attempt() -> Result<(), String> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let store = RecordingStore {
        events: Arc::clone(&events),
        failed_uploads: HashSet::new(),
        failed_deletes: HashSet::new(),
    };
    let pending = [pending("new-profile.avif")];
    let recorded = &events;
    let result = persist_media_objects(&store, &pending, unregistered(), move |_| async move {
        recorded.lock().await.push(Event::Persist);
        Err::<PersistedMedia<()>, _>("database rejected metadata")
    })
    .await;

    match result {
        Err(MediaWriteError::Persistence {
            source,
            compensation_failures,
        }) => {
            assert_eq!(source, "database rejected metadata");
            assert!(compensation_failures.is_empty());
        }
        _ => return Err("expected persistence failure".to_string()),
    }
    assert_eq!(
        *events.lock().await,
        vec![
            Event::Upload("new-profile.avif".to_string()),
            Event::Persist,
            Event::Delete("new-profile.avif".to_string()),
        ]
    );
    Ok(())
}

#[tokio::test]
async fn superseded_object_is_deleted_only_after_database_commit() -> Result<(), String> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let store = RecordingStore {
        events: Arc::clone(&events),
        failed_uploads: HashSet::new(),
        failed_deletes: HashSet::from(["old-profile.avif".to_string()]),
    };
    let pending = [pending("new-profile.avif")];
    let recorded = &events;
    let outcome = persist_media_objects(&store, &pending, unregistered(), move |_| async move {
        recorded.lock().await.push(Event::Persist);
        Ok::<_, &'static str>(PersistedMedia::new(
            7_u8,
            vec![location("old-profile.avif")],
        ))
    })
    .await
    .map_err(|_| "expected successful database commit".to_string())?;

    assert_eq!(outcome.value, 7);
    assert!(outcome.cleaned.is_empty());
    assert_eq!(outcome.cleanup_failures.len(), 1);
    assert!(outcome.cleanup_failures[0].is_retryable());
    assert_eq!(
        *events.lock().await,
        vec![
            Event::Upload("new-profile.avif".to_string()),
            Event::Persist,
            Event::Delete("old-profile.avif".to_string()),
        ]
    );
    Ok(())
}

#[tokio::test]
async fn successful_superseded_delete_is_reported_for_ledger_finalization() -> Result<(), String> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let store = RecordingStore {
        events: Arc::clone(&events),
        failed_uploads: HashSet::new(),
        failed_deletes: HashSet::new(),
    };
    let pending = [pending("new-profile.avif")];
    let recorded = &events;
    let outcome = persist_media_objects(&store, &pending, unregistered(), move |_| async move {
        recorded.lock().await.push(Event::Persist);
        Ok::<_, &'static str>(PersistedMedia::new((), vec![location("old-profile.avif")]))
    })
    .await
    .map_err(|_| "expected successful database commit".to_string())?;

    assert_eq!(outcome.cleaned, vec![location("old-profile.avif")]);
    assert!(outcome.cleanup_failures.is_empty());
    Ok(())
}

#[test]
fn persisted_cleanup_errors_are_character_bounded() {
    let source = ObjectStoreError::new(
        ObjectStoreOperation::Delete,
        "x".repeat(MAX_CLEANUP_ERROR_CHARS * 2),
        true,
    );
    assert_eq!(
        bounded_cleanup_error(&source).chars().count(),
        MAX_CLEANUP_ERROR_CHARS
    );
}

#[tokio::test]
async fn later_upload_failure_compensates_prior_objects() -> Result<(), String> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let store = RecordingStore {
        events: Arc::clone(&events),
        failed_uploads: HashSet::from(["thumbnail.avif".to_string()]),
        failed_deletes: HashSet::new(),
    };
    let pending = [pending("photograph.avif"), pending("thumbnail.avif")];
    let recorded = &events;
    let result = persist_media_objects(&store, &pending, unregistered(), move |_| async move {
        recorded.lock().await.push(Event::Persist);
        Ok::<_, &'static str>(PersistedMedia::new((), Vec::new()))
    })
    .await;

    match result {
        Err(MediaWriteError::Upload {
            compensation_failures,
            ..
        }) if compensation_failures.is_empty() => {}
        _ => return Err("expected compensated upload failure".to_string()),
    }
    assert_eq!(
        *events.lock().await,
        vec![
            Event::Upload("photograph.avif".to_string()),
            Event::Upload("thumbnail.avif".to_string()),
            Event::Delete("thumbnail.avif".to_string()),
            Event::Delete("photograph.avif".to_string()),
        ]
    );
    Ok(())
}
