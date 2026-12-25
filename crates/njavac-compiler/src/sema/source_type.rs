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
    Class(ClassType, TypeArguments),
    Array(SourceArray),
}

/// Whether a type has or can have type arguments (JLS 25 §4.5). Which ones is not known.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TypeArguments {
    /// The class has no type parameters, or its name was written without type arguments, which
    /// makes the type raw (JLS 25 §4.8) unless it is an inner class of a generic one.
    None,
    Unknown,
}

impl TypeArguments {
    /// Whether the type has type arguments. Without them, it is raw if its class has type
    /// parameters.
    pub(super) fn are_given(self) -> bool {
        match self {
            TypeArguments::None => false,
            TypeArguments::Unknown => true,
        }
    }
}

/// A class whose members are searched, with the type arguments of the type that names it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClassUse {
    pub(crate) class: ClassType,
    pub(crate) arguments: TypeArguments,
}

impl ClassUse {
    /// The class that a name without type arguments denotes, or that is around the code.
    pub(crate) fn named(class: ClassType) -> Self {
        Self {
            class,
            arguments: TypeArguments::None,
        }
    }
}

/// An array type with `1..=255` dimensions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SourceArray {
    element: ArrayElement,
    /// Those of the element.
    arguments: TypeArguments,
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
            ..self
        }
    }

    /// The type of `a[i]` for an array `a` of this type.
    pub(super) fn component_type(self) -> SourceType {
        SourceType::with_dims(self.element, self.dims.get() - 1).with_arguments(self.arguments)
    }
}

impl SourceType {
    /// The type of a class without type parameters, or the raw type of another one.
    pub(crate) const fn class(class: ClassType) -> Self {
        SourceType::Class(class, TypeArguments::None)
    }

    /// The type with other type arguments of its class or element.
    pub(super) fn with_arguments(self, arguments: TypeArguments) -> Self {
        match self {
            SourceType::Class(class, _) => SourceType::Class(class, arguments),
            SourceType::Array(array) => SourceType::Array(SourceArray { arguments, ..array }),
            SourceType::Void | SourceType::Null | SourceType::Primitive(_) => self,
        }
    }

    /// The type arguments of the class or of the element of the array.
    pub(super) fn arguments(self) -> TypeArguments {
        match self {
            SourceType::Class(_, arguments) => arguments,
            SourceType::Array(array) => array.arguments,
            SourceType::Void | SourceType::Null | SourceType::Primitive(_) => TypeArguments::None,
        }
    }

    pub(super) fn object() -> Self {
        SourceType::class(ClassType::Object)
    }

    pub(super) fn string() -> Self {
        SourceType::class(ClassType::String)
    }

    /// `element` itself if `dims` is zero, or an array of it.
    pub(crate) fn with_dims(element: ArrayElement, dims: u8) -> Self {
        match (NonZeroU8::new(dims), element) {
            (Some(dims), _) => SourceType::Array(SourceArray {
                element,
                arguments: TypeArguments::None,
                dims,
            }),
            (None, ArrayElement::Primitive(ty)) => SourceType::Primitive(ty),
            (None, ArrayElement::Class(class)) => SourceType::class(class),
        }
    }

    /// The erasure (JLS 25 §4.6). The two types that only `?:` has stay as they are.
    pub(crate) fn erasure(self) -> Type {
        match self {
            SourceType::Void => Type::Void,
            SourceType::Null => Type::Null,
            SourceType::Primitive(ty) => Type::Primitive(ty),
            SourceType::Class(class, _) => Type::Class(class),
            SourceType::Array(array) => Type::Array(ArrayType::new(array.element, array.dims)),
        }
    }

    pub(super) fn as_primitive(self) -> Option<PrimitiveType> {
        match self {
            SourceType::Primitive(ty) => Some(ty),
            SourceType::Void
            | SourceType::Class(_, _)
            | SourceType::Array(_)
            | SourceType::Null => None,
        }
    }

    /// The class or interface that the type names, with its type arguments.
    pub(super) fn as_class(self) -> Option<ClassUse> {
        match self {
            SourceType::Class(class, arguments) => Some(ClassUse { class, arguments }),
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Array(_) => None,
        }
    }

    pub(super) fn as_array(self) -> Option<SourceArray> {
        match self {
            SourceType::Array(array) => Some(array),
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Class(_, _) => None,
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
        self.as_array().is_some()
    }

    pub(super) fn is_reference(self) -> bool {
        match self {
            SourceType::Class(_, _) | SourceType::Array(_) => true,
            SourceType::Void | SourceType::Null | SourceType::Primitive(_) => false,
        }
    }

    pub(super) fn is_reference_or_null(self) -> bool {
        self.is_reference() || self == SourceType::Null
    }

    pub(super) fn is_primitive_or_string(self) -> bool {
        self.as_primitive().is_some() || self.is_string()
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
