//! Local OpenID Provider for end-to-end tests: discovery, JWKS, and a token endpoint that
//! checks client authentication and PKCE before it issues a signed ID token.
//!
//! It serves plain HTTP on 127.0.0.1, which the client accepts only because the test
//! configuration allows loopback HTTP.

use std::{collections::HashMap, net::Ipv4Addr, sync::Arc};

use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::Url;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::{
    authorization::pkce_challenge,
    config::OidcConfig,
    discovery::ConfiguredIssuer,
    http_client::MAX_OIDC_RESPONSE_BYTES,
    test_keys::{TestKeys, access_token_hash},
    token::ClientSecret,
};

pub(super) const CLIENT_ID: &str = "e2e client:1";
pub(super) const CLIENT_SECRET: &str = "s3cret value/+:";
pub(super) const REDIRECT_URI: &str = "https://app.example.test/api/auth/oidc/callback";
pub(super) const SUBJECT: &str = "e2e-subject";
const ACCESS_TOKEN: &str = "e2e-access-token";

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

pub(super) struct Behavior {
    /// Issuer the discovery document claims; the provider's own base URL when absent.
    pub(super) claimed_issuer: Option<String>,
    pub(super) auth_methods: Option<Vec<&'static str>>,
    pub(super) published: Vec<Signer>,
    pub(super) signer: Signer,
    pub(super) oversized: Option<Endpoint>,
}

impl Default for Behavior {
    fn default() -> Self {
        Self {
            claimed_issuer: None,
            auth_methods: None,
            published: vec![Signer::Rsa("rsa-1"), Signer::Ec("ec-1")],
            signer: Signer::Rsa("rsa-1"),
            oversized: None,
        }
    }
}

pub(super) struct RecordedTokenRequest {
    pub(super) authorization: Option<String>,
    pub(super) form: HashMap<String, String>,
}

struct Shared {
    base: String,
    keys: TestKeys,
    behavior: Mutex<Behavior>,
    /// Authorization code to the nonce and PKCE challenge it was issued for.
    codes: Mutex<HashMap<String, (String, String)>>,
    token_requests: Mutex<Vec<RecordedTokenRequest>>,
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
        });
        let router = Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/jwks", get(jwks))
            .route("/token", post(token))
            .with_state(Arc::clone(&shared));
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
        let code = format!("code-{}", self.shared.codes.lock().await.len());
        self.shared
            .codes
            .lock()
            .await
            .insert(code.clone(), (get("nonce")?, get("code_challenge")?));
        Ok((get("state")?, code))
    }

    pub(super) async fn take_token_requests(&self) -> Vec<RecordedTokenRequest> {
        std::mem::take(&mut *self.shared.token_requests.lock().await)
    }
}

fn oversized_body() -> Response {
    // Streamed without a length header, so only the client's running count can stop it.
    let chunk = axum::body::Bytes::from(vec![b' '; 64 * 1024]);
    let chunks = MAX_OIDC_RESPONSE_BYTES / chunk.len() + 1;
    let stream = futures_util::stream::iter(
        (0..chunks).map(move |_| Ok::<_, std::io::Error>(chunk.clone())),
    );
    (
        [(header::CONTENT_TYPE, "application/json")],
        Body::from_stream(stream),
    )
        .into_response()
}

async fn discovery(State(shared): State<Arc<Shared>>) -> Response {
    let behavior = shared.behavior.lock().await;
    if behavior.oversized == Some(Endpoint::Discovery) {
        return (
            [(header::CONTENT_TYPE, "application/json")],
            vec![b' '; MAX_OIDC_RESPONSE_BYTES + 1],
        )
            .into_response();
    }
    let base = &shared.base;
    let issuer = match &behavior.claimed_issuer {
        Some(issuer) => issuer.clone(),
        None => base.clone(),
    };
    let mut document = json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{base}/authorize"),
        "token_endpoint": format!("{base}/token"),
        "jwks_uri": format!("{base}/jwks"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["RS256", "ES256"],
    });
    if let Some(methods) = &behavior.auth_methods {
        document["token_endpoint_auth_methods_supported"] = json!(methods);
    }
    Json(document).into_response()
}

async fn jwks(State(shared): State<Arc<Shared>>) -> Response {
    let behavior = shared.behavior.lock().await;
    if behavior.oversized == Some(Endpoint::Jwks) {
        return (
            [(header::CONTENT_TYPE, "application/jwk-set+json")],
            vec![b' '; MAX_OIDC_RESPONSE_BYTES + 1],
        )
            .into_response();
    }
    let keys: Vec<Value> = behavior
        .published
        .iter()
        .map(|signer| match signer {
            Signer::Rsa(key_id) => shared.keys.rsa_jwk(key_id),
            Signer::Ec(key_id) => shared.keys.ec_jwk(key_id),
        })
        .collect();
    Json(json!({ "keys": keys })).into_response()
}

async fn token(State(shared): State<Arc<Shared>>, headers: HeaderMap, body: String) -> Response {
    let form: HashMap<String, String> = form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let authorization = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    shared
        .token_requests
        .lock()
        .await
        .push(RecordedTokenRequest {
            authorization: authorization.clone(),
            form: form.clone(),
        });
    let behavior = shared.behavior.lock().await;
    if behavior.oversized == Some(Endpoint::Token) {
        return oversized_body();
    }
    let basic = format!(
        "Basic {}",
        STANDARD.encode("e2e+client%3A1:s3cret+value%2F%2B%3A")
    );
    let field = |name: &str| form.get(name).map(String::as_str);
    let authenticated = authorization.as_deref() == Some(basic.as_str())
        || (authorization.is_none()
            && field("client_id") == Some(CLIENT_ID)
            && field("client_secret") == Some(CLIENT_SECRET));
    let issued = match field("code") {
        Some(code) => shared.codes.lock().await.remove(code),
        None => None,
    };
    let (nonce, challenge) = match issued {
        Some(issued) if authenticated => issued,
        _ => return invalid_grant(),
    };
    if field("grant_type") != Some("authorization_code")
        || field("redirect_uri") != Some(REDIRECT_URI)
        || field("code_verifier").map(pkce_challenge) != Some(challenge)
    {
        return invalid_grant();
    }
    let now = jiff::Timestamp::now().as_second();
    let claims = json!({
        "iss": shared.base, "sub": SUBJECT, "aud": CLIENT_ID, "exp": now + 300, "iat": now,
        "nonce": nonce, "email": "member@example.test", "email_verified": true,
        "at_hash": access_token_hash(ACCESS_TOKEN),
    });
    let jose_header = match behavior.signer {
        Signer::Rsa(key_id) => json!({"alg": "RS256", "kid": key_id, "typ": "JWT"}),
        Signer::Ec(key_id) => json!({"alg": "ES256", "kid": key_id, "typ": "JWT"}),
    };
    match shared.keys.sign(&jose_header, &claims) {
        Ok(id_token) => Json(json!({
            "access_token": ACCESS_TOKEN, "token_type": "Bearer", "expires_in": 300,
            "id_token": id_token,
        }))
        .into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn invalid_grant() -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"error": "invalid_grant"})),
    )
        .into_response()
}
