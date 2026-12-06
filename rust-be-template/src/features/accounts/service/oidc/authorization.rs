//! Authorization request URL (OpenID Connect Core section 3.1.2.1) with a PKCE S256
//! challenge (RFC 7636 section 4.2).

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Url;
use sha2::{Digest, Sha256};

/// `openid` makes the request an OpenID Connect one; `email` supplies the address a link
/// records. These are the scopes the integration has always requested.
const SCOPE: &str = "openid email";

pub(super) struct AuthorizationRequest<'a> {
    pub(super) client_id: &'a str,
    pub(super) redirect_uri: &'a str,
    pub(super) state: &'a str,
    pub(super) nonce: &'a str,
    pub(super) code_challenge: &'a str,
}

/// Appends the request parameters to the endpoint, keeping any query it already has, as
/// RFC 6749 section 3.1 requires.
pub(super) fn authorization_url(endpoint: &Url, request: &AuthorizationRequest<'_>) -> Url {
    let mut url = endpoint.clone();
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", request.client_id)
        .append_pair("state", request.state)
        .append_pair("code_challenge", request.code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("redirect_uri", request.redirect_uri)
        .append_pair("scope", SCOPE)
        .append_pair("nonce", request.nonce);
    url
}

/// BASE64URL(SHA-256(ASCII(code_verifier))) without padding.
pub(super) fn pkce_challenge(code_verifier: &str) -> String {
    let digest: [u8; 32] = Sha256::digest(code_verifier.as_bytes()).into();
    URL_SAFE_NO_PAD.encode(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_the_rfc_7636_example() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn authorization_url_keeps_endpoint_query_and_sends_every_parameter() -> anyhow::Result<()> {
        let endpoint = Url::parse("https://id.example.test/authorize?tenant=a")?;
        let url = authorization_url(
            &endpoint,
            &AuthorizationRequest {
                client_id: "client id",
                redirect_uri: "https://app.example.test/api/auth/oidc/callback",
                state: "state-value",
                nonce: "nonce-value",
                code_challenge: "challenge",
            },
        );
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();
        let expected = [
            ("tenant", "a"),
            ("response_type", "code"),
            ("client_id", "client id"),
            ("state", "state-value"),
            ("code_challenge", "challenge"),
            ("code_challenge_method", "S256"),
            (
                "redirect_uri",
                "https://app.example.test/api/auth/oidc/callback",
            ),
            ("scope", "openid email"),
            ("nonce", "nonce-value"),
        ];
        assert_eq!(pairs.len(), expected.len());
        for ((name, value), (expected_name, expected_value)) in pairs.iter().zip(expected) {
            assert_eq!(
                (name.as_str(), value.as_str()),
                (expected_name, expected_value)
            );
        }
        Ok(())
    }
}
