//! OpenID Connect Discovery 1.0 metadata, fetched once at startup.

use reqwest::Url;

use super::{
    config::validate_remote_url,
    error::{OidcClientError, ProviderDocument},
    http_client::{JSON_MEDIA_TYPE, OidcHttpClient},
};

const DISCOVERY_SUFFIX: &str = "/.well-known/openid-configuration";

/// `OIDC_ISSUER_URL` as written and as the URL parser serializes it.
pub(super) struct ConfiguredIssuer {
    written: String,
    url: Url,
}

impl ConfiguredIssuer {
    pub(super) fn new(written: String, url: Url) -> Self {
        Self { written, url }
    }

    pub(super) fn url(&self) -> &Url {
        &self.url
    }

    /// Discovery 1.0 section 4.3 requires the document's issuer to be identical to the issuer
    /// the configuration was fetched for. Both the written value and its serialization are
    /// that issuer: the serialization differs only by normalization such as the trailing
    /// slash the parser adds to a bare host. Comparing only the serialization would refuse
    /// bare-host issuers such as `https://accounts.google.com`, whose documents omit it.
    fn is(&self, issuer: &str) -> bool {
        issuer == self.written || issuer == self.url.as_str()
    }
}

/// The parts of the provider metadata this client uses.
pub(super) struct ProviderMetadata {
    pub(super) issuer: String,
    pub(super) authorization_endpoint: Url,
    pub(super) token_endpoint: Url,
    pub(super) jwks_uri: Url,
    pub(super) es256_advertised: bool,
    pub(super) token_endpoint_auth_methods: Option<Vec<String>>,
}

/// Discovery 1.0 section 3 fields. The response and subject type lists are required there,
/// so metadata without them is refused, but their values are unused.
#[derive(serde_derive::Deserialize)]
struct DiscoveryDocument {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: Option<String>,
    jwks_uri: String,
    #[serde(rename = "response_types_supported")]
    _response_types_supported: Vec<String>,
    #[serde(rename = "subject_types_supported")]
    _subject_types_supported: Vec<String>,
    id_token_signing_alg_values_supported: Vec<String>,
    token_endpoint_auth_methods_supported: Option<Vec<String>>,
}

/// Fetches and validates the configuration published for `issuer`.
pub(super) async fn discover(
    http_client: &OidcHttpClient,
    issuer: &ConfiguredIssuer,
) -> Result<ProviderMetadata, OidcClientError> {
    let url = discovery_url(issuer.url())?;
    let body = http_client
        .get_json(&url, "OIDC discovery URL", &[JSON_MEDIA_TYPE])
        .await?;
    parse_metadata(&body, issuer, http_client.allows_loopback_http())
}

/// Discovery 1.0 section 4.1: drop one terminating slash, then append the well-known path.
fn discovery_url(issuer: &Url) -> Result<Url, OidcClientError> {
    let base = issuer.as_str();
    let base = match base.strip_suffix('/') {
        Some(trimmed) => trimmed,
        None => base,
    };
    match Url::parse(&format!("{base}{DISCOVERY_SUFFIX}")) {
        Ok(url) => Ok(url),
        Err(_) => Err(OidcClientError::InvalidEndpoint {
            field: "OIDC_ISSUER_URL",
        }),
    }
}

pub(super) fn parse_metadata(
    body: &[u8],
    issuer: &ConfiguredIssuer,
    allow_loopback_http: bool,
) -> Result<ProviderMetadata, OidcClientError> {
    let document: DiscoveryDocument = match serde_json::from_slice(body) {
        Ok(document) => document,
        Err(error) => {
            return Err(OidcClientError::MalformedDocument(
                ProviderDocument::Discovery,
                error,
            ));
        }
    };
    if !issuer.is(&document.issuer) {
        return Err(OidcClientError::DiscoveryIssuerMismatch);
    }
    let token_endpoint = match document.token_endpoint {
        Some(token_endpoint) => token_endpoint,
        None => return Err(OidcClientError::MissingTokenEndpoint),
    };
    let es256_advertised = document
        .id_token_signing_alg_values_supported
        .iter()
        .any(|algorithm| algorithm == "ES256");
    Ok(ProviderMetadata {
        authorization_endpoint: endpoint(
            &document.authorization_endpoint,
            "authorization_endpoint",
            allow_loopback_http,
        )?,
        token_endpoint: endpoint(&token_endpoint, "token_endpoint", allow_loopback_http)?,
        jwks_uri: endpoint(&document.jwks_uri, "jwks_uri", allow_loopback_http)?,
        issuer: document.issuer,
        es256_advertised,
        token_endpoint_auth_methods: document.token_endpoint_auth_methods_supported,
    })
}

/// Endpoints must be HTTPS (loopback HTTP in local mode) without user information or a
/// fragment, which RFC 6749 section 3.1 and 3.2 forbid on both endpoints.
fn endpoint(
    value: &str,
    field: &'static str,
    allow_loopback_http: bool,
) -> Result<Url, OidcClientError> {
    let url = match Url::parse(value) {
        Ok(url) => url,
        Err(_) => return Err(OidcClientError::InvalidEndpoint { field }),
    };
    if url.fragment().is_some() || validate_remote_url(&url, allow_loopback_http, field).is_err() {
        return Err(OidcClientError::InsecureEndpoint { field });
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn issuer(written: &str) -> anyhow::Result<ConfiguredIssuer> {
        Ok(ConfiguredIssuer::new(
            written.to_owned(),
            Url::parse(written)?,
        ))
    }

    fn document(issuer: &str, endpoint_base: &str) -> Vec<u8> {
        json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{endpoint_base}/authorize?tenant=a"),
            "token_endpoint": format!("{endpoint_base}/token"),
            "jwks_uri": format!("{endpoint_base}/jwks"),
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["RS256", "ES256"],
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn discovery_url_appends_the_well_known_path_once() -> anyhow::Result<()> {
        let bare = discovery_url(issuer("https://id.example.test")?.url())?;
        assert_eq!(
            bare.as_str(),
            "https://id.example.test/.well-known/openid-configuration"
        );
        let path = discovery_url(issuer("https://id.example.test/realms/a/")?.url())?;
        assert_eq!(
            path.as_str(),
            "https://id.example.test/realms/a/.well-known/openid-configuration"
        );
        Ok(())
    }

    #[test]
    fn issuer_must_equal_the_configured_issuer() -> anyhow::Result<()> {
        let configured = issuer("https://id.example.test")?;
        let base = "https://id.example.test";
        let written = parse_metadata(&document(base, base), &configured, false)?;
        assert_eq!(written.issuer, "https://id.example.test");
        assert!(written.es256_advertised);
        assert_eq!(
            written.authorization_endpoint.as_str(),
            "https://id.example.test/authorize?tenant=a"
        );
        let serialized = parse_metadata(&document(&format!("{base}/"), base), &configured, false)?;
        assert_eq!(serialized.issuer, "https://id.example.test/");
        for other in [
            "https://evil.example.test",
            "https://id.example.test/x",
            "HTTPS://id.example.test",
        ] {
            assert!(matches!(
                parse_metadata(&document(other, base), &configured, false),
                Err(OidcClientError::DiscoveryIssuerMismatch)
            ));
        }
        Ok(())
    }

    #[test]
    fn each_endpoint_must_be_https_outside_local_loopback() -> anyhow::Result<()> {
        let configured = issuer("https://id.example.test")?;
        let secure: serde_json::Value = serde_json::from_slice(&document(
            "https://id.example.test",
            "https://id.example.test",
        ))?;
        // Each value, and whether local mode's loopback allowance admits it.
        let values = [
            ("http://id.example.test/x", false),
            ("https://user@id.example.test/x", false),
            ("https://id.example.test/x#fragment", false),
            ("http://127.0.0.1:9/x", true),
        ];
        for field in ["authorization_endpoint", "token_endpoint", "jwks_uri"] {
            for (value, loopback) in values {
                let mut changed = secure.clone();
                changed[field] = json!(value);
                for allow_loopback_http in [false, true] {
                    let parsed = parse_metadata(
                        changed.to_string().as_bytes(),
                        &configured,
                        allow_loopback_http,
                    );
                    if loopback && allow_loopback_http {
                        assert!(parsed.is_ok(), "{field} = {value}");
                    } else {
                        assert!(
                            matches!(
                                parsed,
                                Err(OidcClientError::InsecureEndpoint { field: refused })
                                    if refused == field
                            ),
                            "{field} = {value}, loopback HTTP allowed: {allow_loopback_http}"
                        );
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn required_metadata_must_be_present() -> anyhow::Result<()> {
        let configured = issuer("https://id.example.test")?;
        let full: serde_json::Value = serde_json::from_slice(&document(
            "https://id.example.test",
            "https://id.example.test",
        ))?;
        for field in [
            "jwks_uri",
            "id_token_signing_alg_values_supported",
            "subject_types_supported",
        ] {
            let mut partial = full.clone();
            if let Some(object) = partial.as_object_mut() {
                object.remove(field);
            }
            assert!(matches!(
                parse_metadata(partial.to_string().as_bytes(), &configured, false),
                Err(OidcClientError::MalformedDocument(
                    ProviderDocument::Discovery,
                    _
                ))
            ));
        }
        let mut no_token = full;
        if let Some(object) = no_token.as_object_mut() {
            object.remove("token_endpoint");
        }
        assert!(matches!(
            parse_metadata(no_token.to_string().as_bytes(), &configured, false),
            Err(OidcClientError::MissingTokenEndpoint)
        ));
        Ok(())
    }
}
