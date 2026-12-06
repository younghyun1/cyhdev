//! Build metadata generated into Cargo's package-specific output directory.

use std::sync::LazyLock;

include!(concat!(env!("OUT_DIR"), "/build_info.rs"));

/// The web framework's name and version as shown to clients, such as `axum 0.8.9`.
///
/// One value backs the `x-server-name` header and the `axum_version` response
/// fields, so the two cannot differ, and the dependency list is searched once.
pub static AXUM_SERVER_NAME: LazyLock<String> =
    LazyLock::new(|| match LIB_VERSION_MAP.get("axum") {
        Some(library) => format!("{} {}", library.get_name(), library.get_version()),
        None => "unknown".to_owned(),
    });
