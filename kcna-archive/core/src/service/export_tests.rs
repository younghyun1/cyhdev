//! Tests for the export writers, and their agreement with the form that
//! collected a whole page first.

use time::macros::date;
use uuid::Uuid;

use crate::{
    error::{Error, Result},
    search::{
        engine::SearchEngine,
        engine_tests::{corpus, engine_over},
        request::{CopyRef, Hit},
        stored::HitRef,
        writer::IndexedDocument,
    },
    service::{
        export::{ExportFormat, MAX_EXPORT_ROWS, csv_field, csv_row, export, json_line},
        params::QueryParams,
    },
    types::{Language, Source},
};

fn row<'a>(title: &'a str, category: Option<&'a str>) -> HitRef<'a> {
    HitRef {
        id: Uuid::from_u128(7),
        title,
        body: Some("본문"),
        date: date!(2026 - 11 - 21),
        language: Language::Korean,
        sources: vec![Source::KcnaKp, Source::KcnaCoJp],
        category,
    }
}

fn field(value: &str) -> String {
    let mut output = Vec::new();
    csv_field(&mut output, value);
    String::from_utf8_lossy(&output).into_owned()
}

#[test]
fn csv_quotes_fields_and_guards_formulas() {
    assert_eq!(field("plain"), "plain");
    assert_eq!(field("a,b"), "\"a,b\"");
    assert_eq!(field("say \"hi\""), "\"say \"\"hi\"\"\"");
    assert_eq!(field("=SUM(A1)"), "'=SUM(A1)");
    assert_eq!(field("-1, then"), "\"'-1, then\"");
    let mut output = Vec::new();
    csv_row(&mut output, &row("제목, 부제", Some("국내소식")));
    assert_eq!(
        String::from_utf8_lossy(&output),
        "00000000-0000-0000-0000-000000000007,2026-11-21,kor,kcna_kp;kcna_co_jp,국내소식,\"제목, 부제\"\r\n"
    );
}

#[test]
fn json_lines_holds_one_object_per_row() -> Result<()> {
    let mut output = Vec::new();
    json_line(&mut output, &row("제목", None))?;
    json_line(&mut output, &row("둘째", None))?;
    let text = String::from_utf8_lossy(&output);
    let rows = text
        .lines()
        .map(serde_json::from_str::<serde_json::Value>)
        .collect::<std::result::Result<Vec<_>, _>>();
    assert!(rows.is_ok_and(|rows| {
        rows.len() == 2
            && rows[0]["title"] == "제목"
            && rows[0]["text"] == "본문"
            && rows[0]["sources"][1] == "kcna_co_jp"
            && rows[0]["category"].is_null()
    }));
    Ok(())
}

/// The CSV writer as it was when it built every row from a collected page.
fn collected_csv(hits: &[Hit]) -> String {
    let quote = |value: &str| {
        let guarded = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            format!("'{value}")
        } else {
            value.to_owned()
        };
        if guarded.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", guarded.replace('"', "\"\""))
        } else {
            guarded
        }
    };
    let mut output = String::from("id,date,language,sources,category,title\r\n");
    for hit in hits {
        let sources = hit
            .sources
            .iter()
            .map(|source| source.code())
            .collect::<Vec<_>>()
            .join(";");
        let fields = [
            hit.id.to_string(),
            hit.date.to_string(),
            hit.language.code().to_owned(),
            sources,
            hit.category.clone().unwrap_or_default(),
            hit.title.clone(),
        ];
        let row = fields.iter().map(|field| quote(field)).collect::<Vec<_>>();
        output.push_str(&row.join(","));
        output.push_str("\r\n");
    }
    output
}

/// The JSON Lines writer as it was when it built a value per collected row.
fn collected_json_lines(hits: &[Hit]) -> String {
    let mut output = String::new();
    for hit in hits {
        let line = serde_json::json!({
            "id": hit.id.to_string(),
            "date": hit.date.to_string(),
            "language": hit.language.code(),
            "sources": hit.sources.iter().map(|source| source.code()).collect::<Vec<_>>(),
            "category": hit.category,
            "title": hit.title,
            "text": hit.body,
        });
        output.push_str(&line.to_string());
        output.push('\n');
    }
    output
}

/// The test corpus plus entries whose text needs quoting and escaping in
/// both formats, one of them held by a second source.
fn engine() -> Result<SearchEngine> {
    let mut documents = corpus();
    let Some(template) = documents.first().cloned() else {
        return Err(Error::Search("the test corpus is empty".to_owned()));
    };
    documents.push(IndexedDocument {
        id: Uuid::from_u128(7),
        title: "=SUM(1,2) \"quoted\"\nsecond line".to_owned(),
        body: Some("Tab\there, a \"quote\", a backslash \\ and\r\nlines.\n\n평화 \u{1}".to_owned()),
        category: Some("Home, \"News\"".to_owned()),
        copies: vec![CopyRef {
            id: Uuid::from_u128(70),
            source: Source::StilesArchive,
            url: "http://example.invalid/70".to_owned(),
        }],
        ..template.clone()
    });
    documents.push(IndexedDocument {
        id: Uuid::from_u128(8),
        title: "-peace, \r+ @home".to_owned(),
        body: None,
        category: None,
        ..template
    });
    engine_over(&documents)
}

#[test]
fn rows_written_in_place_equal_rows_built_from_a_collected_page() -> Result<()> {
    let engine = engine()?;
    let mut compared = 0;
    for (text, sort) in [
        ("", "newest"),
        ("", "oldest"),
        ("peace", "relevance"),
        ("평화", "newest"),
        ("quoted", "oldest"),
        ("김정일", "newest"),
    ] {
        let params = QueryParams {
            q: text.to_owned(),
            sort: Some(sort.to_owned()),
            ..QueryParams::default()
        };
        let service =
            |error: crate::service::archive::ServiceError| Error::Search(error.to_string());
        let filters = params.filters().map_err(service)?;
        let order = params.sort().map_err(service)?;
        let page = engine.search(&filters, order, 0, MAX_EXPORT_ROWS)?;
        compared += page.hits.len();
        assert_eq!(
            export(&engine, &params, ExportFormat::Csv).map_err(service)?,
            collected_csv(&page.hits),
            "{text:?} {sort}"
        );
        assert_eq!(
            export(&engine, &params, ExportFormat::JsonLines).map_err(service)?,
            collected_json_lines(&page.hits),
            "{text:?} {sort}"
        );
    }
    // Every entry was compared at least once, in both orders.
    assert!(compared >= 16);
    Ok(())
}

#[test]
fn text_with_nothing_searchable_exports_nothing() -> Result<()> {
    let engine = engine()?;
    let params = QueryParams {
        q: " !?, ".to_owned(),
        ..QueryParams::default()
    };
    for format in [ExportFormat::Csv, ExportFormat::JsonLines] {
        assert!(export(&engine, &params, format).is_ok_and(|output| output.is_empty()));
    }
    Ok(())
}
