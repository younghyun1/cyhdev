//! Rows of the IP2Location LITE CSV files.
//!
//! DB9 (IP-COUNTRY-REGION-CITY-LATITUDE-LONGITUDE-ZIPCODE) rows have nine
//! quoted fields: first and last address as decimal integers, country code,
//! country name, region, city, latitude, longitude and ZIP code. DB11 adds a
//! tenth, the time zone, which the backend does not serve, so it is read past.
//! Accepting both lets a refresh switch to DB11, the edition licensed under
//! CC BY-SA 4.0, without another conversion step.

use super::{builder::LocationText, coordinates::Microdegrees};

/// Which edition a row came from, told apart by its field count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CsvLayout {
    Db9,
    Db11,
}

/// One parsed row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvRow {
    pub first: u128,
    pub last: u128,
    pub country_code: String,
    pub country_name: String,
    pub state: String,
    pub city: String,
    pub latitude: Microdegrees,
    pub longitude: Microdegrees,
    pub postal: String,
}

impl CsvRow {
    pub fn location(&self) -> LocationText<'_> {
        LocationText {
            country_code: &self.country_code,
            country_name: &self.country_name,
            state: &self.state,
            city: &self.city,
            postal: &self.postal,
            latitude: self.latitude,
            longitude: self.longitude,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CsvError {
    #[error("a quoted field is not closed")]
    Unterminated,
    #[error("text follows a closing quote")]
    TextAfterQuote,
    #[error("the row has {0} fields; DB9 rows have 9 and DB11 rows 10")]
    FieldCount(usize),
    #[error("the {field} field is not a decimal address: {value:?}")]
    Address { field: &'static str, value: String },
    #[error("the {field} field is not a decimal with at most six fraction digits: {value:?}")]
    Coordinate { field: &'static str, value: String },
}

/// Rows never have more fields than DB11's ten; a longer row stops early.
const MAX_FIELDS: usize = 16;

/// Splits one line into fields. A field may be quoted, and a doubled quote
/// inside a quoted field is a literal quote, so commas in names such as
/// `"Washington, D.C."` stay inside their field.
pub fn split_fields(line: &str) -> Result<Vec<String>, CsvError> {
    let mut fields = Vec::with_capacity(10);
    let mut characters = line.chars().peekable();
    loop {
        if fields.len() >= MAX_FIELDS {
            return Err(CsvError::FieldCount(fields.len() + 1));
        }
        let mut field = String::new();
        if characters.next_if_eq(&'"').is_some() {
            loop {
                match characters.next() {
                    None => return Err(CsvError::Unterminated),
                    Some('"') if characters.next_if_eq(&'"').is_some() => field.push('"'),
                    Some('"') => break,
                    Some(character) => field.push(character),
                }
            }
            match characters.next() {
                None => {
                    fields.push(field);
                    return Ok(fields);
                }
                Some(',') => fields.push(field),
                Some(_) => return Err(CsvError::TextAfterQuote),
            }
        } else {
            loop {
                match characters.next() {
                    None => {
                        fields.push(field);
                        return Ok(fields);
                    }
                    Some(',') => break,
                    Some(character) => field.push(character),
                }
            }
            fields.push(field);
        }
    }
}

/// Parses one DB9 or DB11 row.
pub fn parse_row(line: &str) -> Result<(CsvLayout, CsvRow), CsvError> {
    let fields = split_fields(line)?;
    let (layout, fields) = match fields.as_slice() {
        [a, b, c, d, e, f, g, h, i] => (CsvLayout::Db9, [a, b, c, d, e, f, g, h, i]),
        [a, b, c, d, e, f, g, h, i, _time_zone] => (CsvLayout::Db11, [a, b, c, d, e, f, g, h, i]),
        other => return Err(CsvError::FieldCount(other.len())),
    };
    let [
        first,
        last,
        country_code,
        country_name,
        state,
        city,
        latitude,
        longitude,
        postal,
    ] = fields;
    let row = CsvRow {
        first: address("first address", first)?,
        last: address("last address", last)?,
        country_code: country_code.clone(),
        country_name: country_name.clone(),
        state: state.clone(),
        city: city.clone(),
        latitude: coordinate("latitude", latitude)?,
        longitude: coordinate("longitude", longitude)?,
        postal: postal.clone(),
    };
    Ok((layout, row))
}

fn address(field: &'static str, value: &str) -> Result<u128, CsvError> {
    match value.bytes().all(|byte| byte.is_ascii_digit()) {
        true => value.parse::<u128>().map_err(|_| CsvError::Address {
            field,
            value: value.to_owned(),
        }),
        false => Err(CsvError::Address {
            field,
            value: value.to_owned(),
        }),
    }
}

fn coordinate(field: &'static str, value: &str) -> Result<Microdegrees, CsvError> {
    Microdegrees::parse_decimal(value).ok_or_else(|| CsvError::Coordinate {
        field,
        value: value.to_owned(),
    })
}
