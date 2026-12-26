//! The types of the source language, which variables, members, and expressions have.

use std::num::NonZeroU8;

use crate::primitive::PrimitiveType;
use crate::types::{
    ArrayElement, ArrayType, ClassTable, ClassType, ClassUse, IntersectionId, Type, TypeArguments,
};

/// The type of a variable, member, or expression (JLS 25 §4.1). Descriptors, frames, and
/// instructions use its erasure.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SourceType {
    Void,
    Null,
    Primitive(PrimitiveType),
    Class(ClassType, TypeArguments),
    Intersection(IntersectionId),
    Array(SourceArray),
}

/// The type of the innermost components of an array.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SourceElement {
    Primitive(PrimitiveType),
    Class(ClassType),
    Intersection(IntersectionId),
}

/// An array type with `1..=255` dimensions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SourceArray {
    element: SourceElement,
    /// Those of the class of the element. The parts of an intersection have their own.
    arguments: TypeArguments,
    dims: NonZeroU8,
}

impl SourceArray {
    pub(super) fn element(self) -> SourceElement {
        self.element
    }

    pub(super) fn dims(self) -> u8 {
        self.dims.get()
    }

    /// The type of `a[i]` for an array `a` of this type.
    pub(super) fn component_type(self) -> SourceType {
        SourceType::with_dims(self.element, self.dims.get() - 1).with_arguments(self.arguments)
    }
}

impl SourceType {
    /// The type of a class without type arguments, as [`ClassUse::erased`] gives it.
    pub(crate) const fn erased(class: ClassType) -> Self {
        SourceType::Class(class, TypeArguments::None)
    }

    /// The type with other type arguments of its class or element.
    pub(super) fn with_arguments(self, arguments: TypeArguments) -> Self {
        match self {
            SourceType::Class(class, _) => SourceType::Class(class, arguments),
            SourceType::Array(array) => SourceType::Array(SourceArray { arguments, ..array }),
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Intersection(_) => self,
        }
    }

    /// The type arguments of the class or of the element of the array.
    pub(super) fn arguments(self) -> TypeArguments {
        match self {
            SourceType::Class(_, arguments) => arguments,
            SourceType::Array(array) => array.arguments,
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Intersection(_) => TypeArguments::None,
        }
    }

    pub(super) fn object() -> Self {
        SourceType::erased(ClassType::Object)
    }

    pub(super) fn string() -> Self {
        SourceType::erased(ClassType::String)
    }

    /// `element` without type arguments if `dims` is zero, or an array of it.
    pub(crate) fn with_dims(element: SourceElement, dims: u8) -> Self {
        match (NonZeroU8::new(dims), element) {
            (Some(dims), _) => SourceType::Array(SourceArray {
                element,
                arguments: TypeArguments::None,
                dims,
            }),
            (None, SourceElement::Primitive(ty)) => SourceType::Primitive(ty),
            (None, SourceElement::Class(class)) => SourceType::erased(class),
            (None, SourceElement::Intersection(id)) => SourceType::Intersection(id),
        }
    }

    /// The type of an array whose components have the reference type `component`, of which an
    /// array has fewer than 255 dimensions.
    pub(super) fn array_of(component: SourceType) -> Self {
        let (element, dims) = match component {
            SourceType::Class(class, _) => (class.into(), 0),
            SourceType::Intersection(id) => (SourceElement::Intersection(id), 0),
            SourceType::Array(array) => (array.element, array.dims()),
            SourceType::Void | SourceType::Null | SourceType::Primitive(_) => {
                unreachable!("the component has a reference type")
            }
        };
        SourceType::with_dims(element, dims + 1).with_arguments(component.arguments())
    }

    /// The intersection type that this type is or has as array element, and the dimensions of the
    /// array.
    #[inline]
    pub(super) fn intersection(self) -> Option<(IntersectionId, u8)> {
        match self {
            SourceType::Intersection(id) => Some((id, 0)),
            SourceType::Array(array) => match array.element {
                SourceElement::Intersection(id) => Some((id, array.dims())),
                SourceElement::Primitive(_) | SourceElement::Class(_) => None,
            },
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Class(_, _) => None,
        }
    }

    /// The erasure (JLS 25 §4.6), which class files use. That of an intersection is its class,
    /// which each value has.
    #[inline]
    pub(crate) fn erasure(self, classes: &ClassTable<'_>) -> Type {
        match self {
            SourceType::Void => Type::Void,
            SourceType::Null => Type::Null,
            SourceType::Primitive(ty) => Type::Primitive(ty),
            SourceType::Class(class, _) => Type::Class(class),
            SourceType::Intersection(id) => Type::Class(intersection_class(classes, id)),
            SourceType::Array(array) => {
                let element = match array.element {
                    SourceElement::Primitive(ty) => ArrayElement::Primitive(ty),
                    SourceElement::Class(class) => ArrayElement::Class(class),
                    SourceElement::Intersection(id) => {
                        ArrayElement::Class(intersection_class(classes, id))
                    }
                };
                Type::Array(ArrayType::new(element, array.dims))
            }
        }
    }

    pub(super) fn as_primitive(self) -> Option<PrimitiveType> {
        match self {
            SourceType::Primitive(ty) => Some(ty),
            SourceType::Void
            | SourceType::Class(_, _)
            | SourceType::Intersection(_)
            | SourceType::Array(_)
            | SourceType::Null => None,
        }
    }

    /// Whether the members of the type are those of a class or interface.
    pub(super) fn is_class_or_intersection(self) -> bool {
        matches!(self, SourceType::Class(..) | SourceType::Intersection(_))
    }

    /// The class or interface that the type names, with its type arguments.
    pub(super) fn as_class(self) -> Option<ClassUse> {
        match self {
            SourceType::Class(class, arguments) => Some(ClassUse { class, arguments }),
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Intersection(_)
            | SourceType::Array(_) => None,
        }
    }

    pub(super) fn as_array(self) -> Option<SourceArray> {
        match self {
            SourceType::Array(array) => Some(array),
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Class(_, _)
            | SourceType::Intersection(_) => None,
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

    pub(super) fn is_string(self) -> bool {
        self == SourceType::string()
    }

    pub(super) fn is_array(self) -> bool {
        self.as_array().is_some()
    }

    pub(super) fn is_reference(self) -> bool {
        match self {
            SourceType::Class(_, _) | SourceType::Intersection(_) | SourceType::Array(_) => true,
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
        let Some((id, dims)) = self.intersection() else {
            return self.erasure(classes).source_name(classes);
        };
        let intersection = classes.intersection(id);
        let parts = intersection.parts().map(|it| it.class);
        let named = parts.filter(|&it| it != ClassType::Object);
        let names: Vec<_> = named.map(|it| it.source_name(classes)).collect();
        let names = names.join(" & ");
        match dims {
            0 => names,
            _ => format!("({names}){}", "[]".repeat(usize::from(dims))),
        }
    }
}

/// The class of an intersection type. A function of its own keeps `erasure` small enough to be
/// inlined.
#[inline(never)]
fn intersection_class(classes: &ClassTable<'_>, id: IntersectionId) -> ClassType {
    classes.intersection(id).class.class
}

impl From<PrimitiveType> for SourceElement {
    fn from(value: PrimitiveType) -> Self {
        SourceElement::Primitive(value)
    }
}

impl From<ClassType> for SourceElement {
    fn from(value: ClassType) -> Self {
        SourceElement::Class(value)
    }
}

impl From<ClassUse> for SourceType {
    fn from(ty: ClassUse) -> Self {
        SourceType::Class(ty.class, ty.arguments)
    }
}

impl From<PrimitiveType> for SourceType {
    fn from(value: PrimitiveType) -> Self {
        SourceType::Primitive(value)
    }
}

impl From<ArrayElement> for SourceElement {
    fn from(value: ArrayElement) -> Self {
        match value {
            ArrayElement::Primitive(ty) => ty.into(),
            ArrayElement::Class(class) => class.into(),
        }
    }
}
