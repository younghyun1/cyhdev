//! Bounded OIDC HTTP client backed by the workspace's existing reqwest/rustls stack.

use std::time::Duration;

use reqwest::{
    StatusCode, Url,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};

use super::{config::validate_remote_url, error::OidcClientError};

const MAX_OIDC_REQUEST_BYTES: usize = 64 * 1024;
/// Caps discovery, JWKS, and token responses alike; real documents are a few KiB.
pub(super) const MAX_OIDC_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const OIDC_HTTP_TIMEOUT: Duration = Duration::from_secs(10);
pub(super) const JSON_MEDIA_TYPE: &str = "application/json";
const FORM_MEDIA_TYPE: &str = "application/x-www-form-urlencoded";

#[derive(Clone)]
pub(super) struct OidcHttpClient {
    client: reqwest::Client,
    allow_loopback_http: bool,
}

impl OidcHttpClient {
    pub(super) fn new(allow_loopback_http: bool) -> anyhow::Result<Self> {
        let client = reqwest::Client::builder()
            // OIDC endpoints come from trusted discovery metadata. Redirects are
            // rejected so a compromised endpoint cannot turn that trust into SSRF.
            .redirect(reqwest::redirect::Policy::none())
            .timeout(OIDC_HTTP_TIMEOUT)
            .user_agent("cyhdev-oidc/1")
            .build()?;
        Ok(Self {
            client,
            allow_loopback_http,
        })
    }

    pub(super) fn allows_loopback_http(&self) -> bool {
        self.allow_loopback_http
    }

    /// Fetches a document that must answer 200 with one of `media_types` or no content type.
    pub(super) async fn get_json(
        &self,
        url: &Url,
        field: &'static str,
        media_types: &[&str],
    ) -> Result<Vec<u8>, OidcClientError> {
        self.check_url(url, field)?;
        let request = self
            .client
            .get(url.clone())
            .header(ACCEPT, HeaderValue::from_static(JSON_MEDIA_TYPE));
        read_bounded(request, media_types).await
    }

    /// Posts a form body, with `authorization` as the `Authorization` header when present.
    pub(super) async fn post_form(
        &self,
        url: &Url,
        field: &'static str,
        body: String,
        authorization: Option<HeaderValue>,
    ) -> Result<Vec<u8>, OidcClientError> {
        if body.len() > MAX_OIDC_REQUEST_BYTES {
            return Err(OidcClientError::RequestTooLarge);
        }
        self.check_url(url, field)?;
        let mut request = self
            .client
            .post(url.clone())
            .header(ACCEPT, HeaderValue::from_static(JSON_MEDIA_TYPE))
            .header(CONTENT_TYPE, HeaderValue::from_static(FORM_MEDIA_TYPE))
            .body(body);
        if let Some(authorization) = authorization {
            request = request.header(AUTHORIZATION, authorization);
        }
        read_bounded(request, &[JSON_MEDIA_TYPE]).await
    }

    fn check_url(&self, url: &Url, field: &'static str) -> Result<(), OidcClientError> {
        match validate_remote_url(url, self.allow_loopback_http, field) {
            Ok(()) => Ok(()),
            Err(_) => Err(OidcClientError::InsecureEndpoint { field }),
        }
    }
}

/// Sends the request and reads at most [`MAX_OIDC_RESPONSE_BYTES`] of a 200 JSON answer.
///
/// Error bodies are never read: their causes are not logged, so there is nothing to keep.
async fn read_bounded(
    request: reqwest::RequestBuilder,
    media_types: &[&str],
) -> Result<Vec<u8>, OidcClientError> {
    let mut response = match request.send().await {
        Ok(response) => response,
        Err(error) => return Err(OidcClientError::Transport(error)),
    };
    if response.status() != StatusCode::OK {
        return Err(OidcClientError::UnexpectedStatus(
            response.status().as_u16(),
        ));
    }
    if !content_type_allowed(response.headers().get(CONTENT_TYPE), media_types) {
        return Err(OidcClientError::UnexpectedContentType);
    }
    let declared = response.content_length();
    if declared.is_some_and(|length| length > MAX_OIDC_RESPONSE_BYTES as u64) {
        return Err(OidcClientError::ResponseTooLarge);
    }
    let mut body = Vec::with_capacity(declared.map_or(0, |length| {
        length.min(MAX_OIDC_RESPONSE_BYTES as u64) as usize
    }));
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => return Ok(body),
            Err(error) => return Err(OidcClientError::Transport(error)),
        };
        // A missing or false length header must not let a body grow past the bound.
        if body.len().saturating_add(chunk.len()) > MAX_OIDC_RESPONSE_BYTES {
            return Err(OidcClientError::ResponseTooLarge);
        }
        body.extend_from_slice(&chunk);
    }
}

/// True when the header is absent or its media type, ignoring parameters, is allowed.
///
/// An absent header is accepted, because some providers omit it.
fn content_type_allowed(header: Option<&HeaderValue>, allowed: &[&str]) -> bool {
    let value = match header {
        Some(value) => value,
        None => return true,
    };
    let text = match value.to_str() {
        Ok(text) => text,
        Err(_) => return false,
    };
    let essence = match text.split_once(';') {
        Some((essence, _parameters)) => essence,
        None => text,
    };
    allowed
        .iter()
        .any(|media_type| essence.trim().eq_ignore_ascii_case(media_type))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_types_compare_by_essence_without_parameters() {
        let allowed = [JSON_MEDIA_TYPE, "application/jwk-set+json"];
        let check = |value: &'static str| {
            content_type_allowed(Some(&HeaderValue::from_static(value)), &allowed)
        };
        assert!(content_type_allowed(None, &allowed));
        assert!(check("application/json"));
        assert!(check("Application/JSON; charset=utf-8"));
        assert!(check("application/jwk-set+json"));
        assert!(!check("text/html"));
        assert!(!check("application/jsonp"));
    }

    /// Every request rechecks its URL, so plain HTTP is refused before a connection is tried;
    /// a missing check would surface as a transport error instead.
    #[tokio::test]
    async fn plain_http_is_refused_before_any_request() -> anyhow::Result<()> {
        let loopback = Url::parse("http://127.0.0.1:9/jwks")?;
        let remote = Url::parse("http://id.example.test/jwks")?;
        let strict = OidcHttpClient::new(false)?;
        let local = OidcHttpClient::new(true)?;
        let refused = |result: Result<Vec<u8>, OidcClientError>, expected: &str| matches!(result, Err(OidcClientError::InsecureEndpoint { field }) if field == expected);
        let media_types = [JSON_MEDIA_TYPE];
        assert!(refused(
            strict.get_json(&loopback, "jwks_uri", &media_types).await,
            "jwks_uri"
        ));
        assert!(refused(
            strict
                .post_form(&loopback, "token_endpoint", String::new(), None)
                .await,
            "token_endpoint"
        ));
        assert!(refused(
            local.get_json(&remote, "jwks_uri", &media_types).await,
            "jwks_uri"
        ));
        Ok(())
    }
}
