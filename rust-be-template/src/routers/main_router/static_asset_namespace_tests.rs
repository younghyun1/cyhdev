use axum::http::{HeaderValue, StatusCode, header};

use super::request;

#[test]
fn unregistered_api_socket_and_documentation_paths_never_receive_the_shell() {
    for path in [
        "/api",
        "/api/does-not-exist",
        "/ws/unknown",
        "/api-docs/missing",
        "/swagger-ui/missing.js",
    ] {
        let response = request(path, "zstd, gzip;q=0.8");
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        assert_eq!(
            response.headers().get(header::CACHE_CONTROL),
            Some(&HeaderValue::from_static("no-store")),
            "{path}"
        );
        assert_eq!(response.headers().get(header::CONTENT_ENCODING), None);
        assert_ne!(
            response.headers().get(header::CONTENT_TYPE),
            Some(&HeaderValue::from_static("text/html")),
            "{path}"
        );
    }
    // A page that merely starts with the same letters is still a client-side route.
    for path in ["/unknown/route", "/apiary", "/blog/api"] {
        let response = request(path, "identity");
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE),
            Some(&HeaderValue::from_static("text/html")),
            "{path}"
        );
    }
}
