//! The identifiers of classes, the types of the source language over them, and what is known about
//! these types.

use std::num::NonZeroU8;
use std::sync::Arc;

use crate::fxhash::FxHashMap;
use crate::primitive::PrimitiveType;

pub(crate) const JAVA_LANG_OBJECT: &str = "java/lang/Object";
pub(crate) const JAVA_LANG_STRING: &str = "java/lang/String";

/// Index of a class declared in source, valid in the `ClassTable` that issued it.
/// Stored as bytes so that it does not raise the alignment of `Type`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ClassId([u8; 2]);

impl ClassId {
    pub(crate) fn new(index: u16) -> Self {
        Self(index.to_ne_bytes())
    }

    pub(crate) fn index(self) -> usize {
        usize::from(u16::from_ne_bytes(self.0))
    }
}

/// A class of the library, valid in the `UsedClasses` that issued it. Stored as
/// bytes so that it does not raise the alignment of the types that hold it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LibraryClassId([u8; 2]);

impl LibraryClassId {
    pub(crate) fn new(index: u16) -> Self {
        Self(index.to_ne_bytes())
    }

    pub(crate) fn index(self) -> usize {
        usize::from(u16::from_ne_bytes(self.0))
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

impl ClassType {
    pub fn as_source(self) -> Option<ClassId> {
        match self {
            ClassType::Source(id) => Some(id),
            _ => None,
        }
    }
}

/// What is certain about the type arguments of a type (JLS 25 §4.5). A class for which
/// `ClassTable::has_raw_type` does not hold has none.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum TypeArguments {
    /// The type is raw (JLS 25 §4.8) or an erasure (§4.6), or neither the class nor one of its
    /// enclosing instances has type parameters. If the class file of one is missing, it is not
    /// known which.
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
    /// The class without type arguments: the erasure of its types (JLS 25 §4.6), the only type of a
    /// class without type parameters, or a class of which only the declaration matters.
    pub(crate) fn erased(class: ClassType) -> Self {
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

/// The different values of one kind in a compilation, in the order of their first use.
#[derive(Debug)]
pub(crate) struct Interned<T> {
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
    pub(crate) fn get(&self, id: InternedId) -> Arc<T> {
        Arc::clone(&self.values[usize::from(u16::from_ne_bytes(id.0))])
    }

    /// The identifier of `value`, which is the same for equal ones. Nothing for a new value if
    /// there are too many.
    pub(crate) fn add(&mut self, value: T) -> Option<InternedId> {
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

/// Stored as bytes so that it does not raise the alignment of the types that hold it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct InternedId([u8; 2]);

/// Identity of an intersection type in the `ClassTable` that issued it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct IntersectionId(pub(crate) InternedId);

/// Identity of a list of type arguments in the `ClassTable` that issued it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ArgumentsId(pub(crate) InternedId);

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
    pub(crate) fn element(self) -> SourceElement {
        self.element
    }

    pub(crate) fn dims(self) -> NonZeroU8 {
        self.dims
    }

    /// The type of `a[i]` for an array `a` of this type.
    pub(crate) fn component_type(self) -> SourceType {
        SourceType::with_dims(self.element, self.dims.get() - 1).with_arguments(self.arguments)
    }
}

impl SourceType {
    /// The type of a class without type arguments, as [`ClassUse::erased`] gives it.
    pub(crate) const fn erased(class: ClassType) -> Self {
        SourceType::Class(class, TypeArguments::None)
    }

    /// The type with other type arguments of its class or element.
    pub(crate) fn with_arguments(self, arguments: TypeArguments) -> Self {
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
    pub(crate) fn arguments(self) -> TypeArguments {
        match self {
            SourceType::Class(_, arguments) => arguments,
            SourceType::Array(array) => array.arguments,
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Intersection(_) => TypeArguments::None,
        }
    }

    pub(crate) fn object() -> Self {
        SourceType::erased(ClassType::Object)
    }

    pub(crate) fn string() -> Self {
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
    pub(crate) fn array_of(component: SourceType) -> Self {
        let (element, dims) = match component {
            SourceType::Class(class, _) => (class.into(), 0),
            SourceType::Intersection(id) => (SourceElement::Intersection(id), 0),
            SourceType::Array(array) => (array.element, array.dims.get()),
            SourceType::Void | SourceType::Null | SourceType::Primitive(_) => {
                unreachable!("the component has a reference type")
            }
        };
        SourceType::with_dims(element, dims + 1).with_arguments(component.arguments())
    }

    /// The intersection type that this type is or has as array element, and the dimensions of the
    /// array.
    #[inline]
    pub(crate) fn intersection(self) -> Option<(IntersectionId, u8)> {
        match self {
            SourceType::Intersection(id) => Some((id, 0)),
            SourceType::Array(array) => match array.element {
                SourceElement::Intersection(id) => Some((id, array.dims.get())),
                SourceElement::Primitive(_) | SourceElement::Class(_) => None,
            },
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Class(_, _) => None,
        }
    }

    pub(crate) fn as_primitive(self) -> Option<PrimitiveType> {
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
    pub(crate) fn is_class_or_intersection(self) -> bool {
        matches!(self, SourceType::Class(..) | SourceType::Intersection(_))
    }

    /// The class or interface that the type names, with its type arguments.
    pub(crate) fn as_class(self) -> Option<ClassUse> {
        match self {
            SourceType::Class(class, arguments) => Some(ClassUse { class, arguments }),
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Intersection(_)
            | SourceType::Array(_) => None,
        }
    }

    pub(crate) fn as_array(self) -> Option<SourceArray> {
        match self {
            SourceType::Array(array) => Some(array),
            SourceType::Void
            | SourceType::Null
            | SourceType::Primitive(_)
            | SourceType::Class(_, _)
            | SourceType::Intersection(_) => None,
        }
    }

    pub(crate) fn is_void(self) -> bool {
        self == SourceType::Void
    }

    pub(crate) fn primitive(self) -> PrimitiveType {
        self.as_primitive()
            .expect("reference type used as a primitive")
    }

    pub(crate) fn is_boolean(self) -> bool {
        self == SourceType::Primitive(PrimitiveType::Boolean)
    }

    pub(crate) fn is_string(self) -> bool {
        self == SourceType::string()
    }

    pub(crate) fn is_array(self) -> bool {
        self.as_array().is_some()
    }

    pub(crate) fn is_reference(self) -> bool {
        match self {
            SourceType::Class(_, _) | SourceType::Intersection(_) | SourceType::Array(_) => true,
            SourceType::Void | SourceType::Null | SourceType::Primitive(_) => false,
        }
    }

    pub(crate) fn is_reference_or_null(self) -> bool {
        self.is_reference() || self == SourceType::Null
    }

    pub(crate) fn is_primitive_or_string(self) -> bool {
        self.as_primitive().is_some() || self.is_string()
    }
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

/// Why there is no answer. If there are several reasons, the first one in this order counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Unknown {
    /// A class file is missing or damaged.
    ClassFile,
    /// The class files do not fit each other, because they come from different versions.
    Mismatch,
    /// The question is beyond a limit of the compiler.
    Limit,
    /// The lower bound of a type variable can change the answer.
    LowerBound,
    /// Type arguments leave the answer open. This also stands for each reason without a name.
    TypeArguments,
}

/// Whether something holds, or why this is not known.
pub(crate) type Certain = Result<bool, Unknown>;

/// `answer` if it `is_known`, where nothing else has the reason.
pub(crate) fn known_if(is_known: bool, answer: bool) -> Certain {
    is_known.then_some(answer).ok_or(Unknown::TypeArguments)
}

/// Take one from the work that is `left`.
pub(crate) fn take_work(left: &mut usize) -> Result<(), Unknown> {
    *left = left.checked_sub(1).ok_or(Unknown::Limit)?;
    Ok(())
}

/// Whether all parts hold, where a part without an answer matters only if no part fails.
pub(crate) fn all_hold(answers: impl IntoIterator<Item = Certain>) -> Certain {
    let mut known = Ok(true);
    for answer in answers {
        match (answer, known) {
            (Ok(true), _) => {}
            (Ok(false), _) => return answer,
            (Err(reason), Err(other)) => known = Err(reason.min(other)),
            (Err(_), Ok(_)) => known = answer,
        }
    }
    known
}

/// Whether one of the parts holds, where a part without an answer matters only if none does.
pub(crate) fn any_holds(answers: impl IntoIterator<Item = Certain>) -> Certain {
    all_hold(answers.into_iter().map(|it| it.map(|it| !it))).map(|it| !it)
}

/// Both values, unless one is not known.
pub(crate) fn both<A, B>(a: Result<A, Unknown>, b: Result<B, Unknown>) -> Result<(A, B), Unknown> {
    match (a, b) {
        (Ok(a), Ok(b)) => Ok((a, b)),
        (Err(a), Err(b)) => Err(a.min(b)),
        (Err(reason), Ok(_)) | (Ok(_), Err(reason)) => Err(reason),
    }
}

/// Whether the elements of two lists are equal in pairs.
pub(crate) fn all_equal<T>(a: &[T], b: &[T], is_equal: impl Fn(&T, &T) -> Certain) -> Certain {
    if a.len() != b.len() {
        return Ok(false);
    }
    all_hold(a.iter().zip(b).map(|(a, b)| is_equal(a, b)))
}

#[cfg(test)]
mod tests {
    use super::Unknown::{ClassFile, Limit, LowerBound, Mismatch, TypeArguments};
    use super::{Interned, all_hold, any_holds, both};

    #[test]
    fn an_answer_that_decides_wins_and_then_the_first_reason() {
        for (a, b, all, any) in [
            (Ok(true), Ok(false), Ok(false), Ok(true)),
            (Ok(true), Err(Limit), Err(Limit), Ok(true)),
            (Ok(false), Err(Limit), Ok(false), Err(Limit)),
            (
                Err(ClassFile),
                Err(Mismatch),
                Err(ClassFile),
                Err(ClassFile),
            ),
            (Err(Mismatch), Err(Limit), Err(Mismatch), Err(Mismatch)),
            (Err(Limit), Err(LowerBound), Err(Limit), Err(Limit)),
            (
                Err(LowerBound),
                Err(TypeArguments),
                Err(LowerBound),
                Err(LowerBound),
            ),
        ] {
            for answers in [[a, b], [b, a]] {
                assert_eq!(
                    (all_hold(answers), any_holds(answers)),
                    (all, any),
                    "{answers:?}"
                );
            }
        }
        assert_eq!((all_hold([]), any_holds([])), (Ok(true), Ok(false)));
        for (a, b, expected) in [
            (Ok(1), Ok(2), Ok((1, 2))),
            (Ok(1), Err(Limit), Err(Limit)),
            (Err(Limit), Ok(2), Err(Limit)),
            (Err(Mismatch), Err(ClassFile), Err(ClassFile)),
            (Err(ClassFile), Err(Mismatch), Err(ClassFile)),
        ] {
            assert_eq!(both(a, b), expected);
        }
    }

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
