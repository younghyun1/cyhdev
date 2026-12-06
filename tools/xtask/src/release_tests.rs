//! Unit tests for the optimized artifact build options.

use std::path::Path;

use super::{
    DEFAULT_RUST_DOCKER_TAG, artifact_directory, normalize_source_date_epoch,
    validate_rust_docker_tag, validate_token,
};

#[test]
fn build_tokens_reject_shell_and_path_injection() {
    assert!(validate_token("APP_NAME", "rust-be-template", 64, false).is_ok());
    assert!(validate_token("APP_NAME", "../server", 64, false).is_err());
    assert!(validate_token("TARGET_CPU", "znver3", 64, true).is_ok());
    assert!(validate_token("TARGET_CPU", "znver3;touch", 64, true).is_err());
    assert!(validate_token("DOCKER_PLATFORM", "linux/amd64", 64, true).is_ok());
}

#[test]
fn rust_builder_accepts_named_and_digest_pinned_tags() {
    assert!(validate_rust_docker_tag("nightly").is_ok());
    assert!(validate_rust_docker_tag(DEFAULT_RUST_DOCKER_TAG).is_ok());
    assert!(
        include_str!("../../../rust-be-template/Dockerfile")
            .contains(&format!("ARG RUST_DOCKER_TAG={DEFAULT_RUST_DOCKER_TAG}"))
    );
    assert!(validate_rust_docker_tag("nightly@sha256:short").is_err());
    assert!(validate_rust_docker_tag("nightly;touch").is_err());
}

#[test]
fn artifact_path_matches_cargo_release_layout() {
    assert_eq!(
        artifact_directory(Path::new("/repo"), "x86_64-unknown-linux-gnu"),
        Path::new("/repo/target/x86_64-unknown-linux-gnu/release")
    );
}

#[test]
fn source_epoch_is_canonical_and_bounded_to_unsigned_values() -> crate::TaskResult<()> {
    assert_eq!(normalize_source_date_epoch("001234")?, "1234");
    assert!(normalize_source_date_epoch("-1").is_err());
    assert!(normalize_source_date_epoch("").is_err());
    assert!(normalize_source_date_epoch("tomorrow").is_err());
    assert!(normalize_source_date_epoch(&u64::MAX.to_string()).is_err());
    Ok(())
}
