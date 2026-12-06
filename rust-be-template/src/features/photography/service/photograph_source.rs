//! Turns one staged photograph into its stored main image and thumbnail.
//!
//! Every format except AVIF is decoded and encoded to AVIF, which drops the
//! file's embedded metadata. An AVIF upload is instead stored byte-for-byte,
//! so its EXIF (capture time, GPS position, camera and lens), XMP, colour
//! profile, bit depth, and HDR signalling reach the object store unchanged.
//!
//! The server has no AV1 decoder, so it cannot derive a thumbnail from an AVIF
//! original. The client renders the photograph to a small image in a format
//! the server does decode and sends it in the same request; that rendering is
//! the thumbnail's only source. Which of the two paths applies is settled
//! while the request is read (see `source_kind`), so this module only matches
//! on the result.

use std::path::{Path, PathBuf};

use anyhow::anyhow;
use image::ImageFormat;

use crate::util::image::{
    avif_original::require_avif_signature,
    image_variant::CyhdevImageType,
    process_uploaded_image_files::{ProcessedImageFile, process_uploaded_image_files},
};

use super::source_kind::PhotographSourceKind;

/// The file uploaded as the full-size photograph object.
pub enum MainImage {
    /// The source was decoded and encoded to AVIF.
    Encoded(ProcessedImageFile),
    /// The staged AVIF source itself. The caller owns that file and must keep
    /// it until the object has been uploaded.
    Original(PathBuf),
}

impl MainImage {
    pub fn path_buf(&self) -> PathBuf {
        match self {
            Self::Encoded(file) => file.path_buf(),
            Self::Original(path) => path.clone(),
        }
    }

    /// Whether the main object is the staged source rather than a new encode.
    pub fn is_original(&self) -> bool {
        matches!(self, Self::Original(_))
    }
}

/// Both stored objects of a photograph; each is an AVIF file.
pub struct PreparedPhotograph {
    pub main: MainImage,
    pub thumbnail: ProcessedImageFile,
}

/// Produces the main image and thumbnail for one staged photograph.
///
/// `source` is the staged photograph file. For an AVIF original the kind
/// carries the path of the rendered image the thumbnail is made from.
pub async fn prepare_photograph(
    source: &Path,
    kind: PhotographSourceKind<&Path>,
) -> anyhow::Result<PreparedPhotograph> {
    match kind {
        PhotographSourceKind::Decodable { format } => prepare_encoded(source, format).await,
        PhotographSourceKind::AvifOriginal {
            thumbnail_format,
            thumbnail,
        } => prepare_avif_original(source, thumbnail, thumbnail_format).await,
    }
}

async fn prepare_avif_original(
    source: &Path,
    thumbnail_source: &Path,
    thumbnail_format: ImageFormat,
) -> anyhow::Result<PreparedPhotograph> {
    let original = source.to_path_buf();
    let probe_path = original.clone();
    match tokio::task::spawn_blocking(move || require_avif_signature(&probe_path)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return Err(error),
        Err(error) => return Err(anyhow!("AVIF signature check task failed: {error}")),
    }
    let mut outputs = process_uploaded_image_files(
        thumbnail_source,
        thumbnail_format,
        vec![CyhdevImageType::Thumbnail],
    )
    .await?
    .into_iter();
    let Some(thumbnail) = outputs.next() else {
        return Err(anyhow!("encoder produced no thumbnail"));
    };
    Ok(PreparedPhotograph {
        main: MainImage::Original(original),
        thumbnail,
    })
}

async fn prepare_encoded(source: &Path, format: ImageFormat) -> anyhow::Result<PreparedPhotograph> {
    let mut outputs = process_uploaded_image_files(
        source,
        format,
        vec![CyhdevImageType::Photograph, CyhdevImageType::Thumbnail],
    )
    .await?
    .into_iter();
    let Some(main) = outputs.next() else {
        return Err(anyhow!("encoder produced no main image"));
    };
    let Some(thumbnail) = outputs.next() else {
        return Err(anyhow!("encoder produced no thumbnail"));
    };
    Ok(PreparedPhotograph {
        main: MainImage::Encoded(main),
        thumbnail,
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use image::{ImageFormat, Rgb, RgbImage};
    use tempfile::NamedTempFile;

    use super::{PhotographSourceKind, prepare_photograph};

    fn write_image(
        width: u32,
        height: u32,
        format: ImageFormat,
        suffix: &str,
    ) -> anyhow::Result<NamedTempFile> {
        let file = tempfile::Builder::new().suffix(suffix).tempfile()?;
        // RGB rather than RGBA: the JPEG encoder has no alpha channel.
        RgbImage::from_pixel(width, height, Rgb([40, 90, 200]))
            .save_with_format(file.path(), format)?;
        Ok(file)
    }

    fn is_avif(path: &Path) -> anyhow::Result<bool> {
        Ok(std::fs::read(path)?.get(4..12) == Some(b"ftypavif".as_slice()))
    }

    #[tokio::test]
    async fn avif_original_is_stored_untouched_with_a_thumbnail_from_the_rendering()
    -> anyhow::Result<()> {
        let original = write_image(64, 48, ImageFormat::Avif, ".avif")?;
        let original_bytes = std::fs::read(original.path())?;
        let rendering = write_image(96, 72, ImageFormat::Jpeg, ".jpg")?;
        let prepared = prepare_photograph(
            original.path(),
            PhotographSourceKind::AvifOriginal {
                thumbnail_format: ImageFormat::Jpeg,
                thumbnail: rendering.path(),
            },
        )
        .await?;

        assert!(prepared.main.is_original());
        assert_eq!(prepared.main.path_buf(), original.path());
        assert_eq!(std::fs::read(prepared.main.path_buf())?, original_bytes);
        assert!(is_avif(prepared.thumbnail.path())?);
        let thumbnail = std::fs::read(prepared.thumbnail.path())?;
        assert_ne!(thumbnail, original_bytes);
        Ok(())
    }

    #[tokio::test]
    async fn avif_original_needs_a_real_signature_and_a_matching_thumbnail_source()
    -> anyhow::Result<()> {
        let original = write_image(64, 48, ImageFormat::Avif, ".avif")?;
        let rendering = write_image(32, 24, ImageFormat::Png, ".png")?;

        // A PNG declared as AVIF would otherwise be published as `image/avif`.
        let mislabelled = prepare_photograph(
            rendering.path(),
            PhotographSourceKind::AvifOriginal {
                thumbnail_format: ImageFormat::Png,
                thumbnail: rendering.path(),
            },
        )
        .await;
        assert!(mislabelled.is_err());

        // The rendering's bytes must be the type it was declared as.
        let wrong_thumbnail_type = prepare_photograph(
            original.path(),
            PhotographSourceKind::AvifOriginal {
                thumbnail_format: ImageFormat::Jpeg,
                thumbnail: rendering.path(),
            },
        )
        .await;
        assert!(wrong_thumbnail_type.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn other_formats_are_encoded_into_a_new_main_image_and_thumbnail() -> anyhow::Result<()> {
        let source = write_image(48, 32, ImageFormat::Png, ".png")?;
        let prepared = prepare_photograph(
            source.path(),
            PhotographSourceKind::Decodable {
                format: ImageFormat::Png,
            },
        )
        .await?;
        assert!(!prepared.main.is_original());
        assert_ne!(prepared.main.path_buf(), source.path());
        assert!(is_avif(&prepared.main.path_buf())?);
        assert!(is_avif(prepared.thumbnail.path())?);
        Ok(())
    }
}
