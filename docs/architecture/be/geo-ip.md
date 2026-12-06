# Geo-IP lookup

The backend locates addresses without calling an external service. `GET /api/geo-ip-info/{ip_address}`, `GET /api/geolocate/{ip_address}` and `GET /api/geo-ip-info/me`, the visitor board and the live-chat country flags all read two in-memory range tables, one per address family, loaded once at startup from `rust-be-template/geo_ipv4.db` and `rust-be-template/geo_ipv6.db`. The format, reader, builder and writer live in `rust-be-template/src/features/geo/repository/geo_ip_bundle/`; lookup and address-family routing in `geo_ip_database.rs` beside it.

## Data and licence

The tables come from IP2Location LITE DB9 (IP-COUNTRY-REGION-CITY-LATITUDE-LONGITUDE-ZIPCODE), IPv4 and IPv6 editions. The [LITE License Agreement](https://lite.ip2location.com/terms-of-use), version 1.1, consulted on 2026-12-06, says in section 5(b) that the CSV, text and database dump formats may never be redistributed and that the databases may not be distributed as a standalone asset. Section 1(i) takes DB1, DB11, PX1, PX10 and the ASN LITE databases out of that agreement: they are licensed under [Creative Commons Attribution-ShareAlike 4.0](https://creativecommons.org/licenses/by-sa/4.0/).

This repository is public, so the bundles are local deployment inputs. `rust-be-template/.gitignore` ignores them in both formats, the Docker build copies them from the working tree into the image, and they must never be committed. An image that contains them is a private deployment artifact for the same reason.

[DB11](https://lite.ip2location.com/database/db11-ip-country-region-city-latitude-longitude-zipcode-timezone) is DB9 plus a time-zone column and is CC BY-SA 4.0. Bundles built from it could be committed, provided they carry the CC BY-SA 4.0 notice, the attribution "uses the IP2Location LITE database for IP geolocation" with its link (the Geo-IP page and visitor board already show it), and are shared under the same licence. `process_ip2location_dbs` reads DB11 directly and ignores the time zone, so switching needs a download with a LITE account and a rebuild, not a code change. Whether to switch, and how to label committed bundles, is the owner's decision; until then nothing derived from DB9 enters Git.

## Lookup

Each table is a sorted array of range starts (`u32` for IPv4, `u128` for IPv6), a `u32` location id per range, a deduplicated location table and one interned string table. A start begins a piece that runs to the next start, so ends are not stored; `partition_point` finds the piece. A piece whose id is `NO_LOCATION` (`u32::MAX`) is a gap, so an address between two source ranges, before the first or after the last finds nothing, as it always has. The current data covers both address spaces without gaps; the one gap piece is the IPv4-mapped block in the IPv6 table.

A location holds five string ids (country code, country name, region, city, postal code) and latitude and longitude as `i32` millionths of a degree. IP2Location writes six decimals, so microdegrees are exact, and dividing them by 1,000,000 as `f64` gives the same bits parsing the decimal text did, so responses are unchanged to the last bit. IPv6 starts stay 128 bits wide: 187,471 IPv6 range boundaries outside the IPv4-mapped block are not on a /64 boundary, so 64-bit prefixes would not be exact. Location ids need 32 bits because there are 114,886 IPv4 and 71,846 IPv6 locations.

An IPv4-mapped IPv6 address (`::ffff:a.b.c.d`) is answered from the IPv4 table, and the response keeps the address as it was asked. The IPv6 data repeats the whole IPv4 table in `::ffff:0:0/96` (2,913,615 ranges, exactly the IPv4 count, about half of the IPv6 file); the builder drops that block. The conversion check below compared both sides of every boundary of either table through that block and found no difference. The 6to4 (`2002::/16`) and Teredo (`2001::/32`) blocks also embed IPv4 addresses, but this data marks them unknown rather than repeating IPv4 locations, so they stay in the IPv6 table. Client addresses were already canonical before lookup (`extract_client_ip` turns mapped addresses into IPv4), so only explicit lookups of mapped addresses take this path.

The tables are fixed reference data: they are loaded on a blocking thread at startup, never grow, and are replaced only by deploying new files.

## Bundle format, version 1

A bundle is a 36-byte header followed by one zstd frame holding the payload; integers are little-endian.

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 8 | magic `CYHGEOIP` |
| 8 | 2 | format version, 1 |
| 10 | 1 | address family, 4 or 6 |
| 11 | 1 | reserved, 0 |
| 12 | 4 | range count |
| 16 | 4 | location count |
| 20 | 4 | string count |
| 24 | 4 | string table bytes |
| 28 | 8 | compressed payload bytes |

The payload holds, in order: range starts as differences from the previous start, split into byte planes (byte 0 of every difference, then byte 1, and so on); one `u32` location id per range; the location table as seven columns (five `u32` string ids, then latitude and longitude); one `u16` length per string; the string bytes. Strings are sorted by bytes and locations by text and coordinates, so the output does not depend on input order. Columns compress far better than rows, and differences in byte planes leave long runs of zeros: at level 19 the IPv4 starts took 0.80 MB this way against 3.06 MB as plain addresses.

The frame is written at zstd level 22 in one shot, with the content size and a checksum recorded. Because zstd knows the input size, it shrinks the window to the content and marks the frame single-segment. Since the header counts fix the payload size, the reader checks the frame before allocating: it must be one regular frame filling the payload, declare its content size, declare no more than 256 MiB, ask for no window beyond its content, and declare exactly the size the counts need. It then decompresses in one shot into a buffer of that size.

The reader also rejects a file over the largest valid size, a file starting with a zstd frame (the previous format, a bare zstd stream of bitcode), another magic, version, family or a non-zero reserved byte, counts over the limits (8,388,608 ranges, 1,048,576 locations, 2,097,152 strings, 32 MiB of string text, 1,024 bytes per string), no ranges, starts that do not increase or overflow, location or string ids out of range, latitudes beyond 90 or longitudes beyond 180 degrees, string lengths that disagree with the text, and strings that are not UTF-8 on their own. Any failure stops startup with an error naming the file. The range limit is nearly three times the larger current table; the other limits leave more room.

## Tools and refresh

- `cargo run --locked --package rust-be-template --bin process_ip2location_dbs -- -ipv 4 <csv> rust-be-template/geo_ipv4.db`, and `-ipv 6` for IPv6, build a bundle from a DB9 or DB11 CSV. A row with the wrong field count, an unparsable address, a coordinate with more than six decimals, a range out of order or a mix of DB9 and DB11 rows fails with its file and line instead of being skipped or zeroed.
- `convert_geo_ip_bundles`, run from `rust-be-template`, is the one-off migration from the previous files `new_bundle_ipv4.db` and `new_bundle_ipv6.db`. It reads them as the previous loader did, writes the packed bundles, loads them back through the backend reader and compares both formats at every boundary: each previous range's first and last address and the addresses just outside it, every IPv4 boundary seen through the IPv4-mapped block, and every packed piece start with the address before it. Both formats are constant between consecutive boundaries, so agreement there is agreement everywhere. It also compares 100,000 sampled full responses per family. It and its two dependencies, `bitcode` and `internment`, can be removed once no deployment needs the previous files.
- `cargo test --locked -p rust-be-template --lib geo_bundle_report -- --ignored --nocapture`, from `rust-be-template`, measures the bundles in the working directory.

Both tools write through a temporary file and a rename, so an interrupted run never leaves a partial bundle under the loaded name. The new file names differ from the previous ones, so a checkout of either format finds its own files.

## Measurements

Development profile on 2026-12-06, converting the October 2025 bundles (the previous loader's figures from `convert_geo_ip_bundles`, the packed loader's from the ignored report in a fresh process):

| | IPv4 previous | IPv4 packed | IPv6 previous | IPv6 packed |
| --- | --- | --- | --- | --- |
| Ranges or pieces | 2,913,615 | 2,913,615 | 5,593,467 | 2,679,853 |
| File | 24.87 MiB | 5.23 MiB | 42.41 MiB | 3.89 MiB |
| Retained table | about 366.2 MiB | 26.9 MiB | about 699.5 MiB | 54.3 MiB |
| Resident growth on load | 1,142.7 MiB | 91.6 MiB, both tables | 1,735.4 MiB | counted with IPv4 |
| Load | 7.19 s | 0.18 s | 15.06 s | 0.53 s |
| 100,000 sampled lookups with full responses | 106 ms | 87 ms | 105 ms | 83 ms |

The packed loader reads both files in parallel in 0.51 s. Writing both bundles at level 22 took 17 s. The boundary check compared 56,869,716 addresses with no difference, and the sampled responses matched in every field. The previous retained sizes are the earlier layout report's estimate of B-tree nodes and interned strings; resident growth includes what the allocator kept after decoding. Lookup times include building the response, which dominates both.
