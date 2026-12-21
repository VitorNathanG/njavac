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
}

impl From<&str> for JavaString {
    fn from(value: &str) -> Self {
        Self(Rc::from(value.encode_utf16().collect::<Vec<u16>>()))
    }
}
