//! Builds a range table from source ranges in address order.
//!
//! Strings and locations are deduplicated, then sorted so the written tables
//! do not depend on input order and similar text sits together, which helps
//! compression. A hole between source ranges becomes an explicit gap piece, so
//! a lookup inside it finds no location, as a lookup between two source ranges
//! always has.

use std::collections::HashMap;

use super::{
    address::RangeAddress,
    coordinates::Microdegrees,
    error::BundleError,
    format::{Header, MAX_LOCATIONS, MAX_RANGES, MAX_STRING_BYTES, MAX_STRINGS, NO_LOCATION},
    table::{Location, TEXT_FIELDS},
};

#[path = "builder_finish.rs"]
mod finish;

/// The text and coordinates of one source range's location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocationText<'a> {
    pub country_code: &'a str,
    pub country_name: &'a str,
    pub state: &'a str,
    pub city: &'a str,
    pub postal: &'a str,
    pub latitude: Microdegrees,
    pub longitude: Microdegrees,
}

/// A finished table: its header, without the compressed length, and the
/// uncompressed payload.
pub struct EncodedTable {
    pub(super) header: Header,
    pub(super) payload: Vec<u8>,
    routed_ranges: usize,
}

impl EncodedTable {
    /// A table from arbitrary parts, so tests can write payloads the builder
    /// would refuse.
    #[cfg(test)]
    pub(super) fn from_parts(header: Header, payload: Vec<u8>) -> Self {
        Self {
            header,
            payload,
            routed_ranges: 0,
        }
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn payload_len(&self) -> usize {
        self.payload.len()
    }

    /// Source ranges dropped whole because another table answers them.
    pub fn routed_ranges(&self) -> usize {
        self.routed_ranges
    }
}

/// Collects ranges, which must arrive in increasing, non-overlapping order.
pub struct TableBuilder<A> {
    strings: HashMap<Box<str>, u32>,
    locations: HashMap<Location, u32>,
    pieces: Vec<(A, u32)>,
    last_end: Option<A>,
    /// First address after the last piece; `None` before the first piece and
    /// once a piece reaches the largest address.
    next_uncovered: Option<A>,
    routed_ranges: usize,
}

impl<A: RangeAddress> Default for TableBuilder<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A: RangeAddress> TableBuilder<A> {
    pub fn new() -> Self {
        Self {
            strings: HashMap::new(),
            locations: HashMap::new(),
            pieces: Vec::new(),
            last_end: None,
            next_uncovered: None,
            routed_ranges: 0,
        }
    }

    /// Adds the inclusive range `start..=end`. The part of it inside
    /// [`RangeAddress::ROUTED_ELSEWHERE`] is dropped.
    pub fn push(&mut self, start: A, end: A, text: &LocationText<'_>) -> Result<(), BundleError> {
        if start > end {
            return Err(BundleError::InvertedRange {
                start: start.to_u128(),
                end: end.to_u128(),
            });
        }
        if self.last_end.is_some_and(|last_end| start <= last_end) {
            return Err(BundleError::RangeOrder {
                start: start.to_u128(),
            });
        }
        self.last_end = Some(end);
        let parts = match A::ROUTED_ELSEWHERE {
            Some((low, high)) => outside(start, end, low, high),
            None => [Some((start, end)), None],
        };
        if parts.iter().all(Option::is_none) {
            self.routed_ranges += 1;
            return Ok(());
        }
        let id = self.intern_location(text)?;
        for (part_start, part_end) in parts.into_iter().flatten() {
            if let Some(next) = self.next_uncovered
                && part_start > next
            {
                self.add_piece(next, NO_LOCATION)?;
            }
            self.add_piece(part_start, id)?;
            self.next_uncovered = part_end.successor();
        }
        Ok(())
    }

    fn add_piece(&mut self, start: A, id: u32) -> Result<(), BundleError> {
        if self.pieces.len() >= MAX_RANGES as usize {
            return Err(over_limit("range", self.pieces.len() + 1, MAX_RANGES));
        }
        self.pieces.push((start, id));
        Ok(())
    }

    fn intern_location(&mut self, text: &LocationText<'_>) -> Result<u32, BundleError> {
        for (valid, value) in [
            (text.latitude.is_latitude(), text.latitude),
            (text.longitude.is_longitude(), text.longitude),
        ] {
            if !valid {
                return Err(BundleError::CoordinateOutOfRange {
                    index: self.locations.len(),
                    value: value.get(),
                });
            }
        }
        let mut strings = [0; TEXT_FIELDS];
        let fields = [
            text.country_code,
            text.country_name,
            text.state,
            text.city,
            text.postal,
        ];
        for (slot, value) in strings.iter_mut().zip(fields) {
            *slot = self.intern_string(value)?;
        }
        let location = Location {
            strings,
            latitude: text.latitude,
            longitude: text.longitude,
        };
        if let Some(id) = self.locations.get(&location) {
            return Ok(*id);
        }
        let id = self.locations.len();
        if id >= MAX_LOCATIONS as usize {
            return Err(over_limit("location", id + 1, MAX_LOCATIONS));
        }
        let id = count(id, "location")?;
        self.locations.insert(location, id);
        Ok(id)
    }

    fn intern_string(&mut self, value: &str) -> Result<u32, BundleError> {
        if let Some(id) = self.strings.get(value) {
            return Ok(*id);
        }
        if value.len() > MAX_STRING_BYTES {
            return Err(BundleError::StringTooLong {
                index: self.strings.len(),
                bytes: value.len(),
                limit: MAX_STRING_BYTES,
            });
        }
        let id = self.strings.len();
        if id >= MAX_STRINGS as usize {
            return Err(over_limit("string", id + 1, MAX_STRINGS));
        }
        let id = count(id, "string")?;
        self.strings.insert(Box::from(value), id);
        Ok(id)
    }
}

/// The parts of `start..=end` outside `low..=high`.
fn outside<A: RangeAddress>(start: A, end: A, low: A, high: A) -> [Option<(A, A)>; 2] {
    if end < low || start > high {
        return [Some((start, end)), None];
    }
    let before = match start < low {
        true => low.predecessor().map(|last| (start, last)),
        false => None,
    };
    let after = match end > high {
        true => high.successor().map(|first| (first, end)),
        false => None,
    };
    [before, after]
}

fn count(value: usize, field: &'static str) -> Result<u32, BundleError> {
    u32::try_from(value).map_err(|_| over_limit(field, value, u32::MAX))
}

fn over_limit(field: &'static str, count: usize, limit: u32) -> BundleError {
    BundleError::CountOverLimit {
        field,
        count: count as u64,
        limit: u64::from(limit),
    }
}
