//! Values of floating-point literals (JLS 25 §3.10.2).

use std::str::FromStr;

/// The bound of a written exponent. It is far outside both types and far larger than the number
/// of digits a source file can have, so digits cannot bring a larger one back into the types.
const MAX_WRITTEN_EXPONENT: i64 = 1 << 50;

/// How many hexadecimal digits are kept. They have at most 60 bits, so a `u64` can be shifted by
/// all of them.
const KEPT_DIGITS: usize = 15;

/// `float` or `double`.
pub(super) trait FloatingPoint: FromStr + Into<f64> + Copy {
    const INFINITY: Self;
    const SIGNIFICAND_BITS: u32;
    /// The exponents of the last bit of the smallest and of the largest value.
    const SMALLEST_EXPONENT: i64;
    const LARGEST_EXPONENT: i64;

    fn from_bits(bits: u64) -> Self;
}

impl FloatingPoint for f32 {
    const INFINITY: Self = Self::INFINITY;
    const SIGNIFICAND_BITS: u32 = 24;
    const SMALLEST_EXPONENT: i64 = -149;
    const LARGEST_EXPONENT: i64 = 104;

    fn from_bits(bits: u64) -> Self {
        Self::from_bits(u32::try_from(bits).expect("a float has 32 bits"))
    }
}

impl FloatingPoint for f64 {
    const INFINITY: Self = Self::INFINITY;
    const SIGNIFICAND_BITS: u32 = 53;
    const SMALLEST_EXPONENT: i64 = -1074;
    const LARGEST_EXPONENT: i64 = 971;

    fn from_bits(bits: u64) -> Self {
        Self::from_bits(bits)
    }
}

/// The base of the digits.
#[derive(Clone, Copy)]
pub(super) enum Base {
    Decimal,
    Hexadecimal,
}

/// The number 0.d₁d₂… in its base, times 10 or, for hexadecimal digits, 2 to the power of the
/// exponent. The digits have no zeros at their ends, so there are none for zero.
pub(super) struct Number {
    base: Base,
    digits: String,
    exponent: i64,
}

impl Number {
    pub(super) fn new(base: Base, whole: &str, fraction: &str, exponent: i64) -> Self {
        let all = format!("{whole}{fraction}");
        let significant = all.trim_start_matches('0');
        let leading_zeros = all.len() - significant.len();
        let digits_before_point = whole.len() as i64 - leading_zeros as i64;
        let exponent_of_digit = match base {
            Base::Decimal => 1,
            Base::Hexadecimal => 4,
        };
        Self {
            base,
            digits: significant.trim_end_matches('0').to_owned(),
            exponent: exponent + digits_before_point * exponent_of_digit,
        }
    }

    /// The nearest value of the type, or a message if only zero or infinity is near.
    pub(super) fn value<T: FloatingPoint>(&self) -> Result<T, &'static str> {
        if self.digits.is_empty() {
            return Ok(T::from_bits(0));
        }
        let value: T = match self.base {
            Base::Decimal => self.decimal(),
            Base::Hexadecimal => self.hexadecimal(),
        };
        let size: f64 = value.into();
        if size.is_infinite() {
            Err("floating-point number too large")
        } else if size == 0.0 {
            Err("floating-point number too small")
        } else {
            Ok(value)
        }
    }

    /// `parse` misreads an exponent from 655360 on, but still as one of at least 65536. As the
    /// first digit is not 0, both mean zero or infinity.
    fn decimal<T: FloatingPoint>(&self) -> T {
        let text = format!("0.{}e{}", self.digits, self.exponent);
        let Ok(value) = text.parse() else {
            unreachable!("`{text}` is a number");
        };
        value
    }

    /// If there are more digits than are kept, the last kept bit stands for the others, of which
    /// the last is not 0. At least four bits follow those of a `double`, so the rounding goes in
    /// the same direction as with all digits.
    fn hexadecimal<T: FloatingPoint>(&self) -> T {
        let kept = &self.digits[..self.digits.len().min(KEPT_DIGITS)];
        let mut significand = kept.bytes().fold(0, |value, digit| {
            let digit = char::from(digit).to_digit(16);
            value << 4 | u64::from(digit.expect("a hexadecimal digit"))
        });
        if kept.len() < self.digits.len() {
            significand |= 1;
        }
        round(significand, self.exponent - 4 * kept.len() as i64)
    }
}

/// The value nearest to `significand` times 2 to the power of `exponent`, and of two equally near
/// ones that with an even last bit.
fn round<T: FloatingPoint>(significand: u64, exponent: i64) -> T {
    let bits = i64::from(u64::BITS - significand.leading_zeros());
    let full = exponent + bits - i64::from(T::SIGNIFICAND_BITS);
    let last = full.max(T::SMALLEST_EXPONENT);
    if last > T::LARGEST_EXPONENT {
        return T::INFINITY;
    }
    let dropped = last - exponent;
    let rounded = if dropped <= 0 {
        significand << -dropped
    } else if dropped > bits {
        0
    } else {
        let quotient = significand >> dropped;
        let rest = significand - (quotient << dropped);
        let half = 1 << (dropped - 1);
        let is_up = rest > half || rest == half && quotient % 2 == 1;
        quotient + u64::from(is_up)
    };
    // The first bit of a full significand adds 1 to the exponent field, and so does a carry.
    let steps = u64::try_from(last - T::SMALLEST_EXPONENT).expect("at least the smallest");
    T::from_bits((steps << (T::SIGNIFICAND_BITS - 1)) + rounded)
}

/// The value of the digits of an exponent.
pub(super) fn written_exponent(digits: &str) -> i64 {
    digits.bytes().fold(0, |value, digit| {
        (value * 10 + i64::from(digit - b'0')).min(MAX_WRITTEN_EXPONENT)
    })
}
