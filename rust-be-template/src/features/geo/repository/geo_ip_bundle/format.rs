//! Header and limits of the Geo-IP bundle format.
//!
//! A bundle is a fixed 36-byte header followed by one zstd frame holding the
//! payload. Integers are little-endian. The header carries every count the
//! payload layout depends on, so a reader knows the exact decompressed size
//! before it allocates and can refuse a frame that declares anything else.
//!
//! | Offset | Bytes | Field |
//! | --- | --- | --- |
//! | 0 | 8 | magic `CYHGEOIP` |
//! | 8 | 2 | format version |
//! | 10 | 1 | address family, 4 or 6 |
//! | 11 | 1 | reserved, 0 |
//! | 12 | 4 | range count |
//! | 16 | 4 | location count |
//! | 20 | 4 | string count |
//! | 24 | 4 | string table bytes |
//! | 28 | 8 | compressed payload bytes |

use super::error::BundleError;

pub const MAGIC: [u8; 8] = *b"CYHGEOIP";
pub const FORMAT_VERSION: u16 = 1;
pub const HEADER_BYTES: usize = 36;
/// Start of every zstd frame. The previous format was a bare zstd stream, so a
/// file starting with it is an unconverted bundle rather than random data.
pub const ZSTD_FRAME_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

// Limits sit above the IP2Location LITE data (at most 2.9 million ranges,
// 115,000 locations and 147,000 strings of up to 71 bytes per table) and below
// what would let a corrupt header allocate gigabytes.
pub const MAX_RANGES: u32 = 1 << 23;
pub const MAX_LOCATIONS: u32 = 1 << 20;
pub const MAX_STRINGS: u32 = 1 << 21;
pub const MAX_STRING_TABLE_BYTES: u32 = 32 << 20;
/// Longest single string. IP2Location's longest field is 128 characters.
pub const MAX_STRING_BYTES: usize = 1024;
/// Largest decompressed payload. IPv6 counts at their limits need about 225 MiB.
pub const MAX_PAYLOAD_BYTES: u64 = 256 << 20;

/// Location id of a gap: an address range the source data does not cover.
pub const NO_LOCATION: u32 = u32::MAX;
/// Columns of the location table: five string ids, latitude and longitude.
pub const LOCATION_COLUMNS: usize = 7;

/// The fixed part of a bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub family: u8,
    pub range_count: u32,
    pub location_count: u32,
    pub string_count: u32,
    pub string_bytes: u32,
    pub payload_length: u64,
}

impl Header {
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEADER_BYTES);
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        bytes.push(self.family);
        bytes.push(0);
        for count in [
            self.range_count,
            self.location_count,
            self.string_count,
            self.string_bytes,
        ] {
            bytes.extend_from_slice(&count.to_le_bytes());
        }
        bytes.extend_from_slice(&self.payload_length.to_le_bytes());
        bytes
    }

    /// Parses and bounds the header at the start of `bytes`.
    pub fn decode(bytes: &[u8]) -> Result<Self, BundleError> {
        if bytes.starts_with(&ZSTD_FRAME_MAGIC) {
            return Err(BundleError::PreviousFormat);
        }
        let Some((fixed, _)) = bytes.split_first_chunk::<HEADER_BYTES>() else {
            return Err(BundleError::TooShort { bytes: bytes.len() });
        };
        let (magic, rest) = split::<8>(fixed)?;
        if magic != MAGIC {
            return Err(BundleError::BadMagic);
        }
        let (version, rest) = split::<2>(rest)?;
        let version = u16::from_le_bytes(version);
        if version != FORMAT_VERSION {
            return Err(BundleError::UnsupportedVersion {
                found: version,
                supported: FORMAT_VERSION,
            });
        }
        let ([family, reserved], rest) = split::<2>(rest)?;
        if reserved != 0 {
            return Err(BundleError::ReservedByte { value: reserved });
        }
        let (range_count, rest) = split::<4>(rest)?;
        let (location_count, rest) = split::<4>(rest)?;
        let (string_count, rest) = split::<4>(rest)?;
        let (string_bytes, rest) = split::<4>(rest)?;
        let (payload_length, _) = split::<8>(rest)?;
        let header = Self {
            family,
            range_count: u32::from_le_bytes(range_count),
            location_count: u32::from_le_bytes(location_count),
            string_count: u32::from_le_bytes(string_count),
            string_bytes: u32::from_le_bytes(string_bytes),
            payload_length: u64::from_le_bytes(payload_length),
        };
        header.check_counts()?;
        Ok(header)
    }

    /// Rejects counts over the format limits and a bundle without ranges.
    pub fn check_counts(&self) -> Result<(), BundleError> {
        for (field, count, limit) in [
            ("range", self.range_count, MAX_RANGES),
            ("location", self.location_count, MAX_LOCATIONS),
            ("string", self.string_count, MAX_STRINGS),
            ("string byte", self.string_bytes, MAX_STRING_TABLE_BYTES),
        ] {
            if count > limit {
                return Err(BundleError::CountOverLimit {
                    field,
                    count: u64::from(count),
                    limit: u64::from(limit),
                });
            }
        }
        if self.range_count == 0 {
            return Err(BundleError::Empty);
        }
        Ok(())
    }

    /// Exact decompressed payload size for these counts and an address width.
    /// Counts within the limits keep every product far inside `u64`.
    pub fn payload_bytes(&self, address_width: usize) -> u64 {
        let ranges = u64::from(self.range_count);
        let width = address_width as u64;
        ranges * width
            + ranges * 4
            + u64::from(self.location_count) * (LOCATION_COLUMNS as u64) * 4
            + u64::from(self.string_count) * 2
            + u64::from(self.string_bytes)
    }
}

/// Largest file a reader accepts: a header and the worst-case frame for the
/// largest payload.
pub fn max_file_bytes() -> u64 {
    let bound = usize::try_from(MAX_PAYLOAD_BYTES).map_or(usize::MAX, |payload| {
        zstd::zstd_safe::compress_bound(payload)
    });
    (HEADER_BYTES as u64).saturating_add(bound as u64)
}

fn split<const N: usize>(bytes: &[u8]) -> Result<([u8; N], &[u8]), BundleError> {
    match bytes.split_first_chunk::<N>() {
        Some((head, rest)) => Ok((*head, rest)),
        None => Err(BundleError::TooShort { bytes: bytes.len() }),
    }
}
