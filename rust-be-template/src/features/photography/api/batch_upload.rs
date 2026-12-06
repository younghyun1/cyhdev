use axum::{
    Extension,
    extract::{Multipart, State},
    http::StatusCode,
    response::IntoResponse,
};
use serde_derive::Deserialize;
use std::sync::Arc;
use tracing::warn;
use uuid::Uuid;

use crate::{
    dto::responses::{
        photography::batch_status_response::{BatchUploadItem, BatchUploadResponse},
        response_data::http_resp,
    },
    errors::code_error::{CodeError, CodeErrorResp, HandlerResponse, code_err},
    features::photography::{
        domain::photograph::PhotographContext,
        service::{
            batch_upload::{
                BatchMetadata, MAX_FILE_SIZE_BYTES, MAX_FILES_PER_BATCH, StagedBatchFile,
            },
            source_kind::{DeclaredSource, PhotographSourceError, thumbnail_source_format},
        },
    },
    init::state::ServerState,
    util::{
        image::batch_pipeline::BatchStagingDir,
        media::{
            image_upload::MAX_THUMBNAIL_SOURCE_BYTES,
            staged_upload::{read_bounded_text_field, stream_field_to_file},
        },
        time::now::tokio_now,
    },
};

use super::error::map_source_error;

const MAX_BATCH_META_BYTES: usize = 256 * 1024;
const MAX_CONTEXT_BYTES: usize = 128;

/// One staged file while later parts of the request may still complete it.
struct ReceivedFile {
    item_id: Uuid,
    file_name: Option<String>,
    size_bytes: u64,
    source: DeclaredSource,
}

#[derive(Deserialize)]
struct BatchMetaEntry {
    comment: Option<String>,
    lat: Option<f64>,
    lon: Option<f64>,
}

#[utoipa::path(post, path = "/api/photographs/batch-upload", tag = "photography", request_body(content_type = "multipart/form-data"),
responses((status = 202, body = BatchUploadResponse), (status = 400, body = CodeErrorResp), (status = 401, body = CodeErrorResp), (status = 403, body = CodeErrorResp), (status = 500, body = CodeErrorResp)))]
pub async fn batch_upload(
    Extension(user_id): Extension<Uuid>,
    State(state): State<Arc<ServerState>>,
    mut multipart: Multipart,
) -> HandlerResponse<impl IntoResponse> {
    let start = tokio_now();
    let batch_id = Uuid::now_v7();
    // Dropping the staging directory on any early return removes it.
    let staging = BatchStagingDir::create()
        .await
        .map_err(|error| code_err(CodeError::FILE_UPLOAD_ERROR, error))?;
    let mut files: Vec<ReceivedFile> = Vec::new();
    let mut metadata = None;
    let mut context = PhotographContext::Photography;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|error| code_err(CodeError::FILE_UPLOAD_ERROR, error))?
    {
        match field.name().map(str::to_owned).as_deref() {
            Some("files") | Some("file") => {
                if files.len() >= MAX_FILES_PER_BATCH {
                    return Err(code_err(
                        CodeError::BATCH_TOO_MANY_FILES,
                        format!("maximum {MAX_FILES_PER_BATCH} files per batch"),
                    ));
                }
                let file_name = field.file_name().map(str::to_owned);
                let source = DeclaredSource::from_file_type(field.content_type())
                    .map_err(map_source_error)?;
                let item_id = Uuid::now_v7();
                let file = staging
                    .open_item(item_id)
                    .await
                    .map_err(|error| code_err(CodeError::FILE_UPLOAD_ERROR, error))?;
                let size_bytes = stream_field_to_file(field, file, MAX_FILE_SIZE_BYTES)
                    .await
                    .map_err(|error| code_err(CodeError::FILE_UPLOAD_ERROR, error))?;
                files.push(ReceivedFile {
                    item_id,
                    file_name,
                    size_bytes,
                    source,
                });
            }
            // Rendered image for the thumbnail of the AVIF file sent just
            // before it. Position is the pairing: only an AVIF file that is
            // still waiting for its thumbnail image accepts one.
            Some("thumbnail") => {
                let thumbnail_format =
                    thumbnail_source_format(field.content_type()).map_err(map_source_error)?;
                let Some(owner) = files.last_mut() else {
                    return Err(map_source_error(
                        PhotographSourceError::ThumbnailWithoutAvif,
                    ));
                };
                owner.source = owner
                    .source
                    .with_thumbnail((), thumbnail_format)
                    .map_err(map_source_error)?;
                let file = staging
                    .open_thumbnail_source(owner.item_id)
                    .await
                    .map_err(|error| code_err(CodeError::FILE_UPLOAD_ERROR, error))?;
                stream_field_to_file(field, file, MAX_THUMBNAIL_SOURCE_BYTES)
                    .await
                    .map_err(|error| code_err(CodeError::FILE_UPLOAD_ERROR, error))?;
            }
            Some("meta") => {
                let text = read_bounded_text_field(field, MAX_BATCH_META_BYTES)
                    .await
                    .map_err(|error| code_err(CodeError::FILE_UPLOAD_ERROR, error))?;
                let parsed = serde_json::from_str::<Vec<BatchMetaEntry>>(&text)
                    .map_err(|error| code_err(CodeError::INVALID_REQUEST, error))?;
                metadata = Some(
                    parsed
                        .into_iter()
                        .map(|value| BatchMetadata {
                            comment: value.comment,
                            latitude: value.lat,
                            longitude: value.lon,
                        })
                        .collect(),
                );
            }
            Some("context") | Some("photograph_context") => {
                let text = read_bounded_text_field(field, MAX_CONTEXT_BYTES)
                    .await
                    .map_err(|error| code_err(CodeError::FILE_UPLOAD_ERROR, error))?;
                context = PhotographContext::parse(&text).ok_or_else(|| {
                    code_err(CodeError::INVALID_REQUEST, "Invalid photograph context")
                })?;
            }
            Some(other) => warn!(%user_id, field = other, "Ignored unexpected batch field"),
            None => warn!(%user_id, "Ignored unnamed batch field"),
        }
    }
    let metadata =
        metadata.ok_or_else(|| code_err(CodeError::INVALID_REQUEST, "Missing meta field"))?;
    // The stream has ended, so an AVIF still waiting for its thumbnail image
    // will never get one.
    let files = files
        .into_iter()
        .map(|file| {
            Ok(StagedBatchFile {
                item_id: file.item_id,
                file_name: file.file_name,
                kind: file.source.settle()?,
                size_bytes: file.size_bytes,
            })
        })
        .collect::<Result<Vec<_>, PhotographSourceError>>()
        .map_err(map_source_error)?;
    let accepted = state
        .photography_service()
        .accept_batch(user_id, batch_id, context, staging, files, metadata)
        .await
        .map_err(super::error::map_photography_error)?;
    Ok((
        StatusCode::ACCEPTED,
        http_resp(
            BatchUploadResponse {
                batch_id: accepted.batch_id,
                total: accepted.total,
                items: accepted
                    .items
                    .into_iter()
                    .map(|item| BatchUploadItem {
                        item_id: item.item_id,
                        file_name: item.file_name,
                    })
                    .collect(),
            },
            (),
            start,
        ),
    ))
}
