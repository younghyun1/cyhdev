//! Bounded process-local UI text cache owned by the i18n service.
//!
//! Texts are stored per locale and then per reference key, so a lookup borrows the
//! key instead of building an owned one. When the snapshot holds every stored row,
//! the cache also keeps one finished bundle per locale with the fallback applied;
//! a request for that locale then shares it and assembles nothing.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::features::i18n::domain::{
    bundle::UiTextBundle,
    keys::REQUIRED_UI_TEXT_KEYS,
    locale::{EN_US_COUNTRY_CODE, EN_US_LANGUAGE_CODE},
    message::InternationalizationString,
};

pub const I18N_CACHE_MAX_ENTRIES: usize = 50_000;
pub const I18N_CACHE_MAX_BYTES: usize = 64 * 1024 * 1024;
const I18N_CACHE_ENTRY_OVERHEAD_BYTES: usize = 64;
/// Estimated bytes one slot of a finished bundle retains: a key reference, a shared
/// content pointer, and hash-table slack. The text itself belongs to its entry.
const I18N_BUNDLE_SLOT_BYTES: usize = 48;

/// Country and language codes identifying one stored locale.
pub type LocaleCodes = (i32, i32);
/// Locale that fills any key the requested locale lacks.
pub const FALLBACK_LOCALE: LocaleCodes = (EN_US_COUNTRY_CODE, EN_US_LANGUAGE_CODE);

/// Registry, fallback, and bounds of one cache; fixed in production, small in tests.
#[derive(Clone, Copy)]
pub(crate) struct I18nCacheSettings {
    pub(crate) required_keys: &'static [&'static str],
    pub(crate) fallback: LocaleCodes,
    pub(crate) max_entries: usize,
    pub(crate) max_bytes: usize,
}

impl I18nCacheSettings {
    pub(crate) const PRODUCTION: Self = Self {
        required_keys: REQUIRED_UI_TEXT_KEYS,
        fallback: FALLBACK_LOCALE,
        max_entries: I18N_CACHE_MAX_ENTRIES,
        max_bytes: I18N_CACHE_MAX_BYTES,
    };
}

#[derive(Clone, Copy)]
pub struct I18nCacheStats {
    pub entries: usize,
    /// Locales served from a finished bundle.
    pub bundles: usize,
    pub retained_bytes: usize,
    pub complete: bool,
    /// Requests answered from a finished bundle.
    pub hits: u64,
    /// Requests that had to assemble their bundle from the entries.
    pub misses: u64,
    pub rejected_admissions: u64,
    pub database_read_throughs: u64,
}

pub struct I18nCache {
    locales: HashMap<LocaleCodes, HashMap<Box<str>, Arc<str>>>,
    bundles: HashMap<LocaleCodes, UiTextBundle>,
    settings: I18nCacheSettings,
    entries: usize,
    /// Entry bytes plus `bundle_bytes`, checked against the byte bound together.
    retained_bytes: usize,
    bundle_bytes: usize,
    complete: bool,
    hits: AtomicU64,
    misses: AtomicU64,
    rejected_admissions: AtomicU64,
    database_read_throughs: AtomicU64,
}

impl Default for I18nCache {
    fn default() -> Self {
        Self::new()
    }
}

impl I18nCache {
    pub fn new() -> Self {
        Self::with_settings(I18nCacheSettings::PRODUCTION)
    }

    pub(crate) fn with_settings(settings: I18nCacheSettings) -> Self {
        Self {
            locales: HashMap::new(),
            bundles: HashMap::new(),
            settings,
            entries: 0,
            retained_bytes: 0,
            bundle_bytes: 0,
            // Partial read-through must not make a cached fallback hide an unloaded locale.
            complete: false,
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            rejected_admissions: AtomicU64::new(0),
            database_read_throughs: AtomicU64::new(0),
        }
    }

    pub fn from_rows(rows: Vec<InternationalizationString>, source_complete: bool) -> Self {
        Self::from_rows_with(rows, source_complete, I18nCacheSettings::PRODUCTION)
    }

    pub(crate) fn from_rows_with(
        rows: Vec<InternationalizationString>,
        source_complete: bool,
        settings: I18nCacheSettings,
    ) -> Self {
        let mut cache = Self::with_settings(settings);
        cache.complete = source_complete;
        cache.admit_rows(&rows);
        cache
    }

    /// Admits rows read from the database and rebuilds the finished bundles.
    pub fn admit_rows(&mut self, rows: &[InternationalizationString]) {
        if rows.is_empty() {
            return;
        }
        for row in rows {
            self.admit_row(row);
        }
        self.prepare_bundles();
    }

    fn admit_row(&mut self, row: &InternationalizationString) {
        if row.i18n_string_country_subdivision_code.is_some() {
            return;
        }
        let locale = (row.i18n_string_country_code, row.i18n_string_language_code);
        let key = row.i18n_string_reference_key.as_str();
        let entry_bytes = |content_bytes: usize| {
            key.len()
                .saturating_add(content_bytes)
                .saturating_add(I18N_CACHE_ENTRY_OVERHEAD_BYTES)
        };
        // A replaced entry returns its bytes before the bounds are checked.
        let previous = match self.locales.get_mut(&locale) {
            Some(texts) => texts.remove(key),
            None => None,
        };
        if let Some(previous) = previous {
            self.entries = self.entries.saturating_sub(1);
            self.retained_bytes = self
                .retained_bytes
                .saturating_sub(entry_bytes(previous.len()));
        }
        let estimated_bytes = entry_bytes(row.i18n_string_content.len());
        if self.entries >= self.settings.max_entries
            || estimated_bytes > self.settings.max_bytes.saturating_sub(self.retained_bytes)
        {
            self.complete = false;
            self.rejected_admissions.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.entries = self.entries.saturating_add(1);
        self.retained_bytes = self.retained_bytes.saturating_add(estimated_bytes);
        self.locales
            .entry(locale)
            .or_default()
            .insert(Box::from(key), Arc::from(row.i18n_string_content.as_str()));
    }

    /// Rebuilds the finished bundles; none are kept unless the snapshot is complete.
    fn prepare_bundles(&mut self) {
        self.retained_bytes = self.retained_bytes.saturating_sub(self.bundle_bytes);
        self.bundle_bytes = 0;
        self.bundles.clear();
        if !self.complete {
            return;
        }
        let mut bundles = HashMap::with_capacity(self.locales.len());
        let mut bundle_bytes = 0_usize;
        for locale in self.locales.keys() {
            let texts = self.assemble_bundle(*locale);
            // A bundle with a hole stays on the read-through path, which may fill it.
            if texts.len() != self.settings.required_keys.len() {
                continue;
            }
            bundle_bytes =
                bundle_bytes.saturating_add(texts.len().saturating_mul(I18N_BUNDLE_SLOT_BYTES));
            bundles.insert(*locale, UiTextBundle::from(texts));
        }
        if bundle_bytes > self.settings.max_bytes.saturating_sub(self.retained_bytes) {
            // The entries stay authoritative; requests assemble their own bundles.
            self.rejected_admissions.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.bundle_bytes = bundle_bytes;
        self.retained_bytes = self.retained_bytes.saturating_add(bundle_bytes);
        self.bundles = bundles;
    }

    pub const fn is_complete(&self) -> bool {
        self.complete
    }

    pub fn record_database_read_through(&self) {
        self.database_read_throughs.fetch_add(1, Ordering::Relaxed);
    }

    /// The finished bundle for `locale`, when the cache holds one.
    pub fn finished_bundle(&self, locale: LocaleCodes) -> Option<UiTextBundle> {
        let bundle = match self.bundles.get(&locale) {
            Some(bundle) => Some(bundle),
            // A locale with no stored row resolves every key through the fallback.
            None if !self.locales.contains_key(&locale) => {
                self.bundles.get(&self.settings.fallback)
            }
            None => None,
        };
        match bundle {
            Some(bundle) => {
                self.hits.fetch_add(1, Ordering::Relaxed);
                Some(bundle.clone())
            }
            None => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    /// Assembles the texts for `locale` from the entries; keys absent from both the
    /// locale and the fallback are left out.
    pub fn assemble_bundle(&self, locale: LocaleCodes) -> HashMap<&'static str, Arc<str>> {
        let primary = self.locales.get(&locale);
        let fallback = self.locales.get(&self.settings.fallback);
        let mut texts = HashMap::with_capacity(self.settings.required_keys.len());
        for reference_key in self.settings.required_keys {
            let text = match primary.and_then(|texts| texts.get(*reference_key)) {
                Some(text) => Some(text),
                None => fallback.and_then(|texts| texts.get(*reference_key)),
            };
            if let Some(text) = text {
                texts.insert(*reference_key, Arc::clone(text));
            }
        }
        texts
    }

    /// Resolves `required_keys` from database rows, which arrive newest first.
    pub fn ui_text_bundle_from_rows(
        rows: &[InternationalizationString],
        locale: LocaleCodes,
        fallback: LocaleCodes,
        required_keys: &[&'static str],
    ) -> HashMap<&'static str, Arc<str>> {
        let mut newest = HashMap::<(LocaleCodes, &str), &str>::with_capacity(rows.len());
        for row in rows {
            if row.i18n_string_country_subdivision_code.is_some() {
                continue;
            }
            let row_locale = (row.i18n_string_country_code, row.i18n_string_language_code);
            newest
                .entry((row_locale, row.i18n_string_reference_key.as_str()))
                .or_insert(row.i18n_string_content.as_str());
        }
        let mut texts = HashMap::with_capacity(required_keys.len());
        for reference_key in required_keys {
            let text = match newest.get(&(locale, *reference_key)) {
                Some(text) => Some(text),
                None => newest.get(&(fallback, *reference_key)),
            };
            if let Some(text) = text {
                texts.insert(*reference_key, Arc::from(*text));
            }
        }
        texts
    }

    pub fn stats(&self) -> I18nCacheStats {
        I18nCacheStats {
            entries: self.entries,
            bundles: self.bundles.len(),
            retained_bytes: self.retained_bytes,
            complete: self.complete,
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            rejected_admissions: self.rejected_admissions.load(Ordering::Relaxed),
            database_read_throughs: self.database_read_throughs.load(Ordering::Relaxed),
        }
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
