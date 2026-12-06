//! In-memory Geo-IP range table.
//!
//! Range starts are a sorted array searched with `partition_point`; each start
//! begins a piece that runs to the next start, so ends are not stored. A piece
//! carries an index into a deduplicated location table (or [`NO_LOCATION`] for
//! a gap), and locations name their text through one interned string table.

use std::mem::size_of_val;

use super::{address::RangeAddress, coordinates::Microdegrees, format::NO_LOCATION};

/// Positions of the text fields in [`Location::strings`].
pub const COUNTRY_CODE: usize = 0;
pub const COUNTRY_NAME: usize = 1;
pub const STATE: usize = 2;
pub const CITY: usize = 3;
pub const POSTAL: usize = 4;
pub const TEXT_FIELDS: usize = 5;

/// One distinct location: string ids for its text fields and its coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Location {
    pub strings: [u32; TEXT_FIELDS],
    pub latitude: Microdegrees,
    pub longitude: Microdegrees,
}

/// A location with its text resolved, borrowed from the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocationView<'a> {
    pub country_code: &'a str,
    pub country_name: &'a str,
    pub state: &'a str,
    pub city: &'a str,
    pub postal: &'a str,
    pub latitude: Microdegrees,
    pub longitude: Microdegrees,
}

/// Interned strings in one allocation; string `i` ends at `ends[i]`.
pub struct StringTable {
    text: Box<str>,
    ends: Box<[u32]>,
}

impl StringTable {
    pub(super) fn new(text: Box<str>, ends: Box<[u32]>) -> Self {
        Self { text, ends }
    }

    pub fn get(&self, id: u32) -> Option<&str> {
        let index = usize::try_from(id).ok()?;
        let end = usize::try_from(*self.ends.get(index)?).ok()?;
        let start = match index.checked_sub(1) {
            Some(previous) => usize::try_from(*self.ends.get(previous)?).ok()?,
            None => 0,
        };
        self.text.get(start..end)
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    pub fn text_bytes(&self) -> usize {
        self.text.len()
    }

    fn retained_bytes(&self) -> usize {
        self.text.len() + size_of_val(&*self.ends)
    }
}

/// One address family's table, validated when it was decoded.
pub struct RangeTable<A> {
    starts: Box<[A]>,
    location_ids: Box<[u32]>,
    locations: Box<[Location]>,
    strings: StringTable,
}

impl<A: RangeAddress> RangeTable<A> {
    pub(super) fn new(
        starts: Box<[A]>,
        location_ids: Box<[u32]>,
        locations: Box<[Location]>,
        strings: StringTable,
    ) -> Self {
        Self {
            starts,
            location_ids,
            locations,
            strings,
        }
    }

    /// The location of the piece holding `address`; `None` before the first
    /// start and inside gaps.
    pub fn lookup(&self, address: A) -> Option<LocationView<'_>> {
        let piece = self
            .starts
            .partition_point(|start| *start <= address)
            .checked_sub(1)?;
        self.piece_location(piece)
    }

    pub fn piece_location(&self, piece: usize) -> Option<LocationView<'_>> {
        let id = *self.location_ids.get(piece)?;
        if id == NO_LOCATION {
            return None;
        }
        let location = self.locations.get(usize::try_from(id).ok()?)?;
        let [country_code, country_name, state, city, postal] = location.strings;
        Some(LocationView {
            country_code: self.strings.get(country_code)?,
            country_name: self.strings.get(country_name)?,
            state: self.strings.get(state)?,
            city: self.strings.get(city)?,
            postal: self.strings.get(postal)?,
            latitude: location.latitude,
            longitude: location.longitude,
        })
    }

    /// First address of every piece, gaps included.
    pub fn piece_starts(&self) -> &[A] {
        &self.starts
    }

    pub fn locations(&self) -> &[Location] {
        &self.locations
    }

    pub fn strings(&self) -> &StringTable {
        &self.strings
    }

    /// Heap bytes the table keeps; every array is allocated at its exact length.
    pub fn retained_bytes(&self) -> usize {
        size_of_val(&*self.starts)
            + size_of_val(&*self.location_ids)
            + size_of_val(&*self.locations)
            + self.strings.retained_bytes()
    }
}
