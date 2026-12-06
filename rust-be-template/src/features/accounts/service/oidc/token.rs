//! Token endpoint request (RFC 6749 sections 2.3.1 and 4.1.3, RFC 7636 section 4.5) and
//! its bounded response.

use std::fmt;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::{Url, header::HeaderValue};
use zeroize::Zeroizing;

use super::{
    error::{OidcClientError, TokenPart},
    http_client::OidcHttpClient,
};

/// Opaque client credential that no `Debug` or `Display` output reveals.
pub(super) struct ClientSecret(Zeroizing<String>);

impl ClientSecret {
    pub(super) fn new(secret: String) -> Self {
        Self(Zeroizing::new(secret))
    }

    pub(super) fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for ClientSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ClientSecret([REDACTED])")
    }
}

/// How the client proves its identity at the token endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ClientAuthentication {
    SecretBasic,
    SecretPost,
    /// No secret is configured; the client identifies itself with `client_id` alone.
    Public,
}

/// The method chosen for a provider.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Negotiation {
    pub(super) method: ClientAuthentication,
    /// The provider lists token endpoint methods, but neither secret method.
    pub(super) unlisted: bool,
}

impl ClientAuthentication {
    /// HTTP Basic, which RFC 6749 section 2.3.1 requires every server to accept from a
    /// client holding a password and Discovery 1.0 section 3 makes the default when the
    /// provider lists no methods; the form body only when the provider lists it and not
    /// Basic. A provider listing neither secret method still gets Basic on the strength of
    /// that requirement, rather than stopping the whole site over an incomplete list.
    pub(super) fn negotiate(has_secret: bool, advertised: Option<&[String]>) -> Negotiation {
        let listed = |method| Negotiation {
            method,
            unlisted: false,
        };
        if !has_secret {
            return listed(Self::Public);
        }
        let methods = match advertised {
            Some(methods) => methods,
            None => return listed(Self::SecretBasic),
        };
        let lists = |name: &str| methods.iter().any(|method| method == name);
        if lists("client_secret_basic") {
            listed(Self::SecretBasic)
        } else if lists("client_secret_post") {
            listed(Self::SecretPost)
        } else {
            Negotiation {
                method: Self::SecretBasic,
                unlisted: true,
            }
        }
    }
}

pub(super) struct TokenClient {
    pub(super) endpoint: Url,
    pub(super) client_id: String,
    pub(super) client_secret: Option<ClientSecret>,
    pub(super) redirect_uri: String,
    pub(super) authentication: ClientAuthentication,
}

/// The fields of a successful token response this client uses. It has no `Debug`.
pub(super) struct TokenResponse {
    pub(super) access_token: String,
    pub(super) id_token: Option<String>,
}

/// Unknown members such as `expires_in`, `refresh_token`, and `scope` are ignored.
#[derive(serde_derive::Deserialize)]
struct RawTokenResponse {
    access_token: String,
    token_type: String,
    id_token: Option<String>,
}

impl TokenClient {
    /// Redeems an authorization code with its PKCE verifier.
    pub(super) async fn exchange(
        &self,
        http_client: &OidcHttpClient,
        code: &str,
        code_verifier: &str,
    ) -> Result<TokenResponse, OidcClientError> {
        let (body, authorization) = self.request(code, code_verifier)?;
        let response = http_client
            .post_form(&self.endpoint, "token_endpoint", body, authorization)
            .await?;
        parse_token_response(&response)
    }

    pub(super) fn request(
        &self,
        code: &str,
        code_verifier: &str,
    ) -> Result<(String, Option<HeaderValue>), OidcClientError> {
        let mut form = form_urlencoded::Serializer::new(String::new());
        form.append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("code_verifier", code_verifier);
        let authorization = match (self.authentication, &self.client_secret) {
            (ClientAuthentication::SecretBasic, Some(secret)) => {
                Some(basic_authorization(&self.client_id, secret.expose())?)
            }
            (ClientAuthentication::SecretPost, Some(secret)) => {
                form.append_pair("client_id", &self.client_id)
                    .append_pair("client_secret", secret.expose());
                None
            }
            (ClientAuthentication::Public, _)
            | (ClientAuthentication::SecretBasic | ClientAuthentication::SecretPost, None) => {
                form.append_pair("client_id", &self.client_id);
                None
            }
        };
        Ok((form.finish(), authorization))
    }
}

/// RFC 6749 section 2.3.1 form-encodes the identifier and the secret before the Basic
/// encoding, so a `:` in either cannot shift the boundary between them.
fn basic_authorization(client_id: &str, secret: &str) -> Result<HeaderValue, OidcClientError> {
    let mut credentials = Zeroizing::new(String::new());
    credentials.extend(form_urlencoded::byte_serialize(client_id.as_bytes()));
    credentials.push(':');
    credentials.extend(form_urlencoded::byte_serialize(secret.as_bytes()));
    let header = Zeroizing::new(format!("Basic {}", STANDARD.encode(credentials.as_bytes())));
    match HeaderValue::from_str(&header) {
        Ok(mut value) => {
            value.set_sensitive(true);
            Ok(value)
        }
        Err(_) => Err(OidcClientError::UnencodableCredentials),
    }
}

pub(super) fn parse_token_response(body: &[u8]) -> Result<TokenResponse, OidcClientError> {
    let raw: RawTokenResponse = match serde_json::from_slice(body) {
        Ok(raw) => raw,
        Err(error) => {
            return Err(OidcClientError::malformed_token_json(
                TokenPart::TokenResponse,
                &error,
            ));
        }
    };
    // OpenID Connect Core section 3.1.3.3: Bearer unless another type was negotiated, and
    // this client negotiates none. RFC 6749 section 5.1 makes the value case-insensitive.
    if !raw.token_type.eq_ignore_ascii_case("bearer") {
        return Err(OidcClientError::UnexpectedTokenType);
    }
    Ok(TokenResponse {
        access_token: raw.access_token,
        id_token: raw.id_token,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(
        authentication: ClientAuthentication,
        secret: Option<&str>,
    ) -> anyhow::Result<TokenClient> {
        Ok(TokenClient {
            endpoint: Url::parse("https://id.example.test/token")?,
            client_id: "client id:1".to_owned(),
            client_secret: secret.map(|secret| ClientSecret::new(secret.to_owned())),
            redirect_uri: "https://app.example.test/api/auth/oidc/callback".to_owned(),
            authentication,
        })
    }

    #[test]
    fn basic_credentials_are_form_encoded_before_base64() -> anyhow::Result<()> {
        let client = client(ClientAuthentication::SecretBasic, Some("s e:c/r+t"))?;
        let (body, authorization) = client.request("code&1", "verifier")?;
        let expected = format!("Basic {}", STANDARD.encode("client+id%3A1:s+e%3Ac%2Fr%2Bt"));
        assert_eq!(
            authorization.as_ref().and_then(|value| value.to_str().ok()),
            Some(expected.as_str())
        );
        assert!(authorization.is_some_and(|value| value.is_sensitive()));
        assert_eq!(
            body,
            "grant_type=authorization_code&code=code%261\
             &redirect_uri=https%3A%2F%2Fapp.example.test%2Fapi%2Fauth%2Foidc%2Fcallback\
             &code_verifier=verifier"
        );
        Ok(())
    }

    #[test]
    fn post_and_public_clients_identify_in_the_body() -> anyhow::Result<()> {
        let (post, authorization) = client(ClientAuthentication::SecretPost, Some("secret"))?
            .request("code", "verifier")?;
        assert!(authorization.is_none());
        assert!(post.ends_with("&client_id=client+id%3A1&client_secret=secret"));
        let (public, authorization) =
            client(ClientAuthentication::Public, None)?.request("code", "verifier")?;
        assert!(authorization.is_none());
        assert!(public.ends_with("&client_id=client+id%3A1"));
        assert!(!public.contains("client_secret"));
        Ok(())
    }

    #[test]
    fn negotiation_prefers_basic_uses_post_when_listed_alone_and_never_refuses() {
        use ClientAuthentication::{Public, SecretBasic, SecretPost};
        let methods = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let listed = |method| Negotiation {
            method,
            unlisted: false,
        };
        let neither: Vec<String> = methods(&["private_key_jwt", "client_secret_jwt"]);
        let negotiate = ClientAuthentication::negotiate;
        assert_eq!(negotiate(false, None), listed(Public));
        assert_eq!(negotiate(false, Some(&neither)), listed(Public));
        assert_eq!(negotiate(true, None), listed(SecretBasic));
        let both: Vec<String> = methods(&["client_secret_post", "client_secret_basic"]);
        assert_eq!(negotiate(true, Some(&both)), listed(SecretBasic));
        let post: Vec<String> = methods(&["client_secret_post"]);
        assert_eq!(negotiate(true, Some(&post)), listed(SecretPost));
        for unlisted in [neither, Vec::new()] {
            assert_eq!(
                negotiate(true, Some(&unlisted)),
                Negotiation {
                    method: SecretBasic,
                    unlisted: true,
                }
            );
        }
    }

    #[test]
    fn token_responses_need_bearer_type_and_hide_values_in_errors() -> anyhow::Result<()> {
        let bearer =
            br#"{"access_token":"a","token_type":"bearer","id_token":"t","expires_in":60}"#;
        assert!(parse_token_response(bearer).is_ok_and(|response| response.id_token.is_some()));
        let missing_id_token = br#"{"access_token":"a","token_type":"Bearer"}"#;
        assert!(
            parse_token_response(missing_id_token)
                .is_ok_and(|response| response.id_token.is_none())
        );
        let dpop = br#"{"access_token":"a","token_type":"DPoP","id_token":"t"}"#;
        assert!(matches!(
            parse_token_response(dpop),
            Err(OidcClientError::UnexpectedTokenType)
        ));
        // serde quotes a number found where a string belongs, so the unredacted error would
        // carry the sentinel; the client's error must keep only the position.
        let wrong_type = br#"{"access_token":"a","token_type":"Bearer","id_token":918273645}"#;
        let raw = serde_json::from_slice::<std::collections::HashMap<String, String>>(wrong_type);
        assert!(raw.is_err_and(|error| error.to_string().contains("918273645")));
        let error = match parse_token_response(wrong_type) {
            Err(error) => error,
            Ok(_) => return Err(anyhow::anyhow!("a non-string ID token must be refused")),
        };
        assert!(!format!("{error} {error:?}").contains("918273645"));
        assert!(matches!(
            error.into_account_error(),
            crate::features::accounts::error::AccountError::OidcTokenExchange(_)
        ));
        Ok(())
    }
}
