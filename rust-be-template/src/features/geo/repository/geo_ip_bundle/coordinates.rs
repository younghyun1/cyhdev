//! Exact latitude and longitude values.

/// A latitude or longitude in millionths of a degree.
///
/// IP2Location writes coordinates with six decimals, so an `i32` of
/// microdegrees holds every value exactly where an `f32` would not.
/// [`Microdegrees::degrees`] divides two exactly representable numbers, which
/// IEEE 754 rounds once, to the `f64` nearest the decimal; that is the same
/// value parsing the six-decimal text as `f64` gives, so lookups answer the
/// same bits the previous `f64` tables did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Microdegrees(i32);

const PER_DEGREE: i32 = 1_000_000;
const FRACTION_DIGITS: usize = 6;

impl Microdegrees {
    pub const MAX_LATITUDE: i32 = 90 * PER_DEGREE;
    pub const MAX_LONGITUDE: i32 = 180 * PER_DEGREE;

    pub const fn new(value: i32) -> Self {
        Self(value)
    }

    pub const fn get(self) -> i32 {
        self.0
    }

    pub fn degrees(self) -> f64 {
        f64::from(self.0) / f64::from(PER_DEGREE)
    }

    pub fn is_latitude(self) -> bool {
        self.0.abs() <= Self::MAX_LATITUDE
    }

    pub fn is_longitude(self) -> bool {
        self.0.abs() <= Self::MAX_LONGITUDE
    }

    /// The microdegree value whose [`Self::degrees`] has exactly the bits of
    /// `value`, if there is one. Negative zero has none, since it would come
    /// back as positive zero.
    pub fn from_degrees_exact(value: f64) -> Option<Self> {
        let scaled = (value * f64::from(PER_DEGREE)).round();
        if !scaled.is_finite() || scaled < f64::from(i32::MIN) || scaled > f64::from(i32::MAX) {
            return None;
        }
        let candidate = Self(scaled as i32);
        (candidate.degrees().to_bits() == value.to_bits()).then_some(candidate)
    }

    /// Parses a decimal such as `-33.868820` with at most six fraction digits.
    pub fn parse_decimal(text: &str) -> Option<Self> {
        let (negative, unsigned) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
        // Three integer digits cover every coordinate; more could overflow.
        if whole.is_empty()
            || whole.len() > 3
            || fraction.len() > FRACTION_DIGITS
            || !whole.bytes().all(|byte| byte.is_ascii_digit())
            || !fraction.bytes().all(|byte| byte.is_ascii_digit())
            || (unsigned.contains('.') && fraction.is_empty())
        {
            return None;
        }
        let mut value: i32 = 0;
        for byte in whole.bytes() {
            value = value * 10 + i32::from(byte - b'0');
        }
        let mut fraction_value: i32 = 0;
        for index in 0..FRACTION_DIGITS {
            let digit = fraction.as_bytes().get(index).map_or(0, |byte| byte - b'0');
            fraction_value = fraction_value * 10 + i32::from(digit);
        }
        let magnitude = value * PER_DEGREE + fraction_value;
        Some(Self(if negative { -magnitude } else { magnitude }))
    }
}
