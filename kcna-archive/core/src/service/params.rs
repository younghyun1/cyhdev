//! Query-string parameters shared by the search endpoints, and their validation.

use serde::Deserialize;
use time::{Date, macros::format_description};

use crate::{
    search::request::{Bucket, Filters, Sort},
    search_text::{self, Clause},
    service::archive::ServiceError,
    types::{Language, Source},
};

/// Longest accepted query text, in characters.
pub(super) const MAX_QUERY_CHARS: usize = 200;
const MAX_CATEGORY_CHARS: usize = 200;
pub(super) const MAX_PAGE_SIZE: usize = 100;
pub(super) const DEFAULT_PAGE_SIZE: usize = 50;
/// Deepest result position a page request may reach. Offset paging costs grow
/// with depth, and narrowing the query is the way to see further results.
pub(super) const MAX_RESULT_WINDOW: usize = 10_000;
/// A day histogram over more days than this would be thousands of bars.
const MAX_DAY_BUCKET_SPAN: i64 = 366;
/// Ranges up to this many days default to day buckets.
const AUTO_DAY_SPAN: i64 = 92;

#[derive(Clone, Debug, Default, Deserialize)]
pub struct QueryParams {
    #[serde(default)]
    pub q: String,
    /// Comma-separated ISO 639-3 codes.
    pub lang: Option<String>,
    /// Comma-separated source identifiers.
    pub source: Option<String>,
    pub category: Option<String>,
    /// Inclusive bounds as `YYYY-MM-DD`.
    pub from: Option<String>,
    pub to: Option<String>,
    pub sort: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
    pub bucket: Option<String>,
}

impl QueryParams {
    /// Validates the filter parameters into a typed request.
    pub fn filters(&self) -> Result<Filters, ServiceError> {
        let clauses = clauses(&self.q)?;
        let category = match self.category.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(name) if name.chars().count() <= MAX_CATEGORY_CHARS => Some(name.to_owned()),
            Some(_) => return Err(ServiceError::BadRequest),
        };
        let from = parse_date(self.from.as_deref())?;
        let to = parse_date(self.to.as_deref())?;
        if let (Some(from), Some(to)) = (from, to)
            && from > to
        {
            return Err(ServiceError::BadRequest);
        }
        Ok(Filters {
            clauses,
            languages: parse_list(self.lang.as_deref(), Language::from_code)?,
            sources: parse_list(self.source.as_deref(), Source::from_code)?,
            category,
            from,
            to,
        })
    }

    /// True when the text holds characters but nothing searchable, such as
    /// punctuation alone. Such a query matches nothing instead of everything.
    pub fn is_unsearchable(&self, filters: &Filters) -> bool {
        !self.q.trim().is_empty() && filters.clauses.is_empty()
    }

    pub fn sort(&self) -> Result<Sort, ServiceError> {
        match self.sort.as_deref() {
            // The archive is read by date, so that is the order when none is asked for.
            None | Some("" | "newest") => Ok(Sort::Newest),
            Some("relevance") => Ok(Sort::Relevance),
            Some("oldest") => Ok(Sort::Oldest),
            Some(_) => Err(ServiceError::BadRequest),
        }
    }

    /// Returns the validated `(offset, limit)` of a result page.
    pub fn window(&self) -> Result<(usize, usize), ServiceError> {
        let offset = self.offset.unwrap_or(0);
        let limit = self.limit.unwrap_or(DEFAULT_PAGE_SIZE);
        if limit == 0 || limit > MAX_PAGE_SIZE || offset.saturating_add(limit) > MAX_RESULT_WINDOW {
            return Err(ServiceError::BadRequest);
        }
        Ok((offset, limit))
    }

    /// The bucket size of a trends request: years unless months are asked for.
    pub fn trend_bucket(&self) -> Result<Bucket, ServiceError> {
        match self.bucket.as_deref() {
            None | Some("" | "year") => Ok(Bucket::Year),
            Some("month") => Ok(Bucket::Month),
            Some(_) => Err(ServiceError::BadRequest),
        }
    }

    /// The requested bucket size, or one fitting the date range.
    pub fn bucket(&self, filters: &Filters) -> Result<Bucket, ServiceError> {
        let span = match (filters.from, filters.to) {
            (Some(from), Some(to)) => Some((to - from).whole_days()),
            _ => None,
        };
        match self.bucket.as_deref() {
            Some("year") => Ok(Bucket::Year),
            Some("month") => Ok(Bucket::Month),
            Some("day") if span.is_some_and(|days| days <= MAX_DAY_BUCKET_SPAN) => Ok(Bucket::Day),
            Some("day") => Err(ServiceError::BadRequest),
            None | Some("") => Ok(match span {
                Some(days) if days <= AUTO_DAY_SPAN => Bucket::Day,
                _ => Bucket::Month,
            }),
            Some(_) => Err(ServiceError::BadRequest),
        }
    }
}

/// Analyzes query text into clauses, refusing text over the length bound.
///
/// Matching costs clauses times lexemes, for a search and for marking a
/// document alike, so every path that analyzes text a client sent goes
/// through here (the query of every filtered read, document marks, and each
/// trend term) and none can be handed an unbounded number of clauses. Trend terms
/// also have their own, tighter bound in `trends`.
pub(crate) fn clauses(text: &str) -> Result<Vec<Clause>, ServiceError> {
    if text.chars().count() > MAX_QUERY_CHARS {
        return Err(ServiceError::BadRequest);
    }
    Ok(search_text::query_clauses(text))
}

fn parse_date(value: Option<&str>) -> Result<Option<Date>, ServiceError> {
    match value.map(str::trim) {
        None | Some("") => Ok(None),
        Some(text) => Date::parse(text, format_description!("[year]-[month]-[day]"))
            .ok()
            .filter(|date| (1990..=2100).contains(&date.year()))
            .map(Some)
            .ok_or(ServiceError::BadRequest),
    }
}

fn parse_list<T>(
    value: Option<&str>,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Vec<T>, ServiceError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| parse(part).ok_or(ServiceError::BadRequest))
        .collect()
}
