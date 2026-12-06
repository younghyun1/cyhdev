//! Request handlers of the mock OpenID Provider, including the faults tests inject.

use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
};

use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};

use super::{
    authorization::pkce_challenge,
    http_client::MAX_OIDC_RESPONSE_BYTES,
    mock_provider::{
        ACCESS_TOKEN, Behavior, CLIENT_ID, CLIENT_SECRET, Endpoint, Fault, REDIRECT_URI,
        RecordedTokenRequest, SUBJECT, Shared, Signer, expected_basic_authorization,
    },
    test_keys::access_token_hash,
};

pub(super) fn routes(shared: Arc<Shared>) -> Router {
    Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/jwks", get(jwks))
        .route("/token", post(token))
        .with_state(shared)
}

/// The response of the fault injected at `endpoint`, if one is.
fn injected(behavior: &Behavior, endpoint: Endpoint, media_type: &'static str) -> Option<Response> {
    let fault = match behavior.fault {
        Some((at, fault)) if at == endpoint => fault,
        _ => return None,
    };
    Some(match fault {
        Fault::OversizedDeclared => (
            [(header::CONTENT_TYPE, media_type)],
            vec![b' '; MAX_OIDC_RESPONSE_BYTES + 1],
        )
            .into_response(),
        Fault::OversizedStreamed => {
            let chunk = axum::body::Bytes::from(vec![b' '; 64 * 1024]);
            let chunks = MAX_OIDC_RESPONSE_BYTES / chunk.len() + 1;
            let stream = futures_util::stream::iter(
                (0..chunks).map(move |_| Ok::<_, std::io::Error>(chunk.clone())),
            );
            (
                [(header::CONTENT_TYPE, media_type)],
                Body::from_stream(stream),
            )
                .into_response()
        }
        Fault::Redirect => (
            StatusCode::FOUND,
            [(header::LOCATION, "https://elsewhere.example.test/moved")],
        )
            .into_response(),
        Fault::ServerError => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    })
}

async fn discovery(State(shared): State<Arc<Shared>>) -> Response {
    let behavior = shared.behavior.lock().await;
    if let Some(response) = injected(&behavior, Endpoint::Discovery, "application/json") {
        return response;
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
    shared.jwks_requests.fetch_add(1, Ordering::SeqCst);
    let behavior = shared.behavior.lock().await;
    if let Some(response) = injected(&behavior, Endpoint::Jwks, "application/jwk-set+json") {
        return response;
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
    if let Some(response) = injected(&behavior, Endpoint::Token, "application/json") {
        return response;
    }
    let field = |name: &str| form.get(name).map(String::as_str);
    let authenticated = authorization.as_deref() == Some(expected_basic_authorization().as_str())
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
