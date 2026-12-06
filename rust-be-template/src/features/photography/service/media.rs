use std::sync::Arc;
use tracing::{error, warn};
use uuid::Uuid;

use crate::{
    features::accounts::service::account_service::AccountService,
    features::photography::{
        domain::photograph::{NewPhotograph, Photograph, PhotographContext},
        error::PhotographyError,
    },
    util::{
        image::{
            exif_utils::extract_exif_shot_at_from_path, image_variant::IMAGE_ENCODING_FORMAT,
            map_image_format_to_db_enum::map_image_format_to_str,
        },
        media::{
            cleanup::{REASON_DELETED_PHOTOGRAPH_IMAGE, REASON_DELETED_PHOTOGRAPH_THUMBNAIL},
            object_store::{MediaObjectStore, ObjectLocation},
            persistence::{
                CleanupFailure, MediaWriteError, PendingMediaObject, PersistedMedia,
                persist_media_objects,
            },
            staged_upload::StagedUpload,
        },
        s3::AWS_S3_BUCKET_NAME,
    },
};

use super::photograph_source::prepare_photograph;
use super::photography_service::PhotographyService;
use super::source_kind::PhotographSourceKind;

pub struct MediaPorts {
    pub(super) object_store: Arc<dyn MediaObjectStore>,
    pub(super) object_store_region: Arc<str>,
    pub(super) accounts: Arc<AccountService>,
}

impl MediaPorts {
    pub fn new(
        object_store: Arc<dyn MediaObjectStore>,
        object_store_region: Arc<str>,
        accounts: Arc<AccountService>,
    ) -> Self {
        Self {
            object_store,
            object_store_region,
            accounts,
        }
    }
}

pub struct PhotographUpload {
    pub source: StagedUpload,
    /// How `source` is stored. An AVIF original carries the staged
    /// client-rendered image its thumbnail is made from.
    pub kind: PhotographSourceKind<StagedUpload>,
    pub comments: String,
    pub latitude: f64,
    pub longitude: f64,
    pub context: PhotographContext,
}

impl PhotographyService {
    pub async fn upload_photograph(
        &self,
        user_id: Uuid,
        upload: PhotographUpload,
    ) -> Result<Photograph, PhotographyError> {
        let source_path = upload.source.path().to_path_buf();
        let shot_at = read_exif(source_path.clone(), user_id).await;
        let prepared = prepare_photograph(
            &source_path,
            upload.kind.as_ref().map_thumbnail(StagedUpload::path),
        )
        .await
        .map_err(PhotographyError::Image)?;
        drop(source_path);
        // The thumbnail has been encoded, so its staged source can go.
        drop(upload.kind);
        // An AVIF original is uploaded from its staged file, so that file must
        // outlive persistence; any other source is finished once encoded.
        let _staged_original = prepared.main.is_original().then_some(upload.source);
        let main = prepared.main;
        let thumbnail = prepared.thumbnail;

        let image_id = Uuid::now_v7();
        let (extension, image_type) = map_image_format_to_str(IMAGE_ENCODING_FORMAT);
        let image_location =
            ObjectLocation::new(AWS_S3_BUCKET_NAME, format!("images/{image_id}.{extension}"));
        let thumbnail_location = ObjectLocation::new(
            AWS_S3_BUCKET_NAME,
            format!("thumbnails/{image_id}.{extension}"),
        );
        let object_url = image_location.public_s3_url(&self.media.object_store_region);
        let thumbnail_url = thumbnail_location.public_s3_url(&self.media.object_store_region);
        let pending = [
            PendingMediaObject {
                location: image_location,
                content_type: "image/avif".to_owned(),
                source: main.path_buf(),
            },
            PendingMediaObject {
                location: thumbnail_location,
                content_type: "image/avif".to_owned(),
                source: thumbnail.path_buf(),
            },
        ];
        let context = upload.context;
        let comments = upload.comments;
        let latitude = upload.latitude;
        let longitude = upload.longitude;
        let object_url_for_insert = object_url.clone();
        let thumbnail_url_for_insert = thumbnail_url.clone();
        let register = async {
            self.media
                .accounts
                .register_pending_uploads(image_id, &pending)
                .await
                .map_err(|source| PhotographyError::Media(anyhow::Error::new(source)))
        };
        let result = persist_media_objects(
            self.media.object_store.as_ref(),
            &pending,
            register,
            move |uploads| async move {
                let photograph = self
                    .repository
                    .insert_photograph(
                        user_id,
                        NewPhotograph {
                            user_id,
                            photograph_shot_at: shot_at,
                            photograph_image_type: image_type,
                            photograph_context: context,
                            photograph_is_on_cloud: true,
                            photograph_link: object_url_for_insert,
                            photograph_comments: comments,
                            photograph_lat: latitude,
                            photograph_lon: longitude,
                            photograph_thumbnail_link: thumbnail_url_for_insert,
                        },
                        &uploads,
                    )
                    .await?;
                Ok(PersistedMedia::new(photograph, Vec::new()))
            },
        )
        .await;
        let mut photograph = match result {
            Ok(success) => {
                log_cleanup(&success.cleanup_failures);
                enqueue_photograph_compensation_cleanup(
                    &self.media.accounts,
                    image_id,
                    &success.cleanup_failures,
                )
                .await;
                success.value
            }
            Err(MediaWriteError::Upload {
                source,
                compensation_failures,
            }) => {
                log_cleanup(&compensation_failures);
                enqueue_photograph_compensation_cleanup(
                    &self.media.accounts,
                    image_id,
                    &compensation_failures,
                )
                .await;
                return Err(PhotographyError::Media(anyhow::Error::new(source)));
            }
            Err(MediaWriteError::Persistence {
                source,
                compensation_failures,
            }) => {
                log_cleanup(&compensation_failures);
                enqueue_photograph_compensation_cleanup(
                    &self.media.accounts,
                    image_id,
                    &compensation_failures,
                )
                .await;
                return Err(source);
            }
        };
        match self.repository.user_is_deleted(user_id).await {
            Ok(true) => photograph.anonymize_deleted_owner(),
            Ok(false) => {}
            Err(error) => {
                warn!(%user_id, %error, "Committed photograph owner recheck failed; returning a privacy-safe owner projection");
                photograph.anonymize_deleted_owner();
            }
        }
        Ok(photograph)
    }
}

async fn read_exif(path: std::path::PathBuf, user_id: Uuid) -> Option<jiff::Timestamp> {
    match tokio::task::spawn_blocking(move || extract_exif_shot_at_from_path(&path)).await {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => {
            warn!(%user_id, %error, "Failed to parse photograph EXIF");
            None
        }
        Err(error) => {
            error!(%user_id, %error, "Photograph EXIF worker failed");
            None
        }
    }
}

pub(super) fn log_cleanup(failures: &[CleanupFailure]) {
    for failure in failures {
        error!(bucket = %failure.location.bucket(), key = %failure.location.key(), retryable = failure.is_retryable(), error = %failure.error, "Photograph media cleanup remains pending");
    }
}

pub(super) async fn enqueue_photograph_compensation_cleanup(
    accounts: &AccountService,
    source_id: Uuid,
    failures: &[CleanupFailure],
) {
    for failure in failures {
        let reason = photograph_cleanup_reason(&failure.location);
        match accounts
            .enqueue_media_cleanup_failures(source_id, reason, std::slice::from_ref(failure))
            .await
        {
            Ok(report) => {
                warn!(%source_id, reason, submitted = report.submitted, inserted = report.inserted,
                already_registered = report.already_registered, "Registered photograph compensation failure for durable retry")
            }
            Err(error) => {
                error!(%source_id, reason, %error, bucket = %failure.location.bucket(), key = %failure.location.key(),
                "Failed to register photograph compensation failure in the durable cleanup ledger")
            }
        }
    }
}

fn photograph_cleanup_reason(location: &ObjectLocation) -> &'static str {
    if location.key().starts_with("thumbnails/") {
        REASON_DELETED_PHOTOGRAPH_THUMBNAIL
    } else {
        REASON_DELETED_PHOTOGRAPH_IMAGE
    }
}

#[cfg(test)]
mod tests {
    use super::photograph_cleanup_reason;
    use crate::util::media::{
        cleanup::{REASON_DELETED_PHOTOGRAPH_IMAGE, REASON_DELETED_PHOTOGRAPH_THUMBNAIL},
        object_store::ObjectLocation,
    };
    #[test]
    fn compensation_cleanup_preserves_photograph_object_role() {
        let image = ObjectLocation::new("bucket", "images/source.avif");
        let thumbnail = ObjectLocation::new("bucket", "thumbnails/source.avif");
        assert_eq!(
            photograph_cleanup_reason(&image),
            REASON_DELETED_PHOTOGRAPH_IMAGE
        );
        assert_eq!(
            photograph_cleanup_reason(&thumbnail),
            REASON_DELETED_PHOTOGRAPH_THUMBNAIL
        );
    }
}
