use std::{error::Error, net::SocketAddr, sync::Arc};

use axum::{
    Extension, Router,
    extract::Request,
    http::StatusCode,
    middleware::{Next, from_fn, from_fn_with_state},
    response::Response,
    routing::get,
};
use reqwest::{Client, header};
use uuid::Uuid;

use super::{AuthenticatedUser, auth_middleware};
use crate::{
    features::accounts::{
        domain::{
            account::LoginAccount,
            role::RoleType,
            session::{SESSION_COOKIE_NAME, SessionToken},
        },
        service::session_service::SessionService,
    },
    routers::middleware::is_logged_in::ResolvedSession,
};

type TestResult = Result<(), Box<dyn Error>>;

fn account(is_email_verified: bool) -> LoginAccount {
    LoginAccount {
        user_id: Uuid::new_v4(),
        user_name: "auth-middleware-test".to_owned(),
        password_hash: "unused-in-middleware-tests".to_owned(),
        is_email_verified,
        country: 840,
        language: 1,
    }
}

fn cookie(token: &SessionToken) -> String {
    format!("{SESSION_COOKIE_NAME}={}", token.expose())
}

/// Reports the typed identity next to whatever bare `Uuid` the request carries.
async fn identities(user: AuthenticatedUser, Extension(bare_id): Extension<Uuid>) -> String {
    format!("{} {:?} {bare_id}", user.user_id, user.role_type)
}

async fn serve(router: Router) -> Result<SocketAddr, Box<dyn Error>> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let address = listener.local_addr()?;
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok(address)
}

/// Stands in for the outer session middleware by publishing its verdict.
fn publish(router: Router, resolved: ResolvedSession) -> Router {
    router.layer(from_fn(move |mut request: Request, next: Next| {
        let resolved = resolved.clone();
        async move {
            request.extensions_mut().insert(resolved);
            let response: Response = next.run(request).await;
            response
        }
    }))
}

#[tokio::test]
async fn typed_identity_survives_an_unrelated_uuid_extension() -> TestResult {
    let sessions = Arc::new(SessionService::new());
    let account = account(true);
    let token = sessions
        .create(&account, RoleType::User, None, None)
        .await?;
    // A layer between the session check and the handler stores its own `Uuid`.
    let unrelated = Uuid::new_v4();
    let router = Router::new()
        .route("/identities", get(identities))
        .layer(Extension(unrelated))
        .layer(from_fn_with_state(Arc::clone(&sessions), auth_middleware));
    let origin = format!("http://{}", serve(router).await?);
    let client = Client::new();

    let response = client
        .get(format!("{origin}/identities"))
        .header(header::COOKIE, cookie(&token))
        .send()
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    // The bare value now names the other layer's identifier; the typed one does not move.
    assert_eq!(
        response.text().await?,
        format!("{} {:?} {unrelated}", account.user_id, RoleType::User)
    );

    let anonymous = client.get(format!("{origin}/identities")).send().await?;
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
async fn a_published_session_verdict_is_final_and_needs_no_cookie() -> TestResult {
    let sessions = Arc::new(SessionService::new());
    let account = account(true);
    let token = sessions
        .create(&account, RoleType::Younghyun, None, None)
        .await?;
    let session = match sessions.lookup(token.expose()).await {
        Some(session) => session,
        None => return Err("created session was not found".into()),
    };
    let protected = || {
        Router::new()
            .route(
                "/me",
                get(|user: AuthenticatedUser| async move {
                    format!("{} {:?}", user.user_id, user.role_type)
                }),
            )
            .layer(from_fn_with_state(Arc::clone(&sessions), auth_middleware))
    };
    let client = Client::new();

    let active = publish(protected(), ResolvedSession::Active(session));
    let origin = format!("http://{}", serve(active).await?);
    let response = client.get(format!("{origin}/me")).send().await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.text().await?,
        format!("{} {:?}", account.user_id, RoleType::Younghyun)
    );

    // The outer middleware found no session; a cookie is not consulted again.
    let absent = publish(protected(), ResolvedSession::Absent);
    let origin = format!("http://{}", serve(absent).await?);
    let response = client
        .get(format!("{origin}/me"))
        .header(header::COOKIE, cookie(&token))
        .send()
        .await?;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
async fn unverified_sessions_and_unprotected_routes_are_refused() -> TestResult {
    let sessions = Arc::new(SessionService::new());
    let token = sessions
        .create(&account(false), RoleType::User, None, None)
        .await?;
    let router = Router::new()
        .route("/protected", get(|_: AuthenticatedUser| async { "ok" }))
        .layer(from_fn_with_state(Arc::clone(&sessions), auth_middleware))
        // Registered after the layer, so no session check runs in front of it.
        .route("/unprotected", get(|_: AuthenticatedUser| async { "ok" }));
    let origin = format!("http://{}", serve(router).await?);
    let client = Client::new();

    let unverified = client
        .get(format!("{origin}/protected"))
        .header(header::COOKIE, cookie(&token))
        .send()
        .await?;
    assert_eq!(unverified.status(), StatusCode::BAD_REQUEST);

    let unprotected = client
        .get(format!("{origin}/unprotected"))
        .header(header::COOKIE, cookie(&token))
        .send()
        .await?;
    assert_eq!(unprotected.status(), StatusCode::UNAUTHORIZED);
    Ok(())
}
