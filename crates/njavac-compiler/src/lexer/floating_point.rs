//! Values of floating-point literals (JLS 25 §3.10.2).

use std::str::FromStr;

/// The bound of a written exponent. It is far outside both types and far larger than the number
/// of digits a source file can have, so digits cannot bring a larger one back into the types.
const MAX_WRITTEN_EXPONENT: i64 = 1 << 50;

/// A decimal number: 0.d₁d₂… times 10 to the power of the exponent. The digits have no zeros at
/// their ends, so there are none for zero.
pub(super) struct Decimal {
    digits: String,
    exponent: i64,
}

impl Decimal {
    pub(super) fn new(whole: &str, fraction: &str, exponent: i64) -> Self {
        let all = format!("{whole}{fraction}");
        let significant = all.trim_start_matches('0');
        let leading_zeros = all.len() - significant.len();
        Self {
            digits: significant.trim_end_matches('0').to_owned(),
            exponent: exponent + whole.len() as i64 - leading_zeros as i64,
        }
    }

    /// The nearest value of the type, or a message if only zero or infinity is near.
    pub(super) fn value<T: FromStr + Into<f64> + Copy>(&self) -> Result<T, &'static str> {
        // `parse` misreads an exponent from 655360 on, but still as one of at least 65536. As the
        // first digit is not 0, both mean zero or infinity.
        let text = format!("0.{}e{}", self.digits, self.exponent);
        let Ok(value) = text.parse::<T>() else {
            unreachable!("`{text}` is a number");
        };
        let size: f64 = value.into();
        if size.is_infinite() {
            Err("floating-point number too large")
        } else if size == 0.0 && !self.digits.is_empty() {
            Err("floating-point number too small")
        } else {
            Ok(value)
        }
    }
}

/// The value of the digits of an exponent.
pub(super) fn written_exponent(digits: &str) -> i64 {
    digits.bytes().fold(0, |value, digit| {
        (value * 10 + i64::from(digit - b'0')).min(MAX_WRITTEN_EXPONENT)
    })
}
