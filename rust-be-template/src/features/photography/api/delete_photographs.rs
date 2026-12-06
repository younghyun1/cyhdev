use super::error::map_deletion_error;
use crate::{
    dto::{
        requests::photography::delete_photographs_request::DeletePhotographsRequest,
        responses::{
            photography::delete_photographs_response::DeletePhotographsResponse,
            response_data::http_resp,
        },
    },
    errors::code_error::{CodeErrorResp, HandlerResponse},
    init::state::ServerState,
    util::{extract::bounded_json::BoundedJson, time::now::tokio_now},
};
use axum::{Extension, extract::State, response::IntoResponse};
use std::sync::Arc;
use uuid::Uuid;

/// Byte ceiling for a deletion request. The service accepts at most 1,000
/// identifiers, which take about 39 KB as JSON strings: hex digits and hyphens,
/// which no JSON encoder escapes. The router's default limit is sized for
/// uploads and would buffer and parse a far larger array before that cap is
/// applied.
const DELETE_PHOTOGRAPHS_JSON_MAX_BYTES: usize = 64 * 1024;

type DeletePhotographsJson =
    BoundedJson<DeletePhotographsRequest, DELETE_PHOTOGRAPHS_JSON_MAX_BYTES>;

#[utoipa::path(delete, path = "/api/photographs/delete", tag = "photography", request_body = DeletePhotographsRequest,
responses((status = 200, body = DeletePhotographsResponse), (status = 400, body = CodeErrorResp), (status = 401, body = CodeErrorResp), (status = 403, body = CodeErrorResp), (status = 413, body = CodeErrorResp), (status = 500, body = CodeErrorResp)))]
pub async fn delete_photographs(
    Extension(user_id): Extension<Uuid>,
    State(state): State<Arc<ServerState>>,
    BoundedJson(request): DeletePhotographsJson,
) -> HandlerResponse<impl IntoResponse> {
    let start = tokio_now();
    let report = state
        .photography_service()
        .delete_photographs(user_id, request.photograph_ids)
        .await
        .map_err(map_deletion_error)?;
    Ok(http_resp(
        DeletePhotographsResponse {
            deleted_count: report.deleted_count,
            s3_deleted_count: report.s3_deleted_count,
            cleanup_failure_count: report.cleanup_failure_count,
            cleanup_remaining_count: report.cleanup_remaining_count,
            unresolved_cleanup_count: report.unresolved_cleanup_count,
        },
        (),
        start,
    ))
}

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        extract::FromRequest,
        http::{HeaderValue, Request, StatusCode, header::CONTENT_TYPE},
    };
    use uuid::Uuid;

    use super::{DELETE_PHOTOGRAPHS_JSON_MAX_BYTES, DeletePhotographsJson};
    use crate::util::extract::bounded_json::BoundedJson;

    fn deletion_request(identifiers: usize) -> Request<Body> {
        let ids = (0..identifiers)
            .map(|_| format!("\"{}\"", Uuid::now_v7()))
            .collect::<Vec<_>>()
            .join(",");
        let mut request = Request::new(Body::from(format!("{{\"photograph_ids\":[{ids}]}}")));
        request
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        request
    }

    #[tokio::test]
    async fn the_largest_valid_deletion_fits_and_a_larger_body_is_refused() {
        let accepted = DeletePhotographsJson::from_request(deletion_request(1_000), &()).await;
        assert!(matches!(
            accepted,
            Ok(BoundedJson(request)) if request.photograph_ids.len() == 1_000
        ));

        // Each identifier takes 39 bytes, so this body is past the ceiling.
        let oversized = DELETE_PHOTOGRAPHS_JSON_MAX_BYTES / 39 + 1;
        let refused = DeletePhotographsJson::from_request(deletion_request(oversized), &()).await;
        assert!(matches!(
            refused,
            Err(error) if error.http_status_code == StatusCode::PAYLOAD_TOO_LARGE
        ));
    }
}
