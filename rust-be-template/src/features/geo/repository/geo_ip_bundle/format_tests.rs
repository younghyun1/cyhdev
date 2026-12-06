//! Bundle round trips and every header and frame rejection.

use super::{
    error::BundleError,
    format::{
        HEADER_BYTES, Header, MAX_LOCATIONS, MAX_PAYLOAD_BYTES, MAX_RANGES, MAX_STRING_TABLE_BYTES,
        MAX_STRINGS, max_file_bytes,
    },
    reader::{check_file_length, decode_bundle, read_bundle},
    test_support::{TestResult, bundle_bytes, encoded, header_of, patch, place, with_frame},
};

fn sample() -> Result<Vec<u8>, BundleError> {
    bundle_bytes::<u32>(&[
        (10, 19, place("AU", "Adelaide", -34_928_660, 138_598_630)),
        (40, 49, place("JP", "Tokyo", 35_689_500, 139_691_710)),
    ])
}

#[test]
fn bundles_round_trip_for_both_families() -> TestResult {
    let bytes = sample()?;
    let header = header_of(&bytes)?;
    assert_eq!(
        (
            header.family,
            header.range_count,
            header.location_count,
            header.string_count
        ),
        (4, 4, 2, 6)
    );
    assert_eq!(header.payload_length, (bytes.len() - HEADER_BYTES) as u64);
    assert_eq!(Header::decode(&header.encode())?, header);
    let table = decode_bundle::<u32>(&bytes)?;
    assert_eq!(
        table.lookup(19).map(|location| location.city),
        Some("Adelaide")
    );
    assert_eq!(table.lookup(30), None);

    let v6 = bundle_bytes::<u128>(&[(
        1 << 100,
        u128::MAX,
        place("DE", "Munich", 48_137_430, 11_575_490),
    )])?;
    assert_eq!(header_of(&v6)?.family, 6);
    let table = decode_bundle::<u128>(&v6)?;
    assert_eq!(
        table.lookup(u128::MAX).map(|location| location.city),
        Some("Munich")
    );
    assert_eq!(table.lookup((1 << 100) - 1), None);
    Ok(())
}

#[test]
fn rejects_files_of_the_previous_format() -> TestResult {
    let previous = zstd::stream::encode_all(&b"bitcode tables"[..], 3)?;
    assert!(matches!(
        decode_bundle::<u32>(&previous),
        Err(BundleError::PreviousFormat)
    ));
    Ok(())
}

#[test]
fn rejects_bad_headers() -> TestResult {
    let bytes = sample()?;
    assert!(matches!(
        decode_bundle::<u32>(bytes.get(..20).unwrap_or_default()),
        Err(BundleError::TooShort { bytes: 20 })
    ));
    let mut wrong = bytes.clone();
    patch(&mut wrong, 0, b"NOTGEOIP")?;
    assert!(matches!(
        decode_bundle::<u32>(&wrong),
        Err(BundleError::BadMagic)
    ));
    let mut wrong = bytes.clone();
    patch(&mut wrong, 8, &2_u16.to_le_bytes())?;
    assert!(matches!(
        decode_bundle::<u32>(&wrong),
        Err(BundleError::UnsupportedVersion {
            found: 2,
            supported: 1
        })
    ));
    assert!(matches!(
        decode_bundle::<u128>(&bytes),
        Err(BundleError::WrongFamily {
            found: 4,
            expected: 6
        })
    ));
    let mut wrong = bytes.clone();
    patch(&mut wrong, 11, &[1])?;
    assert!(matches!(
        decode_bundle::<u32>(&wrong),
        Err(BundleError::ReservedByte { value: 1 })
    ));
    for (offset, limit, field) in [
        (12, MAX_RANGES, "range"),
        (16, MAX_LOCATIONS, "location"),
        (20, MAX_STRINGS, "string"),
        (24, MAX_STRING_TABLE_BYTES, "string byte"),
    ] {
        let mut wrong = bytes.clone();
        patch(&mut wrong, offset, &(limit + 1).to_le_bytes())?;
        assert!(
            matches!(decode_bundle::<u32>(&wrong), Err(BundleError::CountOverLimit { field: found, .. }) if found == field),
            "{field}"
        );
    }
    let mut wrong = bytes;
    patch(&mut wrong, 12, &0_u32.to_le_bytes())?;
    assert!(matches!(
        decode_bundle::<u32>(&wrong),
        Err(BundleError::Empty)
    ));
    Ok(())
}

#[test]
fn rejects_a_payload_of_another_length() -> TestResult {
    let bytes = sample()?;
    let short = bytes.get(..bytes.len() - 1).unwrap_or_default();
    assert!(matches!(
        decode_bundle::<u32>(short),
        Err(BundleError::PayloadLength { .. })
    ));
    let mut long = bytes;
    long.push(0);
    assert!(matches!(
        decode_bundle::<u32>(&long),
        Err(BundleError::PayloadLength { .. })
    ));
    Ok(())
}

#[test]
fn rejects_frames_that_do_not_declare_what_the_header_needs() -> TestResult {
    let table = encoded::<u32>(&[(0, u32::MAX, place("-", "-", 0, 0))])?;
    let header = *table.header();
    let mut compressor = zstd::bulk::Compressor::new(3)?;
    compressor.set_parameter(zstd::zstd_safe::CParameter::ContentSizeFlag(false))?;
    let unsized_frame = compressor.compress(&table.payload)?;
    assert!(matches!(
        decode_bundle::<u32>(&with_frame(header, &unsized_frame)),
        Err(BundleError::ContentSizeMissing)
    ));

    // A single-segment frame header declaring one byte over the limit: it is
    // refused before anything of that size is allocated.
    let mut oversized = vec![0x28, 0xb5, 0x2f, 0xfd, 0xe0];
    oversized.extend_from_slice(&(MAX_PAYLOAD_BYTES + 1).to_le_bytes());
    oversized.extend_from_slice(&[0x01, 0x00, 0x00]);
    assert!(matches!(
        decode_bundle::<u32>(&with_frame(header, &oversized)),
        Err(BundleError::ContentSizeOverLimit { declared, .. }) if declared == MAX_PAYLOAD_BYTES + 1
    ));

    // A frame asking for a 1 MiB window for 300 bytes of content.
    let wide = [0x28, 0xb5, 0x2f, 0xfd, 0x40, 0x50, 44, 0, 0x01, 0x00, 0x00];
    assert!(matches!(
        decode_bundle::<u32>(&with_frame(header, &wide)),
        Err(BundleError::WindowBeyondContent {
            window: 1_048_576,
            content: 300
        })
    ));

    let skippable = [0x50, 0x2a, 0x4d, 0x18, 4, 0, 0, 0, 1, 2, 3, 4];
    assert!(matches!(
        decode_bundle::<u32>(&with_frame(header, &skippable)),
        Err(BundleError::SkippableFrame)
    ));
    assert!(matches!(
        decode_bundle::<u32>(&with_frame(header, b"not zstd")),
        Err(BundleError::FrameHeader(_))
    ));
    Ok(())
}

#[test]
fn rejects_a_frame_of_another_size_a_second_frame_and_corruption() -> TestResult {
    let bytes = sample()?;
    let header = header_of(&bytes)?;
    let frame = bytes.get(HEADER_BYTES..).unwrap_or_default();

    let mismatched = Header {
        string_bytes: header.string_bytes + 1,
        ..header
    };
    assert!(matches!(
        decode_bundle::<u32>(&with_frame(mismatched, frame)),
        Err(BundleError::ContentSizeMismatch { .. })
    ));

    let mut two_frames = frame.to_vec();
    two_frames.extend_from_slice(&zstd::bulk::compress(b"more", 3)?);
    assert!(matches!(
        decode_bundle::<u32>(&with_frame(header, &two_frames)),
        Err(BundleError::FrameBoundary(_))
    ));

    // The last four bytes are the content checksum.
    let mut corrupted = frame.to_vec();
    let checksum = corrupted.len() - 2;
    if let Some(byte) = corrupted.get_mut(checksum) {
        *byte ^= 0xff;
    }
    assert!(matches!(
        decode_bundle::<u32>(&with_frame(header, &corrupted)),
        Err(BundleError::Decompress(_))
    ));
    Ok(())
}

#[test]
fn refuses_files_over_the_size_limit_and_names_the_file() -> TestResult {
    assert!(check_file_length(max_file_bytes()).is_ok());
    assert!(matches!(
        check_file_length(max_file_bytes() + 1),
        Err(BundleError::FileTooLarge { .. })
    ));
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("new_bundle_ipv4.db");
    std::fs::write(&path, zstd::stream::encode_all(&b"bitcode tables"[..], 3)?)?;
    let message = match read_bundle::<u32>(&path) {
        Ok(_) => return Err("a previous-format file loaded".into()),
        Err(error) => error.to_string(),
    };
    assert!(message.contains(&path.display().to_string()), "{message}");
    assert!(message.contains("previous bundle format"), "{message}");
    Ok(())
}
