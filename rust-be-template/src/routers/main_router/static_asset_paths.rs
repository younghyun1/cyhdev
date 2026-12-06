//! Classification of request paths that matched no embedded file.

/// The EU5 browser application's own asset tree.
const EU5_APPLICATION_PREFIX: &str = "eu5-locations-db/app/";
/// First path segments owned by the API, sockets, and API documentation.
const RESERVED_NAMESPACES: [&str; 4] = ["api", "ws", "api-docs", "swagger-ui"];

/// Why a path without an embedded file must or must not get the application shell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MissingPath {
    /// A build artifact that does not exist; HTML here would be parsed as script or style.
    Asset,
    /// An unregistered API, socket, or documentation path; a client expects a status,
    /// and a 200 shell would make removed routes look healthy.
    ReservedNamespace,
    /// Anything else is a client-side route of the single-page application.
    Page,
}

impl MissingPath {
    /// Body of the 404 for a path that must not receive the shell.
    pub(super) const fn not_found_message(self) -> Option<&'static str> {
        match self {
            Self::Asset => Some("Application asset not found"),
            Self::ReservedNamespace => Some("API route not found"),
            Self::Page => None,
        }
    }
}

/// Classifies `path`, which has no leading slash.
pub(super) fn classify_missing(path: &str) -> MissingPath {
    if path == "assets"
        || path.starts_with("assets/")
        || path == "eu5-locations-db/app"
        || path.starts_with(EU5_APPLICATION_PREFIX)
    {
        return MissingPath::Asset;
    }
    let first_segment = match path.split_once('/') {
        Some((first_segment, _)) => first_segment,
        None => path,
    };
    if RESERVED_NAMESPACES.contains(&first_segment) {
        MissingPath::ReservedNamespace
    } else {
        MissingPath::Page
    }
}

#[cfg(test)]
mod tests {
    use super::{MissingPath, classify_missing};

    #[test]
    fn only_whole_segments_reserve_a_namespace() {
        for path in [
            "api",
            "api/",
            "api/does-not-exist",
            "ws",
            "ws/unknown",
            "api-docs/missing",
            "swagger-ui/missing.js",
        ] {
            assert_eq!(
                classify_missing(path),
                MissingPath::ReservedNamespace,
                "{path}"
            );
        }
        for path in [
            "assets",
            "assets/app.js",
            "eu5-locations-db/app",
            "eu5-locations-db/app/x.js",
        ] {
            assert_eq!(classify_missing(path), MissingPath::Asset, "{path}");
        }
        for path in [
            "unknown/route",
            "apiary",
            "api-documentation",
            "wsx/room",
            "blog/api",
            "eu5-locations-db",
            "minecraft",
        ] {
            assert_eq!(classify_missing(path), MissingPath::Page, "{path}");
        }
    }
}
