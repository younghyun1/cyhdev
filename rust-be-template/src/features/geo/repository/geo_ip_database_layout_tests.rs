//! Measurement of the Geo-IP table layout against a packed prototype.
//!
//! Nothing here runs in the normal test pass. The report loads the deployment bundles
//! when they are present, prints the size and load time of the current tables, builds
//! sorted parallel vectors with a deduplicated location table from the same data,
//! checks that both answer sampled lookups identically, and prints the same figures
//! for the prototype. It informs a decision about the on-disk format; it changes none.

use std::{
    collections::{BTreeMap, HashSet},
    error::Error,
    fs::File,
    mem::{align_of, size_of},
    path::Path,
    time::{Duration, Instant},
};

use memmap2::MmapOptions;

use super::{GeoIpDatabases, IpEntry, IpRangeKey, RawGeoIpBundle, RawIpEntry, load_database};

#[path = "geo_ip_packed_prototype.rs"]
mod prototype;
use prototype::{Bound, Location, PackedTable};

type TestResult = Result<(), Box<dyn Error>>;

/// Entries per B-tree node in the standard library's map.
const BTREE_NODE_CAPACITY: usize = 11;
const SAMPLED_LOOKUPS: usize = 100_000;
/// Compression level for the prototype's in-memory copy; the deployed bundles use 22,
/// which only changes encoding time and size, not what decoding has to do.
const PROTOTYPE_ZSTD_LEVEL: i32 = 3;

/// Bytes of a bulk-built `BTreeMap<IpRangeKey, IpEntry>`: full nodes of eleven entries
/// with their header, one in twelve of them carrying twelve child pointers as well.
fn current_tree_bytes(entries: usize) -> usize {
    let alignment = align_of::<IpRangeKey>().max(align_of::<IpEntry>());
    let unpadded = 2 * size_of::<usize>()
        + BTREE_NODE_CAPACITY * (size_of::<IpRangeKey>() + size_of::<IpEntry>());
    let leaf = unpadded.div_ceil(alignment) * alignment;
    let nodes = entries.div_ceil(BTREE_NODE_CAPACITY);
    let internal_nodes = nodes / (BTREE_NODE_CAPACITY + 1);
    nodes * leaf + internal_nodes * (BTREE_NODE_CAPACITY + 1) * size_of::<usize>()
}

/// Bytes of the distinct strings the current loader interns, with their `String` headers.
fn interned_bytes(raw: &BTreeMap<IpRangeKey, RawIpEntry>) -> (usize, usize) {
    let mut distinct = HashSet::<&str>::new();
    for entry in raw.values() {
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
    let bytes = distinct
        .iter()
        .map(|text| text.len() + size_of::<String>())
        .sum();
    (distinct.len(), bytes)
}

fn decode_raw(path: &Path) -> Result<BTreeMap<IpRangeKey, RawIpEntry>, Box<dyn Error>> {
    let file = File::open(path)?;
    // Read-only map of an immutable deployment artifact, as the loader does.
    let mapped = unsafe { MmapOptions::new().map(&file)? };
    let decompressed = zstd::stream::decode_all(&mapped[..])?;
    let raw: RawGeoIpBundle = bitcode::decode(&decompressed)?;
    Ok(raw.entries)
}

/// Addresses at and around range bounds, which is where the two layouts could differ.
fn sample_addresses<B: Bound>(table: &PackedTable<B>) -> Vec<B> {
    let step = (table.starts.len() / (SAMPLED_LOOKUPS / 6)).max(1);
    let mut addresses = Vec::with_capacity(SAMPLED_LOOKUPS);
    for index in (0..table.starts.len()).step_by(step) {
        for bound in [table.starts[index], table.ends[index]] {
            addresses.push(bound);
            addresses.extend(bound.neighbours().into_iter().flatten());
        }
    }
    addresses.truncate(SAMPLED_LOOKUPS);
    addresses
}

fn megabytes(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn percent_saved(before: f64, after: f64) -> f64 {
    if before <= 0.0 {
        0.0
    } else {
        100.0 * (1.0 - after / before)
    }
}

fn report<B: Bound>(family: &str, path: &Path) -> TestResult {
    if !path.exists() {
        println!("{family}: {} is absent; nothing measured", path.display());
        return Ok(());
    }
    let compressed_bytes = usize::try_from(std::fs::metadata(path)?.len())?;

    let started = Instant::now();
    let current = load_database(path)?;
    let current_load = started.elapsed();
    let entries = current.len();

    let started = Instant::now();
    let raw = decode_raw(path)?;
    let raw_decode = started.elapsed();
    let (distinct_strings, string_bytes) = interned_bytes(&raw);

    let started = Instant::now();
    let packed = PackedTable::<B>::from_raw(&raw)?;
    let pack = started.elapsed();
    drop(raw);

    // What a packed bundle would do at startup: decompress, then decode vectors.
    let encoded = bitcode::encode(&packed);
    let recompressed = zstd::stream::encode_all(&encoded[..], PROTOTYPE_ZSTD_LEVEL)?;
    let (encoded_bytes, recompressed_bytes) = (encoded.len(), recompressed.len());
    drop(encoded);
    let started = Instant::now();
    let decompressed = zstd::stream::decode_all(&recompressed[..])?;
    let reloaded: PackedTable<B> = bitcode::decode(&decompressed)?;
    let packed_load = started.elapsed();
    drop(decompressed);
    assert_eq!(reloaded.starts.len(), entries);

    let databases = match family {
        "ipv4" => GeoIpDatabases {
            v4: current,
            v6: BTreeMap::new(),
        },
        _ => GeoIpDatabases {
            v4: BTreeMap::new(),
            v6: current,
        },
    };
    let addresses = sample_addresses(&packed);
    let (mut hits, mut mismatches) = (0_usize, 0_usize);
    let (mut current_lookup, mut packed_lookup) = (Duration::ZERO, Duration::ZERO);
    for address in &addresses {
        let started = Instant::now();
        let expected = databases.lookup(address.address());
        current_lookup += started.elapsed();
        let started = Instant::now();
        let found = reloaded.lookup(*address);
        packed_lookup += started.elapsed();
        hits += usize::from(expected.is_some());
        let same = match (&expected, found) {
            (None, None) => true,
            (Some(expected), Some(found)) => {
                expected.country_code == found.country_code
                    && expected.country_name == found.country_name
                    && expected.state == found.state
                    && expected.city == found.city
                    && expected.postal == found.postal
                    && expected.latitude.to_bits() == found.latitude.to_bits()
                    && expected.longitude.to_bits() == found.longitude.to_bits()
            }
            (None, Some(_)) | (Some(_), None) => false,
        };
        mismatches += usize::from(!same);
    }

    let current_bytes = current_tree_bytes(entries) + string_bytes;
    let packed_bytes = reloaded.retained_bytes();
    println!(
        "{family}: {entries} ranges, bundle {:.1} MiB",
        megabytes(compressed_bytes)
    );
    println!(
        "  current: key {} B, value {} B, tree {:.1} MiB + {distinct_strings} interned strings {:.1} MiB = {:.1} MiB; load {current_load:?}",
        size_of::<IpRangeKey>(),
        size_of::<IpEntry>(),
        megabytes(current_tree_bytes(entries)),
        megabytes(string_bytes),
        megabytes(current_bytes),
    );
    println!(
        "  packed:  bounds {} B, {} locations of {} B, retained {:.1} MiB; bitcode {:.1} MiB, zstd-{PROTOTYPE_ZSTD_LEVEL} {:.1} MiB; load {packed_load:?} (raw decode {raw_decode:?}, pack {pack:?})",
        size_of::<B>(),
        reloaded.locations.len(),
        size_of::<Location>(),
        megabytes(packed_bytes),
        megabytes(encoded_bytes),
        megabytes(recompressed_bytes),
    );
    println!(
        "  retained bytes saved {:.1} %, load time saved {:.1} %; {} lookups ({hits} hits, {mismatches} mismatches): current {current_lookup:?}, packed {packed_lookup:?}",
        percent_saved(current_bytes as f64, packed_bytes as f64),
        percent_saved(current_load.as_secs_f64(), packed_load.as_secs_f64()),
        addresses.len(),
    );
    assert_eq!(mismatches, 0, "layouts disagree on {family} lookups");
    Ok(())
}

/// Run from the package directory with
/// `cargo test --locked -p rust-be-template --lib geo_bundle_layout_report -- --ignored --nocapture`.
#[test]
#[ignore = "measurement; needs the deployment Geo-IP bundles and several gigabytes of memory"]
fn geo_bundle_layout_report() -> TestResult {
    report::<u32>("ipv4", Path::new("./new_bundle_ipv4.db"))?;
    report::<u128>("ipv6", Path::new("./new_bundle_ipv6.db"))
}
