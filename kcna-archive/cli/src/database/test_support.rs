//! Shared pieces of the tests that run against a real PostgreSQL 18 server.

use std::time::{SystemTime, UNIX_EPOCH};

use diesel::{ExpressionMethods, QueryDsl, TextExpressionMethods};
use diesel_async::RunQueryDsl;
use time::{
    Date, Duration, OffsetDateTime,
    macros::{offset, time},
};

use crate::{
    database::{
        domain::{DocumentBody, DocumentBundle, DocumentTitle, ElementIndex, RawContent},
        pool::PgPool,
        schema::{kcna_categories, kcna_documents, kcna_retrievals, kcna_translation_groups},
        types::{Language, PublicationPrecision, Source},
    },
    error::{Error, Result},
    importer::common::{content_sha256, sha256, validated_url},
};

/// Held by each test for as long as it writes to the shared test database.
/// The copy pass and the snapshot writer read every stored row, so another
/// test's rows must not appear or vanish under them.
pub(crate) static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A marker that isolates one run's rows from anything else stored.
pub(crate) fn run_marker() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos())
}

pub(crate) struct Sample<'a> {
    pub(crate) name: &'a str,
    pub(crate) source: Source,
    pub(crate) language: Language,
    pub(crate) title: &'a str,
    pub(crate) body: &'a str,
}

/// A day-precision document at `{prefix}{name}`, in the run's category and
/// translation group.
pub(crate) fn bundle(
    prefix: &str,
    marker: u128,
    day: Date,
    sample: &Sample<'_>,
) -> Result<DocumentBundle> {
    let url = format!("{prefix}{}", sample.name);
    let raw = format!("<html>{}{}</html>", sample.title, sample.body).into_bytes();
    let invalid = |error: &dyn std::fmt::Display| Error::InvalidRecord(error.to_string());
    Ok(DocumentBundle {
        source: sample.source,
        source_record_id: Some(url.clone()),
        canonical_url: validated_url(&url)?,
        element_index: ElementIndex::try_new(0).map_err(|error| invalid(&error))?,
        language: sample.language,
        translation_group_key: Some(format!("integration:{marker}")),
        title: DocumentTitle::try_new(sample.title).map_err(|error| invalid(&error))?,
        body: Some(DocumentBody::try_new(sample.body).map_err(|error| invalid(&error))?),
        published_at: day.with_time(time!(12:00)).assume_offset(offset!(+9)),
        publication_precision: PublicationPrecision::Day,
        publication_date: day,
        published_at_raw: None,
        category: Some(format!("integration {marker}")),
        content_sha256: content_sha256(sample.title, Some(sample.body)),
        copyright_status: None,
        source_metadata: serde_json::json!({}),
        retrieved_at: OffsetDateTime::UNIX_EPOCH + Duration::days(20_000),
        requested_url: validated_url(&url)?,
        final_url: None,
        http_status: Some(200),
        media_type: Some("text/html".to_owned()),
        charset: Some("utf-8".to_owned()),
        raw_sha256: sha256(&raw),
        raw_content: RawContent::try_new(raw).map_err(|error| invalid(&error))?,
        response_headers: serde_json::json!({}),
        manifest_metadata: serde_json::json!({}),
    })
}

/// Deletes everything a run stored under `prefix` and `marker`.
pub(crate) async fn remove_run(pool: &PgPool, prefix: &str, marker: u128) -> Result<()> {
    let mut connection = pool
        .get()
        .await
        .map_err(|error| Error::DatabasePool(error.to_string()))?;
    diesel::delete(
        kcna_documents::table
            .filter(kcna_documents::document_canonical_url.like(format!("{prefix}%"))),
    )
    .execute(&mut connection)
    .await?;
    diesel::delete(
        kcna_retrievals::table
            .filter(kcna_retrievals::retrieval_requested_url.like(format!("{prefix}%"))),
    )
    .execute(&mut connection)
    .await?;
    diesel::delete(kcna_translation_groups::table.filter(
        kcna_translation_groups::translation_group_source_key.eq(format!("integration:{marker}")),
    ))
    .execute(&mut connection)
    .await?;
    diesel::delete(
        kcna_categories::table
            .filter(kcna_categories::category_name.eq(format!("integration {marker}"))),
    )
    .execute(&mut connection)
    .await?;
    Ok(())
}
