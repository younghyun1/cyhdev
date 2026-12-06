//! Facet counts: matches per language, source, and category.

use crate::{
    error::{Result, search_error},
    search::{
        collectors::{FacetCollector, FacetCounts, FacetSelection},
        engine::SearchEngine,
        fields::{language_code, language_from_code, source_code, source_from_code},
        query::{self, Scope},
        request::{Facets, Filters, Page, Sort},
    },
};

impl SearchEngine {
    /// Counts matches per language, source, and category.
    pub fn facets(&self, filters: &Filters) -> Result<Facets> {
        let searcher = self.searcher();
        let query = query::build(
            self.fields(),
            filters,
            Scope {
                dates: true,
                facets: false,
            },
        )?;
        let mask = |codes: Vec<u64>| {
            (!codes.is_empty())
                .then(|| codes.into_iter().fold(0_u64, |mask, code| mask | 1 << code))
        };
        let selection = FacetSelection {
            languages: mask(
                filters
                    .languages
                    .iter()
                    .map(|value| language_code(*value))
                    .collect(),
            ),
            sources: mask(
                filters
                    .sources
                    .iter()
                    .map(|value| source_code(*value))
                    .collect(),
            ),
            category: filters.category.clone(),
        };
        let counts = searcher
            .search(&query, &FacetCollector { selection })
            .map_err(search_error)?;
        Ok(facets_of(counts))
    }

    /// One page of matches with the facet counts of the whole result set.
    ///
    /// Each facet group ignores its own filter, so the counts need a query of
    /// their own once a language, source, or category is selected. Without
    /// such a filter that query is the page's query, and one pass collects
    /// both: the phrase and prefix clauses, the costly part of a text query,
    /// are evaluated once instead of twice.
    pub fn search_with_facets(
        &self,
        filters: &Filters,
        sort: Sort,
        offset: usize,
        limit: usize,
    ) -> Result<(Page, Facets)> {
        let own_query = !filters.languages.is_empty()
            || !filters.sources.is_empty()
            || filters.category.is_some();
        if own_query {
            return Ok((
                self.search(filters, sort, offset, limit)?,
                self.facets(filters)?,
            ));
        }
        let searcher = self.searcher();
        let counter = FacetCollector {
            selection: FacetSelection::default(),
        };
        let (total, addresses, counts) =
            self.addresses(&searcher, filters, sort, offset, limit, counter)?;
        Ok((self.page(&searcher, total, addresses)?, facets_of(counts)))
    }
}

/// Orders collected counts for display: languages and sources in their fixed
/// order, categories by count and then by name.
fn facets_of(counts: FacetCounts) -> Facets {
    let mut languages = counts
        .languages
        .into_iter()
        .filter_map(|(code, count)| language_from_code(code).map(|value| (value, count)))
        .collect::<Vec<_>>();
    languages.sort_unstable_by_key(|(value, _)| language_code(*value));
    let mut sources = counts
        .sources
        .into_iter()
        .filter_map(|(code, count)| source_from_code(code).map(|value| (value, count)))
        .collect::<Vec<_>>();
    sources.sort_unstable_by_key(|(value, _)| source_code(*value));
    let mut categories = counts.categories.into_iter().collect::<Vec<_>>();
    categories
        .sort_unstable_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    Facets {
        languages,
        sources,
        categories,
    }
}
