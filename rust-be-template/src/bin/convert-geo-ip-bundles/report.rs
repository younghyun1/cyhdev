//! Counts, sizes, timings and memory of both formats.

use std::{
    hint::black_box,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::Path,
    time::{Duration, Instant},
};

use rust_be_template::features::geo::{
    domain::geo_ip::IpInfo,
    repository::{
        geo_ip_bundle::{address::RangeAddress, builder::EncodedTable, table::RangeTable},
        geo_ip_database::GeoIpDatabases,
    },
};

use super::legacy::{self, IpRangeKey, LegacyTable};

const SAMPLED_LOOKUPS: usize = 100_000;

pub fn mebibytes(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn file_bytes(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |metadata| metadata.len())
}

/// What one address family measured.
pub struct Family<'a, A> {
    pub name: &'static str,
    pub old_path: &'a Path,
    pub new_path: &'a Path,
    pub old: &'a LegacyTable,
    pub old_load: Duration,
    pub old_resident: Option<u64>,
    pub encoded: &'a EncodedTable,
    pub encode: Duration,
    pub new: &'a RangeTable<A>,
    pub new_load: Duration,
}

pub fn print_family<A: RangeAddress>(family: &Family<'_, A>) {
    let header = family.encoded.header();
    let old_retained = legacy::retained_bytes(family.old) as u64;
    let new_retained = family.new.retained_bytes() as u64;
    println!("{}:", family.name);
    println!(
        "  previous: {} ranges; file {:.2} MiB; retained about {:.1} MiB; resident {}; load {:?}",
        family.old.len(),
        mebibytes(file_bytes(family.old_path)),
        mebibytes(old_retained),
        family
            .old_resident
            .map_or("unavailable".to_owned(), |bytes| format!(
                "+{:.1} MiB",
                mebibytes(bytes)
            )),
        family.old_load
    );
    println!(
        "  packed:   {} pieces ({} source ranges left to the IPv4 table), {} locations, {} strings of {} bytes",
        header.range_count,
        family.encoded.routed_ranges(),
        header.location_count,
        header.string_count,
        header.string_bytes
    );
    println!(
        "            payload {:.2} MiB, file {:.2} MiB written in {:?}; retained {:.1} MiB; load {:?}",
        mebibytes(family.encoded.payload_len() as u64),
        mebibytes(file_bytes(family.new_path)),
        family.encode,
        mebibytes(new_retained),
        family.new_load
    );
}

/// Range bounds and the addresses beside them, from every few previous ranges.
fn sample(table: &LegacyTable) -> Vec<IpAddr> {
    let step = (table.len() / (SAMPLED_LOOKUPS / 6)).max(1);
    let mut addresses = Vec::with_capacity(SAMPLED_LOOKUPS);
    for (start, entry) in table.iter().step_by(step) {
        for bound in [start.value(), entry.end.value()] {
            for address in [bound.checked_sub(1), Some(bound), bound.checked_add(1)]
                .into_iter()
                .flatten()
            {
                addresses.extend(match start {
                    IpRangeKey::V4(_) => u32::try_from(address)
                        .ok()
                        .map(|address| IpAddr::V4(Ipv4Addr::from(address))),
                    IpRangeKey::V6(_) => Some(IpAddr::V6(Ipv6Addr::from(address))),
                });
            }
        }
    }
    addresses.truncate(SAMPLED_LOOKUPS);
    addresses
}

fn same_info(previous: Option<&IpInfo>, packed: Option<&IpInfo>) -> bool {
    match (previous, packed) {
        (None, None) => true,
        (Some(previous), Some(packed)) => {
            previous.ip == packed.ip
                && previous.country_code == packed.country_code
                && previous.country_name == packed.country_name
                && previous.state == packed.state
                && previous.city == packed.city
                && previous.postal == packed.postal
                && previous.latitude.to_bits() == packed.latitude.to_bits()
                && previous.longitude.to_bits() == packed.longitude.to_bits()
        }
        (None, Some(_)) | (Some(_), None) => false,
    }
}

/// Times 100,000 sampled lookups per family with both formats building the
/// full response, and compares the responses; returns the mismatch count.
pub fn lookups(old_v4: &LegacyTable, old_v6: &LegacyTable, new: &GeoIpDatabases) -> u64 {
    let mut mismatches = 0;
    for (name, addresses) in [("ipv4", sample(old_v4)), ("ipv6", sample(old_v6))] {
        let started = Instant::now();
        let previous: Vec<Option<IpInfo>> = addresses
            .iter()
            .map(|ip| {
                black_box(legacy::lookup(old_v4, old_v6, *ip).map(|entry| legacy::info(entry, *ip)))
            })
            .collect();
        let previous_time = started.elapsed();
        let started = Instant::now();
        let packed: Vec<Option<IpInfo>> = addresses
            .iter()
            .map(|ip| black_box(new.lookup(*ip)))
            .collect();
        let packed_time = started.elapsed();
        let differing = previous
            .iter()
            .zip(&packed)
            .filter(|(previous, packed)| !same_info(previous.as_ref(), packed.as_ref()))
            .count() as u64;
        let hits = packed.iter().filter(|info| info.is_some()).count();
        println!(
            "{name}: {} sampled lookups ({hits} hits, {differing} differing responses): previous {previous_time:?}, packed {packed_time:?}",
            addresses.len()
        );
        mismatches += differing;
    }
    mismatches
}
