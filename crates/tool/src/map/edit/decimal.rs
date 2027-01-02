//! Exact decimal arithmetic for relative key edits: a result is computed
//! from the digits as written, so `8 * 1.1` is `8.8`, never `8.800000000000001`.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cmp::Ordering;

/// `digits × 10^-scale`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Decimal {
    digits: i128,
    scale: u32,
}

/// The most fraction digits a result keeps; past it a product refuses
/// rather than round silently.
const MAX_SCALE: u32 = 18;

impl Decimal {
    /// A plain decimal: optional sign, digits, optional fraction. No
    /// exponent, no spaces.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (negative, rest) = match text.as_bytes().first()? {
            b'-' => (true, &text[1..]),
            b'+' => (false, &text[1..]),
            _ => (false, text),
        };
        let (whole, fraction) = rest.split_once('.').unwrap_or((rest, ""));
        if whole.is_empty() && fraction.is_empty()
            || !whole.bytes().all(|byte| byte.is_ascii_digit())
            || !fraction.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        let scale = u32::try_from(fraction.len())
            .ok()
            .filter(|&s| s <= MAX_SCALE)?;
        let digits: i128 = format!("{whole}{fraction}").parse().ok()?;
        Some(Self {
            digits: if negative { -digits } else { digits },
            scale,
        })
    }

    fn rescaled(self, scale: u32) -> Option<i128> {
        self.digits
            .checked_mul(10i128.checked_pow(scale - self.scale)?)
    }

    pub(crate) fn add(self, other: Self) -> Option<Self> {
        let scale = self.scale.max(other.scale);
        Some(
            Self {
                digits: self.rescaled(scale)?.checked_add(other.rescaled(scale)?)?,
                scale,
            }
            .normalized(),
        )
    }

    pub(crate) fn mul(self, other: Self) -> Option<Self> {
        let product = Self {
            digits: self.digits.checked_mul(other.digits)?,
            scale: self.scale + other.scale,
        }
        .normalized();
        (product.scale <= MAX_SCALE).then_some(product)
    }

    pub(crate) const fn whole(value: i128) -> Self {
        Self {
            digits: value,
            scale: 0,
        }
    }

    pub(crate) fn negated(self) -> Option<Self> {
        let digits = self.digits.checked_neg()?;
        Some(Self { digits, ..self })
    }

    pub(crate) fn to_f64(self) -> f64 {
        self.to_string().parse().unwrap_or(f64::NAN)
    }

    /// Trailing fraction zeros dropped.
    fn normalized(mut self) -> Self {
        while self.scale > 0 && self.digits % 10 == 0 {
            self.digits /= 10;
            self.scale -= 1;
        }
        self
    }

    pub(crate) fn is_whole(self) -> bool {
        self.normalized().scale == 0
    }

    /// The nearest whole number, halves away from zero.
    pub(crate) fn round(self) -> Self {
        let value = self.normalized();
        if value.scale == 0 {
            return value;
        }
        let unit = 10i128.pow(value.scale);
        let whole = value.digits / unit;
        let rest = (value.digits % unit).unsigned_abs() * 2;
        let away = match rest.cmp(&unit.unsigned_abs()) {
            Ordering::Less => 0,
            _ => value.digits.signum(),
        };
        Self {
            digits: whole + away,
            scale: 0,
        }
    }
}

impl std::fmt::Display for Decimal {
    /// Without trailing zeros: `8.8`, `5`, `-0.25`.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = self.normalized();
        if value.scale == 0 {
            return write!(formatter, "{}", value.digits);
        }
        let unit = 10u128.pow(value.scale);
        let sign = if value.digits < 0 { "-" } else { "" };
        // `i128::MIN` has no positive `i128`; an `add` can reach it.
        let magnitude = value.digits.unsigned_abs();
        write!(
            formatter,
            "{sign}{}.{:0width$}",
            magnitude / unit,
            magnitude % unit,
            width = value.scale as usize
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Decimal;

    fn d(text: &str) -> Decimal {
        Decimal::parse(text).expect("a decimal")
    }

    #[test]
    fn relative_results_print_from_the_digits_as_written() {
        assert_eq!(d("8").mul(d("1.1")).unwrap().to_string(), "8.8");
        assert_eq!(d("0.2").add(d("0.1")).unwrap().to_string(), "0.3");
        assert_eq!(d("2.50").mul(d("2")).unwrap().to_string(), "5");
        assert_eq!(d("303").mul(d("1.5")).unwrap().round().to_string(), "455");
        assert_eq!(d("-454.5").round().to_string(), "-455");
        assert_eq!(d("100").mul(d("1.1")).unwrap().to_string(), "110");
        assert!(Decimal::parse("1e3").is_none());
        assert!(Decimal::parse("bright").is_none());
        assert!(Decimal::parse("-").is_none());
    }

    #[test]
    fn the_most_negative_sum_prints() {
        // -(i128::MAX) tenths, less one tenth: digits of exactly i128::MIN.
        let low = d("-17014118346046923173168730371588410572.7")
            .add(d("-0.1"))
            .expect("in range");
        assert_eq!(low.digits, i128::MIN);
        assert_eq!(low.to_string(), "-17014118346046923173168730371588410572.8");
        assert_eq!(
            low.round().to_string(),
            "-17014118346046923173168730371588410573"
        );
    }
}
