//! How one uploaded photograph is stored, decided once from its declared types.
//!
//! A photograph is either decoded and encoded to AVIF, or it already is an
//! AVIF and is stored as uploaded, with a client-rendered image standing in
//! as the source of its thumbnail. Both upload endpoints read their multipart
//! parts into a [`DeclaredSource`] and settle it into a
//! [`PhotographSourceKind`] before anything reaches the encoder. An AVIF
//! without a thumbnail image and a thumbnail image sent with any other type
//! are refused at that one step, so later stages match on the kind and have
//! no pairing left to check.
//!
//! The type parameter is whatever locates the staged thumbnail image: nothing
//! for a batch item, whose staging path follows from its identifier; the
//! staged file for a single upload; a path once the encoder needs it.

use image::ImageFormat;

use crate::util::media::image_upload::{image_format_for_mime, is_avif_mime};

/// Why the declared types of a photograph's parts were refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PhotographSourceError {
    #[error("Content type is required")]
    MissingType,
    #[error("Unsupported image type")]
    UnsupportedType,
    #[error("An AVIF photograph requires a thumbnail image")]
    AvifWithoutThumbnail,
    #[error("A thumbnail image is only accepted with an AVIF photograph that has none")]
    ThumbnailWithoutAvif,
    #[error("Unsupported thumbnail image type")]
    UnsupportedThumbnailType,
}

/// The settled way a photograph becomes its stored main image and thumbnail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotographSourceKind<T = ()> {
    /// Decoded with `format` and encoded to AVIF; the thumbnail is derived
    /// from the same decoded image.
    Decodable { format: ImageFormat },
    /// Stored byte-for-byte. `thumbnail` locates the rendered image the
    /// thumbnail is made from, and `thumbnail_format` is its decoder.
    AvifOriginal {
        thumbnail_format: ImageFormat,
        thumbnail: T,
    },
}

impl<T> PhotographSourceKind<T> {
    /// Borrows the thumbnail locator without consuming the kind.
    pub fn as_ref(&self) -> PhotographSourceKind<&T> {
        match self {
            Self::Decodable { format } => PhotographSourceKind::Decodable { format: *format },
            Self::AvifOriginal {
                thumbnail_format,
                thumbnail,
            } => PhotographSourceKind::AvifOriginal {
                thumbnail_format: *thumbnail_format,
                thumbnail,
            },
        }
    }

    /// Replaces what locates the thumbnail image and keeps the kind.
    pub fn map_thumbnail<U>(self, locate: impl FnOnce(T) -> U) -> PhotographSourceKind<U> {
        match self {
            Self::Decodable { format } => PhotographSourceKind::Decodable { format },
            Self::AvifOriginal {
                thumbnail_format,
                thumbnail,
            } => PhotographSourceKind::AvifOriginal {
                thumbnail_format,
                thumbnail: locate(thumbnail),
            },
        }
    }
}

/// One photograph file's kind while the rest of its request is being read.
///
/// `AvifAwaitingThumbnail` is the only state that still needs a part: a
/// thumbnail image moves it to `AvifOriginal`, and settling it as it stands
/// is an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclaredSource<T = ()> {
    Decodable {
        format: ImageFormat,
    },
    AvifAwaitingThumbnail,
    AvifOriginal {
        thumbnail_format: ImageFormat,
        thumbnail: T,
    },
}

impl<T> DeclaredSource<T> {
    /// Classifies the declared type of a photograph file part: a decodable
    /// type, or AVIF, which is stored as uploaded and never decoded.
    pub fn from_file_type(content_type: Option<&str>) -> Result<Self, PhotographSourceError> {
        let Some(content_type) = content_type else {
            return Err(PhotographSourceError::MissingType);
        };
        if is_avif_mime(content_type) {
            return Ok(Self::AvifAwaitingThumbnail);
        }
        match image_format_for_mime(content_type) {
            Some(format) => Ok(Self::Decodable { format }),
            None => Err(PhotographSourceError::UnsupportedType),
        }
    }

    /// Attaches a thumbnail image. Only an AVIF that has none yet takes one,
    /// which keeps a thumbnail from differing from a photograph the server
    /// can decode itself.
    pub fn with_thumbnail(
        self,
        thumbnail: T,
        thumbnail_format: ImageFormat,
    ) -> Result<Self, PhotographSourceError> {
        match self {
            Self::AvifAwaitingThumbnail => Ok(Self::AvifOriginal {
                thumbnail_format,
                thumbnail,
            }),
            Self::Decodable { .. } | Self::AvifOriginal { .. } => {
                Err(PhotographSourceError::ThumbnailWithoutAvif)
            }
        }
    }

    /// Ends the wait for parts once the request has been read.
    pub fn settle(self) -> Result<PhotographSourceKind<T>, PhotographSourceError> {
        match self {
            Self::Decodable { format } => Ok(PhotographSourceKind::Decodable { format }),
            Self::AvifOriginal {
                thumbnail_format,
                thumbnail,
            } => Ok(PhotographSourceKind::AvifOriginal {
                thumbnail_format,
                thumbnail,
            }),
            Self::AvifAwaitingThumbnail => Err(PhotographSourceError::AvifWithoutThumbnail),
        }
    }
}

/// Decoder for the declared type of a thumbnail image part. The part must be
/// one of the decodable types, so a second AVIF cannot stand in for it.
pub fn thumbnail_source_format(
    content_type: Option<&str>,
) -> Result<ImageFormat, PhotographSourceError> {
    match content_type.and_then(image_format_for_mime) {
        Some(format) => Ok(format),
        None => Err(PhotographSourceError::UnsupportedThumbnailType),
    }
}

#[cfg(test)]
mod tests {
    use image::ImageFormat;

    use super::{
        DeclaredSource, PhotographSourceError, PhotographSourceKind, thumbnail_source_format,
    };

    /// Settles a photograph part and an optional thumbnail part the way both
    /// upload parsers do.
    fn pair(
        content_type: Option<&str>,
        thumbnail_content_type: Option<&str>,
    ) -> Result<PhotographSourceKind, PhotographSourceError> {
        let declared = DeclaredSource::from_file_type(content_type)?;
        match thumbnail_content_type {
            Some(thumbnail) => declared
                .with_thumbnail((), thumbnail_source_format(Some(thumbnail))?)?
                .settle(),
            None => declared.settle(),
        }
    }

    #[test]
    fn a_thumbnail_image_accompanies_avif_photographs_only() {
        assert_eq!(
            pair(Some("image/avif"), Some("image/jpeg")),
            Ok(PhotographSourceKind::AvifOriginal {
                thumbnail_format: ImageFormat::Jpeg,
                thumbnail: (),
            })
        );
        assert_eq!(
            pair(Some("IMAGE/JPEG; q=1"), None),
            Ok(PhotographSourceKind::Decodable {
                format: ImageFormat::Jpeg,
            })
        );
        assert_eq!(
            pair(Some("image/avif"), None),
            Err(PhotographSourceError::AvifWithoutThumbnail)
        );
        assert_eq!(
            pair(Some("image/jpeg"), Some("image/png")),
            Err(PhotographSourceError::ThumbnailWithoutAvif)
        );
    }

    #[test]
    fn missing_and_unsupported_types_are_refused_before_pairing() {
        assert_eq!(
            pair(None, Some("image/jpeg")),
            Err(PhotographSourceError::MissingType)
        );
        assert_eq!(
            pair(Some("image/heic"), None),
            Err(PhotographSourceError::UnsupportedType)
        );
        // A second AVIF cannot be the thumbnail source: nothing decodes it.
        assert_eq!(
            pair(Some("image/avif"), Some("image/avif")),
            Err(PhotographSourceError::UnsupportedThumbnailType)
        );
        assert_eq!(
            thumbnail_source_format(None),
            Err(PhotographSourceError::UnsupportedThumbnailType)
        );
    }

    #[test]
    fn an_avif_takes_exactly_one_thumbnail_image() {
        let paired =
            DeclaredSource::<()>::AvifAwaitingThumbnail.with_thumbnail((), ImageFormat::Png);
        assert!(matches!(
            paired.and_then(|source| source.with_thumbnail((), ImageFormat::Png)),
            Err(PhotographSourceError::ThumbnailWithoutAvif)
        ));
    }

    #[test]
    fn the_thumbnail_locator_can_be_replaced_without_changing_the_kind() {
        let kind = PhotographSourceKind::AvifOriginal {
            thumbnail_format: ImageFormat::Jpeg,
            thumbnail: 7_u8,
        };
        assert_eq!(
            kind.as_ref().map_thumbnail(|value| u32::from(*value) + 1),
            PhotographSourceKind::AvifOriginal {
                thumbnail_format: ImageFormat::Jpeg,
                thumbnail: 8_u32,
            }
        );
        let decodable = PhotographSourceKind::<u8>::Decodable {
            format: ImageFormat::Png,
        };
        assert_eq!(
            decodable.map_thumbnail(u32::from),
            PhotographSourceKind::Decodable {
                format: ImageFormat::Png,
            }
        );
    }
}
