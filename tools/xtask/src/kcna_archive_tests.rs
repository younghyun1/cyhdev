use std::path::Path;

use super::kcna_archive::{RemoteDirectory, push_command, snapshot_command, validate_destination};

fn arguments(command: &std::process::Command) -> Vec<String> {
    command
        .get_args()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn snapshot_runs_the_collector_in_the_development_profile() {
    let forwarded = ["--rebuild".to_owned()];
    let command = snapshot_command(Path::new("/workspace"), &forwarded);
    let arguments = arguments(&command);

    assert_eq!(
        arguments,
        [
            "run",
            "--locked",
            "--package",
            "kcna-archive",
            "--",
            "--snapshot-dir",
            "/workspace/rust-be-template/data/kcna_archive",
            "database",
            "snapshot",
            "--rebuild"
        ]
    );
    assert!(!arguments.iter().any(|argument| argument == "--release"));
    assert_eq!(command.get_current_dir(), Some(Path::new("/workspace")));
}

#[test]
fn push_copies_directory_contents_and_swaps_at_the_end() {
    let command = push_command(
        Path::new("/workspace/rust-be-template/data/kcna_archive"),
        "host:dist/data/kcna_archive/",
    );
    let arguments = arguments(&command);

    assert_eq!(command.get_program(), "rsync");
    assert!(arguments.contains(&"--delay-updates".to_owned()));
    assert!(arguments.contains(&"--delete-delay".to_owned()));
    assert_eq!(
        arguments
            .get(arguments.len().saturating_sub(2))
            .map(String::as_str),
        Some("/workspace/rust-be-template/data/kcna_archive/")
    );
    assert_eq!(
        arguments.last().map(String::as_str),
        Some("host:dist/data/kcna_archive/")
    );
}

#[test]
fn destinations_that_rsync_or_a_shell_could_misread_are_rejected() {
    for accepted in [
        "host:dist/data/kcna_archive/",
        "user@host.example:~/dist/data/kcna_archive/",
        "/srv/site/data/kcna_archive/",
    ] {
        assert!(
            validate_destination(accepted, RemoteDirectory::Snapshot).is_ok(),
            "{accepted}"
        );
    }
    for rejected in [
        "",
        "--rsh=sh",
        "host:dist/data/kcna_archive",
        "host:dist/$(id)/",
        "host:dist/a b/",
        "host:dist/;rm/",
    ] {
        for directory in [RemoteDirectory::Snapshot, RemoteDirectory::Any] {
            assert!(
                validate_destination(rejected, directory).is_err(),
                "{rejected}"
            );
        }
    }
}

/// The push deletes whatever the snapshot does not contain, so a destination
/// one path segment short must not reach rsync.
#[test]
fn destinations_outside_a_snapshot_directory_need_the_explicit_override() {
    for misdirected in [
        "host:dist/",
        "/srv/site/",
        "host:dist/data/kcna_archive_old/",
        "kcna_archive:dist/",
    ] {
        let refusal = match validate_destination(misdirected, RemoteDirectory::Snapshot) {
            Ok(()) => String::new(),
            Err(error) => error.to_string(),
        };
        assert!(refusal.contains("--any-directory"), "{misdirected}");
        assert!(
            validate_destination(misdirected, RemoteDirectory::Any).is_ok(),
            "{misdirected}"
        );
    }
    // No override reaches a root, a home directory or a parent.
    for unsafe_anywhere in [
        "host:~/",
        "host:/",
        "/",
        "host:dist/data/kcna_archive/../",
        "host:./",
    ] {
        for directory in [RemoteDirectory::Snapshot, RemoteDirectory::Any] {
            assert!(
                validate_destination(unsafe_anywhere, directory).is_err(),
                "{unsafe_anywhere}"
            );
        }
    }
    for accepted in [
        "host:kcna_archive/",
        "kcna_archive/",
        "host:data/kcna_archive//",
    ] {
        assert!(
            validate_destination(accepted, RemoteDirectory::Snapshot).is_ok(),
            "{accepted}"
        );
    }
}

/// A home directory holds far more than a snapshot, and the push deletes
/// everything else in it, so no spelling of one passes even with the override.
#[test]
fn home_directories_are_refused_in_every_spelling() {
    for home in [
        "host:~/",
        "host:~deploy/",
        "deploy@host:~deploy/",
        "host:~deploy/./",
        "~deploy/",
        "host:/home/deploy/",
        "host:/home//deploy/",
        "host:/home/./deploy/",
        "host:/home/other/../deploy/",
        "host:/root/",
        "host:/var/home/deploy/",
        "host:/Users/deploy/",
        "/home/deploy/",
        "host:/home/deploy/kcna_archive/../",
        "host:../",
    ] {
        for directory in [RemoteDirectory::Snapshot, RemoteDirectory::Any] {
            let refusal = match validate_destination(home, directory) {
                Ok(()) => String::new(),
                Err(error) => error.to_string(),
            };
            assert!(refusal.contains("home"), "{home}: {refusal}");
        }
    }
    // Directories inside a home, or merely named like one elsewhere, remain usable.
    for accepted in [
        "host:/home/deploy/site/data/",
        "host:/srv/home/deploy/",
        "host:/srv/root/",
        "host:dist/home/",
        "host:~/dist/data/",
    ] {
        assert!(
            validate_destination(accepted, RemoteDirectory::Any).is_ok(),
            "{accepted}"
        );
    }
    for accepted in [
        "host:/home/deploy/kcna_archive/",
        "host:~deploy/dist/data/kcna_archive/",
    ] {
        assert!(
            validate_destination(accepted, RemoteDirectory::Snapshot).is_ok(),
            "{accepted}"
        );
    }
}
