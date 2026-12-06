//! Exactness of microdegree coordinates.

use super::coordinates::Microdegrees;

fn decimal(value: i32) -> String {
    let sign = if value < 0 { "-" } else { "" };
    let magnitude = value.unsigned_abs();
    format!(
        "{sign}{}.{:06}",
        magnitude / 1_000_000,
        magnitude % 1_000_000
    )
}

#[test]
fn parses_six_decimal_coordinates_exactly() {
    for (text, expected) in [
        ("0.000000", 0),
        ("-33.868820", -33_868_820),
        ("151.209290", 151_209_290),
        ("+1.5", 1_500_000),
        ("12", 12_000_000),
        ("-180.000000", -180_000_000),
        ("0.000001", 1),
    ] {
        assert_eq!(
            Microdegrees::parse_decimal(text),
            Some(Microdegrees::new(expected)),
            "{text}"
        );
    }
    for text in [
        "",
        "-",
        "1.",
        ".5",
        "1.2345678",
        "1e5",
        "abc",
        "1234.0",
        " 1.0",
        "1.0 ",
        "--1",
    ] {
        assert_eq!(Microdegrees::parse_decimal(text), None, "{text:?}");
    }
}

/// Every value answers the bits parsing its six-decimal text as `f64` gives,
/// which is what the previous tables stored and served.
#[test]
fn degrees_match_the_parsed_decimal_bit_for_bit() -> Result<(), std::num::ParseFloatError> {
    let mut values: Vec<i32> = (-180_000_000..=180_000_000).step_by(7_919).collect();
    values.extend([-180_000_000, -1, 0, 1, 33_868_820, 180_000_000, 89_999_999]);
    for value in values {
        let text = decimal(value);
        let parsed = text.parse::<f64>()?;
        let coordinate = Microdegrees::new(value);
        assert_eq!(coordinate.degrees().to_bits(), parsed.to_bits(), "{text}");
        assert_eq!(
            Microdegrees::parse_decimal(&text),
            Some(coordinate),
            "{text}"
        );
        assert_eq!(
            Microdegrees::from_degrees_exact(parsed),
            Some(coordinate),
            "{text}"
        );
    }
    Ok(())
}

#[test]
fn only_exact_degree_values_convert() {
    for value in [
        0.123_456_7,
        -0.0,
        f64::NAN,
        f64::INFINITY,
        1e10,
        0.000_000_5,
    ] {
        assert_eq!(Microdegrees::from_degrees_exact(value), None, "{value}");
    }
    assert!(Microdegrees::new(90_000_000).is_latitude());
    assert!(!Microdegrees::new(-90_000_001).is_latitude());
    assert!(Microdegrees::new(-180_000_000).is_longitude());
    assert!(!Microdegrees::new(180_000_001).is_longitude());
}
