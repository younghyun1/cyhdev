//! Builds a Geo-IP bundle from an IP2Location LITE CSV file.
//!
//! Usage: `process_ip2location_dbs -ipv [4|6] <csv> <output-bundle>`. The CSV may
//! be the DB9 or the DB11 edition; DB11's time zone column is ignored. The
//! output is the packed bundle format the backend loads, written at zstd level
//! 22; see `docs/architecture/be/geo-ip.md`.

use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
    process::ExitCode,
    time::Instant,
};

use rust_be_template::features::geo::repository::geo_ip_bundle::{
    address::RangeAddress,
    builder::TableBuilder,
    source_csv::{CsvLayout, parse_row},
    writer::{BUNDLE_ZSTD_LEVEL, encode_bundle, write_bundle_file},
};

const USAGE: &str = "Usage: process_ip2location_dbs -ipv [4|6] <csv> <output-bundle>";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().collect();
    let result = match arguments.as_slice() {
        [_, flag, family, input, output] if flag == "-ipv" && family == "4" => {
            convert::<u32>(Path::new(input), Path::new(output))
        }
        [_, flag, family, input, output] if flag == "-ipv" && family == "6" => {
            convert::<u128>(Path::new(input), Path::new(output))
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Failed to process IP2Location database: {error}");
            ExitCode::FAILURE
        }
    }
}

fn convert<A: RangeAddress>(input: &Path, output: &Path) -> anyhow::Result<()> {
    let started = Instant::now();
    let reader = BufReader::new(File::open(input)?);
    let mut builder = TableBuilder::<A>::new();
    let mut layout: Option<CsvLayout> = None;
    let mut rows: usize = 0;
    for (index, line) in reader.lines().enumerate() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = format!("{}:{}", input.display(), index + 1);
        let (row_layout, row) = match parse_row(line) {
            Ok(parsed) => parsed,
            Err(error) => anyhow::bail!("{at}: {error}"),
        };
        match layout {
            None => layout = Some(row_layout),
            Some(expected) if expected != row_layout => {
                anyhow::bail!("{at}: a {row_layout:?} row in a {expected:?} file")
            }
            Some(_) => {}
        }
        let (Some(first), Some(last)) = (A::from_u128(row.first), A::from_u128(row.last)) else {
            anyhow::bail!("{at}: the range does not fit an IPv{} address", A::FAMILY);
        };
        if let Err(error) = builder.push(first, last, &row.location()) {
            anyhow::bail!("{at}: {error}");
        }
        rows += 1;
    }
    let parsed = started.elapsed();
    let table = builder.finish()?;
    let header = *table.header();
    let started = Instant::now();
    let bundle = encode_bundle(&table, BUNDLE_ZSTD_LEVEL)?;
    let compressed = started.elapsed();
    write_bundle_file(output, &bundle)?;
    let edition = match layout {
        Some(CsvLayout::Db9) => "DB9",
        Some(CsvLayout::Db11) => "DB11",
        None => "no",
    };
    println!(
        "{rows} {edition} rows read in {parsed:?}; {} left to the IPv4 table",
        table.routed_ranges()
    );
    println!(
        "{} pieces, {} locations, {} strings; payload {} bytes, bundle {} bytes at level {BUNDLE_ZSTD_LEVEL} in {compressed:?}",
        header.range_count,
        header.location_count,
        header.string_count,
        table.payload_len(),
        bundle.len()
    );
    Ok(())
}
