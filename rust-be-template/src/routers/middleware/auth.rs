//! Session enforcement for protected routes and the identity it publishes.

use std::sync::Arc;

use axum::{
    body::Body,
    extract::{FromRequestParts, Request, State},
    http::request::Parts,
    middleware::Next,
    response::IntoResponse,
};
use axum_extra::extract::CookieJar;
use uuid::Uuid;

use crate::{
    errors::code_error::{CodeError, CodeErrorResp, HandlerResponse, code_err},
    features::accounts::{
        domain::{
            role::RoleType,
            session::{SESSION_COOKIE_NAME, Session},
        },
        service::session_service::SessionService,
    },
    routers::middleware::is_logged_in::ResolvedSession,
};

/// The verified account a protected request acts as.
///
/// [`auth_middleware`] is its only writer. A request extension is keyed by type
/// alone, so a bare `Uuid` or `RoleType` can be replaced by any later layer that
/// stores another value of that type, such as a request identifier. This type has no
/// other producer, which makes it the value new readers should extract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuthenticatedUser {
    pub user_id: Uuid,
    pub role_type: RoleType,
}

impl<S> FromRequestParts<S> for AuthenticatedUser
where
    S: Send + Sync,
{
    type Rejection = CodeErrorResp;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        match parts.extensions.get::<Self>() {
            Some(user) => Ok(*user),
            // The route is not behind `auth_middleware`; refuse instead of guessing.
            None => Err(code_err(
                CodeError::UNAUTHORIZED_ACCESS,
                "Missing authenticated user in request",
            )),
        }
    }
}

pub async fn auth_middleware(
    State(sessions): State<Arc<SessionService>>,
    mut request: Request<Body>,
    next: Next,
) -> HandlerResponse<impl IntoResponse> {
    // Read the three fields through the borrow; the session itself is not copied.
    let published = match request.extensions().get::<ResolvedSession>() {
        Some(ResolvedSession::Active(session)) => Some(verified_user(session)),
        Some(ResolvedSession::Absent) => Some(Err(code_err(
            CodeError::UNAUTHORIZED_ACCESS,
            "Failed to retrieve session",
        ))),
        None => None,
    };
    let user = match published {
        Some(outcome) => outcome?,
        // No outer session middleware ran, as on the documentation routes. Only this
        // path needs the cookie, so only it pays for parsing the header.
        None => {
            let cookie_jar = CookieJar::from_headers(request.headers());
            verified_user(&lookup_session(&sessions, &cookie_jar).await?)?
        }
    };

    request.extensions_mut().insert(user);
    // Existing handlers still extract the bare values; both come from `user`.
    request.extensions_mut().insert(user.user_id);
    request.extensions_mut().insert(user.role_type);

    let response = next.run(request).await;

    Ok(response)
}

/// The identity of a session whose email address has been verified.
fn verified_user(session: &Session) -> HandlerResponse<AuthenticatedUser> {
    if !session.get_is_email_verified() {
        return Err(code_err(
            CodeError::EMAIL_NOT_VERIFIED,
            "Email is not verified".to_string(),
        ));
    }
    Ok(AuthenticatedUser {
        user_id: session.get_user_id(),
        role_type: session.get_role_type(),
    })
}

/// Resolves the session directly when no outer middleware already did.
async fn lookup_session(
    sessions: &SessionService,
    cookie_jar: &CookieJar,
) -> HandlerResponse<Session> {
    let session_token = match cookie_jar.get(SESSION_COOKIE_NAME) {
        Some(session_cookie) => session_cookie.value(),
        None => {
            return Err(code_err(
                CodeError::UNAUTHORIZED_ACCESS,
                "Session cookie is missing".to_string(),
            ));
        }
    };
    match sessions.lookup(session_token).await {
        Some(session) => Ok(session),
        None => Err(code_err(
            CodeError::UNAUTHORIZED_ACCESS,
            "Failed to retrieve session",
        )),
    }
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;
