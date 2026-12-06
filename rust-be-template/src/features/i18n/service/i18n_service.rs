//! UI text cache, read-through, and source synchronization use cases.

use std::sync::Arc;

use tokio::sync::RwLock;
use tracing::info;

use crate::features::i18n::{
    domain::{
        bundle::UiTextBundle,
        keys::REQUIRED_UI_TEXT_KEYS,
        locale::UiLocale,
        source::source_bundles,
        source_sync::{SourceSyncOutcome, changed_source_rows},
    },
    repository::i18n_repository::I18nRepository,
    service::cache::{FALLBACK_LOCALE, I18N_CACHE_MAX_BYTES, I18N_CACHE_MAX_ENTRIES, I18nCache},
};

pub struct I18nService {
    repository: Arc<I18nRepository>,
    cache: RwLock<I18nCache>,
}

impl I18nService {
    pub fn new(repository: Arc<I18nRepository>) -> Self {
        Self {
            repository,
            cache: RwLock::new(I18nCache::new()),
        }
    }

    pub async fn synchronize_cache(&self) -> anyhow::Result<usize> {
        let start = tokio::time::Instant::now();
        let limit = i64::try_from(I18N_CACHE_MAX_ENTRIES.saturating_add(1))?;
        let mut rows = self.repository.cache_rows(limit).await?;
        let source_complete = rows.len() <= I18N_CACHE_MAX_ENTRIES;
        if !source_complete {
            rows.truncate(I18N_CACHE_MAX_ENTRIES);
        }
        let row_count = rows.len();
        let cache = I18nCache::from_rows(rows, source_complete);
        let stats = cache.stats();
        *self.cache.write().await = cache;
        info!(
            elapsed = ?start.elapsed(),
            rows_synchronized = row_count,
            entries = stats.entries,
            finished_bundles = stats.bundles,
            retained_bytes = stats.retained_bytes,
            max_entries = I18N_CACHE_MAX_ENTRIES,
            max_bytes = I18N_CACHE_MAX_BYTES,
            cache_complete = stats.complete,
            rejected_admissions = stats.rejected_admissions,
            "Synchronized UI i18n cache"
        );
        Ok(row_count)
    }

    /// Every registered UI text for `locale`, with en-US filling any key it lacks.
    ///
    /// With a complete snapshot this returns the cache's finished bundle and copies
    /// nothing. Otherwise the texts are assembled per request, and keys the snapshot
    /// cannot answer are read from PostgreSQL for both locales in one query.
    pub async fn ui_text_bundle(&self, locale: UiLocale) -> anyhow::Result<UiTextBundle> {
        let codes = (locale.country_code(), locale.language_code());
        let (cached, cache_complete) = {
            let cache = self.cache.read().await;
            if let Some(bundle) = cache.finished_bundle(codes) {
                return Ok(bundle);
            }
            (cache.assemble_bundle(codes), cache.is_complete())
        };
        if cache_complete && cached.len() == REQUIRED_UI_TEXT_KEYS.len() {
            return Ok(cached.into());
        }
        let query_keys = if cache_complete {
            REQUIRED_UI_TEXT_KEYS
                .iter()
                .copied()
                .filter(|key| !cached.contains_key(key))
                .collect::<Vec<_>>()
        } else {
            REQUIRED_UI_TEXT_KEYS.to_vec()
        };
        if query_keys.is_empty() {
            return Ok(cached.into());
        }
        self.cache.read().await.record_database_read_through();
        let rows = self
            .repository
            .bundle_rows(&query_keys, codes, FALLBACK_LOCALE)
            .await?;
        let database_texts =
            I18nCache::ui_text_bundle_from_rows(&rows, codes, FALLBACK_LOCALE, &query_keys);
        self.cache.write().await.admit_rows(&rows);
        if cache_complete {
            let mut result = cached;
            result.extend(database_texts);
            Ok(result.into())
        } else {
            Ok(database_texts.into())
        }
    }

    /// Writes embedded catalog rows that PostgreSQL lacks or holds with other content.
    ///
    /// Unchanged rows are filtered out before the upsert because PostgreSQL
    /// locks every row that reaches `ON CONFLICT DO UPDATE`, even when its
    /// `WHERE` skips the update. Sending the whole catalog would mark all of
    /// its rows and write WAL on every restart; measured on PostgreSQL 18, about
    /// 0.9 MB for 5,656 unchanged rows after a checkpoint. With nothing to
    /// write, this is one read and no transaction.
    pub async fn synchronize_file_sources(&self) -> anyhow::Result<SourceSyncOutcome> {
        let start = tokio::time::Instant::now();
        let bundles = source_bundles()?;
        let source_rows = bundles.iter().map(|bundle| bundle.entries.len()).sum();
        let stored = self.repository.source_texts(REQUIRED_UI_TEXT_KEYS).await?;
        let changed = changed_source_rows(&bundles, &stored);
        drop(stored);
        let written_rows = self.repository.upsert_source_rows(&changed).await?;
        info!(
            elapsed = ?start.elapsed(),
            source_rows,
            changed_rows = changed.len(),
            written_rows,
            "Synchronized file-backed UI i18n source data"
        );
        Ok(SourceSyncOutcome {
            source_rows,
            written_rows,
        })
    }
}
