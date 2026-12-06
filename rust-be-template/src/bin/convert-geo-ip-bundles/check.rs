//! Exhaustive comparison of the previous tables with the packed ones.
//!
//! Both formats answer a constant location over each piece of address space
//! between consecutive boundaries, so they agree everywhere when they agree on
//! both sides of every boundary of either one. The boundaries are the previous
//! ranges' first and last addresses, the IPv4 ranges seen through the
//! IPv4-mapped IPv6 block (which the previous IPv6 table answered and the IPv4
//! table now answers), and the packed tables' piece starts.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use rust_be_template::features::geo::repository::{
    geo_ip_bundle::{address::RangeAddress, table::LocationView},
    geo_ip_database::GeoIpDatabases,
};

use super::legacy::{self, IpRangeKey, LegacyEntry, LegacyTable};

const REPORTED_MISMATCHES: u64 = 10;

#[derive(Default)]
pub struct Summary {
    pub addresses: u64,
    pub mismatches: u64,
}

pub fn compare(old_v4: &LegacyTable, old_v6: &LegacyTable, new: &GeoIpDatabases) -> Summary {
    let mut summary = Summary::default();
    let mut check = |ip: IpAddr| {
        summary.addresses += 1;
        let previous = legacy::lookup(old_v4, old_v6, ip);
        let packed = new.locate(ip);
        if !same(previous, packed.as_ref()) {
            summary.mismatches += 1;
            if summary.mismatches <= REPORTED_MISMATCHES {
                eprintln!(
                    "{ip}: previous {:?}, packed {packed:?}",
                    previous.map(|entry| (entry.country_code.as_str(), entry.city.as_str()))
                );
            }
        }
    };
    for table in [old_v4, old_v6] {
        for (start, entry) in table {
            for address in around(start, &entry.end).into_iter().flatten() {
                check(address);
            }
        }
    }
    for (start, entry) in old_v4 {
        for address in around(start, &entry.end).into_iter().flatten() {
            if let IpAddr::V4(address) = address {
                check(IpAddr::V6(address.to_ipv6_mapped()));
            }
        }
    }
    for start in new.ipv4().piece_starts() {
        check(start.ip());
        check_before(&mut check, *start);
    }
    for start in new.ipv6().piece_starts() {
        check(start.ip());
        check_before(&mut check, *start);
    }
    summary
}

fn check_before<A: RangeAddress>(check: &mut impl FnMut(IpAddr), start: A) {
    if let Some(before) = start.predecessor() {
        check(before.ip());
    }
}

/// A range's first and last address and the addresses just outside it.
fn around(start: &IpRangeKey, end: &IpRangeKey) -> [Option<IpAddr>; 4] {
    match (start, end) {
        (IpRangeKey::V4(start), IpRangeKey::V4(end)) => [
            Some(*start),
            Some(*end),
            start.checked_sub(1),
            end.checked_add(1),
        ]
        .map(|address| address.map(|address| IpAddr::V4(Ipv4Addr::from(address)))),
        (IpRangeKey::V6(start), IpRangeKey::V6(end)) => [
            Some(*start),
            Some(*end),
            start.checked_sub(1),
            end.checked_add(1),
        ]
        .map(|address| address.map(|address| IpAddr::V6(Ipv6Addr::from(address)))),
        (IpRangeKey::V4(_), IpRangeKey::V6(_)) | (IpRangeKey::V6(_), IpRangeKey::V4(_)) => {
            [None; 4]
        }
    }
}

/// Every field equal, coordinates bit for bit.
pub fn same(previous: Option<&LegacyEntry>, packed: Option<&LocationView<'_>>) -> bool {
    match (previous, packed) {
        (None, None) => true,
        (Some(previous), Some(packed)) => {
            previous.country_code.as_str() == packed.country_code
                && previous.country_name.as_str() == packed.country_name
                && previous.state.as_str() == packed.state
                && previous.city.as_str() == packed.city
                && previous.postal.as_str() == packed.postal
                && previous.latitude.to_bits() == packed.latitude.degrees().to_bits()
                && previous.longitude.to_bits() == packed.longitude.degrees().to_bits()
        }
        (None, Some(_)) | (Some(_), None) => false,
    }
}
