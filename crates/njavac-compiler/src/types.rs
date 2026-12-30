//! The classes of one compilation and the erased types over them.

mod class_table;

use std::num::NonZeroU8;

use crate::library::{CapturedParameter, Element, ErasedType};
use crate::primitive::PrimitiveType;
use crate::source_type::{
    ClassType, Hidden, IntersectionId, JAVA_LANG_OBJECT, JAVA_LANG_STRING, SourceElement,
    SourceType,
};

pub use class_table::{ClassTable, ClassTableError, join_package};
pub(crate) use class_table::{CodeContext, LocalScope, Parents, SurroundingClass};

/// The class or interface that an intersection type induces.
#[derive(Debug)]
pub(crate) struct InducedClass {
    pub(crate) class: ClassType,
    /// For each of its type parameters the one of a part whose type variable it stands for.
    captured: Vec<CapturedParameter>,
    /// What a type parameter of a supertype can hide if the parts do not give its type.
    hidden: Hidden,
}

/// How class files write the type `ty` of a field or parameter.
pub(crate) fn erased_type(classes: &ClassTable<'_>, ty: Type) -> ErasedType {
    let class = |ty: ClassType| Element::Class(ty.internal_name(classes).into());
    let (element, dims) = match ty {
        Type::Primitive(ty) => (Element::Primitive(ty), 0),
        Type::Class(ty) => (class(ty), 0),
        Type::Array(array) => {
            let element = match array.element() {
                ArrayElement::Primitive(ty) => Element::Primitive(ty),
                ArrayElement::Class(ty) => class(ty),
            };
            (element, array.dims())
        }
        Type::Void | Type::Null => unreachable!("no field or parameter has the type"),
    };
    ErasedType { element, dims }
}

impl ClassType {
    /// The binary name with slashes.
    pub fn internal_name<'t>(self, classes: &'t ClassTable<'_>) -> &'t str {
        match self {
            ClassType::String => JAVA_LANG_STRING,
            ClassType::Source(id) => classes.internal_name(id),
            ClassType::Library(id) => classes.types().library_class_name(id),
            ClassType::Object => JAVA_LANG_OBJECT,
        }
    }

    /// The class as a diagnostic writes it.
    pub(crate) fn source_name(self, classes: &ClassTable<'_>) -> String {
        match self {
            ClassType::Object => "Object".to_owned(),
            ClassType::String => "String".to_owned(),
            ClassType::Source(id) => classes.source_name(id),
            ClassType::Library(id) => {
                let name = classes.types().library_class_name(id);
                let name = name.strip_prefix("java/lang/").unwrap_or(name);
                name.replace(['/', '$'], ".")
            }
        }
    }

    fn write_descriptor(self, classes: &ClassTable<'_>, out: &mut String) {
        out.push('L');
        out.push_str(self.internal_name(classes));
        out.push(';');
    }
}

/// Innermost non-array element type of an array.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ArrayElement {
    Primitive(PrimitiveType),
    Class(ClassType),
}

/// An array type with `1..=255` dimensions, the JVM descriptor limit.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ArrayType {
    element: ArrayElement,
    dims: NonZeroU8,
}

impl ArrayType {
    pub fn new(element: ArrayElement, dims: NonZeroU8) -> Self {
        Self { element, dims }
    }

    pub fn element(self) -> ArrayElement {
        self.element
    }

    pub fn dims(self) -> u8 {
        self.dims.get()
    }

    /// The type of `a[i]` for an array `a` of this type.
    pub fn component_type(self) -> Type {
        match NonZeroU8::new(self.dims.get() - 1) {
            Some(dims) => Type::Array(ArrayType::new(self.element, dims)),
            None => self.element.into(),
        }
    }

    pub fn write_descriptor(self, classes: &ClassTable<'_>, out: &mut String) {
        for _ in 0..self.dims.get() {
            out.push('[');
        }
        match self.element {
            ArrayElement::Primitive(ty) => out.push_str(ty.descriptor_str()),
            ArrayElement::Class(class) => class.write_descriptor(classes, out),
        }
    }

    /// The array descriptor, which is also its `CONSTANT_Class` and verifier name.
    pub fn internal_name(self, classes: &ClassTable<'_>) -> String {
        let mut descriptor = String::new();
        self.write_descriptor(classes, &mut descriptor);
        descriptor
    }
}

/// An erased type, or the type of `null`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Type {
    Void,
    Null,
    Primitive(PrimitiveType),
    Class(ClassType),
    Array(ArrayType),
}

impl Type {
    pub fn object() -> Self {
        Type::Class(ClassType::Object)
    }

    /// The type `Object[]`, of which each array of references is a subtype.
    pub fn array_of_objects() -> Self {
        let element = ArrayElement::Class(ClassType::Object);
        Type::Array(ArrayType::new(element, NonZeroU8::MIN))
    }

    pub fn string() -> Self {
        Type::Class(ClassType::String)
    }

    pub fn array(element: impl Into<ArrayElement>, dims: NonZeroU8) -> Self {
        Type::Array(ArrayType::new(element.into(), dims))
    }

    pub fn as_primitive(self) -> Option<PrimitiveType> {
        match self {
            Type::Primitive(ty) => Some(ty),
            Type::Void | Type::Class(_) | Type::Array(_) | Type::Null => None,
        }
    }

    pub fn as_array(self) -> Option<ArrayType> {
        match self {
            Type::Array(array) => Some(array),
            Type::Void | Type::Null | Type::Primitive(_) | Type::Class(_) => None,
        }
    }

    pub fn is_void(self) -> bool {
        self == Type::Void
    }

    pub fn is_string(self) -> bool {
        self == Type::string()
    }

    pub fn is_reference(self) -> bool {
        matches!(self, Type::Class(_) | Type::Array(_))
    }

    pub fn is_reference_or_null(self) -> bool {
        self.is_reference() || self == Type::Null
    }

    pub fn width(self) -> u16 {
        match self {
            Type::Void => panic!("void has no local-slot width"),
            Type::Primitive(ty) => ty.width(),
            Type::Class(_) | Type::Array(_) | Type::Null => 1,
        }
    }

    pub fn write_descriptor(self, classes: &ClassTable<'_>, out: &mut String) {
        match self {
            Type::Void => out.push('V'),
            Type::Primitive(ty) => out.push_str(ty.descriptor_str()),
            Type::Class(class) => class.write_descriptor(classes, out),
            Type::Array(array) => array.write_descriptor(classes, out),
            Type::Null => panic!("null type has no JVM field descriptor"),
        }
    }

    /// The type as a diagnostic writes it.
    pub fn source_name(self, classes: &ClassTable<'_>) -> String {
        match self {
            Type::Void => "void".to_owned(),
            Type::Null => "null".to_owned(),
            Type::Primitive(ty) => ty.source_name().to_owned(),
            Type::Class(class) => class.source_name(classes),
            Type::Array(array) => {
                let element = Type::from(array.element()).source_name(classes);
                let dims = "[]".repeat(usize::from(array.dims()));
                format!("{element}{dims}")
            }
        }
    }
}

impl From<PrimitiveType> for Type {
    fn from(value: PrimitiveType) -> Self {
        Type::Primitive(value)
    }
}

impl From<PrimitiveType> for ArrayElement {
    fn from(value: PrimitiveType) -> Self {
        ArrayElement::Primitive(value)
    }
}

impl From<ClassType> for ArrayElement {
    fn from(value: ClassType) -> Self {
        ArrayElement::Class(value)
    }
}

impl From<ArrayElement> for Type {
    fn from(value: ArrayElement) -> Self {
        match value {
            ArrayElement::Primitive(ty) => Type::Primitive(ty),
            ArrayElement::Class(class) => Type::Class(class),
        }
    }
}

impl SourceType {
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
            SourceType::Variable(_) | SourceType::Unknown(_) => {
                classes.upper(self).ty().erasure(classes)
            }
            SourceType::Array(array) => {
                let element = match array.element() {
                    SourceElement::Primitive(ty) => ArrayElement::Primitive(ty),
                    SourceElement::Class(class) => ArrayElement::Class(class.class),
                    SourceElement::Intersection(id) => {
                        ArrayElement::Class(intersection_class(classes, id))
                    }
                    SourceElement::Variable(_) | SourceElement::Unknown(_) => {
                        return classes.upper(self).ty().erasure(classes);
                    }
                };
                Type::Array(ArrayType::new(element, array.dims()))
            }
        }
    }

    /// The type as a diagnostic writes it.
    pub(crate) fn source_name(self, classes: &ClassTable<'_>) -> String {
        let Some((id, dims)) = classes.upper(self).intersection() else {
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

impl From<Type> for SourceType {
    /// The type without type arguments.
    fn from(value: Type) -> Self {
        match value {
            Type::Void => SourceType::Void,
            Type::Null => SourceType::Null,
            Type::Primitive(ty) => SourceType::Primitive(ty),
            Type::Class(class) => SourceType::erased(class),
            Type::Array(array) => SourceType::with_dims(array.element().into(), array.dims()),
        }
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
