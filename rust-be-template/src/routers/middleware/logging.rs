use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, LazyLock},
};

use axum::{
    body::Body,
    extract::{ConnectInfo, State},
    http::{HeaderMap, HeaderValue, Request, Response, StatusCode},
    middleware::Next,
};
use jiff::Timestamp;
use tokio::time::Instant;
use tracing::Level;
use uuid::Uuid;

use crate::{
    build_info::{AXUM_SERVER_NAME, BUILD_TIME_UTC, RUSTC_VERSION},
    errors::code_error::CodeErrorLogContext,
    init::state::{DeploymentEnvironment, ServerState},
    routers::middleware::is_logged_in::AuthSession,
    util::extract::client_ip::extract_client_ip,
};

/// `x-server-name` value. The name is fixed at build time, so it is validated once
/// instead of being looked up and formatted for every response.
static SERVER_NAME_HEADER: LazyLock<HeaderValue> = LazyLock::new(|| {
    match HeaderValue::from_str(&AXUM_SERVER_NAME) {
        Ok(header_value) => header_value,
        Err(e) => {
            tracing::warn!(error = %e, value = %*AXUM_SERVER_NAME, "Failed to build x-server-name header");
            HeaderValue::from_static("unknown")
        }
    }
});

#[derive(Debug, Clone)]
pub struct RequestLogContext {
    pub request_id: String,
    pub received_at: jiff::Timestamp,
    pub client_ip: Option<IpAddr>,
}

#[derive(Debug, Clone)]
struct RequestActor {
    user_id: Uuid,
    user_name: Arc<str>,
    role_type: crate::features::accounts::domain::role::RoleType,
}

impl From<&AuthSession> for RequestActor {
    fn from(auth_session: &AuthSession) -> Self {
        Self {
            user_id: auth_session.user_id,
            user_name: Arc::clone(&auth_session.user_name),
            role_type: auth_session.role_type,
        }
    }
}

struct CompletedRequestLog<'a> {
    request_id: &'a str,
    method: &'a axum::http::Method,
    path: &'a str,
    client_ip: Option<IpAddr>,
    actor: Option<RequestActor>,
    status: StatusCode,
    duration: std::time::Duration,
    error_context: Option<CodeErrorLogContext>,
}

macro_rules! log_request_completion {
    ($level:expr_2021, request_id = $request_id:expr_2021, method = $method:expr_2021, path = $path:expr_2021, client_ip = $client_ip:expr_2021, actor = $actor:expr_2021, status_code = $status_code:expr_2021, duration = $duration:expr_2021, error_code = $error_code:expr_2021, message = $message:expr_2021, detail = $detail:expr_2021) => {
        match $level {
            Level::ERROR => tracing::error!(event = "request_completed", request_id = %$request_id, method = %$method, path = %$path, client_ip = ?$client_ip, user_id = ?$actor.as_ref().map(|actor| actor.user_id), user_name = ?$actor.as_ref().map(|actor| &*actor.user_name), role_type = ?$actor.as_ref().map(|actor| actor.role_type), status_code = %$status_code, duration = ?$duration, error_code = ?$error_code, message = ?$message, detail = ?$detail),
            Level::WARN => tracing::warn!(event = "request_completed", request_id = %$request_id, method = %$method, path = %$path, client_ip = ?$client_ip, user_id = ?$actor.as_ref().map(|actor| actor.user_id), user_name = ?$actor.as_ref().map(|actor| &*actor.user_name), role_type = ?$actor.as_ref().map(|actor| actor.role_type), status_code = %$status_code, duration = ?$duration, error_code = ?$error_code, message = ?$message, detail = ?$detail),
            Level::INFO => tracing::info!(event = "request_completed", request_id = %$request_id, method = %$method, path = %$path, client_ip = ?$client_ip, user_id = ?$actor.as_ref().map(|actor| actor.user_id), user_name = ?$actor.as_ref().map(|actor| &*actor.user_name), role_type = ?$actor.as_ref().map(|actor| actor.role_type), status_code = %$status_code, duration = ?$duration, error_code = ?$error_code, message = ?$message, detail = ?$detail),
            Level::DEBUG => tracing::debug!(event = "request_completed", request_id = %$request_id, method = %$method, path = %$path, client_ip = ?$client_ip, user_id = ?$actor.as_ref().map(|actor| actor.user_id), user_name = ?$actor.as_ref().map(|actor| &*actor.user_name), role_type = ?$actor.as_ref().map(|actor| actor.role_type), status_code = %$status_code, duration = ?$duration, error_code = ?$error_code, message = ?$message, detail = ?$detail),
            Level::TRACE => tracing::trace!(event = "request_completed", request_id = %$request_id, method = %$method, path = %$path, client_ip = ?$client_ip, user_id = ?$actor.as_ref().map(|actor| actor.user_id), user_name = ?$actor.as_ref().map(|actor| &*actor.user_name), role_type = ?$actor.as_ref().map(|actor| actor.role_type), status_code = %$status_code, duration = ?$duration, error_code = ?$error_code, message = ?$message, detail = ?$detail),
        }
    };
}

pub async fn log_middleware(
    State(state): State<Arc<ServerState>>,
    ConnectInfo(info): ConnectInfo<SocketAddr>,
    mut request: Request<Body>,
    next: Next,
) -> Response<Body> {
    let start = Instant::now();
    let now = Timestamp::now(); // earliest possible timestamp of server-received request

    state.server_status_service().record_response();

    let method = request.method().clone();
    let path = request.uri().path().to_owned();

    let client_ip = extract_client_ip(request.headers(), info);
    let request_id = request_id_from_headers(request.headers());

    match state.get_deployment_environment() {
        DeploymentEnvironment::Local
        | DeploymentEnvironment::Staging
        | DeploymentEnvironment::Dev => (),
        DeploymentEnvironment::Prod => {
            state.visitor_service().enqueue(client_ip).await;
        }
    }

    request.extensions_mut().insert(now);
    request.extensions_mut().insert(RequestLogContext {
        request_id: request_id.clone(),
        received_at: now,
        client_ip,
    });

    let mut response = next.run(request).await;
    add_server_headers(&mut response, &request_id);

    let duration = start.elapsed();
    let status = response.status();
    let error_context = response.extensions().get::<CodeErrorLogContext>().cloned();
    let actor = response
        .extensions()
        .get::<AuthSession>()
        .map(RequestActor::from);
    log_completed_request(CompletedRequestLog {
        request_id: &request_id,
        method: &method,
        path: &path,
        client_ip,
        actor,
        status,
        duration,
        error_context,
    });

    response
}

fn request_id_from_headers(headers: &HeaderMap) -> String {
    match headers.get("x-request-id") {
        Some(value) if value.as_bytes().len() == 36 => value
            .to_str()
            .ok()
            .and_then(|value| Uuid::parse_str(value).ok())
            .map_or_else(|| Uuid::now_v7().to_string(), |value| value.to_string()),
        Some(_) | None => Uuid::now_v7().to_string(),
    }
}

fn add_server_headers(response: &mut Response<Body>, request_id: &str) {
    let headers = response.headers_mut();

    headers.insert(
        "x-server-built-time",
        HeaderValue::from_static(BUILD_TIME_UTC),
    );
    headers.insert("x-server-name", SERVER_NAME_HEADER.clone());
    headers.insert(
        "x-server-rust-version",
        HeaderValue::from_static(RUSTC_VERSION),
    );
    match HeaderValue::from_str(request_id) {
        Ok(header_value) => {
            headers.insert("x-request-id", header_value);
        }
        Err(e) => {
            tracing::warn!(error = %e, request_id = %request_id, "Failed to build x-request-id header");
        }
    }
}

fn log_completed_request(completed: CompletedRequestLog<'_>) {
    // Formatted by the subscriber only when the event's level is enabled.
    let duration = completed.duration;
    match completed.error_context {
        Some(context) => {
            log_request_completion!(
                context.log_level,
                request_id = completed.request_id,
                method = completed.method,
                path = completed.path,
                client_ip = completed.client_ip,
                actor = completed.actor,
                status_code = context.status_code.as_u16(),
                duration = duration,
                error_code = Some(context.error_code),
                message = Some(context.message.as_str()),
                detail = Some(context.detail.as_str())
            );
        }
        None => {
            let level = if completed.status.is_server_error() {
                Level::ERROR
            } else if completed.status.is_client_error() {
                Level::WARN
            } else {
                Level::INFO
            };
            log_request_completion!(
                level,
                request_id = completed.request_id,
                method = completed.method,
                path = completed.path,
                client_ip = completed.client_ip,
                actor = completed.actor,
                status_code = completed.status.as_u16(),
                duration = duration,
                error_code = Option::<u8>::None,
                message = Option::<&str>::None,
                detail = Option::<&str>::None
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::Response,
        response::IntoResponse,
    };

    use super::add_server_headers;
    use crate::{build_info::AXUM_SERVER_NAME, features::server_status::api::http::healthcheck};

    #[tokio::test]
    async fn header_and_healthcheck_report_the_same_server_name()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut response = Response::new(Body::empty());
        add_server_headers(&mut response, "0190a8c4-6f2e-7b1a-9c3d-5e4f3a2b1c0d");
        let header = response
            .headers()
            .get("x-server-name")
            .and_then(|value| value.to_str().ok());
        assert_eq!(header, Some(AXUM_SERVER_NAME.as_str()));
        // Name, one space, version: the form the header has always used.
        assert!(matches!(
            AXUM_SERVER_NAME.split_once(' '),
            Some(("axum", version)) if !version.is_empty() && !version.contains(' ')
        ));

        let body = to_bytes(healthcheck().await.into_response().into_body(), 4096).await?;
        let body: serde_json::Value = serde_json::from_slice(&body)?;
        assert_eq!(body["axum_version"].as_str(), header);
        Ok(())
    }
}
