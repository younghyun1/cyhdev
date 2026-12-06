//! Tests that a page collected together with its facet counts equals the
//! page and the counts collected in two passes.

use time::macros::date;

use crate::{
    error::Result,
    search::{
        engine_tests::{corpus, engine_over},
        request::{Filters, Sort},
    },
    search_text,
    types::{Language, Source},
};

fn text(needle: &str) -> Filters {
    Filters {
        clauses: search_text::query_clauses(needle),
        ..Filters::default()
    }
}

#[test]
fn one_pass_returns_the_page_and_counts_of_two_passes() -> Result<()> {
    let engine = engine_over(&corpus())?;
    let cases = [
        // Without a facet filter the page and the counts share one pass.
        Filters::default(),
        text("peace"),
        text("statement"),
        text("김정은"),
        text("핵"),
        text("로동당 대회"),
        text("김정일"),
        Filters {
            from: Some(date!(2026 - 01 - 01)),
            ..text("peace")
        },
        // A facet filter gives the counts a query of their own.
        Filters {
            languages: vec![Language::English],
            ..text("peace")
        },
        Filters {
            sources: vec![Source::KcnaKp],
            ..text("statement")
        },
        Filters {
            category: Some("Home News".to_owned()),
            ..text("peace")
        },
    ];
    for filters in &cases {
        for sort in [Sort::Relevance, Sort::Newest, Sort::Oldest] {
            for (offset, limit) in [(0, 10), (1, 1), (0, 0), (50, 10)] {
                let (page, facets) = engine.search_with_facets(filters, sort, offset, limit)?;
                let expected = engine.search(filters, sort, offset, limit)?;
                let counts = engine.facets(filters)?;
                let context = format!("{filters:?} {sort:?} {offset}+{limit}");
                assert_eq!(page.total, expected.total, "{context}");
                assert_eq!(
                    page.hits.iter().map(|hit| hit.id).collect::<Vec<_>>(),
                    expected.hits.iter().map(|hit| hit.id).collect::<Vec<_>>(),
                    "{context}"
                );
                assert_eq!(facets.languages, counts.languages, "{context}");
                assert_eq!(facets.sources, counts.sources, "{context}");
                assert_eq!(facets.categories, counts.categories, "{context}");
            }
        }
    }
    // The shared pass counted the matches themselves, one per source.
    let (page, facets) = engine.search_with_facets(&text("peace"), Sort::Newest, 0, 10)?;
    assert_eq!(page.total, 2);
    assert_eq!(facets.sources, [(Source::KcnaKp, 1), (Source::KcnaCoJp, 1)]);
    Ok(())
}
