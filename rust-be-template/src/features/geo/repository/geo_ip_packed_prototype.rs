//! Packed Geo-IP table used only by the layout measurement.

use std::{
    collections::{BTreeMap, HashMap},
    error::Error,
    mem::size_of,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

use bitcode::{Decode, Encode};

use super::super::{IpRangeKey, RawIpEntry};

#[derive(Encode, Decode, Clone, PartialEq)]
pub(super) struct Location {
    pub(super) country_code: String,
    pub(super) country_name: String,
    pub(super) state: String,
    pub(super) city: String,
    pub(super) postal: String,
    pub(super) latitude: f64,
    pub(super) longitude: f64,
}

/// Range bounds as integers: `u32` for IPv4, `u128` for IPv6.
pub(super) trait Bound: Copy + Ord + Encode + for<'a> Decode<'a> {
    fn of(key: &IpRangeKey) -> Option<Self>;
    fn address(self) -> IpAddr;
    fn neighbours(self) -> [Option<Self>; 2];
}

impl Bound for u32 {
    fn of(key: &IpRangeKey) -> Option<Self> {
        match key {
            IpRangeKey::V4(value) => Some(*value),
            IpRangeKey::V6(_) => None,
        }
    }
    fn address(self) -> IpAddr {
        IpAddr::V4(Ipv4Addr::from(self))
    }
    fn neighbours(self) -> [Option<Self>; 2] {
        [self.checked_sub(1), self.checked_add(1)]
    }
}

impl Bound for u128 {
    fn of(key: &IpRangeKey) -> Option<Self> {
        match key {
            IpRangeKey::V6(value) => Some(*value),
            IpRangeKey::V4(_) => None,
        }
    }
    fn address(self) -> IpAddr {
        IpAddr::V6(Ipv6Addr::from(self))
    }
    fn neighbours(self) -> [Option<Self>; 2] {
        [self.checked_sub(1), self.checked_add(1)]
    }
}

/// The prototype: three parallel vectors sorted by range start, plus shared locations.
#[derive(Encode, Decode)]
pub(super) struct PackedTable<B> {
    pub(super) starts: Vec<B>,
    pub(super) ends: Vec<B>,
    location_index: Vec<u32>,
    pub(super) locations: Vec<Location>,
}

impl<B: Bound> PackedTable<B> {
    pub(super) fn from_raw(raw: &BTreeMap<IpRangeKey, RawIpEntry>) -> Result<Self, Box<dyn Error>> {
        let mut table = Self {
            starts: Vec::with_capacity(raw.len()),
            ends: Vec::with_capacity(raw.len()),
            location_index: Vec::with_capacity(raw.len()),
            locations: Vec::new(),
        };
        let mut known = HashMap::<(&str, &str, &str, &str, &str, u64, u64), u32>::new();
        for (start, entry) in raw {
            let (Some(start), Some(end)) = (B::of(start), B::of(&entry.end)) else {
                return Err("bundle mixes address families".into());
            };
            let key = (
                entry.country_code.as_str(),
                entry.country_name.as_str(),
                entry.state.as_str(),
                entry.city.as_str(),
                entry.postal.as_str(),
                entry.lat.to_bits(),
                entry.lon.to_bits(),
            );
            let index = match known.get(&key) {
                Some(index) => *index,
                None => {
                    let index = u32::try_from(table.locations.len())?;
                    table.locations.push(Location {
                        country_code: entry.country_code.clone(),
                        country_name: entry.country_name.clone(),
                        state: entry.state.clone(),
                        city: entry.city.clone(),
                        postal: entry.postal.clone(),
                        latitude: entry.lat,
                        longitude: entry.lon,
                    });
                    known.insert(key, index);
                    index
                }
            };
            table.starts.push(start);
            table.ends.push(end);
            table.location_index.push(index);
        }
        table.locations.shrink_to_fit();
        Ok(table)
    }

    pub(super) fn lookup(&self, address: B) -> Option<&Location> {
        let after = self.starts.partition_point(|start| *start <= address);
        let candidate = after.checked_sub(1)?;
        if address > *self.ends.get(candidate)? {
            return None;
        }
        let index = usize::try_from(*self.location_index.get(candidate)?).ok()?;
        self.locations.get(index)
    }

    /// Heap bytes the table retains: three vectors, the location structs, their text.
    pub(super) fn retained_bytes(&self) -> usize {
        let text: usize = self
            .locations
            .iter()
            .map(|location| {
                location.country_code.len()
                    + location.country_name.len()
                    + location.state.len()
                    + location.city.len()
                    + location.postal.len()
            })
            .sum();
        self.starts.capacity() * size_of::<B>() * 2
            + self.location_index.capacity() * size_of::<u32>()
            + self.locations.capacity() * size_of::<Location>()
            + text
    }
}
