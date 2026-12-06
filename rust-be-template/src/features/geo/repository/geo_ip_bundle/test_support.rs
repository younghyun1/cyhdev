//! Small tables for tests.

use super::{
    address::RangeAddress,
    builder::{EncodedTable, LocationText, TableBuilder},
    coordinates::Microdegrees,
    error::BundleError,
    format::{HEADER_BYTES, Header},
    reader::decode_bundle,
    table::RangeTable,
    writer::encode_bundle,
};

/// A fast level; the format does not depend on it.
pub(crate) const TEST_LEVEL: i32 = 3;

pub(crate) type TestResult = Result<(), Box<dyn std::error::Error>>;

pub(crate) fn place(
    country_code: &'static str,
    city: &'static str,
    latitude: i32,
    longitude: i32,
) -> LocationText<'static> {
    LocationText {
        country_code,
        country_name: country_code,
        state: "State",
        city,
        postal: "-",
        latitude: Microdegrees::new(latitude),
        longitude: Microdegrees::new(longitude),
    }
}

pub(crate) fn encoded<A: RangeAddress>(
    ranges: &[(A, A, LocationText<'_>)],
) -> Result<EncodedTable, BundleError> {
    let mut builder = TableBuilder::new();
    for (start, end, text) in ranges {
        builder.push(*start, *end, text)?;
    }
    builder.finish()
}

pub(crate) fn bundle_bytes<A: RangeAddress>(
    ranges: &[(A, A, LocationText<'_>)],
) -> Result<Vec<u8>, BundleError> {
    encode_bundle(&encoded(ranges)?, TEST_LEVEL)
}

pub(crate) fn build<A: RangeAddress>(
    ranges: &[(A, A, LocationText<'_>)],
) -> Result<RangeTable<A>, BundleError> {
    decode_bundle(&bundle_bytes(ranges)?)
}

/// Bundle bytes for any header and payload, compressed as the writer does.
pub(crate) fn raw_bundle(header: Header, payload: Vec<u8>) -> Result<Vec<u8>, BundleError> {
    encode_bundle(&EncodedTable::from_parts(header, payload), TEST_LEVEL)
}

/// A header with `frame` after it, its length recorded.
pub(crate) fn with_frame(header: Header, frame: &[u8]) -> Vec<u8> {
    let mut bytes = Header {
        payload_length: frame.len() as u64,
        ..header
    }
    .encode();
    bytes.extend_from_slice(frame);
    bytes
}

/// Overwrites bytes at `offset`.
pub(crate) fn patch(bytes: &mut [u8], offset: usize, value: &[u8]) -> Result<(), String> {
    match bytes.get_mut(offset..offset + value.len()) {
        Some(target) => {
            target.copy_from_slice(value);
            Ok(())
        }
        None => Err(format!("offset {offset} is outside the bundle")),
    }
}

/// The header of a bundle produced by these helpers.
pub(crate) fn header_of(bytes: &[u8]) -> Result<Header, BundleError> {
    Header::decode(bytes.get(..HEADER_BYTES).unwrap_or_default())
}
