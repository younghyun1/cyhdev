use std::sync::Arc;

use axum::{
    Extension,
    extract::{Path, State},
    response::IntoResponse,
};
use uuid::Uuid;

use crate::{
    dto::{
        requests::wasm_module::UpdateWasmModuleRequest,
        responses::{response_data::http_resp, wasm_module::WasmModuleItem},
    },
    errors::code_error::{CodeErrorResp, HandlerResponse},
    init::state::ServerState,
    util::{extract::bounded_json::BoundedJson, time::now::tokio_now},
};

use super::error::{WasmMutation, map_wasm_error};

/// Byte ceiling for a metadata edit: the largest description is 64 KiB, and
/// the rest leaves room for the title and for JSON escaping. The router's
/// default body limit is sized for bundle uploads and would let this route
/// buffer a body thousands of times larger than any valid edit.
const METADATA_JSON_MAX_BYTES: usize = 128 * 1024;

#[utoipa::path(
    patch,
    path = "/api/wasm-modules/{wasm_module_id}",
    tag = "wasm_module",
    params(("wasm_module_id" = Uuid, Path, description = "WASM module UUID")),
    request_body = UpdateWasmModuleRequest,
    responses(
        (status = 200, description = "WASM module updated", body = WasmModuleItem),
        (status = 400, description = "Blank or oversized title or description", body = CodeErrorResp),
        (status = 401, description = "Unauthorized", body = CodeErrorResp),
        (status = 403, description = "Forbidden", body = CodeErrorResp),
        (status = 404, description = "WASM module not found", body = CodeErrorResp),
        (status = 413, description = "Request body too large", body = CodeErrorResp),
        (status = 500, description = "Internal server error", body = CodeErrorResp)
    )
)]
pub async fn update_wasm_module(
    Extension(user_id): Extension<Uuid>,
    State(state): State<Arc<ServerState>>,
    Path(module_id): Path<Uuid>,
    BoundedJson(request): BoundedJson<UpdateWasmModuleRequest, METADATA_JSON_MAX_BYTES>,
) -> HandlerResponse<impl IntoResponse> {
    let start = tokio_now();
    let updated = state
        .wasm_service()
        .update_metadata(
            user_id,
            module_id,
            request.wasm_module_title,
            request.wasm_module_description,
        )
        .await
        .map_err(|error| map_wasm_error(error, WasmMutation::Update))?;
    Ok(http_resp(WasmModuleItem::from(updated), (), start))
}
