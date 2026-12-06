//! One-off conversion of the Geo-IP bundles from the previous format.
//!
//! Usage, from the backend directory:
//! `convert_geo_ip_bundles [<old-ipv4> <old-ipv6> <new-ipv4> <new-ipv6>]`, by
//! default `new_bundle_ipv4.db new_bundle_ipv6.db geo_ipv4.db geo_ipv6.db`.
//!
//! The previous bundles are only read, exactly as the previous loader read
//! them. The packed bundles are written at zstd level 22, loaded back through
//! the backend's reader and compared with the previous tables at every range
//! boundary (see `check.rs`) and on 100,000 sampled full responses per family.
//! Any difference fails the run. Counts, sizes, load times, memory and lookup
//! times of both formats are printed.

mod check;
mod legacy;
mod report;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

use rust_be_template::{
    features::geo::repository::{
        geo_ip_bundle::{
            address::RangeAddress,
            builder::{EncodedTable, LocationText, TableBuilder},
            coordinates::Microdegrees,
            reader::read_bundle,
            writer::{BUNDLE_ZSTD_LEVEL, encode_bundle, write_bundle_file},
        },
        geo_ip_database::{GeoIpDatabases, IPV4_BUNDLE, IPV6_BUNDLE},
    },
    util::process_memory::resident_set_bytes,
};

use legacy::LegacyTable;

const USAGE: &str = "Usage: convert_geo_ip_bundles [<old-ipv4> <old-ipv6> <new-ipv4> <new-ipv6>]";

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("The packed tables do not answer exactly as the previous ones; see above.");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("Geo-IP bundle conversion failed: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn timed<T>(work: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<(T, Duration)> {
    let started = Instant::now();
    let value = work()?;
    Ok((value, started.elapsed()))
}

fn run() -> anyhow::Result<bool> {
    let arguments: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [old_v4_path, old_v6_path, new_v4_path, new_v6_path] = match arguments.as_slice() {
        [] => [
            PathBuf::from("new_bundle_ipv4.db"),
            PathBuf::from("new_bundle_ipv6.db"),
            PathBuf::from(IPV4_BUNDLE),
            PathBuf::from(IPV6_BUNDLE),
        ],
        [a, b, c, d] => [a.clone(), b.clone(), c.clone(), d.clone()],
        _ => anyhow::bail!("{USAGE}"),
    };
    for output in [&new_v4_path, &new_v6_path] {
        for input in [&old_v4_path, &old_v6_path] {
            if same_file(input, output) {
                anyhow::bail!("{} would overwrite an input bundle", output.display());
            }
        }
    }

    // The previous tables load first, so the resident-memory growth is theirs alone.
    let resident = resident_set_bytes();
    let (old_v4, old_v4_load) = timed(|| legacy::load(&old_v4_path))?;
    let after_v4 = resident_set_bytes();
    let (old_v6, old_v6_load) = timed(|| legacy::load(&old_v6_path))?;
    let after_v6 = resident_set_bytes();
    let growth = |before: Option<u64>, after: Option<u64>| Some(after?.saturating_sub(before?));

    let (v4_encoded, v4_encode) = timed(|| write::<u32>(&old_v4, &new_v4_path))?;
    let (v6_encoded, v6_encode) = timed(|| write::<u128>(&old_v6, &new_v6_path))?;
    let (new_v4, new_v4_load) = timed(|| Ok(read_bundle::<u32>(&new_v4_path)?))?;
    let (new_v6, new_v6_load) = timed(|| Ok(read_bundle::<u128>(&new_v6_path)?))?;

    report::print_family(&report::Family {
        name: "ipv4",
        old_path: &old_v4_path,
        new_path: &new_v4_path,
        old: &old_v4,
        old_load: old_v4_load,
        old_resident: growth(resident, after_v4),
        encoded: &v4_encoded,
        encode: v4_encode,
        new: &new_v4,
        new_load: new_v4_load,
    });
    report::print_family(&report::Family {
        name: "ipv6",
        old_path: &old_v6_path,
        new_path: &new_v6_path,
        old: &old_v6,
        old_load: old_v6_load,
        old_resident: growth(after_v4, after_v6),
        encoded: &v6_encoded,
        encode: v6_encode,
        new: &new_v6,
        new_load: new_v6_load,
    });

    let databases = GeoIpDatabases::new(new_v4, new_v6);
    let sampled_mismatches = report::lookups(&old_v4, &old_v6, &databases);
    let started = Instant::now();
    let summary = check::compare(&old_v4, &old_v6, &databases);
    println!(
        "boundary check: {} addresses, {} mismatches, {:?}",
        summary.addresses,
        summary.mismatches,
        started.elapsed()
    );
    Ok(summary.mismatches == 0 && sampled_mismatches == 0)
}

fn same_file(first: &Path, second: &Path) -> bool {
    match (first.canonicalize(), second.canonicalize()) {
        (Ok(first), Ok(second)) => first == second,
        _ => first == second,
    }
}

/// Builds the packed table from a previous one and writes it.
fn write<A: RangeAddress>(old: &LegacyTable, path: &Path) -> anyhow::Result<EncodedTable> {
    let mut builder = TableBuilder::<A>::new();
    for (start, entry) in old {
        let (Some(first), Some(last)) =
            (A::from_u128(start.value()), A::from_u128(entry.end.value()))
        else {
            anyhow::bail!("range {start:?} is not an IPv{} range", A::FAMILY);
        };
        let exact = |degrees: f64| {
            Microdegrees::from_degrees_exact(degrees).ok_or_else(|| {
                anyhow::anyhow!(
                    "coordinate {degrees} at {start:?} is not a whole number of microdegrees"
                )
            })
        };
        let text = LocationText {
            country_code: &entry.country_code,
            country_name: &entry.country_name,
            state: &entry.state,
            city: &entry.city,
            postal: &entry.postal,
            latitude: exact(entry.latitude)?,
            longitude: exact(entry.longitude)?,
        };
        builder.push(first, last, &text)?;
    }
    let encoded = builder.finish()?;
    let bundle = encode_bundle(&encoded, BUNDLE_ZSTD_LEVEL)?;
    write_bundle_file(path, &bundle)?;
    Ok(encoded)
}
