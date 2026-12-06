//! Resident memory of the current process, for measurement reports.

/// Resident set size in bytes from `/proc/self/status`; `None` where procfs
/// is unavailable, as on macOS, or the field cannot be read.
pub fn resident_set_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let kibibytes = line
        .trim_start_matches("VmRSS:")
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse::<u64>()
        .ok()?;
    kibibytes.checked_mul(1024)
}

#[cfg(test)]
mod tests {
    use super::resident_set_bytes;

    #[test]
    fn reports_a_resident_size_where_procfs_exists() {
        let has_procfs = std::path::Path::new("/proc/self/status").exists();
        assert_eq!(
            resident_set_bytes().is_some_and(|bytes| bytes > 0),
            has_procfs
        );
    }
}
