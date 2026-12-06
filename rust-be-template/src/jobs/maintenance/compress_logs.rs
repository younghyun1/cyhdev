//! Daily zstd compression of rotated log files.
//!
//! A file is replaced by its archive only after the archive is complete on disk: it
//! is written under a temporary name, flushed, synced, and renamed, and the original
//! is removed last. A failed write therefore leaves the original in place for the
//! next run instead of a truncated archive and no source.

use std::{
    ffi::OsString,
    fs::File,
    io::{self, BufReader, BufWriter},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use jiff::Timestamp;
use tracing::{error, info};
use zstd::stream::copy_encode;

use crate::{LOGS_DIR, init::state::ServerState};

/// Already compressed files, and archives still being written or left by a crash.
const EXCLUDED_EXTENSIONS: [&str; 3] = ["gz", "zst", "tmp"];
/// Suffix of an archive that is not yet complete.
const PARTIAL_SUFFIX: &str = ".zst.tmp";
const ARCHIVE_SUFFIX: &str = ".zst";
const COMPRESSION_LEVEL: i32 = 11;
const MAX_WALK_DEPTH: usize = 4;

pub async fn compress_old_logs(_state: Arc<ServerState>) {
    let today = Timestamp::now().strftime("%Y-%m-%d").to_string();
    // Directory reads, compression, and syncs all block, so the whole pass runs off
    // the async workers.
    let pass = tokio::task::spawn_blocking(move || compress_directory(Path::new(LOGS_DIR), &today));
    if let Err(join_error) = pass.await {
        error!(error = %join_error, "Log compression task panicked or was cancelled");
    }
}

/// Compresses every candidate under `root`; one failure does not stop the rest.
fn compress_directory(root: &Path, today: &str) {
    for source in candidates(root, today) {
        let started = Instant::now();
        match compress_file(&source) {
            Ok(archive) => info!(
                log_file_path = %source.display(),
                archive_path = %archive.display(),
                duration = ?started.elapsed(),
                "Log file compressed"
            ),
            Err(error) => {
                error!(log_file_path = %source.display(), error = %error, "Failed to compress log file");
            }
        }
    }
}

/// Regular files under `root` that are not compressed, not partial archives, and not
/// today's log, whose name carries `today` (`YYYY-MM-DD`) while it is still written.
fn candidates(root: &Path, today: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in walkdir::WalkDir::new(root).max_depth(MAX_WALK_DEPTH) {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                error!(logs_dir = %root.display(), error = %error, "Error walking logs directory");
                continue;
            }
        };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = match path.file_name().and_then(|name| name.to_str()) {
            Some(file_name) => file_name,
            None => continue,
        };
        let excluded = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| EXCLUDED_EXTENSIONS.contains(&extension));
        if excluded || file_name.contains(today) {
            continue;
        }
        found.push(path.to_path_buf());
    }
    found
}

/// Writes `<source>.zst`, then removes `source`; returns the archive path.
fn compress_file(source: &Path) -> io::Result<PathBuf> {
    let archive = with_suffix(source, ARCHIVE_SUFFIX);
    let partial = with_suffix(source, PARTIAL_SUFFIX);
    let written = match write_archive(source, &partial) {
        Ok(()) => std::fs::rename(&partial, &archive),
        Err(error) => Err(error),
    };
    if let Err(error) = written {
        // Best effort: a partial archive that stays behind is overwritten next run.
        let _ = std::fs::remove_file(&partial);
        return Err(error);
    }
    std::fs::remove_file(source)?;
    Ok(archive)
}

/// Encodes `source` into `partial` and makes the result durable.
fn write_archive(source: &Path, partial: &Path) -> io::Result<()> {
    let mut reader = BufReader::new(File::open(source)?);
    let mut writer = BufWriter::new(File::create(partial)?);
    copy_encode(&mut reader, &mut writer, COMPRESSION_LEVEL)?;
    // The encoder's final frame may still sit in the buffer, and dropping a
    // `BufWriter` discards flush errors, so the flush has to be explicit.
    let output = match writer.into_inner() {
        Ok(output) => output,
        Err(error) => return Err(error.into_error()),
    };
    output.sync_all()
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
#[path = "compress_logs_tests.rs"]
mod tests;
