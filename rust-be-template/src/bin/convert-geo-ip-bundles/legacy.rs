//! The previous bundle format, read exactly as the previous loader read it:
//! one zstd stream holding a bitcode-encoded `BTreeMap` from range start to an
//! entry with interned strings and `f64` coordinates.

use std::{
    collections::{BTreeMap, HashSet},
    mem::{align_of, size_of},
    net::IpAddr,
    path::Path,
};

use bitcode::Decode;
use internment::Intern;
use rust_be_template::features::geo::domain::geo_ip::IpInfo;

/// Field order and types must stay as written: bitcode encodes by position.
#[derive(Decode, Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum IpRangeKey {
    V4(u32),
    V6(u128),
}

impl IpRangeKey {
    pub fn value(&self) -> u128 {
        match self {
            Self::V4(value) => u128::from(*value),
            Self::V6(value) => *value,
        }
    }
}

#[derive(Decode)]
struct RawIpEntry {
    start: IpRangeKey,
    end: IpRangeKey,
    country_code: String,
    country_name: String,
    state: String,
    city: String,
    lat: f64,
    lon: f64,
    postal: String,
}

#[derive(Decode)]
struct RawGeoIpBundle {
    entries: BTreeMap<IpRangeKey, RawIpEntry>,
}

/// The previous in-memory entry, field for field.
pub struct LegacyEntry {
    pub end: IpRangeKey,
    pub country_code: Intern<String>,
    pub country_name: Intern<String>,
    pub state: Intern<String>,
    pub city: Intern<String>,
    pub postal: Intern<String>,
    pub latitude: f64,
    pub longitude: f64,
}

pub type LegacyTable = BTreeMap<IpRangeKey, LegacyEntry>;

/// Loads a previous-format bundle. The previous loader mapped the file
/// instead of reading it; the decoded tables are the same.
pub fn load(path: &Path) -> anyhow::Result<LegacyTable> {
    let compressed = std::fs::read(path)?;
    let decompressed = zstd::stream::decode_all(&compressed[..])?;
    drop(compressed);
    let raw: RawGeoIpBundle = bitcode::decode(&decompressed)?;
    drop(decompressed);
    let mut table = LegacyTable::new();
    for (key, raw) in raw.entries {
        if raw.start != key {
            anyhow::bail!(
                "{}: entry keyed {key:?} starts at {:?}",
                path.display(),
                raw.start
            );
        }
        table.insert(
            key,
            LegacyEntry {
                end: raw.end,
                country_code: Intern::new(raw.country_code),
                country_name: Intern::new(raw.country_name),
                state: Intern::new(raw.state),
                city: Intern::new(raw.city),
                postal: Intern::new(raw.postal),
                latitude: raw.lat,
                longitude: raw.lon,
            },
        );
    }
    Ok(table)
}

/// The previous lookup: the entry with the greatest start at or below the
/// address, if its end reaches the address. IPv4-mapped addresses went to the
/// IPv6 table like any other IPv6 address.
pub fn lookup<'a>(v4: &'a LegacyTable, v6: &'a LegacyTable, ip: IpAddr) -> Option<&'a LegacyEntry> {
    let (table, key, address) = match ip {
        IpAddr::V4(address) => (
            v4,
            IpRangeKey::V4(address.into()),
            u128::from(u32::from(address)),
        ),
        IpAddr::V6(address) => (v6, IpRangeKey::V6(address.into()), u128::from(address)),
    };
    let (_, entry) = table.range(..=key).next_back()?;
    let same_family = matches!(
        (ip, &entry.end),
        (IpAddr::V4(_), IpRangeKey::V4(_)) | (IpAddr::V6(_), IpRangeKey::V6(_))
    );
    (same_family && address <= entry.end.value()).then_some(entry)
}

/// The response the previous lookup built.
pub fn info(entry: &LegacyEntry, ip: IpAddr) -> IpInfo {
    IpInfo {
        ip: ip.to_string(),
        country_code: entry.country_code.to_string(),
        country_name: entry.country_name.to_string(),
        state: entry.state.to_string(),
        city: entry.city.to_string(),
        postal: entry.postal.to_string(),
        latitude: entry.latitude,
        longitude: entry.longitude,
    }
}

/// Entries per B-tree node in the standard library's map.
const BTREE_NODE_CAPACITY: usize = 11;

/// Bytes the previous table retained, estimated as the earlier layout report
/// did: bulk-built B-tree nodes of eleven entries with their headers, one in
/// twelve also carrying child pointers, plus every distinct interned string.
pub fn retained_bytes(table: &LegacyTable) -> usize {
    let alignment = align_of::<IpRangeKey>().max(align_of::<LegacyEntry>());
    let unpadded = 2 * size_of::<usize>()
        + BTREE_NODE_CAPACITY * (size_of::<IpRangeKey>() + size_of::<LegacyEntry>());
    let leaf = unpadded.div_ceil(alignment) * alignment;
    let nodes = table.len().div_ceil(BTREE_NODE_CAPACITY);
    let internal_nodes = nodes / (BTREE_NODE_CAPACITY + 1);
    let tree = nodes * leaf + internal_nodes * (BTREE_NODE_CAPACITY + 1) * size_of::<usize>();
    let mut distinct = HashSet::<&str>::new();
    for entry in table.values() {
        for text in [
            &entry.country_code,
            &entry.country_name,
            &entry.state,
            &entry.city,
            &entry.postal,
        ] {
            distinct.insert(text.as_str());
        }
    }
    tree + distinct
        .iter()
        .map(|text| text.len() + size_of::<String>())
        .sum::<usize>()
}
