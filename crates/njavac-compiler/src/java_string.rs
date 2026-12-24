use std::rc::Rc;

/// An immutable Java UTF-16 string payload preserving BMP scalars, surrogate
/// pairs, and unpaired surrogates without UTF-8 replacement loss.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct JavaString(Rc<[u16]>);

impl JavaString {
    pub fn from_units(units: Vec<u16>) -> Self {
        Self(Rc::from(units))
    }

    pub fn units(&self) -> &[u16] {
        &self.0
    }

    /// The length of the string in the Modified UTF-8 of a class file, in bytes.
    pub(crate) fn modified_utf8_len(&self) -> usize {
        self.0.iter().copied().map(modified_utf8_unit_len).sum()
    }
}

/// The bytes of one UTF-16 code unit in Modified UTF-8 (JVMS 25 §4.4.7).
pub(crate) fn modified_utf8_unit_len(unit: u16) -> usize {
    match unit {
        1..=0x7f => 1,
        0 | 0x80..=0x7ff => 2,
        _ => 3,
    }
}

impl From<&str> for JavaString {
    fn from(value: &str) -> Self {
        Self(Rc::from(value.encode_utf16().collect::<Vec<u16>>()))
    }
}
