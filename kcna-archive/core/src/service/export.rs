//! Serializes a result set as CSV or JSON Lines.

use serde::{Serialize, Serializer};
use uuid::Uuid;

use crate::{
    error::{Error, Result},
    search::{engine::SearchEngine, stored::HitRef},
    service::{archive::ServiceError, params::QueryParams},
    types::Source,
};

/// Rows in one export.
pub const MAX_EXPORT_ROWS: usize = 10_000;

const CSV_HEADER: &str = "id,date,language,sources,category,title\r\n";
/// A field opening with one of these is evaluated as a formula by spreadsheet
/// programs.
const FORMULA_STARTS: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];
/// A field holding one of these has to be quoted.
const QUOTED_CHARS: [char; 4] = [',', '"', '\n', '\r'];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExportFormat {
    Csv,
    JsonLines,
}

impl ExportFormat {
    /// Parses the `format` request parameter; absent means CSV.
    pub fn parse(value: Option<&str>) -> Option<Self> {
        match value {
            None | Some("" | "csv") => Some(Self::Csv),
            Some("jsonl") => Some(Self::JsonLines),
            Some(_) => None,
        }
    }

    pub const fn media_type(self) -> &'static str {
        match self {
            Self::Csv => "text/csv; charset=utf-8",
            Self::JsonLines => "application/x-ndjson",
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::JsonLines => "jsonl",
        }
    }
}

/// Serializes up to [`MAX_EXPORT_ROWS`] results of a query.
///
/// Each row is written into the output while its stored entry is read, so an
/// export holds the output and one entry, never the result set, and CSV never
/// copies the bodies it does not print.
pub fn export(
    engine: &SearchEngine,
    params: &QueryParams,
    format: ExportFormat,
) -> std::result::Result<String, ServiceError> {
    let filters = params.filters()?;
    let sort = params.sort()?;
    if params.is_unsearchable(&filters) {
        return Ok(String::new());
    }
    let mut output = Vec::new();
    if format == ExportFormat::Csv {
        output.extend_from_slice(CSV_HEADER.as_bytes());
    }
    engine.for_each_hit(&filters, sort, MAX_EXPORT_ROWS, |hit| match format {
        ExportFormat::Csv => {
            csv_row(&mut output, hit);
            Ok(())
        }
        ExportFormat::JsonLines => json_line(&mut output, hit),
    })?;
    // Only text was appended, so this is one validating pass and no copy.
    match String::from_utf8(output) {
        Ok(text) => Ok(text),
        Err(error) => Err(ServiceError::Unavailable(Error::Export(error.to_string()))),
    }
}

fn source_list(hit: &HitRef<'_>) -> String {
    hit.sources
        .iter()
        .map(|source| source.code())
        .collect::<Vec<_>>()
        .join(";")
}

/// Appends one CSV row: id, date, language, sources, category, title.
pub(super) fn csv_row(output: &mut Vec<u8>, hit: &HitRef<'_>) {
    let mut id = Uuid::encode_buffer();
    let date = hit.date.to_string();
    let sources = source_list(hit);
    let fields: [&str; 6] = [
        hit.id.hyphenated().encode_lower(&mut id),
        &date,
        hit.language.code(),
        &sources,
        hit.category.unwrap_or_default(),
        hit.title,
    ];
    for (index, field) in fields.into_iter().enumerate() {
        if index > 0 {
            output.push(b',');
        }
        csv_field(output, field);
    }
    output.extend_from_slice(b"\r\n");
}

/// Appends a field, quoted when it needs it, and neutralizes a leading
/// character that spreadsheet programs would evaluate as a formula.
pub(super) fn csv_field(output: &mut Vec<u8>, value: &str) {
    let quoted = value.contains(QUOTED_CHARS);
    if quoted {
        output.push(b'"');
    }
    if value.starts_with(FORMULA_STARTS) {
        output.push(b'\'');
    }
    if !quoted {
        output.extend_from_slice(value.as_bytes());
        return;
    }
    // Inside quotes, a quote is written twice.
    let mut rest = value;
    while let Some(at) = rest.find('"') {
        output.extend_from_slice(&rest.as_bytes()[..=at]);
        output.push(b'"');
        rest = &rest[at + 1..];
    }
    output.extend_from_slice(rest.as_bytes());
    output.push(b'"');
}

/// One JSON Lines row, borrowing its text. The field order is the key order
/// of the output.
#[derive(Serialize)]
struct JsonRow<'a> {
    id: &'a str,
    date: &'a str,
    language: &'static str,
    #[serde(serialize_with = "source_codes")]
    sources: &'a [Source],
    category: Option<&'a str>,
    title: &'a str,
    text: Option<&'a str>,
}

fn source_codes<S: Serializer>(
    sources: &&[Source],
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.collect_seq(sources.iter().map(|source| source.code()))
}

/// Appends one JSON object and a line feed.
pub(super) fn json_line(output: &mut Vec<u8>, hit: &HitRef<'_>) -> Result<()> {
    let mut id = Uuid::encode_buffer();
    let date = hit.date.to_string();
    let row = JsonRow {
        id: hit.id.hyphenated().encode_lower(&mut id),
        date: &date,
        language: hit.language.code(),
        sources: &hit.sources,
        category: hit.category,
        title: hit.title,
        text: hit.body,
    };
    match serde_json::to_writer(&mut *output, &row) {
        Ok(()) => {}
        Err(error) => return Err(Error::Export(error.to_string())),
    }
    output.push(b'\n');
    Ok(())
}
