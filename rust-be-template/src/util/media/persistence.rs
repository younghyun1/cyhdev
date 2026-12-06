//! Ordered object-store/database persistence with explicit compensation.

use std::{collections::HashSet, future::Future, path::PathBuf, pin::Pin};

use futures_util::{StreamExt, stream};

use super::{
    object_store::{MediaObjectStore, ObjectLocation, ObjectStoreError, ObjectStoreOperation},
    pending_uploads::PendingUploads,
};

/// Database constraint and log-safety bound for persisted cleanup failures.
pub const MAX_CLEANUP_ERROR_CHARS: usize = 2_048;

/// Retains a useful object-store error without allowing an unbounded ledger row.
pub fn bounded_cleanup_error(error: &ObjectStoreError) -> String {
    error
        .to_string()
        .chars()
        .take(MAX_CLEANUP_ERROR_CHARS)
        .collect()
}

/// A processed file waiting to be uploaded.
#[derive(Clone, Debug)]
pub struct PendingMediaObject {
    pub location: ObjectLocation,
    pub content_type: String,
    pub source: PathBuf,
}

/// Database commit result plus objects superseded by the new metadata.
#[derive(Debug)]
pub struct PersistedMedia<T> {
    pub value: T,
    pub superseded: Vec<ObjectLocation>,
}

impl<T> PersistedMedia<T> {
    pub fn new(value: T, superseded: Vec<ObjectLocation>) -> Self {
        Self { value, superseded }
    }
}

/// A failed cleanup which callers may enqueue for retry.
#[derive(Debug)]
pub struct CleanupFailure {
    pub location: ObjectLocation,
    pub error: ObjectStoreError,
}

impl CleanupFailure {
    pub fn is_retryable(&self) -> bool {
        self.error.is_retryable()
    }
}

/// Successful database commit, including any deferred cleanup work.
#[derive(Debug)]
pub struct MediaWriteSuccess<T> {
    pub value: T,
    /// Superseded objects confirmed absent from the object store.
    pub cleaned: Vec<ObjectLocation>,
    pub cleanup_failures: Vec<CleanupFailure>,
}

/// Failure before the database commit, including incomplete compensation.
#[derive(Debug)]
pub enum MediaWriteError<E> {
    Upload {
        source: ObjectStoreError,
        compensation_failures: Vec<CleanupFailure>,
    },
    Persistence {
        source: E,
        compensation_failures: Vec<CleanupFailure>,
    },
}

/// Boxed ordered media-write operation returned across the object-store boundary.
pub type MediaWriteFuture<'a, T, E> =
    Pin<Box<dyn Future<Output = Result<MediaWriteSuccess<T>, MediaWriteError<E>>> + Send + 'a>>;

/// Registers new objects, uploads them, commits their metadata, then removes
/// superseded objects.
///
/// `register` commits ledger rows naming every pending object before the first
/// upload, and `persist` receives them to remove in its metadata transaction, so
/// an exit at any point leaves each uploaded object named by a row or by
/// metadata. A failed registration uploads nothing. A failed upload or database
/// commit deletes every newly uploaded object and hands the rows to the retry
/// job. Old objects are never deleted until the database commit has made the
/// new media authoritative. Cleanup failures remain explicit and are safe to
/// retry.
pub fn persist_media_objects<'a, T, E, Register, Persist, PersistFuture>(
    store: &'a dyn MediaObjectStore,
    pending: &'a [PendingMediaObject],
    register: Register,
    persist: Persist,
) -> MediaWriteFuture<'a, T, E>
where
    T: Send + 'a,
    E: Send + 'a,
    Register: Future<Output = Result<PendingUploads, E>> + Send + 'a,
    Persist: FnOnce(PendingUploads) -> PersistFuture + Send + 'a,
    PersistFuture: Future<Output = Result<PersistedMedia<T>, E>> + Send + 'a,
{
    Box::pin(async move {
        let registered = match register.await {
            Ok(registered) => registered,
            Err(source) => {
                return Err(MediaWriteError::Persistence {
                    source,
                    compensation_failures: Vec::new(),
                });
            }
        };
        let mut uploaded = Vec::with_capacity(pending.len());
        for object in pending {
            if let Err(source) = store
                .put_file(
                    object.location.clone(),
                    object.content_type.clone(),
                    object.source.clone(),
                )
                .await
            {
                // A retryable send failure is ambiguous: S3 may have committed the
                // PUT before the response was lost. Delete the attempted key too.
                if source.operation() == ObjectStoreOperation::Upload {
                    uploaded.push(object.location.clone());
                }
                let (_, compensation_failures) =
                    cleanup_objects(store, uploaded.iter().rev().cloned().collect()).await;
                registered.release().await;
                return Err(MediaWriteError::Upload {
                    source,
                    compensation_failures,
                });
            }
            uploaded.push(object.location.clone());
        }

        let settled_by_commit = registered.clone();
        let persisted = match persist(settled_by_commit).await {
            Ok(persisted) => persisted,
            Err(source) => {
                let (_, compensation_failures) =
                    cleanup_objects(store, uploaded.iter().rev().cloned().collect()).await;
                registered.release().await;
                return Err(MediaWriteError::Persistence {
                    source,
                    compensation_failures,
                });
            }
        };

        let uploaded_set: HashSet<&ObjectLocation> = uploaded.iter().collect();
        let superseded = persisted
            .superseded
            .iter()
            .filter(|location| !uploaded_set.contains(location))
            .cloned()
            .collect();
        let (cleaned, cleanup_failures) = cleanup_objects(store, superseded).await;
        Ok(MediaWriteSuccess {
            value: persisted.value,
            cleaned,
            cleanup_failures,
        })
    })
}

async fn cleanup_objects(
    store: &dyn MediaObjectStore,
    locations: Vec<ObjectLocation>,
) -> (Vec<ObjectLocation>, Vec<CleanupFailure>) {
    let mut cleaned = Vec::new();
    let mut failures = Vec::new();
    let mut visited = HashSet::new();
    for location in locations {
        if !visited.insert(location.clone()) {
            continue;
        }
        match store.delete(location.clone()).await {
            Ok(()) => cleaned.push(location),
            Err(error) => failures.push(CleanupFailure { location, error }),
        }
    }
    (cleaned, failures)
}

/// Deletes a committed batch with bounded concurrency and deterministic deduplication.
pub async fn cleanup_committed_objects(
    store: &dyn MediaObjectStore,
    locations: Vec<ObjectLocation>,
    max_concurrency: usize,
) -> (Vec<ObjectLocation>, Vec<CleanupFailure>) {
    let mut visited = HashSet::with_capacity(locations.len());
    let unique = locations
        .into_iter()
        .filter(|location| visited.insert(location.clone()))
        .collect::<Vec<_>>();
    let outcomes = stream::iter(unique)
        .map(|location| async move {
            let result = store.delete(location.clone()).await;
            (location, result)
        })
        .buffer_unordered(max_concurrency.clamp(1, 32))
        .collect::<Vec<_>>()
        .await;
    let mut cleaned = Vec::new();
    let mut failures = Vec::new();
    for (location, result) in outcomes {
        match result {
            Ok(()) => cleaned.push(location),
            Err(error) => failures.push(CleanupFailure { location, error }),
        }
    }
    (cleaned, failures)
}
