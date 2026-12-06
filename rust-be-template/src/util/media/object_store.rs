//! Injectable object-store boundary for media persistence.

use std::{future::Future, path::PathBuf, pin::Pin, time::Duration};

use aws_sdk_s3::{config::timeout::TimeoutConfig, primitives::ByteStream};

/// Time to open a connection to the object store. This is the SDK's own default,
/// restated so that supplying the other timeouts cannot drop it.
const S3_CONNECT_TIMEOUT: Duration = Duration::from_millis(3_100);
/// Longest single attempt of any operation, and longest wait for response headers.
///
/// The SDK starts both clocks when the request is sent, so they cover the upload of
/// the body as well. Fifteen minutes matches the upload request deadline, which
/// assumes a full-size body on a slow link; without them a store that accepts a
/// request and never answers would hold the caller for good.
const S3_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Longest wait for one delete. Deletes carry no body, so a healthy one takes well
/// under a second, and the cleanup job that issues them has no request deadline.
const S3_DELETE_TIMEOUT: Duration = Duration::from_secs(30);

/// An object address independent of a concrete object-store client.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ObjectLocation {
    bucket: String,
    key: String,
}

impl ObjectLocation {
    pub fn new(bucket: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            bucket: bucket.into(),
            key: key.into(),
        }
    }

    pub fn bucket(&self) -> &str {
        &self.bucket
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn public_s3_url(&self, region: &str) -> String {
        format!(
            "https://{}.s3.{}.amazonaws.com/{}",
            self.bucket, region, self.key
        )
    }

    /// Parses a URL produced by [`Self::public_s3_url`] for the expected bucket.
    pub fn from_public_s3_url(expected_bucket: &str, value: &str) -> Option<Self> {
        let url = match reqwest::Url::parse(value) {
            Ok(url) => url,
            Err(_) => return None,
        };
        let host = url.host_str()?;
        let regional_prefix = format!("{expected_bucket}.s3.");
        let global_host = format!("{expected_bucket}.s3.amazonaws.com");
        let valid_host = host == global_host
            || (host.starts_with(&regional_prefix) && host.ends_with(".amazonaws.com"));
        let key = url.path().trim_start_matches('/');
        if !valid_host || key.is_empty() {
            return None;
        }
        Some(Self::new(expected_bucket, key))
    }
}

/// Object-store operation associated with a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectStoreOperation {
    ReadSource,
    Upload,
    Delete,
}

/// Erased object-store failure with retry classification.
#[derive(Debug, thiserror::Error)]
#[error("{operation:?} failed: {message}")]
pub struct ObjectStoreError {
    operation: ObjectStoreOperation,
    message: String,
    retryable: bool,
}

impl ObjectStoreError {
    pub fn new(
        operation: ObjectStoreOperation,
        message: impl Into<String>,
        retryable: bool,
    ) -> Self {
        Self {
            operation,
            message: message.into(),
            retryable,
        }
    }

    pub fn operation(&self) -> ObjectStoreOperation {
        self.operation
    }

    pub fn is_retryable(&self) -> bool {
        self.retryable
    }
}

/// Minimal media object-store contract used by compensation workflows.
pub type MediaObjectStoreFuture<'a> =
    Pin<Box<dyn Future<Output = Result<(), ObjectStoreError>> + Send + 'a>>;

pub trait MediaObjectStore: Send + Sync {
    fn put_file<'a>(
        &'a self,
        location: ObjectLocation,
        content_type: String,
        source: PathBuf,
    ) -> MediaObjectStoreFuture<'a>;

    fn delete<'a>(&'a self, location: ObjectLocation) -> MediaObjectStoreFuture<'a>;
}

/// Browser and CDN caching for every uploaded media object. Keys embed a
/// fresh UUIDv7 per upload and are never overwritten; a replacement is a new
/// key, so a cached copy can never go stale.
pub const IMMUTABLE_MEDIA_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

/// AWS S3 implementation of [`MediaObjectStore`].
#[derive(Clone)]
pub struct S3MediaObjectStore {
    client: aws_sdk_s3::Client,
}

impl S3MediaObjectStore {
    pub fn from_config(config: &aws_config::SdkConfig) -> Self {
        let service_config = aws_sdk_s3::config::Builder::from(config)
            .timeout_config(s3_timeouts())
            .build();
        Self {
            client: aws_sdk_s3::Client::from_conf(service_config),
        }
    }
}

/// Timeouts for every media operation; the SDK default sets only a connect timeout.
fn s3_timeouts() -> TimeoutConfig {
    TimeoutConfig::builder()
        .connect_timeout(S3_CONNECT_TIMEOUT)
        .operation_attempt_timeout(S3_ATTEMPT_TIMEOUT)
        .read_timeout(S3_ATTEMPT_TIMEOUT)
        .build()
}

/// Fails `operation` as retryable when `request` has not finished within `limit`.
async fn within<F>(
    limit: Duration,
    operation: ObjectStoreOperation,
    request: F,
) -> Result<(), ObjectStoreError>
where
    F: Future<Output = Result<(), ObjectStoreError>>,
{
    match tokio::time::timeout(limit, request).await {
        Ok(result) => result,
        Err(_) => Err(ObjectStoreError::new(
            operation,
            format!("no response within {limit:?}"),
            true,
        )),
    }
}

impl MediaObjectStore for S3MediaObjectStore {
    fn put_file<'a>(
        &'a self,
        location: ObjectLocation,
        content_type: String,
        source: PathBuf,
    ) -> MediaObjectStoreFuture<'a> {
        Box::pin(async move {
            let body = ByteStream::from_path(source).await.map_err(|error| {
                ObjectStoreError::new(ObjectStoreOperation::ReadSource, error.to_string(), false)
            })?;
            self.client
                .put_object()
                .bucket(location.bucket())
                .key(location.key())
                .content_type(content_type)
                .cache_control(IMMUTABLE_MEDIA_CACHE_CONTROL)
                .body(body)
                .send()
                .await
                .map_err(|error| {
                    ObjectStoreError::new(ObjectStoreOperation::Upload, error.to_string(), true)
                })?;
            Ok(())
        })
    }

    fn delete<'a>(&'a self, location: ObjectLocation) -> MediaObjectStoreFuture<'a> {
        Box::pin(within(
            S3_DELETE_TIMEOUT,
            ObjectStoreOperation::Delete,
            async move {
                self.client
                    .delete_object()
                    .bucket(location.bucket())
                    .key(location.key())
                    .send()
                    .await
                    .map_err(|error| {
                        // Delete is idempotent, so every remote failure is safe to retry.
                        ObjectStoreError::new(ObjectStoreOperation::Delete, error.to_string(), true)
                    })?;
                Ok(())
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use aws_config::{BehaviorVersion, Region, SdkConfig};

    use super::{
        ObjectStoreError, ObjectStoreOperation, S3_ATTEMPT_TIMEOUT, S3_CONNECT_TIMEOUT,
        S3MediaObjectStore, within,
    };

    #[tokio::test]
    async fn media_client_carries_attempt_and_read_timeouts() {
        let config = SdkConfig::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new("us-west-1"))
            .build();
        let store = S3MediaObjectStore::from_config(&config);
        let timeouts = store.client.config().timeout_config();
        assert_eq!(
            timeouts.and_then(|timeouts| timeouts.connect_timeout()),
            Some(S3_CONNECT_TIMEOUT)
        );
        assert_eq!(
            timeouts.and_then(|timeouts| timeouts.operation_attempt_timeout()),
            Some(S3_ATTEMPT_TIMEOUT)
        );
        assert_eq!(
            timeouts.and_then(|timeouts| timeouts.read_timeout()),
            Some(S3_ATTEMPT_TIMEOUT)
        );
    }

    #[tokio::test]
    async fn an_unanswered_request_becomes_a_retryable_failure() {
        let limit = Duration::from_millis(20);
        let stalled = within(
            limit,
            ObjectStoreOperation::Delete,
            std::future::pending::<Result<(), ObjectStoreError>>(),
        )
        .await;
        assert!(matches!(
            &stalled,
            Err(error) if error.is_retryable() && error.operation() == ObjectStoreOperation::Delete
        ));

        let answered = within(limit, ObjectStoreOperation::Delete, async { Ok(()) }).await;
        assert!(answered.is_ok());
        let refused = within(limit, ObjectStoreOperation::Delete, async {
            Err(ObjectStoreError::new(
                ObjectStoreOperation::Delete,
                "denied",
                false,
            ))
        })
        .await;
        assert!(matches!(&refused, Err(error) if !error.is_retryable()));
    }
}
