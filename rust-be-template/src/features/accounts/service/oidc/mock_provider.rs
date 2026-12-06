//! Local OpenID Provider for end-to-end tests: discovery, JWKS, and a token endpoint that
//! checks client authentication and PKCE before it issues a signed ID token.
//!
//! It serves plain HTTP on 127.0.0.1, which the client accepts only because the test
//! configuration allows loopback HTTP. Its request handlers live in `mock_provider_routes`.

use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::Url;
use tokio::sync::Mutex;

use super::{
    config::OidcConfig, discovery::ConfiguredIssuer, mock_provider_routes::routes,
    test_keys::TestKeys, token::ClientSecret,
};

pub(super) const CLIENT_ID: &str = "e2e client:1";
pub(super) const CLIENT_SECRET: &str = "s3cret value/+:";
pub(super) const REDIRECT_URI: &str = "https://app.example.test/api/auth/oidc/callback";
pub(super) const SUBJECT: &str = "e2e-subject";
pub(super) const ACCESS_TOKEN: &str = "e2e-access-token";

/// The Basic credentials RFC 6749 section 2.3.1 makes of [`CLIENT_ID`] and [`CLIENT_SECRET`]:
/// each form-encoded, then joined by a colon and base64-encoded.
pub(super) fn expected_basic_authorization() -> String {
    format!(
        "Basic {}",
        STANDARD.encode("e2e+client%3A1:s3cret+value%2F%2B%3A")
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Signer {
    Rsa(&'static str),
    Ec(&'static str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Endpoint {
    Discovery,
    Jwks,
    Token,
}

/// A failure the mock provider can inject at one endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Fault {
    /// A body one byte over the client's limit, with its length declared up front.
    OversizedDeclared,
    /// An over-limit body streamed without a length, so only the running count can stop it.
    OversizedStreamed,
    /// A 302 to another HTTPS host, which the client must not follow.
    Redirect,
    ServerError,
}

pub(super) struct Behavior {
    /// Issuer the discovery document claims; the provider's own base URL when absent.
    pub(super) claimed_issuer: Option<String>,
    pub(super) auth_methods: Option<Vec<&'static str>>,
    pub(super) published: Vec<Signer>,
    pub(super) signer: Signer,
    pub(super) fault: Option<(Endpoint, Fault)>,
}

impl Default for Behavior {
    fn default() -> Self {
        Self {
            claimed_issuer: None,
            auth_methods: None,
            published: vec![Signer::Rsa("rsa-1"), Signer::Ec("ec-1")],
            signer: Signer::Rsa("rsa-1"),
            fault: None,
        }
    }
}

pub(super) struct RecordedTokenRequest {
    pub(super) authorization: Option<String>,
    pub(super) form: HashMap<String, String>,
}

/// State the request handlers share with the test.
pub(super) struct Shared {
    pub(super) base: String,
    pub(super) keys: TestKeys,
    pub(super) behavior: Mutex<Behavior>,
    /// Authorization code to the nonce and PKCE challenge it was issued for.
    pub(super) codes: Mutex<HashMap<String, (String, String)>>,
    pub(super) token_requests: Mutex<Vec<RecordedTokenRequest>>,
    pub(super) jwks_requests: AtomicUsize,
}

pub(super) struct MockProvider {
    shared: Arc<Shared>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for MockProvider {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl MockProvider {
    pub(super) async fn start(behavior: Behavior) -> anyhow::Result<Self> {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let shared = Arc::new(Shared {
            base: format!("http://{}", listener.local_addr()?),
            keys: TestKeys::new()?,
            behavior: Mutex::new(behavior),
            codes: Mutex::new(HashMap::new()),
            token_requests: Mutex::new(Vec::new()),
            jwks_requests: AtomicUsize::new(0),
        });
        let router = routes(Arc::clone(&shared));
        let server = tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, router).await {
                tracing::error!(%error, "mock OpenID Provider stopped");
            }
        });
        Ok(Self { shared, server })
    }

    /// The issuer, a bare host without a trailing slash, as many real providers publish.
    pub(super) fn issuer(&self) -> &str {
        &self.shared.base
    }

    pub(super) fn config(&self) -> anyhow::Result<OidcConfig> {
        Ok(OidcConfig {
            provider_name: Arc::from("Mock provider"),
            issuer: ConfiguredIssuer::new(self.shared.base.clone(), Url::parse(&self.shared.base)?),
            client_id: CLIENT_ID.to_owned(),
            client_secret: Some(ClientSecret::new(CLIENT_SECRET.to_owned())),
            redirect_url: REDIRECT_URI.to_owned(),
            allow_loopback_http: true,
        })
    }

    pub(super) async fn update(&self, change: impl FnOnce(&mut Behavior)) {
        change(&mut *self.shared.behavior.lock().await);
    }

    /// Plays the user's visit to the authorization endpoint: checks the request and returns
    /// the state to echo and a fresh code bound to its nonce and PKCE challenge.
    pub(super) async fn authorize(
        &self,
        authorization_url: &str,
    ) -> anyhow::Result<(String, String)> {
        let url = Url::parse(authorization_url)?;
        let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
        let get = |name: &str| match query.get(name) {
            Some(value) => Ok(value.clone()),
            None => Err(anyhow::anyhow!("authorization request lacks {name}")),
        };
        let expected = [
            ("response_type", "code"),
            ("client_id", CLIENT_ID),
            ("redirect_uri", REDIRECT_URI),
            ("scope", "openid email"),
            ("code_challenge_method", "S256"),
        ];
        for (name, value) in expected {
            if get(name)? != value {
                return Err(anyhow::anyhow!("authorization request has a wrong {name}"));
            }
        }
        let mut codes = self.shared.codes.lock().await;
        let code = format!("code-{}", codes.len());
        codes.insert(code.clone(), (get("nonce")?, get("code_challenge")?));
        Ok((get("state")?, code))
    }

    pub(super) async fn take_token_requests(&self) -> Vec<RecordedTokenRequest> {
        std::mem::take(&mut *self.shared.token_requests.lock().await)
    }

    /// How many JWKS requests the provider has answered, including the one at startup.
    pub(super) fn jwks_requests(&self) -> usize {
        self.shared.jwks_requests.load(Ordering::SeqCst)
    }
}
