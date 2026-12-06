//! Range boundaries, gaps, the IPv4-mapped block and the location table.

use super::{
    error::BundleError,
    format::MAX_STRING_BYTES,
    test_support::{TestResult, build, encoded, place},
};

const ADELAIDE: (i32, i32) = (-34_928_660, 138_598_630);

#[test]
fn lookups_hold_from_the_first_to_the_last_address_of_a_range() -> TestResult {
    let table = build::<u32>(&[
        (10, 19, place("AU", "Adelaide", ADELAIDE.0, ADELAIDE.1)),
        (20, 29, place("CN", "Fuzhou", 26_061_390, 119_306_110)),
        (40, 49, place("JP", "Tokyo", 35_689_500, 139_691_710)),
    ])?;
    let city = |address: u32| table.lookup(address).map(|location| location.city);
    assert_eq!(city(9), None, "before the first range");
    assert_eq!(city(10), Some("Adelaide"));
    assert_eq!(city(19), Some("Adelaide"));
    assert_eq!(city(20), Some("Fuzhou"));
    assert_eq!(city(29), Some("Fuzhou"));
    assert_eq!(city(30), None, "first address of the gap");
    assert_eq!(city(39), None, "last address of the gap");
    assert_eq!(city(40), Some("Tokyo"));
    assert_eq!(city(49), Some("Tokyo"));
    assert_eq!(city(50), None, "after the last range");
    assert_eq!(city(u32::MAX), None);
    assert_eq!(table.piece_starts(), &[10, 20, 30, 40, 50]);
    Ok(())
}

#[test]
fn a_table_reaching_the_largest_address_has_no_trailing_gap() -> TestResult {
    let table = build::<u32>(&[
        (0, 0, place("-", "-", 0, 0)),
        (1, u32::MAX, place("US", "Ashburn", 39_043_720, -77_487_490)),
    ])?;
    assert_eq!(table.piece_starts(), &[0, 1]);
    assert_eq!(table.lookup(0).map(|location| location.city), Some("-"));
    assert_eq!(
        table.lookup(u32::MAX).map(|location| location.city),
        Some("Ashburn")
    );
    Ok(())
}

#[test]
fn locations_and_strings_are_shared_and_sorted() -> TestResult {
    let table = build::<u32>(&[
        (0, 9, place("NZ", "Wellington", -41_286_460, 174_776_240)),
        (10, 19, place("AU", "Adelaide", ADELAIDE.0, ADELAIDE.1)),
        (20, 29, place("NZ", "Wellington", -41_286_460, 174_776_240)),
    ])?;
    assert_eq!(table.locations().len(), 2);
    // AU, Adelaide, NZ, State, Wellington, and "-" for the postal codes.
    assert_eq!(table.strings().len(), 6);
    let texts: Vec<&str> = (0..6).filter_map(|id| table.strings().get(id)).collect();
    assert_eq!(texts, ["-", "AU", "Adelaide", "NZ", "State", "Wellington"]);
    assert_eq!(table.lookup(0), table.lookup(25));
    let adelaide = table.lookup(15).ok_or("Adelaide is missing")?;
    assert_eq!(
        (
            adelaide.country_code,
            adelaide.country_name,
            adelaide.state,
            adelaide.postal
        ),
        ("AU", "AU", "State", "-")
    );
    assert_eq!(
        adelaide.latitude.degrees().to_bits(),
        "-34.928660".parse::<f64>()?.to_bits()
    );
    assert_eq!(
        adelaide.longitude.degrees().to_bits(),
        "138.598630".parse::<f64>()?.to_bits()
    );
    Ok(())
}

#[test]
fn ipv6_tables_leave_the_ipv4_mapped_block_to_the_ipv4_table() -> TestResult {
    let unknown = place("-", "-", 0, 0);
    let ranges = [
        (0, 0xfffe_ffff_ffff, unknown),
        (0xffff_0000_0000, 0xffff_00ff_ffff, unknown),
        (
            0xffff_0100_0000,
            0xffff_0100_00ff,
            place("AU", "Brisbane", -27_467_940, 153_028_090),
        ),
        (
            0xffff_0100_0100,
            0xffff_ffff_ffff,
            place("CN", "Fuzhou", 26_061_390, 119_306_110),
        ),
        (0x1_0000_0000_0000, u128::MAX, unknown),
    ];
    let table_parts = encoded::<u128>(&ranges)?;
    assert_eq!(table_parts.routed_ranges(), 3);
    assert_eq!(
        table_parts.header().location_count,
        1,
        "only the unknown location remains"
    );
    let table = build::<u128>(&ranges)?;
    assert_eq!(
        table.piece_starts(),
        &[0, 0xffff_0000_0000, 0x1_0000_0000_0000]
    );
    assert_eq!(table.lookup(0xffff_0100_0005), None);
    assert_eq!(
        table.lookup(0xfffe_ffff_ffff).map(|location| location.city),
        Some("-")
    );
    assert_eq!(
        table
            .lookup(0x1_0000_0000_0000)
            .map(|location| location.city),
        Some("-")
    );
    Ok(())
}

#[test]
fn a_range_across_the_mapped_block_keeps_its_parts_outside_it() -> TestResult {
    let table = build::<u128>(&[(
        0xfffe_0000_0000,
        0x1_0000_0000_00ff,
        place("XX", "Edge", 1, 2),
    )])?;
    assert_eq!(
        table.piece_starts(),
        &[
            0xfffe_0000_0000,
            0xffff_0000_0000,
            0x1_0000_0000_0000,
            0x1_0000_0000_0100
        ]
    );
    assert_eq!(
        table.lookup(0xfffe_ffff_ffff).map(|location| location.city),
        Some("Edge")
    );
    assert_eq!(table.lookup(0xffff_ffff_ffff), None);
    assert_eq!(
        table
            .lookup(0x1_0000_0000_00ff)
            .map(|location| location.city),
        Some("Edge")
    );
    assert_eq!(table.lookup(0x1_0000_0000_0100), None);
    Ok(())
}

#[test]
fn the_builder_refuses_ranges_it_cannot_represent() {
    let here = place("AU", "Adelaide", ADELAIDE.0, ADELAIDE.1);
    assert!(matches!(
        encoded::<u32>(&[(5, 4, here)]),
        Err(BundleError::InvertedRange { start: 5, end: 4 })
    ));
    assert!(matches!(
        encoded::<u32>(&[(0, 20, here), (20, 30, here)]),
        Err(BundleError::RangeOrder { start: 20 })
    ));
    assert!(matches!(
        encoded::<u32>(&[(10, 20, here), (0, 5, here)]),
        Err(BundleError::RangeOrder { start: 0 })
    ));
    assert!(matches!(
        encoded::<u32>(&[(0, u32::MAX, here), (0, 0, here)]),
        Err(BundleError::RangeOrder { start: 0 })
    ));
    assert!(matches!(
        encoded::<u32>(&[(0, 1, place("AU", "North", 90_000_001, 0))]),
        Err(BundleError::CoordinateOutOfRange {
            value: 90_000_001,
            ..
        })
    ));
    assert!(matches!(
        encoded::<u32>(&[(0, 1, place("AU", "West", 0, -180_000_001))]),
        Err(BundleError::CoordinateOutOfRange {
            value: -180_000_001,
            ..
        })
    ));
    let long = "a".repeat(MAX_STRING_BYTES + 1);
    let mut text = here;
    text.city = &long;
    assert!(matches!(
        encoded::<u32>(&[(0, 1, text)]),
        Err(BundleError::StringTooLong { bytes, .. }) if bytes == MAX_STRING_BYTES + 1
    ));
    assert!(matches!(encoded::<u32>(&[]), Err(BundleError::Empty)));
}
