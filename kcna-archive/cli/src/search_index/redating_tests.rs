//! Snapshot checks against a real PostgreSQL 18 server: an incremental run
//! after a document was stored again under a new identifier.
//!
//! Runs only when `KCNA_TEST_DATABASE_URL` names a disposable database.

use std::path::PathBuf;

use diesel::{ExpressionMethods, QueryDsl, TextExpressionMethods, dsl::count_star};
use diesel_async::RunQueryDsl;
use kcna_archive_core::service::{
    archive::{Archive, ServiceError},
    models::DocumentResponse,
};
use time::{
    Duration,
    macros::{date, offset, time},
};
use uuid::Uuid;

use crate::{
    database::{
        migrate,
        pool::{self, PgPool},
        schema::kcna_documents,
        store,
        test_support::{SERIAL, Sample, bundle, remove_run, run_marker},
        types::{Language, Source},
    },
    error::{Error, Result, io_error},
    importer::copies,
    search_index::indexer,
};

/// The identifiers stored under `prefix`, ordered by address.
async fn stored_ids(pool: &PgPool, prefix: &str) -> Result<Vec<Uuid>> {
    let mut connection = pool
        .get()
        .await
        .map_err(|error| Error::DatabasePool(error.to_string()))?;
    Ok(kcna_documents::table
        .filter(kcna_documents::document_canonical_url.like(format!("{prefix}%")))
        .select(kcna_documents::document_id)
        .order(kcna_documents::document_canonical_url.asc())
        .load::<Uuid>(&mut connection)
        .await?)
}

/// Stored documents that are not a copy of another, each of which has an
/// index entry of its own.
async fn preferred_documents(pool: &PgPool) -> Result<u64> {
    let mut connection = pool
        .get()
        .await
        .map_err(|error| Error::DatabasePool(error.to_string()))?;
    let stored = kcna_documents::table
        .filter(kcna_documents::document_canonical_document_id.is_null())
        .select(count_star())
        .get_result::<i64>(&mut connection)
        .await?;
    Ok(u64::try_from(stored).unwrap_or(0))
}

/// Opens `id` in the snapshot as a reader would; `None` when it has no entry.
fn open(archive: &Archive, id: Uuid) -> Result<Option<DocumentResponse>> {
    match archive.document(&id.to_string(), "") {
        Ok(document) => Ok(Some(document)),
        Err(ServiceError::NotFound) => Ok(None),
        Err(error) => Err(Error::InvalidRecord(format!(
            "snapshot could not be read: {error}"
        ))),
    }
}

async fn redate_and_check(
    pool: PgPool,
    prefix: String,
    marker: u128,
    snapshot: PathBuf,
) -> Result<()> {
    let (pool, prefix, snapshot) = (&pool, prefix.as_str(), snapshot.as_path());
    let day = date!(2031 - 03 - 05);
    // The copy pass pairs documents by date and title across the whole
    // table, so the title carries the run's marker: rows another run left
    // behind can never join this article.
    let title = format!("보도 {marker}");
    let text = Sample {
        name: "a",
        source: Source::KcnaKp,
        language: Language::Korean,
        title: &title,
        body: "김정은동지께서 연설하시였다",
    };
    let live = bundle(prefix, marker, day, &text)?;
    let mirror = bundle(
        prefix,
        marker,
        day,
        &Sample {
            name: "c",
            source: Source::KcnaCoJp,
            ..text
        },
    )?;

    // An import stores, links copies, and writes the snapshot, in that order.
    store::upsert_batch(pool, &[live.clone(), mirror]).await?;
    copies::refresh(pool).await?;
    indexer::sync(pool, snapshot, false).await?;
    let before = stored_ids(pool, prefix).await?;
    let [live_id, mirror_id] = before[..] else {
        return Err(Error::InvalidRecord(format!(
            "expected two stored documents, found {}",
            before.len()
        )));
    };
    let archive = Archive::load_into_memory(snapshot)?;
    // The mirror's copy has no entry of its own: its identifier opens the
    // live article, which names both sources.
    let folded = open(&archive, mirror_id)?;
    assert!(folded.is_some_and(|document| {
        document.id == live_id.to_string()
            && document.sources == [Source::KcnaKp, Source::KcnaCoJp]
            && document.copies.len() == 1
    }));

    // The live article's date is corrected, so it is stored again under a
    // new identifier, and the mirror's copy is no longer a copy of anything.
    let corrected_day = day + Duration::days(2);
    let mut corrected = live;
    corrected.publication_date = corrected_day;
    corrected.published_at = corrected_day
        .with_time(time!(12:00))
        .assume_offset(offset!(+9));
    store::upsert_batch(pool, &[corrected]).await?;
    copies::refresh(pool).await?;
    let report = indexer::sync(pool, snapshot, false).await?;
    let after = stored_ids(pool, prefix).await?;
    let [new_live_id, same_mirror_id] = after[..] else {
        return Err(Error::InvalidRecord(format!(
            "expected two stored documents, found {}",
            after.len()
        )));
    };
    assert_ne!(new_live_id, live_id);
    assert_eq!(same_mirror_id, mirror_id);

    // One run brought the snapshot in line: the entry under the old
    // identifier is gone, the article has one under the new one, and the
    // former copy has an entry of its own.
    assert!(!report.rebuilt);
    assert_eq!((report.written, report.removed), (2, 1));
    assert_eq!(report.total, preferred_documents(pool).await?);
    let archive = Archive::load_into_memory(snapshot)?;
    assert!(open(&archive, live_id)?.is_none());
    let moved = open(&archive, new_live_id)?;
    assert!(moved.is_some_and(|document| {
        document.id == new_live_id.to_string()
            && document.publication_date == corrected_day.to_string()
            && document.sources == [Source::KcnaKp]
            && document.copies.is_empty()
    }));
    let alone = open(&archive, mirror_id)?;
    assert!(alone.is_some_and(|document| {
        document.id == mirror_id.to_string() && document.sources == [Source::KcnaCoJp]
    }));
    Ok(())
}

#[tokio::test]
async fn an_incremental_snapshot_follows_a_redated_document_and_its_copy() -> Result<()> {
    let Ok(database_url) = std::env::var("KCNA_TEST_DATABASE_URL") else {
        eprintln!("KCNA_TEST_DATABASE_URL is unset; skipping PostgreSQL checks");
        return Ok(());
    };
    let _serial = SERIAL.lock().await;
    migrate::run(&database_url).await?;
    let pool = pool::connect(&database_url).await?;
    let marker = run_marker();
    let prefix = format!("http://integration.test/{marker}/");
    let snapshot = std::env::temp_dir().join(format!("kcna-archive-snapshot-test-{marker}"));
    // On a task of their own, so a failed assertion ends the task and not
    // this function: the rows and the directory are removed either way.
    let checks = tokio::spawn(redate_and_check(
        pool.clone(),
        prefix.clone(),
        marker,
        snapshot.clone(),
    ));
    let outcome = match checks.await {
        Ok(outcome) => outcome,
        Err(failure) => Err(Error::InvalidRecord(format!(
            "snapshot checks failed: {failure}"
        ))),
    };
    let cleaned = remove_run(&pool, &prefix, marker).await;
    match tokio::fs::remove_dir_all(&snapshot).await {
        Ok(()) => {}
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => return Err(io_error(&snapshot)(source)),
    }
    outcome?;
    cleaned
}
