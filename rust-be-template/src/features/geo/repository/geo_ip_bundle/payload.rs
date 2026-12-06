//! Column layout of a bundle payload and its validation.
//!
//! In order, all little-endian:
//!
//! 1. range starts as differences from the previous start (the first from
//!    zero), split into byte planes: byte 0 of every difference, then byte 1,
//!    and so on;
//! 2. one `u32` location id per range, [`NO_LOCATION`] for a gap;
//! 3. the location table as seven columns: country code, country name, state,
//!    city and postal string ids (`u32`), then latitude and longitude (`i32`
//!    microdegrees);
//! 4. one `u16` byte length per string;
//! 5. the string bytes, concatenated.
//!
//! Columns compress far better than rows. Sorted starts differ mostly in their
//! low bytes, so differences in byte planes leave long runs of zeros; measured
//! at level 19 on the IPv4 data, the starts column took 0.80 MB this way against
//! 3.06 MB as plain addresses.

use super::{
    address::RangeAddress,
    coordinates::Microdegrees,
    error::BundleError,
    format::{Header, LOCATION_COLUMNS, MAX_STRING_BYTES, NO_LOCATION},
    table::{Location, RangeTable, StringTable, TEXT_FIELDS},
};

/// The parts of a payload, as written. Nothing here is checked; the builder
/// produces valid columns and tests produce invalid ones on purpose.
pub(super) struct PayloadColumns<'a, A> {
    pub differences: &'a [A],
    pub location_ids: &'a [u32],
    pub locations: &'a [Location],
    pub string_lengths: &'a [u16],
    pub string_bytes: &'a [u8],
}

pub(super) fn encode<A: RangeAddress>(columns: &PayloadColumns<'_, A>) -> Vec<u8> {
    let mut payload = Vec::with_capacity(
        columns.differences.len() * (A::WIDTH + 4)
            + columns.locations.len() * LOCATION_COLUMNS * 4
            + columns.string_lengths.len() * 2
            + columns.string_bytes.len(),
    );
    for plane in 0..A::WIDTH {
        payload.extend(columns.differences.iter().map(|value| value.byte(plane)));
    }
    for id in columns.location_ids {
        payload.extend_from_slice(&id.to_le_bytes());
    }
    for field in 0..TEXT_FIELDS {
        for location in columns.locations {
            let id = location.strings.get(field).copied().unwrap_or(0);
            payload.extend_from_slice(&id.to_le_bytes());
        }
    }
    for location in columns.locations {
        payload.extend_from_slice(&location.latitude.get().to_le_bytes());
    }
    for location in columns.locations {
        payload.extend_from_slice(&location.longitude.get().to_le_bytes());
    }
    for length in columns.string_lengths {
        payload.extend_from_slice(&length.to_le_bytes());
    }
    payload.extend_from_slice(columns.string_bytes);
    payload
}

/// Splits and validates a decompressed payload whose size already matches the
/// header's counts.
pub(super) fn decode<A: RangeAddress>(
    payload: &[u8],
    header: &Header,
) -> Result<RangeTable<A>, BundleError> {
    let ranges = header.range_count as usize;
    let locations = header.location_count as usize;
    let strings = header.string_count as usize;
    let mismatch = || BundleError::ContentSizeMismatch {
        declared: payload.len() as u64,
        expected: header.payload_bytes(A::WIDTH),
    };
    let (planes, rest) = payload
        .split_at_checked(ranges * A::WIDTH)
        .ok_or_else(mismatch)?;
    let (ids, rest) = rest.split_at_checked(ranges * 4).ok_or_else(mismatch)?;
    let (columns, rest) = rest
        .split_at_checked(locations * LOCATION_COLUMNS * 4)
        .ok_or_else(mismatch)?;
    let (lengths, text) = rest.split_at_checked(strings * 2).ok_or_else(mismatch)?;
    if text.len() != header.string_bytes as usize {
        return Err(mismatch());
    }
    let starts = decode_starts::<A>(planes, ranges)?;
    let location_ids = decode_location_ids(ids, header.location_count)?;
    let locations = decode_locations(columns, locations, header.string_count)?;
    let strings = decode_strings(lengths, text)?;
    Ok(RangeTable::new(starts, location_ids, locations, strings))
}

fn decode_starts<A: RangeAddress>(planes: &[u8], count: usize) -> Result<Box<[A]>, BundleError> {
    let mut starts = vec![A::ZERO; count];
    if count == 0 {
        return Ok(starts.into_boxed_slice());
    }
    for (plane, bytes) in planes.chunks_exact(count).enumerate() {
        for (value, byte) in starts.iter_mut().zip(bytes) {
            *value = value.with_byte(plane, *byte);
        }
    }
    let mut previous: Option<A> = None;
    for (index, value) in starts.iter_mut().enumerate() {
        if let Some(previous) = previous {
            if *value == A::ZERO {
                return Err(BundleError::StartsNotIncreasing { index });
            }
            *value = match previous.checked_add(*value) {
                Some(start) => start,
                None => return Err(BundleError::StartOverflow { index }),
            };
        }
        previous = Some(*value);
    }
    Ok(starts.into_boxed_slice())
}

fn decode_location_ids(bytes: &[u8], location_count: u32) -> Result<Box<[u32]>, BundleError> {
    let (words, _) = bytes.as_chunks::<4>();
    let mut ids = Vec::with_capacity(words.len());
    for (index, word) in words.iter().enumerate() {
        let id = u32::from_le_bytes(*word);
        if id >= location_count && id != NO_LOCATION {
            return Err(BundleError::LocationIdOutOfRange {
                index,
                id,
                count: location_count,
            });
        }
        ids.push(id);
    }
    Ok(ids.into_boxed_slice())
}

fn decode_locations(
    bytes: &[u8],
    count: usize,
    string_count: u32,
) -> Result<Box<[Location]>, BundleError> {
    let empty = Location {
        strings: [0; TEXT_FIELDS],
        latitude: Microdegrees::new(0),
        longitude: Microdegrees::new(0),
    };
    let mut locations = vec![empty; count];
    if count == 0 {
        return Ok(locations.into_boxed_slice());
    }
    let (words, _) = bytes.as_chunks::<4>();
    for (column, values) in words.chunks_exact(count).enumerate() {
        for (index, (location, word)) in locations.iter_mut().zip(values).enumerate() {
            if let Some(slot) = location.strings.get_mut(column) {
                let id = u32::from_le_bytes(*word);
                if id >= string_count {
                    return Err(BundleError::StringIdOutOfRange {
                        index,
                        id,
                        count: string_count,
                    });
                }
                *slot = id;
                continue;
            }
            let value = Microdegrees::new(i32::from_le_bytes(*word));
            let valid = match column == TEXT_FIELDS {
                true => value.is_latitude(),
                false => value.is_longitude(),
            };
            if !valid {
                return Err(BundleError::CoordinateOutOfRange {
                    index,
                    value: value.get(),
                });
            }
            match column == TEXT_FIELDS {
                true => location.latitude = value,
                false => location.longitude = value,
            }
        }
    }
    Ok(locations.into_boxed_slice())
}

fn decode_strings(lengths: &[u8], bytes: &[u8]) -> Result<StringTable, BundleError> {
    let (lengths, _) = lengths.as_chunks::<2>();
    let lengths: Vec<usize> = lengths
        .iter()
        .map(|length| usize::from(u16::from_le_bytes(*length)))
        .collect();
    let mut total: u64 = 0;
    for (index, length) in lengths.iter().enumerate() {
        if *length > MAX_STRING_BYTES {
            return Err(BundleError::StringTooLong {
                index,
                bytes: *length,
                limit: MAX_STRING_BYTES,
            });
        }
        total += *length as u64;
    }
    if total != bytes.len() as u64 {
        return Err(BundleError::StringBytesMismatch {
            declared: bytes.len() as u64,
            actual: total,
        });
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            let index = string_holding(&lengths, error.valid_up_to());
            return Err(BundleError::InvalidUtf8 { index });
        }
    };
    let mut ends = Vec::with_capacity(lengths.len());
    let mut end: usize = 0;
    for (index, length) in lengths.iter().enumerate() {
        end += *length;
        // Every string must be valid UTF-8 on its own, so each one has to end
        // on a character boundary of the shared text.
        if !text.is_char_boundary(end) {
            return Err(BundleError::InvalidUtf8 { index });
        }
        match u32::try_from(end) {
            Ok(end) => ends.push(end),
            Err(_) => return Err(BundleError::InvalidUtf8 { index }),
        }
    }
    Ok(StringTable::new(Box::from(text), ends.into_boxed_slice()))
}

/// Index of the string whose bytes include `offset`.
fn string_holding(lengths: &[usize], offset: usize) -> usize {
    let mut end = 0;
    for (index, length) in lengths.iter().enumerate() {
        end += *length;
        if offset < end {
            return index;
        }
    }
    lengths.len()
}
