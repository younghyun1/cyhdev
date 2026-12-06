//! Payload validation: starts, location ids, locations and strings.

use super::{
    coordinates::Microdegrees,
    error::BundleError,
    format::{Header, MAX_STRING_BYTES, NO_LOCATION},
    payload::{PayloadColumns, encode},
    reader::decode_bundle,
    table::{Location, RangeTable},
    test_support::raw_bundle,
};

fn location(strings: [u32; 5], latitude: i32, longitude: i32) -> Location {
    Location {
        strings,
        latitude: Microdegrees::new(latitude),
        longitude: Microdegrees::new(longitude),
    }
}

/// Decodes an IPv4 bundle written from the given columns as they are.
fn decode_v4(
    differences: &[u32],
    location_ids: &[u32],
    locations: &[Location],
    string_lengths: &[u16],
    string_bytes: &[u8],
) -> Result<RangeTable<u32>, BundleError> {
    let header = Header {
        family: 4,
        range_count: differences.len() as u32,
        location_count: locations.len() as u32,
        string_count: string_lengths.len() as u32,
        string_bytes: string_bytes.len() as u32,
        payload_length: 0,
    };
    let payload = encode(&PayloadColumns {
        differences,
        location_ids,
        locations,
        string_lengths,
        string_bytes,
    });
    decode_bundle(&raw_bundle(header, payload)?)
}

const ONE: [u32; 5] = [0; 5];

#[test]
fn valid_columns_decode() -> Result<(), BundleError> {
    let table = decode_v4(
        &[5, 10],
        &[0, NO_LOCATION],
        &[location(ONE, 1, 2)],
        &[2],
        b"AU",
    )?;
    assert_eq!(table.piece_starts(), &[5, 15]);
    assert_eq!(table.lookup(14).map(|found| found.country_code), Some("AU"));
    assert_eq!(table.lookup(15), None);
    Ok(())
}

#[test]
fn rejects_starts_that_do_not_increase_or_overflow() {
    let one = [location(ONE, 0, 0)];
    assert!(matches!(
        decode_v4(&[5, 0], &[0, 0], &one, &[1], b"-"),
        Err(BundleError::StartsNotIncreasing { index: 1 })
    ));
    assert!(matches!(
        decode_v4(&[u32::MAX, 1], &[0, 0], &one, &[1], b"-"),
        Err(BundleError::StartOverflow { index: 1 })
    ));
}

#[test]
fn rejects_ids_outside_their_tables() {
    let one = [location(ONE, 0, 0)];
    assert!(matches!(
        decode_v4(&[0], &[1], &one, &[1], b"-"),
        Err(BundleError::LocationIdOutOfRange {
            index: 0,
            id: 1,
            count: 1
        })
    ));
    assert!(matches!(
        decode_v4(&[0], &[0], &[location([0, 0, 0, 1, 0], 0, 0)], &[1], b"-"),
        Err(BundleError::StringIdOutOfRange {
            index: 0,
            id: 1,
            count: 1
        })
    ));
}

#[test]
fn rejects_coordinates_out_of_range() {
    for (latitude, longitude, value) in [
        (90_000_001, 0, 90_000_001),
        (-90_000_001, 0, -90_000_001),
        (0, 180_000_001, 180_000_001),
        (0, -180_000_001, -180_000_001),
    ] {
        assert!(
            matches!(
                decode_v4(&[0], &[0], &[location(ONE, latitude, longitude)], &[1], b"-"),
                Err(BundleError::CoordinateOutOfRange { value: found, .. }) if found == value
            ),
            "{latitude} {longitude}"
        );
    }
}

#[test]
fn rejects_strings_over_their_limits_or_not_utf8() {
    let one = [location(ONE, 0, 0)];
    let long = vec![b'a'; MAX_STRING_BYTES + 1];
    assert!(matches!(
        decode_v4(&[0], &[0], &one, &[(MAX_STRING_BYTES + 1) as u16], &long),
        Err(BundleError::StringTooLong { index: 0, .. })
    ));
    assert!(matches!(
        decode_v4(&[0], &[0], &one, &[1], b"ab"),
        Err(BundleError::StringBytesMismatch {
            declared: 2,
            actual: 1
        })
    ));
    assert!(matches!(
        decode_v4(&[0], &[0], &one, &[1, 1], b"a\xff"),
        Err(BundleError::InvalidUtf8 { index: 1 })
    ));
    // Valid as a whole, but the split falls inside the two-byte character.
    assert!(matches!(
        decode_v4(&[0], &[0], &one, &[1, 1], "é".as_bytes()),
        Err(BundleError::InvalidUtf8 { index: 0 })
    ));
}
