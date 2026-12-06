//! Writing the KCNA archive snapshot and copying it to a server.
//!
//! The website serves the archive from a snapshot directory it reads into
//! memory. The snapshot is data, not code: it is built from the collector's
//! PostgreSQL corpus, lives outside Git and outside the backend binary, and is
//! copied to the server on its own, so changing either one never requires
//! rebuilding or reshipping the other.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use crate::{TaskError, TaskResult, run_command};

/// Where the development backend looks for the snapshot, relative to the
/// workspace root. The backend resolves the same path relative to its own
/// working directory.
const LOCAL_SNAPSHOT: &str = "rust-be-template/data/kcna_archive";

/// Final directory name of the local snapshot and of the backend's default
/// `KCNA_ARCHIVE_DIR`, and so of every destination a push normally targets.
const SNAPSHOT_DIRECTORY: &str = "kcna_archive";

/// Follows the destination to push into a directory with another name.
const ANY_DIRECTORY_FLAG: &str = "--any-directory";

const PUSH_USAGE: &str = "usage: cargo xtask kcna-snapshot-push DESTINATION [--any-directory] (an rsync target such as host:dist/data/kcna_archive/)";

/// Which remote directory names a push may write into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RemoteDirectory {
    /// Only a directory named like the snapshot directory.
    Snapshot,
    /// Any directory; the operator vouched for it with `--any-directory`.
    Any,
}

/// Brings the local snapshot up to date with the collector's database.
///
/// Runs the collector in the development profile, whose search and
/// compression dependencies are optimized, so a full rebuild of the corpus
/// takes well under a minute. `DATABASE_URL` must name the corpus database.
pub(super) fn run_snapshot(root: &Path, arguments: &[String]) -> TaskResult<()> {
    let mut command = snapshot_command(root, arguments);
    run_command(&mut command)
}

pub(crate) fn snapshot_command(root: &Path, arguments: &[String]) -> Command {
    let mut command = Command::new("cargo");
    command
        .args(["run", "--locked", "--package", "kcna-archive", "--"])
        .arg("--snapshot-dir")
        .arg(local_snapshot(root))
        .args(["database", "snapshot"])
        .args(arguments)
        .current_dir(root);
    command
}

/// Copies the local snapshot to `DESTINATION`, an rsync target such as
/// `host:dist/data/kcna_archive/`.
///
/// The transfer deletes remote files that are not part of the snapshot, so
/// the destination must be a directory named `kcna_archive` unless
/// `--any-directory` follows it.
///
/// Changed files are staged beside their final names and moved into place
/// together at the end of the transfer, so a server that loads the directory
/// meanwhile sees either the old snapshot or the new one. Index segments are
/// immutable and named by content, so an incremental snapshot transfers only
/// its new segments. A running server keeps serving its loaded copy until it
/// restarts or an administrator reloads the snapshot from the status page.
pub(super) fn run_push(root: &Path, arguments: &[String]) -> TaskResult<()> {
    let (destination, directory) = match arguments {
        [destination] => (destination, RemoteDirectory::Snapshot),
        [destination, flag] if flag == ANY_DIRECTORY_FLAG => (destination, RemoteDirectory::Any),
        _ => return Err(TaskError(PUSH_USAGE.to_owned())),
    };
    validate_destination(destination, directory)?;
    let source = local_snapshot(root);
    if !source.join("snapshot.json").is_file() {
        return Err(TaskError(format!(
            "{} holds no snapshot; run `cargo xtask kcna-snapshot` first",
            source.display()
        )));
    }
    let mut command = push_command(&source, destination);
    run_command(&mut command)
}

pub(crate) fn push_command(source: &Path, destination: &str) -> Command {
    let mut from = source.as_os_str().to_owned();
    // A trailing slash copies the directory's contents, not the directory.
    from.push("/");
    let mut command = Command::new("rsync");
    command
        .args([
            "--archive",
            "--delete-delay",
            "--delay-updates",
            "--human-readable",
            "--info=stats1",
            // Lock files belong to the process that wrote the index.
            "--exclude=.tantivy-*.lock",
        ])
        .arg(from)
        .arg(destination);
    command
}

fn local_snapshot(root: &Path) -> PathBuf {
    root.join(LOCAL_SNAPSHOT)
}

/// Accepts a plain rsync target and nothing rsync would read as an option or
/// that a remote shell could expand.
///
/// The push runs `rsync --delete-delay`, which removes everything under the
/// destination that the snapshot does not contain. One dropped path segment,
/// such as `host:dist/`, would therefore erase the deployment beside the
/// snapshot, so the final directory must carry the snapshot's name unless the
/// caller allows any.
pub(crate) fn validate_destination(
    destination: &str,
    directory: RemoteDirectory,
) -> TaskResult<()> {
    let allowed = |character: char| {
        character.is_ascii_alphanumeric()
            || matches!(character, '.' | '_' | '-' | '/' | ':' | '@' | '~')
    };
    if destination.is_empty()
        || destination.len() > 256
        || destination.starts_with('-')
        || !destination.chars().all(allowed)
        || !destination.ends_with('/')
    {
        return Err(TaskError(format!(
            "`{destination}` is not an accepted rsync destination: use letters, digits and . _ - / : @ ~ only, and end with a slash"
        )));
    }
    let name = final_directory(destination);
    // A root, a home directory or a parent is never where a snapshot lives,
    // whatever the operator vouched for.
    if matches!(name, "" | "." | "..") || names_home_directory(remote_path(destination)) {
        return Err(TaskError(format!(
            "`{destination}` names a root, home or parent directory, and the push deletes remote files that are not in the snapshot; name the snapshot directory itself"
        )));
    }
    if directory == RemoteDirectory::Snapshot && name != SNAPSHOT_DIRECTORY {
        return Err(TaskError(format!(
            "`{destination}` does not end in `{SNAPSHOT_DIRECTORY}/`: the push deletes remote files that are not in the snapshot, so it only writes to a directory of that name; add {ANY_DIRECTORY_FLAG} after the destination if the server keeps the snapshot under another name"
        )));
    }
    Ok(())
}

/// Whether `path` is a home directory in any spelling rsync or a remote shell
/// accepts: `~` or `~user`, and the home layouts of Linux and macOS
/// (`/root`, `/home/user`, `/var/home/user`, `/Users/user`), after empty and
/// `.` segments and any `..` are resolved.
fn names_home_directory(path: &str) -> bool {
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                // Above the root, or above a relative start: refused as a parent.
                if segments.pop().is_none() {
                    return true;
                }
            }
            segment => segments.push(segment),
        }
    }
    let absolute = path.starts_with('/');
    match segments.as_slice() {
        [first] if first.starts_with('~') => true,
        ["root"] => absolute,
        ["home" | "Users", _] => absolute,
        ["var", "home", _] => absolute,
        _ => false,
    }
}

/// An rsync target without the `host:` prefix of a remote one.
fn remote_path(destination: &str) -> &str {
    match destination.rsplit_once(':') {
        Some((_, path)) => path,
        None => destination,
    }
}

/// Last directory name of an rsync target, without the `host:` prefix of a
/// remote one and without trailing slashes.
fn final_directory(destination: &str) -> &str {
    let path = remote_path(destination);
    let trimmed = path.trim_end_matches('/');
    match trimmed.rsplit_once('/') {
        Some((_, name)) => name,
        None => trimmed,
    }
}
