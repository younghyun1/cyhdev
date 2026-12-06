use std::{error::Error, fs, path::Path};

use super::{COMPRESSION_LEVEL, candidates, compress_directory, compress_file, with_suffix};

type TestResult = Result<(), Box<dyn Error>>;

const TODAY: &str = "2026-12-06";

fn log_lines() -> Vec<u8> {
    (0..2_000)
        .flat_map(|line| {
            format!("{{\"line\":{line},\"message\":\"request_completed\"}}\n").into_bytes()
        })
        .collect()
}

fn names(directory: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(directory)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

#[test]
fn a_compressed_log_decodes_to_the_source_and_replaces_it() -> TestResult {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("backend.2026-12-05");
    let content = log_lines();
    fs::write(&source, &content)?;

    let archive = compress_file(&source)?;

    assert_eq!(archive, with_suffix(&source, ".zst"));
    assert_eq!(names(directory.path())?, ["backend.2026-12-05.zst"]);
    let decoded = zstd::stream::decode_all(fs::File::open(&archive)?)?;
    assert_eq!(decoded, content);
    assert!(fs::metadata(&archive)?.len() < content.len() as u64);
    Ok(())
}

#[test]
fn a_failed_archive_write_keeps_the_source() -> TestResult {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("backend.2026-12-05");
    fs::write(&source, log_lines())?;
    // A directory in the partial archive's place makes creating the file fail.
    fs::create_dir(with_suffix(&source, ".zst.tmp"))?;

    assert!(compress_file(&source).is_err());

    assert_eq!(fs::read(&source)?, log_lines());
    assert!(!with_suffix(&source, ".zst").exists());
    Ok(())
}

/// The final zstd frame is still in the write buffer when encoding returns, so a disk
/// that fills up then fails only the last flush. That failure has to reach the caller
/// before the archive is renamed and the source removed.
#[cfg(target_os = "linux")]
#[test]
fn a_failed_final_flush_keeps_the_source() -> TestResult {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("backend.2026-12-05");
    let content = log_lines();
    fs::write(&source, &content)?;
    // The whole archive must fit the 8 KiB write buffer, so nothing reaches the
    // device before the flush.
    assert!(zstd::stream::encode_all(content.as_slice(), COMPRESSION_LEVEL)?.len() < 8 * 1024);
    // Every write to /dev/full fails with ENOSPC, while opening it succeeds.
    std::os::unix::fs::symlink("/dev/full", with_suffix(&source, ".zst.tmp"))?;

    let error = match compress_file(&source) {
        Ok(archive) => return Err(format!("archived to {}", archive.display()).into()),
        Err(error) => error,
    };

    // ENOSPC comes from the flush; syncing /dev/full would fail with EINVAL instead.
    assert_eq!(error.kind(), std::io::ErrorKind::StorageFull);
    assert_eq!(fs::read(&source)?, content);
    assert!(!with_suffix(&source, ".zst").exists());
    Ok(())
}

#[test]
fn a_missing_source_leaves_no_partial_archive() -> TestResult {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("backend.2026-12-05");

    assert!(compress_file(&source).is_err());

    assert!(names(directory.path())?.is_empty());
    Ok(())
}

#[test]
fn only_finished_uncompressed_logs_are_candidates() -> TestResult {
    let directory = tempfile::tempdir()?;
    let nested = directory.path().join("backend-0.1.0");
    fs::create_dir(&nested)?;
    for name in [
        "backend.2026-12-04",
        "backend.2026-12-05.zst",
        "backend.2026-12-03.gz",
        // Left behind by a pass that was interrupted.
        "backend.2026-12-02.zst.tmp",
        "backend.2026-12-06",
    ] {
        fs::write(nested.join(name), b"line\n")?;
    }

    assert_eq!(
        candidates(directory.path(), TODAY),
        [nested.join("backend.2026-12-04")]
    );

    compress_directory(directory.path(), TODAY);
    assert_eq!(
        names(&nested)?,
        [
            "backend.2026-12-02.zst.tmp",
            "backend.2026-12-03.gz",
            "backend.2026-12-04.zst",
            "backend.2026-12-05.zst",
            "backend.2026-12-06",
        ]
    );
    Ok(())
}
