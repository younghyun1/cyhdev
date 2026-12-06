//! Measurement of the packed Geo-IP tables built from the deployment bundles.
//!
//! Nothing here runs in the normal test pass. The report loads the bundles when
//! they are present and prints their file sizes, the bytes each table retains,
//! the process's resident memory before and after loading, the load time, and
//! the time of 100,000 sampled lookups per family. The comparison with the
//! previous format is printed by the `convert_geo_ip_bundles` binary, which still
//! reads it.

use std::{
    hint::black_box,
    net::IpAddr,
    path::Path,
    time::{Duration, Instant},
};

use super::{GeoIpDatabases, IPV4_BUNDLE, IPV6_BUNDLE};
use crate::{
    features::geo::repository::geo_ip_bundle::{
        address::RangeAddress, table::RangeTable, test_support::TestResult,
    },
    util::process_memory::resident_set_bytes,
};

const SAMPLED_LOOKUPS: usize = 100_000;

fn mebibytes(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// Piece starts and the addresses beside them, where a lookup could go wrong.
fn sample<A: RangeAddress>(table: &RangeTable<A>) -> Vec<IpAddr> {
    let starts = table.piece_starts();
    let step = (starts.len() / (SAMPLED_LOOKUPS / 3)).max(1);
    let mut addresses = Vec::with_capacity(SAMPLED_LOOKUPS);
    for start in starts.iter().step_by(step) {
        addresses.push(start.ip());
        addresses.extend(start.predecessor().map(RangeAddress::ip));
        addresses.extend(start.successor().map(RangeAddress::ip));
    }
    addresses.truncate(SAMPLED_LOOKUPS);
    addresses
}

fn time_lookups(databases: &GeoIpDatabases, addresses: &[IpAddr]) -> (Duration, usize) {
    let started = Instant::now();
    let hits = addresses
        .iter()
        .filter(|address| black_box(databases.lookup(**address)).is_some())
        .count();
    (started.elapsed(), hits)
}

/// Run from the package directory with
/// `cargo test --locked -p rust-be-template --lib geo_bundle_report -- --ignored --nocapture`.
#[test]
#[ignore = "measurement; needs the deployment Geo-IP bundles"]
fn geo_bundle_report() -> TestResult {
    let (v4_path, v6_path) = (Path::new(IPV4_BUNDLE), Path::new(IPV6_BUNDLE));
    if !v4_path.exists() || !v6_path.exists() {
        println!("{IPV4_BUNDLE} or {IPV6_BUNDLE} is absent; nothing measured");
        return Ok(());
    }
    let resident_before = resident_set_bytes();
    let started = Instant::now();
    let databases = GeoIpDatabases::load(v4_path, v6_path)?;
    let load = started.elapsed();
    let resident_after = resident_set_bytes();
    for (family, path, table_bytes, pieces, locations, strings) in [
        (
            "ipv4",
            v4_path,
            databases.ipv4().retained_bytes(),
            databases.ipv4().piece_starts().len(),
            databases.ipv4().locations().len(),
            databases.ipv4().strings().len(),
        ),
        (
            "ipv6",
            v6_path,
            databases.ipv6().retained_bytes(),
            databases.ipv6().piece_starts().len(),
            databases.ipv6().locations().len(),
            databases.ipv6().strings().len(),
        ),
    ] {
        println!(
            "{family}: bundle {:.2} MiB; {pieces} pieces, {locations} locations, {strings} strings; retained {:.1} MiB",
            mebibytes(std::fs::metadata(path)?.len()),
            mebibytes(table_bytes as u64),
        );
    }
    let resident = match (resident_before, resident_after) {
        (Some(before), Some(after)) => format!(
            "{:.1} MiB before, {:.1} MiB after, {:.1} MiB added",
            mebibytes(before),
            mebibytes(after),
            mebibytes(after.saturating_sub(before))
        ),
        _ => "unavailable".to_owned(),
    };
    println!(
        "both: retained {:.1} MiB; resident {resident}; load {load:?} (both files in parallel)",
        mebibytes(databases.retained_bytes() as u64)
    );
    for (family, addresses) in [
        ("ipv4", sample(databases.ipv4())),
        ("ipv6", sample(databases.ipv6())),
    ] {
        let (elapsed, hits) = time_lookups(&databases, &addresses);
        println!(
            "{family}: {} lookups ({hits} hits) in {elapsed:?}",
            addresses.len()
        );
    }
    Ok(())
}
