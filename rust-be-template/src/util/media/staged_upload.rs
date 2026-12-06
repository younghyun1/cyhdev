//! Bounded multipart streaming into automatically removed temporary files.

use std::path::Path;

use axum::extract::multipart::{Field, MultipartError};
use tempfile::TempPath;
use tokio::io::{AsyncWriteExt, BufWriter};

/// Fixed userspace buffer used while copying multipart chunks to disk.
const UPLOAD_BUFFER_BYTES: usize = 64 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum StageUploadError {
    #[error("multipart stream failed: {0}")]
    Multipart(#[from] MultipartError),
    #[error("temporary upload file failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("upload exceeded its {limit_bytes}-byte limit")]
    TooLarge { limit_bytes: u64 },
    #[error("upload was empty")]
    Empty,
    #[error("multipart text was not UTF-8: {0}")]
    InvalidUtf8(#[from] std::string::FromUtf8Error),
}

/// A multipart file staged on disk; dropping it removes the file.
pub struct StagedUpload {
    path: TempPath,
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    pub size_bytes: u64,
}

impl StagedUpload {
    pub fn path(&self) -> &Path {
        self.path.as_ref()
    }
}

/// Streams one multipart file field to a bounded temporary file.
pub async fn stage_file_field(
    field: Field<'_>,
    max_bytes: u64,
) -> Result<StagedUpload, StageUploadError> {
    let file_name = field.file_name().map(str::to_owned);
    let content_type = field.content_type().map(str::to_owned);
    let named = tempfile::Builder::new()
        .prefix("cyhdev-upload-")
        .suffix(".media")
        .tempfile()?;
    let (file, path) = named.into_parts();
    let size_bytes =
        stream_field_to_file(field, tokio::fs::File::from_std(file), max_bytes).await?;
    Ok(StagedUpload {
        path,
        file_name,
        content_type,
        size_bytes,
    })
}

/// Streams one multipart file field into an opened file through the fixed
/// upload buffer and returns the number of bytes written.
///
/// An empty part and a part larger than `max_bytes` are refused. The buffer
/// is flushed before returning: Tokio finishes a file write on a blocking
/// thread and reports its failure on the next write or flush, so without the
/// flush a failed final chunk (a full disk, an I/O error) would go unnoticed
/// and the part would be accepted with bytes missing.
pub async fn stream_field_to_file(
    mut field: Field<'_>,
    file: tokio::fs::File,
    max_bytes: u64,
) -> Result<u64, StageUploadError> {
    let mut writer = BufWriter::with_capacity(UPLOAD_BUFFER_BYTES, file);
    let mut size_bytes = 0_u64;

    while let Some(chunk) = field.chunk().await? {
        let chunk_bytes = u64::try_from(chunk.len()).map_err(|_| StageUploadError::TooLarge {
            limit_bytes: max_bytes,
        })?;
        size_bytes = size_bytes
            .checked_add(chunk_bytes)
            .filter(|total| *total <= max_bytes)
            .ok_or(StageUploadError::TooLarge {
                limit_bytes: max_bytes,
            })?;
        writer.write_all(&chunk).await?;
    }
    writer.flush().await?;
    drop(writer);

    if size_bytes == 0 {
        return Err(StageUploadError::Empty);
    }
    Ok(size_bytes)
}

/// Reads a small multipart text field without allowing request-sized growth.
pub async fn read_bounded_text_field(
    mut field: Field<'_>,
    max_bytes: usize,
) -> Result<String, StageUploadError> {
    let mut bytes = Vec::with_capacity(max_bytes.min(1024));
    while let Some(chunk) = field.chunk().await? {
        let next_len = bytes
            .len()
            .checked_add(chunk.len())
            .filter(|length| *length <= max_bytes)
            .ok_or(StageUploadError::TooLarge {
                limit_bytes: max_bytes as u64,
            })?;
        bytes.reserve(next_len.saturating_sub(bytes.len()));
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(StageUploadError::InvalidUtf8)
}

#[cfg(test)]
mod tests {
    use anyhow::anyhow;
    use axum::{
        body::Body,
        extract::{FromRequest, Multipart},
        http::{Request, header::CONTENT_TYPE},
    };

    use super::{StageUploadError, stage_file_field, stream_field_to_file};

    const BOUNDARY: &str = "staged-upload-boundary";

    /// A multipart request holding one file part with the given bytes.
    async fn single_part(payload: &[u8]) -> anyhow::Result<Multipart> {
        let mut body = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; \
             filename=\"part.bin\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(payload);
        body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
        let request = Request::builder()
            .header(
                CONTENT_TYPE,
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .body(Body::from(body))?;
        Multipart::from_request(request, &())
            .await
            .map_err(|rejection| anyhow!("multipart request was refused: {rejection}"))
    }

    /// Streams the single part of `payload` into a new temporary file.
    async fn stream(
        payload: &[u8],
        max_bytes: u64,
    ) -> anyhow::Result<(Result<u64, StageUploadError>, Vec<u8>)> {
        let mut multipart = single_part(payload).await?;
        let field = match multipart.next_field().await? {
            Some(field) => field,
            None => return Err(anyhow!("multipart request held no part")),
        };
        let target = tempfile::NamedTempFile::new()?;
        let file = tokio::fs::File::from_std(target.reopen()?);
        let result = stream_field_to_file(field, file, max_bytes).await;
        Ok((result, std::fs::read(target.path())?))
    }

    #[tokio::test]
    async fn a_part_spanning_several_buffers_reaches_the_disk_whole() -> anyhow::Result<()> {
        let payload = (0..200_000_u32)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>();
        let limit = payload.len() as u64;
        let (written, on_disk) = stream(&payload, limit).await?;
        assert!(matches!(written, Ok(bytes) if bytes == limit));
        assert_eq!(on_disk, payload);
        Ok(())
    }

    #[tokio::test]
    async fn empty_and_oversized_parts_are_refused() -> anyhow::Result<()> {
        let (empty, _) = stream(b"", 16).await?;
        assert!(matches!(empty, Err(StageUploadError::Empty)));

        let payload = vec![7_u8; 4_096];
        let limit = payload.len() as u64 - 1;
        let (oversized, _) = stream(&payload, limit).await?;
        assert!(matches!(
            oversized,
            Err(StageUploadError::TooLarge { limit_bytes }) if limit_bytes == limit
        ));
        Ok(())
    }

    #[tokio::test]
    async fn a_staged_field_keeps_its_declared_name_type_and_size() -> anyhow::Result<()> {
        let mut multipart = single_part(b"staged bytes").await?;
        let field = match multipart.next_field().await? {
            Some(field) => field,
            None => return Err(anyhow!("multipart request held no part")),
        };
        let staged = stage_file_field(field, 64).await?;
        assert_eq!(staged.file_name.as_deref(), Some("part.bin"));
        assert_eq!(staged.content_type.as_deref(), Some("image/png"));
        assert_eq!(staged.size_bytes, 12);
        assert_eq!(std::fs::read(staged.path())?, b"staged bytes");
        Ok(())
    }
}
