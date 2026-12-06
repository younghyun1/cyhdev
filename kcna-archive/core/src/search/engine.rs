//! Query execution over an index: the loaded snapshot, or the one a snapshot
//! writer is updating.

use tantivy::{
    DocAddress, Index, IndexReader, Order, ReloadPolicy, Searcher, TantivyDocument,
    collector::{Collector, Count, TopDocs},
    query::Query,
};

use crate::{
    error::{Result, search_error},
    search::{
        collectors::{HistogramCollector, Nothing},
        fields::{DATE, Fields},
        query::{self, Scope},
        request::{Bucket, Filters, Histogram, Hit, Page, Sort},
        stored::{self, HitRef},
    },
};

pub struct SearchEngine {
    reader: IndexReader,
    fields: Fields,
}

impl SearchEngine {
    pub fn from_index(index: &Index, fields: Fields, policy: ReloadPolicy) -> Result<Self> {
        let reader = index
            .reader_builder()
            .reload_policy(policy)
            .try_into()
            .map_err(search_error)?;
        Ok(Self { reader, fields })
    }

    pub(super) const fn fields(&self) -> &Fields {
        &self.fields
    }

    pub(super) fn searcher(&self) -> Searcher {
        self.reader.searcher()
    }

    /// Number of indexed documents.
    pub fn documents(&self) -> u64 {
        self.reader.searcher().num_docs()
    }

    /// Returns one page of matches and the total match count.
    pub fn search(
        &self,
        filters: &Filters,
        sort: Sort,
        offset: usize,
        limit: usize,
    ) -> Result<Page> {
        let searcher = self.reader.searcher();
        let (total, addresses, ()) =
            self.addresses(&searcher, filters, sort, offset, limit, Nothing)?;
        self.page(&searcher, total, addresses)
    }

    /// Calls `visit` with each of the first `limit` matches in `sort` order.
    ///
    /// One stored entry is decoded at a time and lent to the visitor, so a
    /// caller that writes rows out holds neither the result set nor a copy of
    /// any text. Stops at the first failure of the index or of the visitor.
    pub fn for_each_hit(
        &self,
        filters: &Filters,
        sort: Sort,
        limit: usize,
        mut visit: impl FnMut(&HitRef<'_>) -> Result<()>,
    ) -> Result<()> {
        let searcher = self.reader.searcher();
        let (_, addresses, ()) = self.addresses(&searcher, filters, sort, 0, limit, Nothing)?;
        for address in addresses {
            let document = searcher
                .doc::<TantivyDocument>(address)
                .map_err(search_error)?;
            visit(&stored::hit_ref(&document, &self.fields)?)?;
        }
        Ok(())
    }

    /// The total match count and the addresses of one page in `sort` order,
    /// plus whatever `extra` collected over every match in the same pass.
    pub(super) fn addresses<E: Collector>(
        &self,
        searcher: &Searcher,
        filters: &Filters,
        sort: Sort,
        offset: usize,
        limit: usize,
        extra: E,
    ) -> Result<(usize, Vec<DocAddress>, E::Fruit)> {
        let query = query::build(
            &self.fields,
            filters,
            Scope {
                dates: true,
                facets: true,
            },
        )?;
        // The collector reserves room for `offset + limit` hits up front, so
        // both are capped by the corpus size instead of trusting the request.
        let documents = usize::try_from(searcher.num_docs()).unwrap_or(usize::MAX);
        let offset = offset.min(documents);
        let limit = limit.min(documents - offset);
        if limit == 0 {
            let (total, extra) = searcher
                .search(&query, &(Count, extra))
                .map_err(search_error)?;
            return Ok((total, Vec::new(), extra));
        }
        let top = || TopDocs::with_limit(limit).and_offset(offset);
        let by_date = |order| top().order_by_fast_field::<i64>(DATE, order);
        match (sort, filters.clauses.is_empty()) {
            (Sort::Relevance, false) => ranked(searcher, &*query, top().order_by_score(), extra),
            (Sort::Oldest, _) => ranked(searcher, &*query, by_date(Order::Asc), extra),
            // Without query text every score is equal, so relevance means newest.
            (Sort::Newest, _) | (Sort::Relevance, true) => {
                ranked(searcher, &*query, by_date(Order::Desc), extra)
            }
        }
    }

    /// Counts matches per time bucket. Year and month buckets cover the whole
    /// time axis, so a selected range can be widened from the same chart; day
    /// buckets are only meaningful inside the selected range and keep it.
    pub fn histogram(&self, filters: &Filters, bucket: Bucket) -> Result<Histogram> {
        let searcher = self.reader.searcher();
        let scope = Scope {
            dates: bucket == Bucket::Day,
            facets: true,
        };
        let query = query::build(&self.fields, filters, scope)?;
        let counts = searcher
            .search(&query, &HistogramCollector { bucket })
            .map_err(search_error)?;
        let mut histogram = counts
            .into_iter()
            .filter_map(|(key, count)| bucket.start(key).map(|start| (start, count)))
            .collect::<Vec<_>>();
        histogram.sort_unstable_by_key(|(start, _)| *start);
        Ok(histogram)
    }

    /// The oldest and newest publication dates in the index.
    pub fn coverage(&self) -> Result<Option<(time::Date, time::Date)>> {
        let all = Filters::default();
        let oldest = self.search(&all, Sort::Oldest, 0, 1)?.hits.pop();
        let newest = self.search(&all, Sort::Newest, 0, 1)?.hits.pop();
        Ok(oldest
            .zip(newest)
            .map(|(oldest, newest)| (oldest.date, newest.date)))
    }

    /// Decodes the stored entries of one page.
    pub(super) fn page(
        &self,
        searcher: &Searcher,
        total: usize,
        addresses: Vec<DocAddress>,
    ) -> Result<Page> {
        let hits = addresses
            .into_iter()
            .map(|address| self.hit(searcher, address))
            .collect::<Result<Vec<_>>>()?;
        Ok(Page { total, hits })
    }

    fn hit(&self, searcher: &Searcher, address: DocAddress) -> Result<Hit> {
        let document = searcher
            .doc::<TantivyDocument>(address)
            .map_err(search_error)?;
        stored::hit(&document, &self.fields)
    }
}

/// Runs `query` under a ranking collector and keeps the match count and the
/// page's addresses; the sort keys only served to order it.
fn ranked<K, E: Collector>(
    searcher: &Searcher,
    query: &dyn Query,
    top: impl Collector<Fruit = Vec<(K, DocAddress)>>,
    extra: E,
) -> Result<(usize, Vec<DocAddress>, E::Fruit)> {
    let (total, hits, extra) = searcher
        .search(query, &(Count, top, extra))
        .map_err(search_error)?;
    Ok((
        total,
        hits.into_iter().map(|(_, address)| address).collect(),
        extra,
    ))
}
