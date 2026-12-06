//! Authenticated bounded multipart adapter for profile-picture uploads.

use std::{future::Future, sync::Arc};

use axum::{
    Extension,
    extract::{Multipart, State},
};
use tracing::{error, warn};
use uuid::Uuid;

use crate::{
    dto::responses::response_data::{Response as ApiResponse, http_resp},
    errors::code_error::{CodeError, CodeErrorResp, HandlerResponse, code_err},
    features::accounts::{
        error::AccountError, service::profile_picture_upload::ProfilePictureUploadError,
    },
    init::state::ServerState,
    util::{
        media::{
            detached::run_detached,
            image_upload::{has_file_extension, is_allowed_image_mime},
            staged_upload::{StageUploadError, StagedUpload, stage_file_field},
        },
        time::now::tokio_now,
    },
};

const MAX_PROFILE_PICTURE_BYTES: u64 = 10 * 1024 * 1024;

#[utoipa::path(post, path = "/api/user/upload-profile-picture", tag = "user",
    request_body(content_type = "multipart/form-data"),
    responses(
        (status = 200, description = "Profile picture uploaded successfully"),
        (status = 400, description = "Invalid upload payload", body = CodeErrorResp),
        (status = 401, description = "Unauthorized", body = CodeErrorResp),
        (status = 500, description = "Internal server error", body = CodeErrorResp)
    )
)]
pub async fn upload_profile_picture(
    Extension(user_id): Extension<Uuid>,
    State(state): State<Arc<ServerState>>,
    mut multipart: Multipart,
) -> HandlerResponse<ApiResponse<(), ()>> {
    let start = tokio_now();
    let upload = read_profile_picture(&mut multipart, user_id).await?;
    let service = state.account_service();
    finish_detached(async move { service.upload_profile_picture(user_id, upload).await }).await?;
    Ok(http_resp((), (), start))
}

/// Runs the profile-picture write on its own task and maps its outcome.
///
/// The write stores the object and then commits the row that names it. Once the object
/// is in the bucket the write has to reach that commit or its compensation, so a client
/// disconnect or the request deadline ends only this wait.
async fn finish_detached<F>(write: F) -> HandlerResponse<()>
where
    F: Future<Output = Result<(), ProfilePictureUploadError>> + Send + 'static,
{
    match run_detached(write).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(map_upload_error(error)),
        Err(error) => Err(code_err(CodeError::JOIN_ERROR, error)),
    }
}

async fn read_profile_picture(
    multipart: &mut Multipart,
    user_id: Uuid,
) -> HandlerResponse<StagedUpload> {
    let mut upload = None;
    while let Some(field) = multipart.next_field().await.map_err(|source| {
        error!(error = %source, user_id = %user_id, "Failed to read multipart field");
        code_err(CodeError::FILE_UPLOAD_ERROR, source)
    })? {
        if upload.is_some() {
            return Err(code_err(
                CodeError::FILE_UPLOAD_ERROR,
                "Only one profile picture may be uploaded",
            ));
        }
        validate_file_metadata(field.file_name(), field.content_type(), user_id)?;
        upload = Some(
            stage_file_field(field, MAX_PROFILE_PICTURE_BYTES)
                .await
                .map_err(map_stage_error)?,
        );
    }
    upload.ok_or_else(|| code_err(CodeError::FILE_UPLOAD_ERROR, "File is empty"))
}

fn validate_file_metadata(
    file_name: Option<&str>,
    content_type: Option<&str>,
    user_id: Uuid,
) -> HandlerResponse<()> {
    let file_name = file_name.ok_or_else(|| {
        warn!(user_id = %user_id, "Profile picture is missing a filename");
        code_err(CodeError::FILE_UPLOAD_ERROR, "Filename is required")
    })?;
    if !has_file_extension(file_name) {
        return Err(code_err(
            CodeError::FILE_UPLOAD_ERROR,
            "Filename extension is required",
        ));
    }
    let content_type = content_type
        .ok_or_else(|| code_err(CodeError::FILE_UPLOAD_ERROR, "Content type is required"))?;
    if !is_allowed_image_mime(content_type) {
        return Err(code_err(
            CodeError::FILE_UPLOAD_ERROR,
            "Unsupported image type",
        ));
    }
    Ok(())
}

fn map_stage_error(source: StageUploadError) -> CodeErrorResp {
    let code = if matches!(&source, StageUploadError::TooLarge { .. }) {
        CodeError::IMAGE_TOO_LARGE
    } else {
        CodeError::FILE_UPLOAD_ERROR
    };
    code_err(code, source)
}

fn map_upload_error(error: ProfilePictureUploadError) -> CodeErrorResp {
    match error {
        ProfilePictureUploadError::Processing(source) => {
            code_err(CodeError::COULD_NOT_PROCESS_IMAGE, source)
        }
        ProfilePictureUploadError::Upload(source) => code_err(CodeError::FILE_UPLOAD_ERROR, source),
        ProfilePictureUploadError::Persistence(source) => {
            let code = match &source {
                AccountError::Pool(_) => CodeError::POOL_ERROR,
                _ => CodeError::DB_INSERTION_ERROR,
            };
            code_err(code, source)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::Arc, time::Duration};

    use tokio::sync::{Mutex, Notify};
    use uuid::Uuid;

    use super::{
        MAX_PROFILE_PICTURE_BYTES, finish_detached, map_stage_error, validate_file_metadata,
    };
    use crate::{
        errors::code_error::CodeError,
        features::accounts::service::profile_picture_upload::ProfilePictureUploadError,
        util::media::{
            object_store::{ObjectLocation, ObjectStoreError, ObjectStoreOperation},
            pending_uploads::PendingUploads,
            persistence::{PendingMediaObject, PersistedMedia, persist_media_objects},
            staged_upload::StageUploadError,
            test_store::{MediaEvent, RecordingStore},
        },
    };

    #[tokio::test]
    async fn a_dropped_request_still_commits_the_stored_picture() -> Result<(), String> {
        let events = Arc::new(Mutex::new(Vec::new()));
        let uploaded = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let finished = Arc::new(Notify::new());
        let store = RecordingStore {
            events: Arc::clone(&events),
            uploaded: Arc::clone(&uploaded),
        };
        let write = {
            let (events, release, finished) = (
                Arc::clone(&events),
                Arc::clone(&release),
                Arc::clone(&finished),
            );
            async move {
                let pending = [PendingMediaObject {
                    location: ObjectLocation::new("test-bucket", "images/picture.avif"),
                    content_type: "image/avif".to_owned(),
                    source: PathBuf::from("picture.avif"),
                }];
                let registered = async { Ok(PendingUploads::none()) };
                let committed =
                    persist_media_objects(&store, &pending, registered, move |_| async move {
                        release.notified().await;
                        events.lock().await.push(MediaEvent::Commit);
                        Ok::<_, &'static str>(PersistedMedia::new((), Vec::new()))
                    })
                    .await;
                finished.notify_one();
                match committed {
                    Ok(_) => Ok(()),
                    Err(_) => Err(ProfilePictureUploadError::Processing(anyhow::anyhow!(
                        "the test write failed"
                    ))),
                }
            }
        };
        let mut request = Box::pin(finish_detached(write));
        tokio::select! {
            _ = &mut request => return Err("the upload finished before it was released".to_owned()),
            () = uploaded.notified() => {}
        }
        // The client goes away once the object is stored and before its row is committed.
        drop(request);
        release.notify_one();
        if tokio::time::timeout(Duration::from_secs(10), finished.notified())
            .await
            .is_err()
        {
            return Err("the detached upload never finished".to_owned());
        }
        assert_eq!(
            *events.lock().await,
            vec![
                MediaEvent::Upload("images/picture.avif".to_owned()),
                MediaEvent::Commit,
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_failed_detached_write_keeps_its_error_code() {
        let failed = finish_detached(async {
            Err(ProfilePictureUploadError::Upload(ObjectStoreError::new(
                ObjectStoreOperation::Upload,
                "injected upload failure",
                true,
            )))
        })
        .await;
        assert!(
            matches!(failed, Err(response) if response.error_code == CodeError::FILE_UPLOAD_ERROR.error_code)
        );
    }

    #[test]
    fn metadata_requires_one_supported_named_image() {
        let user_id = Uuid::nil();
        assert!(validate_file_metadata(Some("avatar.jpg"), Some("image/jpeg"), user_id).is_ok());
        assert!(validate_file_metadata(None, Some("image/jpeg"), user_id).is_err());
        assert!(validate_file_metadata(Some("avatar"), Some("image/jpeg"), user_id).is_err());
        assert!(validate_file_metadata(Some("avatar.jpg"), None, user_id).is_err());
        assert!(validate_file_metadata(Some("avatar.txt"), Some("text/plain"), user_id).is_err());
    }

    #[test]
    fn oversized_staging_uses_the_image_size_error() {
        let response = map_stage_error(StageUploadError::TooLarge {
            limit_bytes: MAX_PROFILE_PICTURE_BYTES,
        });
        assert_eq!(response.error_code, CodeError::IMAGE_TOO_LARGE.error_code);
    }
}
