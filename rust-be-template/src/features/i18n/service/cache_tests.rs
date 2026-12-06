use std::{
    collections::HashMap,
    hint::black_box,
    time::{Duration, Instant},
};

use jiff::Timestamp;
use uuid::Uuid;

use super::{I18N_CACHE_MAX_BYTES, I18nCache, I18nCacheSettings, LocaleCodes};
use crate::features::i18n::domain::{
    keys::REQUIRED_UI_TEXT_KEYS, locale::UiLocale, message::InternationalizationString,
};

const EN_US: LocaleCodes = (840, 41);
const KO_KR: LocaleCodes = (410, 86);
const EN_CA: LocaleCodes = (124, 41);

/// A two-key registry keeps the cases readable; the bounds are overridden per test.
const SETTINGS: I18nCacheSettings = I18nCacheSettings {
    required_keys: &["common.save", "common.cancel"],
    fallback: EN_US,
    max_entries: 16,
    max_bytes: 64 * 1024,
};

fn row(locale: LocaleCodes, key: &str, content: &str) -> InternationalizationString {
    let now = Timestamp::now();
    InternationalizationString {
        i18n_string_id: Uuid::now_v7(),
        i18n_string_content: content.to_owned(),
        i18n_string_created_at: now,
        i18n_string_created_by: Uuid::nil(),
        i18n_string_updated_at: now,
        i18n_string_updated_by: Uuid::nil(),
        i18n_string_language_code: locale.1,
        i18n_string_country_code: locale.0,
        i18n_string_country_subdivision_code: None,
        i18n_string_reference_key: key.to_owned(),
    }
}

fn catalog() -> Vec<InternationalizationString> {
    vec![
        row(EN_US, "common.save", "Save"),
        row(EN_US, "common.cancel", "Cancel"),
        row(KO_KR, "common.save", "저장"),
    ]
}

#[test]
fn cold_read_through_does_not_claim_the_database_is_fully_cached() {
    let mut cache = I18nCache::with_settings(SETTINGS);
    assert!(!cache.is_complete());
    cache.admit_rows(&catalog());
    assert!(!cache.is_complete());
    // Without a complete snapshot nothing is finished, though entries still resolve.
    assert!(cache.finished_bundle(EN_US).is_none());
    assert_eq!(cache.assemble_bundle(EN_US).len(), 2);
    assert!(I18nCache::from_rows_with(catalog(), true, SETTINGS).is_complete());
}

#[test]
fn requested_locale_wins_and_fallback_fills_a_miss() {
    let cache = I18nCache::from_rows_with(catalog(), true, SETTINGS);
    let korean = cache.finished_bundle(KO_KR);
    assert_eq!(
        korean.as_ref().and_then(|bundle| bundle.get("common.save")),
        Some("저장")
    );
    assert_eq!(
        korean
            .as_ref()
            .and_then(|bundle| bundle.get("common.cancel")),
        Some("Cancel")
    );
    // A locale with no rows of its own is the fallback bundle itself.
    let canadian = cache.finished_bundle(EN_CA);
    let english = cache.finished_bundle(EN_US);
    assert_eq!(
        canadian
            .as_ref()
            .and_then(|bundle| bundle.get("common.save")),
        Some("Save")
    );
    assert!(matches!(
        (&canadian, &english),
        (Some(canadian), Some(english)) if canadian.shares_storage_with(english)
    ));
}

#[test]
fn repeated_requests_share_one_finished_bundle() {
    let cache = I18nCache::from_rows_with(catalog(), true, SETTINGS);
    let (first, second) = (cache.finished_bundle(KO_KR), cache.finished_bundle(KO_KR));
    assert!(matches!(
        (&first, &second),
        (Some(first), Some(second)) if first.shares_storage_with(second)
    ));
    let stats = cache.stats();
    assert_eq!((stats.hits, stats.misses, stats.bundles), (2, 0, 2));
    // Three entries plus two finished two-key bundles are all counted.
    assert!(stats.retained_bytes > 3 * 64 + 4 * 48);
}

#[test]
fn a_rejected_row_leaves_no_finished_bundle() {
    let settings = I18nCacheSettings {
        max_entries: 2,
        ..SETTINGS
    };
    let cache = I18nCache::from_rows_with(catalog(), true, settings);
    let stats = cache.stats();
    assert!(!stats.complete);
    assert_eq!(
        (stats.entries, stats.bundles, stats.rejected_admissions),
        (2, 0, 1)
    );
    assert!(cache.finished_bundle(EN_US).is_none());
    assert_eq!(cache.stats().misses, 1);
}

#[test]
fn bundles_that_exceed_the_byte_bound_are_not_kept() {
    // Room for the three entries (about 240 bytes) but not for four bundle slots.
    let settings = I18nCacheSettings {
        max_bytes: 300,
        ..SETTINGS
    };
    let cache = I18nCache::from_rows_with(catalog(), true, settings);
    let stats = cache.stats();
    assert!(stats.complete);
    assert_eq!((stats.entries, stats.bundles), (3, 0));
    assert!(stats.retained_bytes <= 300);
    assert!(cache.finished_bundle(KO_KR).is_none());
    assert_eq!(
        cache
            .assemble_bundle(KO_KR)
            .get("common.save")
            .map(|text| &**text),
        Some("저장")
    );
}

#[test]
fn a_bundle_with_a_missing_key_is_not_finished_until_the_key_arrives() {
    let mut cache =
        I18nCache::from_rows_with(vec![row(EN_US, "common.save", "Save")], true, SETTINGS);
    assert!(cache.finished_bundle(EN_US).is_none());
    assert_eq!(cache.assemble_bundle(EN_US).len(), 1);

    cache.admit_rows(&[row(EN_US, "common.cancel", "Cancel")]);
    let english = cache.finished_bundle(EN_US);
    assert_eq!(english.as_ref().map(|bundle| bundle.len()), Some(2));

    // A newer row for an existing key replaces the text in the next bundle.
    cache.admit_rows(&[row(EN_US, "common.save", "Save changes")]);
    assert_eq!(
        cache
            .finished_bundle(EN_US)
            .as_ref()
            .and_then(|bundle| bundle.get("common.save")),
        Some("Save changes")
    );
    assert_eq!(cache.stats().entries, 2);
}

#[test]
fn database_rows_resolve_newest_first_with_fallback() {
    let rows = [
        row(KO_KR, "common.save", "저장"),
        row(KO_KR, "common.save", "older"),
        row(EN_US, "common.save", "Save"),
        row(EN_US, "common.cancel", "Cancel"),
    ];
    let texts = I18nCache::ui_text_bundle_from_rows(
        &rows,
        KO_KR,
        EN_US,
        &["common.save", "common.cancel", "common.absent"],
    );
    assert_eq!(texts.get("common.save").map(|text| &**text), Some("저장"));
    assert_eq!(
        texts.get("common.cancel").map(|text| &**text),
        Some("Cancel")
    );
    assert_eq!(texts.len(), 2);
}

/// The former lookup: an owned key for the locale and one for the fallback per
/// reference key, then an owned copy of the key and the text.
fn owned_key_bundle(
    entries: &HashMap<(String, i32, i32), String>,
    locale: LocaleCodes,
    fallback: LocaleCodes,
) -> HashMap<String, String> {
    let mut texts = HashMap::with_capacity(REQUIRED_UI_TEXT_KEYS.len());
    for key in REQUIRED_UI_TEXT_KEYS {
        let primary = ((*key).to_owned(), locale.0, locale.1);
        let fallback = ((*key).to_owned(), fallback.0, fallback.1);
        if let Some(text) = entries.get(&primary).or_else(|| entries.get(&fallback)) {
            texts.insert((*key).to_owned(), text.clone());
        }
    }
    texts
}

fn per_call(iterations: u32, mut call: impl FnMut()) -> Duration {
    let started = Instant::now();
    for _ in 0..iterations {
        call();
    }
    started.elapsed() / iterations
}

/// Development-profile timing of one bundle request, old lookup against new.
/// Run with `cargo test --locked -p rust-be-template --lib ui_text_bundle_cost_report -- --ignored --nocapture`.
#[test]
#[ignore = "measurement; prints timings instead of asserting them"]
fn ui_text_bundle_cost_report() {
    let locales = [
        UiLocale::EnUs,
        UiLocale::KoKr,
        UiLocale::FrFr,
        UiLocale::JaJp,
        UiLocale::DeDe,
        UiLocale::Ar,
    ]
    .map(|locale| (locale.country_code(), locale.language_code()));
    let mut rows = Vec::new();
    let mut owned_entries = HashMap::new();
    for locale in locales {
        for key in REQUIRED_UI_TEXT_KEYS {
            let content = format!("{key} text for {}-{}", locale.0, locale.1);
            owned_entries.insert(((*key).to_owned(), locale.0, locale.1), content.clone());
            rows.push(row(locale, key, &content));
        }
    }
    let cache = I18nCache::from_rows(rows, true);
    let stats = cache.stats();
    let (korean, english) = (locales[1], locales[0]);
    let iterations = 2_000;

    let owned = per_call(iterations, || {
        black_box(owned_key_bundle(black_box(&owned_entries), korean, english));
    });
    let borrowed = per_call(iterations, || {
        black_box(cache.assemble_bundle(black_box(korean)));
    });
    let finished = per_call(iterations, || {
        black_box(cache.finished_bundle(black_box(korean)));
    });
    println!(
        "keys={} locales={} entries={} bundles={} retained_bytes={} (bound {I18N_CACHE_MAX_BYTES})",
        REQUIRED_UI_TEXT_KEYS.len(),
        locales.len(),
        stats.entries,
        stats.bundles,
        stats.retained_bytes
    );
    println!(
        "per request: owned-key lookup {owned:?}, borrowed assembly {borrowed:?}, finished bundle {finished:?}"
    );
}
