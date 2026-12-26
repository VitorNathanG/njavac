//! The classes of one compilation and the types over them.

mod class_table;

use std::num::NonZeroU8;
use std::sync::Arc;

use crate::fxhash::FxHashMap;
use crate::library::{CapturedParameter, JAVA_LANG_OBJECT, JAVA_LANG_STRING, LibraryClassId};
use crate::primitive::PrimitiveType;

pub use class_table::{ClassTable, ClassTableError, join_package};
pub(crate) use class_table::{LocalContext, LocalScope, Parents, SourceMembers};

/// Index of a class declared in source, valid in the `ClassTable` that issued it.
/// Stored as bytes so that it does not raise the alignment of `Type`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ClassId([u8; 2]);

impl ClassId {
    pub(crate) fn index(self) -> usize {
        usize::from(u16::from_ne_bytes(self.0))
    }
}

/// The different values of one kind in a compilation, in the order of their first use.
#[derive(Debug)]
struct Interned<T> {
    values: Vec<Arc<T>>,
    ids: FxHashMap<Arc<T>, InternedId>,
}

impl<T> Default for Interned<T> {
    fn default() -> Self {
        Self {
            values: Vec::new(),
            ids: FxHashMap::default(),
        }
    }
}

impl<T: Eq + std::hash::Hash> Interned<T> {
    fn get(&self, id: InternedId) -> Arc<T> {
        Arc::clone(&self.values[usize::from(u16::from_ne_bytes(id.0))])
    }

    /// The identifier of `value`, which is the same for equal ones. Nothing for a new value if
    /// there are too many.
    fn add(&mut self, value: T) -> Option<InternedId> {
        if let Some(&id) = self.ids.get(&value) {
            return Some(id);
        }
        let id = InternedId(u16::try_from(self.values.len()).ok()?.to_ne_bytes());
        let value = Arc::new(value);
        self.values.push(Arc::clone(&value));
        self.ids.insert(value, id);
        Some(id)
    }
}

/// A reference class type of the supported subset.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ClassType {
    Object,
    String,
    /// A class declared in source.
    Source(ClassId),
    /// A class or interface of the library other than `Object` and `String`, or one that an
    /// intersection type induces.
    Library(LibraryClassId),
}

/// What is certain about the type arguments of a type (JLS 25 §4.5). A class for which
/// [`ClassTable::has_raw_type`] does not hold has none.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum TypeArguments {
    /// The type is raw (JLS 25 §4.8), or neither the class nor one of its enclosing instances
    /// has type parameters. If the class file of one is missing, it is not known which.
    None,
    /// The type has type arguments, which are not known.
    Given,
    /// The type has these type arguments, of which parts can be unknown.
    Known(ArgumentsId),
    /// The type is raw or has type arguments.
    Perhaps,
}

/// A class or interface with the type arguments of the type that names it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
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

/// An intersection type (JLS 25 §4.9) of a class and interfaces, of which none is a supertype of
/// another one, except that `Object` stands for a missing class.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Intersection {
    pub(crate) class: ClassUse,
    /// In the order of the binary names.
    pub(crate) interfaces: Vec<ClassUse>,
}

impl Intersection {
    /// The class and the interfaces.
    pub(crate) fn parts(&self) -> impl Iterator<Item = ClassUse> {
        std::iter::once(self.class).chain(self.interfaces.iter().copied())
    }
}

/// Stored as bytes so that it does not raise the alignment of the types that hold it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct InternedId([u8; 2]);

/// The class or interface that an intersection type induces.
#[derive(Debug)]
pub(crate) struct InducedClass {
    pub(crate) class: ClassType,
    /// For each of its type parameters the one of a part whose type variable it stands for.
    captured: Vec<CapturedParameter>,
}

/// Identity of an intersection type in the [`ClassTable`] that issued it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct IntersectionId(InternedId);

/// Identity of a list of type arguments in the [`ClassTable`] that issued it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ArgumentsId(InternedId);

impl ClassType {
    pub fn as_source(self) -> Option<ClassId> {
        match self {
            ClassType::Source(id) => Some(id),
            _ => None,
        }
    }

    /// The binary name with slashes.
    pub fn internal_name<'t>(self, classes: &'t ClassTable<'_>) -> &'t str {
        match self {
            ClassType::String => JAVA_LANG_STRING,
            ClassType::Source(id) => classes.internal_name(id),
            ClassType::Library(id) => &classes.library().record(id).name,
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
                let name = &classes.library().record(id).name;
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

    /// An array type with the same number of dimensions.
    pub fn with_element(self, element: impl Into<ArrayElement>) -> Self {
        Self::new(element.into(), self.dims)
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

#[cfg(test)]
mod tests {
    use super::Interned;

    #[test]
    fn equal_values_have_one_identifier_also_in_a_full_table() {
        let mut table = Interned::default();
        let ids: Vec<_> = (0..=65_535).map(|it| table.add(it)).collect();
        assert!(ids.iter().all(Option::is_some));
        assert_eq!(table.add(65_536), None);
        assert_eq!(table.add(7), ids[7]);
        assert_eq!(*table.get(ids[7].unwrap()), 7);
        assert_ne!(ids[7], ids[8]);
    }
}
