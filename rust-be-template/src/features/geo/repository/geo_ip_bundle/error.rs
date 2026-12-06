//! Failures of reading, building or writing a Geo-IP bundle.

use std::path::PathBuf;

/// Why a bundle could not be read, built or written.
#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    #[error("file access failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("the file has {bytes} bytes, more than the {limit}-byte limit")]
    FileTooLarge { bytes: u64, limit: u64 },
    #[error("the file has {bytes} bytes, fewer than a bundle header")]
    TooShort { bytes: usize },
    #[error(
        "the file is in the previous bundle format, a bare zstd stream; convert it with the \
         convert_geo_ip_bundles binary or rebuild it with process_ip2location_dbs"
    )]
    PreviousFormat,
    #[error("the file does not start with the Geo-IP bundle magic")]
    BadMagic,
    #[error("format version {found} is not supported; this build reads version {supported}")]
    UnsupportedVersion { found: u16, supported: u16 },
    #[error("the bundle holds address family {found}, expected {expected}")]
    WrongFamily { found: u8, expected: u8 },
    #[error("the reserved header byte is {value}, expected 0")]
    ReservedByte { value: u8 },
    #[error("the {field} count {count} exceeds the limit of {limit}")]
    CountOverLimit {
        field: &'static str,
        count: u64,
        limit: u64,
    },
    #[error("the bundle holds no ranges")]
    Empty,
    #[error(
        "the header declares a {declared}-byte compressed payload but {actual} bytes follow it"
    )]
    PayloadLength { declared: u64, actual: u64 },
    #[error("the payload does not start with a zstd frame header: {0}")]
    FrameHeader(&'static str),
    #[error("the payload starts with a skippable zstd frame")]
    SkippableFrame,
    #[error("the zstd frame does not record its content size")]
    ContentSizeMissing,
    #[error("the zstd frame declares {declared} content bytes, more than the {limit}-byte limit")]
    ContentSizeOverLimit { declared: u64, limit: u64 },
    #[error("the zstd frame asks for a {window}-byte window for {content} content bytes")]
    WindowBeyondContent { window: u64, content: u64 },
    #[error(
        "the zstd frame declares {declared} content bytes but the header counts need {expected}"
    )]
    ContentSizeMismatch { declared: u64, expected: u64 },
    #[error("the payload is not exactly one zstd frame: {0}")]
    FrameBoundary(String),
    #[error("the zstd frame could not be decompressed: {0}")]
    Decompress(std::io::Error),
    #[error("range start {index} does not follow the previous start")]
    StartsNotIncreasing { index: usize },
    #[error("range start {index} lies beyond the largest address")]
    StartOverflow { index: usize },
    #[error("range {index} names location {id}, but the bundle has {count} locations")]
    LocationIdOutOfRange { index: usize, id: u32, count: u32 },
    #[error("location {index} names string {id}, but the bundle has {count} strings")]
    StringIdOutOfRange { index: usize, id: u32, count: u32 },
    #[error("location {index} has a coordinate of {value} millionths of a degree, out of range")]
    CoordinateOutOfRange { index: usize, value: i32 },
    #[error("string {index} has {bytes} bytes, more than the {limit}-byte limit")]
    StringTooLong {
        index: usize,
        bytes: usize,
        limit: usize,
    },
    #[error("the string lengths add up to {actual} bytes, but the string table has {declared}")]
    StringBytesMismatch { declared: u64, actual: u64 },
    #[error("string {index} is not valid UTF-8")]
    InvalidUtf8 { index: usize },
    #[error("range {start:#x}..={end:#x} ends before it starts")]
    InvertedRange { start: u128, end: u128 },
    #[error("range starting at {start:#x} overlaps or precedes the previous range")]
    RangeOrder { start: u128 },
    #[error("compression failed: {0}")]
    Compress(std::io::Error),
    #[error("the bundle loader thread panicked")]
    LoaderPanicked,
}

/// A bundle failure together with the file it concerns, so a startup failure
/// names the file to replace.
#[derive(Debug, thiserror::Error)]
#[error("Geo-IP bundle {path} is unusable: {reason}", path = .path.display())]
pub struct BundleFileError {
    pub path: PathBuf,
    pub reason: BundleError,
}
