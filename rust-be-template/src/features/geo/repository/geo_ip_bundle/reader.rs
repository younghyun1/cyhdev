//! Reads and validates a Geo-IP bundle.

use std::path::Path;

use zstd::zstd_safe::{FrameHeaderStatus, FrameType};

use super::{
    address::RangeAddress,
    error::{BundleError, BundleFileError},
    format::{HEADER_BYTES, Header, MAX_PAYLOAD_BYTES, max_file_bytes},
    payload,
    table::RangeTable,
};

/// Reads the bundle at `path`; any failure names the file.
pub fn read_bundle<A: RangeAddress>(path: &Path) -> Result<RangeTable<A>, BundleFileError> {
    read(path).map_err(|reason| BundleFileError {
        path: path.to_path_buf(),
        reason,
    })
}

fn read<A: RangeAddress>(path: &Path) -> Result<RangeTable<A>, BundleError> {
    check_file_length(std::fs::metadata(path)?.len())?;
    let bytes = std::fs::read(path)?;
    decode_bundle(&bytes)
}

/// Refuses a file larger than any valid bundle before it is read.
pub fn check_file_length(bytes: u64) -> Result<(), BundleError> {
    let limit = max_file_bytes();
    match bytes > limit {
        true => Err(BundleError::FileTooLarge { bytes, limit }),
        false => Ok(()),
    }
}

/// Decodes a whole bundle held in memory.
pub fn decode_bundle<A: RangeAddress>(bytes: &[u8]) -> Result<RangeTable<A>, BundleError> {
    check_file_length(bytes.len() as u64)?;
    let header = Header::decode(bytes)?;
    if header.family != A::FAMILY {
        return Err(BundleError::WrongFamily {
            found: header.family,
            expected: A::FAMILY,
        });
    }
    let frame = bytes.get(HEADER_BYTES..).unwrap_or_default();
    if frame.len() as u64 != header.payload_length {
        return Err(BundleError::PayloadLength {
            declared: header.payload_length,
            actual: frame.len() as u64,
        });
    }
    let expected = header.payload_bytes(A::WIDTH);
    check_frame(frame, expected)?;
    let capacity = usize::try_from(expected).map_err(|_| BundleError::ContentSizeOverLimit {
        declared: expected,
        limit: MAX_PAYLOAD_BYTES,
    })?;
    let mut decompressed = Vec::with_capacity(capacity);
    let written = zstd::bulk::Decompressor::new()
        .and_then(|mut decompressor| decompressor.decompress_to_buffer(frame, &mut decompressed))
        .map_err(BundleError::Decompress)?;
    if written as u64 != expected {
        return Err(BundleError::ContentSizeMismatch {
            declared: written as u64,
            expected,
        });
    }
    payload::decode(&decompressed, &header)
}

/// Checks everything the frame header declares before anything is allocated:
/// a regular frame that records its content size, no larger than the payload
/// limit, with no window beyond its content, of exactly the size the counts
/// need, and filling the payload with nothing after it.
fn check_frame(frame: &[u8], expected: u64) -> Result<(), BundleError> {
    let header = match zstd::zstd_safe::get_frame_header(frame) {
        Ok(FrameHeaderStatus::Complete(header)) => header,
        Ok(FrameHeaderStatus::Incomplete { .. }) => {
            return Err(BundleError::FrameHeader("the frame header is cut short"));
        }
        Err(code) => {
            return Err(BundleError::FrameHeader(zstd::zstd_safe::get_error_name(
                code,
            )));
        }
    };
    if matches!(header.frameType, FrameType::ZSTD_skippableFrame) {
        return Err(BundleError::SkippableFrame);
    }
    let content = header.frameContentSize;
    if content == zstd::zstd_safe::CONTENTSIZE_UNKNOWN {
        return Err(BundleError::ContentSizeMissing);
    }
    if content > MAX_PAYLOAD_BYTES {
        return Err(BundleError::ContentSizeOverLimit {
            declared: content,
            limit: MAX_PAYLOAD_BYTES,
        });
    }
    if header.windowSize > content {
        return Err(BundleError::WindowBeyondContent {
            window: header.windowSize,
            content,
        });
    }
    if content != expected {
        return Err(BundleError::ContentSizeMismatch {
            declared: content,
            expected,
        });
    }
    match zstd::zstd_safe::find_frame_compressed_size(frame) {
        Ok(size) if size == frame.len() => Ok(()),
        Ok(size) => Err(BundleError::FrameBoundary(format!(
            "the frame ends after {size} of {} bytes",
            frame.len()
        ))),
        Err(code) => Err(BundleError::FrameBoundary(
            zstd::zstd_safe::get_error_name(code).to_owned(),
        )),
    }
}
