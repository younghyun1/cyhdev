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
    features::wasm::domain::metadata::ModuleTextField,
    init::state::ServerState,
    util::{extract::bounded_json::BoundedJson, time::now::tokio_now},
};

use super::error::{WasmMutation, map_wasm_error};

/// Longest JSON form of one byte of text: a control character written `\u0001`.
/// Both fields only need visible content somewhere, so the rest may be such characters.
const MAX_ESCAPED_BYTES_PER_BYTE: usize = 6;
/// Field names, quotes, braces and separators, with room for whitespace.
const ENVELOPE_BYTES: usize = 1024;

/// Byte ceiling for a metadata edit: the largest title and description with
/// every byte escaped at its longest, about 388 KiB, so no valid edit is
/// refused. The router's default body limit is sized for bundle uploads and
/// would let this route buffer a body hundreds of times larger.
const METADATA_JSON_MAX_BYTES: usize = MAX_ESCAPED_BYTES_PER_BYTE
    * (ModuleTextField::Title.max_bytes() + ModuleTextField::Description.max_bytes())
    + ENVELOPE_BYTES;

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

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        extract::FromRequest,
        http::{HeaderValue, Request, header::CONTENT_TYPE},
    };

    use super::METADATA_JSON_MAX_BYTES;
    use crate::{
        dto::requests::wasm_module::UpdateWasmModuleRequest,
        features::wasm::domain::metadata::ModuleTextField,
        util::extract::bounded_json::BoundedJson,
    };

    /// Visible text padded to `bytes` with a control character, which JSON writes as
    /// the six bytes `\u0001`: the largest escaped form of any one byte of text.
    fn worst_case_text(bytes: usize) -> String {
        format!("v{}", "\u{1}".repeat(bytes - 1))
    }

    #[tokio::test]
    async fn the_largest_valid_edit_fits_after_escaping() -> Result<(), String> {
        let title = worst_case_text(ModuleTextField::Title.max_bytes());
        let description = worst_case_text(ModuleTextField::Description.max_bytes());
        // Both values are accepted by the rule every write applies.
        if ModuleTextField::Title
            .replacement(Some(title.clone()))
            .is_err()
            || ModuleTextField::Description
                .replacement(Some(description.clone()))
                .is_err()
        {
            return Err("the worst-case fields are not valid".to_owned());
        }
        let body = serde_json::json!({
            "wasm_module_title": title,
            "wasm_module_description": description,
        })
        .to_string();
        let mut request = Request::new(Body::from(body));
        request
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        let parsed = BoundedJson::<UpdateWasmModuleRequest, METADATA_JSON_MAX_BYTES>::from_request(
            request,
            &(),
        )
        .await;
        match parsed {
            Ok(BoundedJson(edit))
                if edit.wasm_module_description.as_deref() == Some(description.as_str()) =>
            {
                Ok(())
            }
            Ok(_) => Err("the description did not round-trip".to_owned()),
            Err(error) => Err(format!("a valid edit was refused: {error}")),
        }
    }
}
