use super::{Lexer, TokenKind, ascii_byte, format_unit};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::java_string::JavaString;

impl Lexer<'_> {
    pub(super) fn string_literal(&mut self) -> CompileResult<TokenKind> {
        let start = self.pos;
        self.bump(); // opening quote
        let mut units = Vec::new();
        loop {
            match self.peek() {
                None => {
                    return Err(Diagnostic::lexical(
                        self.span_from(start),
                        "unterminated string literal",
                    ));
                }
                Some(u) if matches!(ascii_byte(u), Some(b'\r' | b'\n')) => {
                    return Err(Diagnostic::lexical(
                        self.span_from(start),
                        "newline in string literal",
                    ));
                }
                Some(u) if u == u16::from(b'"') => {
                    self.bump();
                    return Ok(TokenKind::StringLit(JavaString::from_units(units)));
                }
                Some(u) if u == u16::from(b'\\') => {
                    self.bump();
                    units.push(self.decode_escape()?);
                }
                Some(u) => {
                    self.bump();
                    units.push(u);
                }
            }
        }
    }

    pub(super) fn char_literal(&mut self) -> CompileResult<TokenKind> {
        let start = self.pos;
        self.bump(); // opening '
        let unit = match self.peek() {
            None => {
                return Err(Diagnostic::lexical(
                    self.span_from(start),
                    "unterminated character literal",
                ));
            }
            Some(u) if matches!(ascii_byte(u), Some(b'\r' | b'\n')) => {
                return Err(Diagnostic::lexical(
                    self.span_from(start),
                    "newline in character literal",
                ));
            }
            Some(u) if u == u16::from(b'\'') => {
                self.bump();
                return Err(Diagnostic::lexical(
                    self.span_from(start),
                    "empty character literal",
                ));
            }
            Some(u) if u == u16::from(b'\\') => {
                self.bump();
                self.decode_escape()?
            }
            Some(u) => {
                self.bump();
                u
            }
        };
        match self.peek() {
            Some(u) if u == u16::from(b'\'') => {
                self.bump();
            }
            _ => {
                return Err(Diagnostic::lexical(
                    self.span_from(start),
                    "unterminated character literal",
                ));
            }
        }
        Ok(TokenKind::CharLit(unit))
    }

    /// Decode an escape that stands for a character (JLS 25 §3.10.7), the
    /// backslash already consumed. Handles simple escapes, `\s`, and octal
    /// `\0`..`\377`; `\uXXXX` escapes are translated before tokenization.
    pub(super) fn decode_escape(&mut self) -> CompileResult<u16> {
        let start = self.pos.saturating_sub(1);
        let e = match self.peek() {
            None => {
                return Err(Diagnostic::lexical(
                    self.span_from(start),
                    "unterminated escape",
                ));
            }
            Some(e) => e,
        };
        // Octal escape: \0 .. \377 (1-3 octal digits; 3 only when the first is 0-3).
        if matches!(ascii_byte(e), Some(b'0'..=b'7')) {
            let d0 = self.bump() - u16::from(b'0');
            let max_more = if d0 <= 3 { 2 } else { 1 };
            let mut val = d0;
            for _ in 0..max_more {
                match self.peek().and_then(ascii_byte) {
                    Some(c @ b'0'..=b'7') => {
                        self.bump();
                        val = val * 8 + u16::from(c - b'0');
                    }
                    _ => break,
                }
            }
            return Ok(val);
        }
        self.bump();
        let unit = match ascii_byte(e) {
            Some(b't') => 0x09,
            Some(b'n') => 0x0A,
            Some(b'r') => 0x0D,
            Some(b'"') => 0x22,
            Some(b'\'') => 0x27,
            Some(b'\\') => 0x5C,
            Some(b'b') => 0x08,
            Some(b'f') => 0x0C,
            Some(b's') => 0x20,
            _ => {
                return Err(Diagnostic::lexical(
                    self.span_from(start),
                    format!("unknown escape: \\{}", format_unit(e)),
                ));
            }
        };
        Ok(unit)
    }

    /// Scan a numeric literal (integer or floating point) and resolve it to a
    /// typed value token, except decimal minimum-magnitude literals which return
    /// `IntMinMag` or `LongMinMag` for unary `-` folding in the parser.
    pub(super) fn number(&mut self) -> CompileResult<TokenKind> {
        let start = self.pos;
        let radix = match self.peek2().and_then(ascii_byte) {
            Some(b'x' | b'X') if self.peek() == Some(u16::from(b'0')) => 16,
            Some(b'b' | b'B') if self.peek() == Some(u16::from(b'0')) => 2,
            _ => 10,
        };
        if radix != 10 {
            self.bump();
            self.bump();
            let mut digits = String::new();
            self.digits(start, radix, &mut digits)?;
            if digits.is_empty() {
                let base = if radix == 16 { "hexadecimal" } else { "binary" };
                return Err(Diagnostic::lexical(
                    self.span_from(start),
                    format!("{base} number without a digit"),
                ));
            }
            if matches!(self.peek().and_then(ascii_byte), Some(b'L' | b'l')) {
                self.bump();
                return long_from_str(&digits, radix)
                    .map(TokenKind::LongLit)
                    .map_err(|message| Diagnostic::lexical(self.span_from(start), message));
            }
            return int_from_str(&digits, radix)
                .map(TokenKind::IntLit)
                .map_err(|message| Diagnostic::lexical(self.span_from(start), message));
        }

        // Decimal / octal integer, or floating point.
        let mut text = String::new();
        let mut is_float = false;
        self.digits(start, 10, &mut text)?;
        // A `.` directly after unsuffixed decimal digits is always a decimal point.
        if self.peek() == Some(u16::from(b'.')) {
            is_float = true;
            text.push('.');
            self.bump();
            self.digits(start, 10, &mut text)?;
        }
        // Exponent.
        if matches!(self.peek().and_then(ascii_byte), Some(b'e' | b'E')) {
            is_float = true;
            text.push('e');
            self.bump();
            if matches!(self.peek().and_then(ascii_byte), Some(b'+' | b'-')) {
                text.push(self.bump() as u8 as char);
            }
            let before = text.len();
            self.digits(start, 10, &mut text)?;
            if text.len() == before {
                return Err(Diagnostic::lexical(
                    self.span_from(start),
                    "exponent without a digit",
                ));
            }
        }
        // Type suffix.
        match self.peek().and_then(ascii_byte) {
            Some(b'L' | b'l') if !is_float => {
                self.bump();
                let parsed = if is_octal(&text) {
                    long_from_str(&text, 8).map(TokenKind::LongLit)
                } else {
                    decimal_long_from_str(&text)
                };
                return parsed
                    .map_err(|message| Diagnostic::lexical(self.span_from(start), message));
            }
            Some(b'f' | b'F') => {
                self.bump();
                return text.parse().map(TokenKind::FloatLit).map_err(|_| {
                    Diagnostic::lexical(self.span_from(start), "malformed float literal")
                });
            }
            Some(b'd' | b'D') => {
                self.bump();
                return text.parse().map(TokenKind::DoubleLit).map_err(|_| {
                    Diagnostic::lexical(self.span_from(start), "malformed double literal")
                });
            }
            _ => {}
        }
        if is_float {
            text.parse()
                .map(TokenKind::DoubleLit)
                .map_err(|_| Diagnostic::lexical(self.span_from(start), "malformed double literal"))
        } else if is_octal(&text) {
            int_from_str(&text, 8)
                .map(TokenKind::IntLit)
                .map_err(|message| Diagnostic::lexical(self.span_from(start), message))
        } else {
            decimal_int_from_str(&text)
                .map_err(|message| Diagnostic::lexical(self.span_from(start), message))
        }
    }

    /// Append the digits of a sequence to `text`, without the underscores between them. The
    /// sequence can be empty, but it cannot begin or end with an underscore (JLS 25 §3.10.1).
    fn digits(&mut self, start: usize, radix: u32, text: &mut String) -> CompileResult<()> {
        let underscore = Some(b'_');
        let starts_with_underscore = self.peek().and_then(ascii_byte) == underscore;
        let mut last = None;
        while let Some(next) = self.peek().and_then(ascii_byte) {
            if char::from(next).is_digit(radix) {
                text.push(char::from(next));
            } else if Some(next) != underscore {
                break;
            }
            last = Some(next);
            self.bump();
        }
        if starts_with_underscore || last == underscore {
            return Err(Diagnostic::lexical(
                self.span_from(start),
                "illegal underscore",
            ));
        }
        Ok(())
    }
}

/// True if a decimal-form integer text is actually octal (leading zero, length
/// greater than one, e.g. "010"). A bare "0" is decimal zero.
fn is_octal(text: &str) -> bool {
    text.len() > 1 && text.starts_with('0')
}

/// Parse a decimal `int` literal's digit text (underscores already stripped).
/// `2147483648` yields `TokenKind::IntMinMag` so only unary `-` can fold it.
fn decimal_int_from_str(digits: &str) -> Result<TokenKind, String> {
    let value = digits
        .parse::<u32>()
        .map_err(|_| "integer number too large".to_string())?;
    if value <= i32::MAX as u32 {
        Ok(TokenKind::IntLit(value as i32))
    } else if value == (i32::MAX as u32) + 1 {
        Ok(TokenKind::IntMinMag)
    } else {
        Err("integer number too large".to_string())
    }
}

/// Parse a decimal `long` literal's digit text (underscores already stripped).
/// `9223372036854775808` yields `TokenKind::LongMinMag` so only unary `-` can fold it.
fn decimal_long_from_str(digits: &str) -> Result<TokenKind, String> {
    let value = digits
        .parse::<u64>()
        .map_err(|_| "long number too large".to_string())?;
    if value <= i64::MAX as u64 {
        Ok(TokenKind::LongLit(value as i64))
    } else if value == (i64::MAX as u64) + 1 {
        Ok(TokenKind::LongMinMag)
    } else {
        Err("long number too large".to_string())
    }
}

/// Parse an integer literal's digit text (underscores already stripped) in the
/// given radix to its 32-bit pattern. Values are read into a `u32` so the full
/// unsigned range (`0xFFFFFFFF` -> `-1`) round-trips to the right `i32` bits.
fn int_from_str(digits: &str, radix: u32) -> Result<i32, String> {
    u32::from_str_radix(digits, radix)
        .map(|value| value as i32)
        .map_err(|_| format!("malformed or out-of-range integer literal (radix {radix})"))
}

/// Parse a `long` literal's digit text in the given radix to its 64-bit pattern,
/// via `u64` for the same full-range round-trip.
fn long_from_str(digits: &str, radix: u32) -> Result<i64, String> {
    u64::from_str_radix(digits, radix)
        .map(|value| value as i64)
        .map_err(|_| format!("malformed or out-of-range long literal (radix {radix})"))
}
