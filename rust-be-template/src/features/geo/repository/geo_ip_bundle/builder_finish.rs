//! Ordering and encoding of a finished table.

use super::{
    super::{
        address::RangeAddress,
        error::BundleError,
        format::{Header, NO_LOCATION},
        payload::{self, PayloadColumns},
        table::Location,
    },
    EncodedTable, TableBuilder, count,
};

impl<A: RangeAddress> TableBuilder<A> {
    /// Closes the table: adds a trailing gap when the last range ends before
    /// the largest address, sorts strings by bytes and locations by text and
    /// coordinates, and writes the payload.
    pub fn finish(mut self) -> Result<EncodedTable, BundleError> {
        if self.pieces.is_empty() {
            return Err(BundleError::Empty);
        }
        if let Some(next) = self.next_uncovered {
            self.add_piece(next, NO_LOCATION)?;
        }
        let mut strings: Vec<(Box<str>, u32)> = self.strings.into_iter().collect();
        strings.sort_unstable();
        let string_rank = ranks(strings.iter().map(|(_, provisional)| *provisional));
        let mut locations: Vec<(Location, u32)> = self
            .locations
            .into_iter()
            .map(|(location, provisional)| {
                let strings = location
                    .strings
                    .map(|id| string_rank.get(id as usize).copied().unwrap_or(id));
                (
                    Location {
                        strings,
                        ..location
                    },
                    provisional,
                )
            })
            .collect();
        // String ids now follow byte order, so this sorts by text, then coordinates.
        locations.sort_unstable();
        let location_rank = ranks(locations.iter().map(|(_, provisional)| *provisional));

        let mut differences = Vec::with_capacity(self.pieces.len());
        let mut location_ids = Vec::with_capacity(self.pieces.len());
        let mut previous = A::ZERO;
        for (start, id) in &self.pieces {
            match start.checked_sub(previous) {
                Some(difference) => differences.push(difference),
                None => {
                    return Err(BundleError::RangeOrder {
                        start: start.to_u128(),
                    });
                }
            }
            previous = *start;
            location_ids.push(match *id {
                NO_LOCATION => NO_LOCATION,
                id => location_rank.get(id as usize).copied().unwrap_or(id),
            });
        }
        let string_lengths: Vec<u16> = strings
            .iter()
            .map(|(text, _)| u16::try_from(text.len()).unwrap_or(u16::MAX))
            .collect();
        let string_bytes: Vec<u8> = strings.iter().flat_map(|(text, _)| text.bytes()).collect();
        let locations: Vec<Location> = locations
            .into_iter()
            .map(|(location, _)| location)
            .collect();
        let header = Header {
            family: A::FAMILY,
            range_count: count(self.pieces.len(), "range")?,
            location_count: count(locations.len(), "location")?,
            string_count: count(strings.len(), "string")?,
            string_bytes: count(string_bytes.len(), "string byte")?,
            payload_length: 0,
        };
        header.check_counts()?;
        let payload = payload::encode(&PayloadColumns {
            differences: &differences,
            location_ids: &location_ids,
            locations: &locations,
            string_lengths: &string_lengths,
            string_bytes: &string_bytes,
        });
        Ok(EncodedTable {
            header,
            payload,
            routed_ranges: self.routed_ranges,
        })
    }
}

/// Final position of each provisional id, given provisional ids in final order.
fn ranks(order: impl ExactSizeIterator<Item = u32>) -> Vec<u32> {
    let mut rank = vec![0; order.len()];
    for (position, provisional) in order.enumerate() {
        if let Some(slot) = rank.get_mut(provisional as usize) {
            *slot = u32::try_from(position).unwrap_or(u32::MAX);
        }
    }
    rank
}
