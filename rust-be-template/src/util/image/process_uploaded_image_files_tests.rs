//! Tests for bounded image decoding, orientation, and encoding.

use std::io::{BufWriter, Cursor, Write};

use anyhow::anyhow;
use exif::{Field, In, Tag, Value, experimental::Writer};
use image::{
    ExtendedColorType, GenericImageView, ImageEncoder, ImageFormat, Rgb, RgbImage,
    codecs::jpeg::JpegEncoder,
};
use tempfile::NamedTempFile;

use super::{
    CyhdevImageType, decode_upright, process_files, require_matching_signature,
    validate_dimensions, validate_variant_order,
};

/// A little-endian TIFF block holding only the orientation tag, as it sits
/// inside a JPEG's EXIF segment.
fn exif_with_orientation(orientation: u16) -> anyhow::Result<Vec<u8>> {
    let field = Field {
        tag: Tag::Orientation,
        ifd_num: In::PRIMARY,
        value: Value::Short(vec![orientation]),
    };
    let mut writer = Writer::new();
    writer.push_field(&field);
    let mut block = Cursor::new(Vec::new());
    writer.write(&mut block, true)?;
    Ok(block.into_inner())
}

/// Writes a 40x20 JPEG whose left half is white and right half is black,
/// optionally tagged with an EXIF orientation.
fn landscape_jpeg(orientation: Option<u16>) -> anyhow::Result<NamedTempFile> {
    let file = tempfile::Builder::new().suffix(".jpg").tempfile()?;
    let image = RgbImage::from_fn(40, 20, |x, _| {
        if x < 20 {
            Rgb([255, 255, 255])
        } else {
            Rgb([0, 0, 0])
        }
    });
    let mut output = BufWriter::new(file.reopen()?);
    let mut encoder = JpegEncoder::new_with_quality(&mut output, 95);
    if let Some(orientation) = orientation {
        encoder
            .set_exif_metadata(exif_with_orientation(orientation)?)
            .map_err(|error| anyhow!("JPEG encoder refused EXIF: {error}"))?;
    }
    encoder.write_image(image.as_raw(), 40, 20, ExtendedColorType::Rgb8)?;
    output.flush()?;
    drop(output);
    Ok(file)
}

#[test]
fn signature_must_match_the_declared_format() -> anyhow::Result<()> {
    let mut png = tempfile::NamedTempFile::new()?;
    png.write_all(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")?;
    assert!(require_matching_signature(png.path(), ImageFormat::Png).is_ok());
    assert!(require_matching_signature(png.path(), ImageFormat::Jpeg).is_err());
    let mut unknown = tempfile::NamedTempFile::new()?;
    unknown.write_all(b"not an image")?;
    assert!(require_matching_signature(unknown.path(), ImageFormat::Png).is_err());
    Ok(())
}

#[test]
fn declared_png_encodes_to_avif_and_a_mislabelled_one_is_refused() -> anyhow::Result<()> {
    let source = tempfile::Builder::new().suffix(".png").tempfile()?;
    image::RgbaImage::from_pixel(32, 24, image::Rgba([200, 40, 90, 255]))
        .save_with_format(source.path(), ImageFormat::Png)?;
    let outputs = process_files(
        source.path(),
        ImageFormat::Png,
        vec![
            CyhdevImageType::Photograph,
            CyhdevImageType::Thumbnail,
            CyhdevImageType::DemoThumbnail,
            CyhdevImageType::ProfilePicture,
        ],
    )?;
    assert_eq!(outputs.len(), 4);
    for output in outputs {
        let encoded = std::fs::read(output.path())?;
        assert_eq!(encoded.get(4..12), Some(b"ftypavif".as_slice()));
    }
    assert!(
        process_files(
            source.path(),
            ImageFormat::Jpeg,
            vec![CyhdevImageType::Thumbnail]
        )
        .is_err()
    );
    assert!(process_files(source.path(), ImageFormat::Png, Vec::new()).is_err());
    Ok(())
}

#[test]
fn rejects_pixel_bombs_and_inverted_variant_order() {
    assert!(validate_dimensions((65_536, 65_536)).is_err());
    assert!(
        validate_variant_order(&[CyhdevImageType::Thumbnail, CyhdevImageType::Photograph,])
            .is_err()
    );
}

#[test]
fn an_untagged_image_keeps_its_stored_pixel_order() -> anyhow::Result<()> {
    let untagged = landscape_jpeg(None)?;
    let image = decode_upright(untagged.path(), ImageFormat::Jpeg, 6_000)?.to_rgb8();
    assert_eq!(image.dimensions(), (40, 20));
    assert!(image.get_pixel(5, 10).0[0] > 200);
    assert!(image.get_pixel(35, 10).0[0] < 50);
    Ok(())
}

#[test]
fn exif_orientation_turns_the_decoded_image_upright() -> anyhow::Result<()> {
    // Orientation 6 asks for a quarter turn clockwise: width and height swap
    // and the stored left half ends up on top.
    let quarter_turn = landscape_jpeg(Some(6))?;
    let upright = decode_upright(quarter_turn.path(), ImageFormat::Jpeg, 6_000)?.to_rgb8();
    assert_eq!(upright.dimensions(), (20, 40));
    assert!(upright.get_pixel(10, 5).0[0] > 200);
    assert!(upright.get_pixel(10, 35).0[0] < 50);

    // Orientation 3 is a half turn: same dimensions, halves swapped.
    let half_turn = landscape_jpeg(Some(3))?;
    let upright = decode_upright(half_turn.path(), ImageFormat::Jpeg, 6_000)?.to_rgb8();
    assert_eq!(upright.dimensions(), (40, 20));
    assert!(upright.get_pixel(5, 10).0[0] < 50);
    assert!(upright.get_pixel(35, 10).0[0] > 200);
    Ok(())
}

#[test]
fn the_long_edge_bound_applies_whatever_the_orientation() -> anyhow::Result<()> {
    let quarter_turn = landscape_jpeg(Some(6))?;
    let bounded = decode_upright(quarter_turn.path(), ImageFormat::Jpeg, 10)?;
    assert_eq!(bounded.dimensions(), (5, 10));
    Ok(())
}
