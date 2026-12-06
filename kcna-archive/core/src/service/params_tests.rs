//! Tests for request validation: filters, sorting, paging, and bucket choice.

use time::macros::date;

use crate::{
    search::request::{Bucket, Sort},
    service::params::{
        DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE, MAX_QUERY_CHARS, MAX_RESULT_WINDOW, QueryParams,
    },
    types::{Language, Source},
};

fn params(pairs: &[(&str, &str)]) -> QueryParams {
    let mut params = QueryParams::default();
    for (key, value) in pairs {
        let text = (*value).to_owned();
        match *key {
            "q" => params.q = text,
            "lang" => params.lang = Some(text),
            "source" => params.source = Some(text),
            "category" => params.category = Some(text),
            "from" => params.from = Some(text),
            "to" => params.to = Some(text),
            "sort" => params.sort = Some(text),
            "bucket" => params.bucket = Some(text),
            _ => {}
        }
    }
    params
}

#[test]
fn parses_filters_into_typed_values() {
    let filters = params(&[
        ("q", "김정은 peace"),
        ("lang", "kor, eng"),
        ("source", "kcna_kp"),
        ("category", " 국내소식 "),
        ("from", "2026-09-01"),
        ("to", "2026-11-21"),
    ])
    .filters();
    assert!(filters.is_ok_and(|filters| {
        filters.clauses.len() == 2
            && filters.languages == [Language::Korean, Language::English]
            && filters.sources == [Source::KcnaKp]
            && filters.category.as_deref() == Some("국내소식")
            && filters.from == Some(date!(2026 - 09 - 01))
            && filters.to == Some(date!(2026 - 11 - 21))
    }));
}

#[test]
fn sorts_newest_first_unless_asked_otherwise() {
    assert!(matches!(params(&[]).sort(), Ok(Sort::Newest)));
    assert!(matches!(params(&[("q", "평화")]).sort(), Ok(Sort::Newest)));
    assert!(matches!(
        params(&[("sort", "relevance")]).sort(),
        Ok(Sort::Relevance)
    ));
    assert!(matches!(
        params(&[("sort", "oldest")]).sort(),
        Ok(Sort::Oldest)
    ));
}

#[test]
fn rejects_malformed_filters() {
    for bad in [
        ("lang", "kor,xx"),
        ("source", "elsewhere"),
        ("from", "2026-9-1"),
        ("from", "1800-01-01"),
        ("sort", "random"),
    ] {
        let request = params(&[bad]);
        assert!(
            request.filters().is_err() || request.sort().is_err(),
            "{bad:?}"
        );
    }
    assert!(
        params(&[("from", "2026-11-02"), ("to", "2026-11-01")])
            .filters()
            .is_err()
    );
    assert!(
        params(&[("q", &"가".repeat(MAX_QUERY_CHARS + 1))])
            .filters()
            .is_err()
    );
}

#[test]
fn detects_text_with_nothing_searchable() {
    let punctuation = params(&[("q", " !?, ")]);
    assert!(
        punctuation
            .filters()
            .is_ok_and(|filters| punctuation.is_unsearchable(&filters))
    );
    let empty = params(&[]);
    assert!(
        empty
            .filters()
            .is_ok_and(|filters| !empty.is_unsearchable(&filters))
    );
}

#[test]
fn bounds_the_result_window() {
    let mut request = QueryParams::default();
    assert_eq!(request.window().ok(), Some((0, DEFAULT_PAGE_SIZE)));
    request.limit = Some(MAX_PAGE_SIZE + 1);
    assert!(request.window().is_err());
    request.limit = Some(0);
    assert!(request.window().is_err());
    request.limit = Some(50);
    request.offset = Some(MAX_RESULT_WINDOW);
    assert!(request.window().is_err());
    request.offset = Some(MAX_RESULT_WINDOW - 50);
    assert!(request.window().is_ok());
}

#[test]
fn chooses_a_bucket_that_fits_the_range() {
    let range = |from: &str, to: &str| params(&[("from", from), ("to", to)]);
    let bucket = |request: &QueryParams| {
        request
            .filters()
            .and_then(|filters| request.bucket(&filters))
            .ok()
    };
    assert_eq!(bucket(&params(&[])), Some(Bucket::Month));
    assert_eq!(
        bucket(&range("2026-09-01", "2026-11-21")),
        Some(Bucket::Day)
    );
    assert_eq!(
        bucket(&range("2020-01-01", "2026-11-21")),
        Some(Bucket::Month)
    );
    let mut wide = range("2020-01-01", "2026-11-21");
    wide.bucket = Some("day".to_owned());
    assert_eq!(bucket(&wide), None);
    wide.bucket = Some("year".to_owned());
    assert_eq!(bucket(&wide), Some(Bucket::Year));
}
