use super::{error::map_insertion_error, upload_request::read_upload};
use crate::{
    dto::responses::response_data::{Response as ApiResponse, http_resp},
    errors::code_error::{CodeError, CodeErrorResp, HandlerResponse, code_err},
    features::photography::domain::photograph::Photograph,
    init::state::ServerState,
    util::{media::detached::run_detached, time::now::tokio_now},
};
use axum::{
    Extension,
    extract::{Multipart, State},
};
use std::sync::Arc;
use uuid::Uuid;

#[utoipa::path(post, path = "/api/photographs/upload", tag = "photography", request_body(content_type = "multipart/form-data"),
responses((status = 200, body = Photograph), (status = 400, body = CodeErrorResp), (status = 401, body = CodeErrorResp), (status = 403, body = CodeErrorResp), (status = 500, body = CodeErrorResp)))]
pub async fn upload_photograph(
    Extension(user_id): Extension<Uuid>,
    State(state): State<Arc<ServerState>>,
    mut multipart: Multipart,
) -> HandlerResponse<ApiResponse<Photograph, ()>> {
    let start = tokio_now();
    let upload = read_upload(&mut multipart, user_id).await?;
    let service = state.photography_service();
    // Once objects reach the bucket the upload has to finish or compensate,
    // even if the client disconnects or the request deadline passes.
    let photograph = run_detached(async move { service.upload_photograph(user_id, upload).await })
        .await
        .map_err(|error| code_err(CodeError::JOIN_ERROR, error))?
        .map_err(map_insertion_error)?;
    Ok(http_resp(photograph, (), start))
}
