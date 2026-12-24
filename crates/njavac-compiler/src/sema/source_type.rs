//! The types of the source language, which variables, members, and expressions have.

use std::num::NonZeroU8;

use crate::ast::{ArrayElement, ArrayType, ClassTable, ClassType, PrimitiveType, Type};

/// The type of a variable, member, or expression (JLS 25 §4.1). Descriptors, frames, and
/// instructions use its erasure.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SourceType {
    Void,
    Null,
    Primitive(PrimitiveType),
    Class(ClassType),
    Array(SourceArray),
}

/// An array type with `1..=255` dimensions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SourceArray {
    element: ArrayElement,
    dims: NonZeroU8,
}

impl SourceArray {
    pub(super) fn element(self) -> ArrayElement {
        self.element
    }

    pub(super) fn dims(self) -> u8 {
        self.dims.get()
    }

    /// An array type with the same number of dimensions.
    pub(super) fn with_element(self, element: impl Into<ArrayElement>) -> Self {
        Self {
            element: element.into(),
            dims: self.dims,
        }
    }

    /// The type of `a[i]` for an array `a` of this type.
    pub(super) fn component_type(self) -> SourceType {
        SourceType::with_dims(self.element, self.dims.get() - 1)
    }
}

impl SourceType {
    pub(super) fn object() -> Self {
        SourceType::Class(ClassType::Object)
    }

    pub(super) fn string() -> Self {
        SourceType::Class(ClassType::String)
    }

    /// `element` itself if `dims` is zero, or an array of it.
    pub(crate) fn with_dims(element: ArrayElement, dims: u8) -> Self {
        match (NonZeroU8::new(dims), element) {
            (Some(dims), _) => SourceType::Array(SourceArray { element, dims }),
            (None, ArrayElement::Primitive(ty)) => SourceType::Primitive(ty),
            (None, ArrayElement::Class(class)) => SourceType::Class(class),
        }
    }

    /// The erasure (JLS 25 §4.6). The two types that only `?:` has stay as they are.
    pub(crate) fn erasure(self) -> Type {
        match self {
            SourceType::Void => Type::Void,
            SourceType::Null => Type::Null,
            SourceType::Primitive(ty) => Type::Primitive(ty),
            SourceType::Class(class) => Type::Class(class),
            SourceType::Array(array) => Type::Array(ArrayType::new(array.element, array.dims)),
        }
    }

    pub(super) fn as_primitive(self) -> Option<PrimitiveType> {
        match self {
            SourceType::Primitive(ty) => Some(ty),
            SourceType::Void | SourceType::Class(_) | SourceType::Array(_) | SourceType::Null => {
                None
            }
        }
    }

    pub(super) fn as_array(self) -> Option<SourceArray> {
        match self {
            SourceType::Array(array) => Some(array),
            _ => None,
        }
    }

    pub(super) fn is_void(self) -> bool {
        self == SourceType::Void
    }

    pub(super) fn primitive(self) -> PrimitiveType {
        self.as_primitive()
            .expect("reference type used as a primitive")
    }

    pub(super) fn is_boolean(self) -> bool {
        self == SourceType::Primitive(PrimitiveType::Boolean)
    }

    pub(super) fn is_object(self) -> bool {
        self == SourceType::object()
    }

    pub(super) fn is_string(self) -> bool {
        self == SourceType::string()
    }

    pub(super) fn is_array(self) -> bool {
        matches!(self, SourceType::Array(_))
    }

    pub(super) fn is_reference(self) -> bool {
        matches!(self, SourceType::Class(_) | SourceType::Array(_))
    }

    pub(super) fn is_reference_or_null(self) -> bool {
        self.is_reference() || self == SourceType::Null
    }

    pub(super) fn is_primitive_or_string(self) -> bool {
        matches!(self, SourceType::Primitive(_)) || self.is_string()
    }

    /// The type as a diagnostic writes it.
    pub(super) fn source_name(self, classes: &ClassTable<'_>) -> String {
        self.erasure().source_name(classes)
    }
}

impl From<PrimitiveType> for SourceType {
    fn from(value: PrimitiveType) -> Self {
        SourceType::Primitive(value)
    }
}
