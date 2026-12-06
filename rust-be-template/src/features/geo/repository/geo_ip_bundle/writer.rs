//! Compresses a built table into a bundle file.

use std::{fs::File, io::Write, path::Path};

use zstd::zstd_safe::CParameter;

use super::{builder::EncodedTable, error::BundleError};

/// zstd's highest level. Bundles are written once per data refresh and read
/// at every start, so the slow encode buys the smallest deployment artifact.
pub const BUNDLE_ZSTD_LEVEL: i32 = 22;

/// The bundle bytes: header, then the payload as one zstd frame that records
/// its content size and a checksum.
///
/// A one-shot compression knows the input size, so zstd shrinks the window to
/// the content and marks the frame single-segment; a reader then needs no
/// window beyond the output buffer it allocates for the declared size.
pub fn encode_bundle(table: &EncodedTable, level: i32) -> Result<Vec<u8>, BundleError> {
    let mut compressor = zstd::bulk::Compressor::new(level).map_err(BundleError::Compress)?;
    for parameter in [
        CParameter::ContentSizeFlag(true),
        CParameter::ChecksumFlag(true),
    ] {
        compressor
            .set_parameter(parameter)
            .map_err(BundleError::Compress)?;
    }
    let frame = compressor
        .compress(&table.payload)
        .map_err(BundleError::Compress)?;
    match zstd::zstd_safe::get_frame_content_size(&frame) {
        Ok(Some(size)) if size == table.payload.len() as u64 => {}
        Ok(_) | Err(_) => return Err(BundleError::ContentSizeMissing),
    }
    let mut header = table.header;
    header.payload_length = frame.len() as u64;
    let mut bytes = header.encode();
    bytes.extend_from_slice(&frame);
    Ok(bytes)
}

/// Writes `bytes` to `path` through a temporary file in the same directory,
/// so a failed or interrupted write never leaves a partial bundle under the
/// name the backend loads.
pub fn write_bundle_file(path: &Path, bytes: &[u8]) -> Result<(), BundleError> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".partial");
    let temporary = Path::new(&temporary);
    let result = File::create(temporary)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(temporary, path));
    if result.is_err() {
        match std::fs::remove_file(temporary) {
            Ok(()) | Err(_) => {}
        }
    }
    result.map_err(BundleError::Io)
}
