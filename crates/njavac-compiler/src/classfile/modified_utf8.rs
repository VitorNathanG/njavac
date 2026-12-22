use super::buffer::ByteBuf;
use super::error::ClassfileError;

fn unit_mutf8_len(unit: u16) -> usize {
    match unit {
        0 => 2,
        1..=0x7f => 1,
        0x80..=0x7ff => 2,
        _ => 3,
    }
}

/// Measure the exact JVM Modified UTF-8 byte length of a UTF-16 code-unit slice.
pub fn modified_utf8_len(units: &[u16]) -> usize {
    units.iter().copied().map(unit_mutf8_len).sum()
}

/// Encode a Rust UTF-8 string slice into JVM Modified UTF-8 bytes, failing if
/// the encoded byte length exceeds JVMS 25 §4.4.7's 65,535-byte ceiling.
pub(super) fn encode_str(value: &str) -> Result<Vec<u8>, ClassfileError> {
    encode_units(value.encode_utf16())
}

/// Encode a UTF-16 code-unit slice (including unpaired surrogates and NUL) into
/// JVM Modified UTF-8 bytes, failing if the encoded byte length exceeds 65,535.
pub(super) fn encode_utf16(units: &[u16]) -> Result<Vec<u8>, ClassfileError> {
    encode_units(units.iter().copied())
}

fn encode_units(units: impl Iterator<Item = u16> + Clone) -> Result<Vec<u8>, ClassfileError> {
    let len: usize = units.clone().map(unit_mutf8_len).sum();
    let validated_len =
        u16::try_from(len).map_err(|_| ClassfileError::ModifiedUtf8TooLong { len })?;
    let mut out = Vec::with_capacity(usize::from(validated_len));
    for unit in units {
        match unit {
            0 => {
                out.push(0xc0);
                out.push(0x80);
            }
            1..=0x7f => out.push(unit as u8),
            0x80..=0x7ff => {
                out.push(0xc0 | (unit >> 6) as u8);
                out.push(0x80 | (unit & 0x3f) as u8);
            }
            _ => {
                out.push(0xe0 | (unit >> 12) as u8);
                out.push(0x80 | ((unit >> 6) & 0x3f) as u8);
                out.push(0x80 | (unit & 0x3f) as u8);
            }
        }
    }
    debug_assert_eq!(out.len(), usize::from(validated_len));
    Ok(out)
}

/// Write an already-validated Modified UTF-8 byte slice prefixed by its `u2` byte length.
pub(super) fn write_bytes(bytes: &[u8], buf: &mut ByteBuf) {
    let len = u16::try_from(bytes.len()).expect("validated Modified UTF-8 length fits u16");
    buf.u16(len);
    buf.bytes(bytes);
}
