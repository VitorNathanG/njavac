//! Conversions between reference types, and between primitive and reference types.

use std::cmp::Ordering;
use std::num::NonZeroU8;

use super::primitive_widens_to;
use crate::ast::{ArrayElement, ClassTable, ClassType, Type};
use crate::fxhash::FxHashMap;
use crate::library::{
    ACC_FINAL, CLONEABLE, ClassFileRecord, JAVA_LANG_STRING, LibraryClassId, LibraryError,
    SERIALIZABLE,
};

type Answer = Result<bool, LibraryError>;

fn has_library_supertype(
    classes: &ClassTable<'_>,
    class: LibraryClassId,
    supertype: &str,
) -> Answer {
    let supertypes = classes.supertypes(class)?;
    Ok(supertypes.iter().any(|it| it.record.name == supertype))
}

fn is_class_subtype(classes: &ClassTable<'_>, sub: ClassType, sup: ClassType) -> Answer {
    if sub == sup || sup == ClassType::Object {
        return Ok(true);
    }
    match (sub, sup) {
        (_, ClassType::Library(sup)) => {
            let sup = classes.library().record(sup).name.as_str();
            match sub {
                ClassType::Library(sub) => has_library_supertype(classes, sub, sup),
                ClassType::String => {
                    let string = classes.library().require(JAVA_LANG_STRING)?;
                    has_library_supertype(classes, string, sup)
                }
                ClassType::Serializable => Ok(sup == SERIALIZABLE),
                ClassType::CloneableSerializable => Ok(sup == SERIALIZABLE || sup == CLONEABLE),
                ClassType::Object | ClassType::Source(_) => Ok(false),
            }
        }
        (ClassType::Library(sub), ClassType::Source(_)) => {
            // This fails if a source class is among the supertypes.
            classes.supertypes(sub)?;
            Ok(false)
        }
        (ClassType::Library(sub), ClassType::Serializable) => {
            has_library_supertype(classes, sub, SERIALIZABLE)
        }
        (ClassType::Library(sub), ClassType::CloneableSerializable) => {
            Ok(has_library_supertype(classes, sub, SERIALIZABLE)?
                && has_library_supertype(classes, sub, CLONEABLE)?)
        }
        (ClassType::String | ClassType::CloneableSerializable, ClassType::Serializable) => Ok(true),
        _ => Ok(false),
    }
}

/// Whether every array is a subtype of `sup`: it is an `Object`, `Cloneable`,
/// and `Serializable`.
fn is_array_supertype(classes: &ClassTable<'_>, sup: ClassType) -> bool {
    match sup {
        ClassType::Object | ClassType::Serializable | ClassType::CloneableSerializable => true,
        ClassType::Library(sup) => {
            matches!(
                classes.library().record(sup).name.as_str(),
                SERIALIZABLE | CLONEABLE
            )
        }
        ClassType::String | ClassType::Source(_) => false,
    }
}

/// Reference subtyping (JLS 25 §4.10.2, §4.10.3) over `null`, classes, and arrays.
pub(super) fn is_reference_subtype(classes: &ClassTable<'_>, sub: Type, sup: Type) -> Answer {
    match (sub, sup) {
        (Type::Null, _) => Ok(sup.is_reference_or_null()),
        (Type::Class(sub), Type::Class(sup)) => is_class_subtype(classes, sub, sup),
        (Type::Array(_), Type::Class(sup)) => Ok(is_array_supertype(classes, sup)),
        (Type::Array(sub_array), Type::Array(sup_array)) => {
            if sub_array == sup_array {
                return Ok(true);
            }
            let ArrayElement::Class(sup_class) = sup_array.element() else {
                return Ok(false);
            };
            match (sub_array.dims().cmp(&sup_array.dims()), sub_array.element()) {
                (Ordering::Equal, ArrayElement::Class(sub_class)) => {
                    is_class_subtype(classes, sub_class, sup_class)
                }
                (Ordering::Greater, _) => Ok(is_array_supertype(classes, sup_class)),
                (Ordering::Less | Ordering::Equal, _) => Ok(false),
            }
        }
        _ => Ok(false),
    }
}

/// The class of the library that `ty` is or has as array element.
fn library_class(ty: Type) -> Option<LibraryClassId> {
    match ty {
        Type::Class(ClassType::Library(class)) => Some(class),
        Type::Array(array) => match array.element() {
            ArrayElement::Class(ClassType::Library(class)) => Some(class),
            _ => None,
        },
        _ => None,
    }
}

/// Whether `ty` is a class of the library or an array of one.
pub(super) fn uses_library(ty: Type) -> bool {
    library_class(ty).is_some()
}

/// What the language says about the two operands of `==`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Support {
    Valid,
    Invalid,
    /// The program can be valid, but the compiler does not decide it.
    Unsupported,
}

/// Whether `==` accepts two reference or `null` operands (JLS 25 §15.21.3): one type
/// must convert to the other by casting. If the wider type is generic, that depends on
/// type arguments and is unsupported.
pub(super) fn reference_comparison(
    classes: &ClassTable<'_>,
    a: Type,
    b: Type,
) -> Result<Support, LibraryError> {
    if a == Type::Null || b == Type::Null {
        return Ok(Support::Valid);
    }
    let wider = if is_reference_subtype(classes, a, b)? {
        b
    } else if is_reference_subtype(classes, b, a)? {
        a
    } else if is_castable(classes, a, b)? {
        return Ok(Support::Valid);
    } else {
        return Ok(Support::Invalid);
    };
    let is_generic = library_class(wider).is_some_and(|class| {
        let signature = classes.library().record(class).signature.as_ref();
        signature.is_some_and(|it| !it.parameters.is_empty())
    });
    Ok(if is_generic {
        Support::Unsupported
    } else {
        Support::Valid
    })
}

/// Whether a cast converts a value of the class, interface, array, or `null` type
/// `from` to `to` (JLS 25 §5.5). Type arguments are not known here, so they are not
/// compared.
pub(super) fn is_castable(classes: &ClassTable<'_>, from: Type, to: Type) -> Answer {
    if is_reference_subtype(classes, from, to)? || is_reference_subtype(classes, to, from)? {
        return Ok(true);
    }
    match (from, to) {
        (Type::Array(from), Type::Array(to)) => {
            // Primitive component types have no subtypes, so they must be equal.
            let (from, to) = (from.component_type(), to.component_type());
            Ok(from == to || is_castable(classes, from, to)?)
        }
        (Type::Class(from), Type::Class(to)) => {
            let mut disjointness = Disjointness {
                classes,
                known: FxHashMap::default(),
            };
            for &from in &declared_parts(classes, from)? {
                for &to in &declared_parts(classes, to)? {
                    if disjointness.are_disjoint(from, to)? {
                        return Ok(false);
                    }
                }
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// The classes and interfaces that a value of type `class` has. Only the type of a
/// conditional expression can be an intersection.
fn declared_parts(
    classes: &ClassTable<'_>,
    class: ClassType,
) -> Result<Vec<ClassType>, LibraryError> {
    let names: &[&str] = match class {
        ClassType::Serializable => &[SERIALIZABLE],
        ClassType::CloneableSerializable => &[CLONEABLE, SERIALIZABLE],
        _ => return Ok(vec![class]),
    };
    let library = classes.library();
    let parts = names
        .iter()
        .map(|name| library.require(name).map(ClassType::Library));
    parts.collect()
}

/// The answers of one question whether classes and interfaces are disjoint. Sealed
/// hierarchies can reach the same pair on many paths.
struct Disjointness<'c, 'l> {
    classes: &'c ClassTable<'l>,
    known: FxHashMap<(ClassType, ClassType), bool>,
}

impl Disjointness<'_, '_> {
    /// Whether it is certain that no object belongs to both (JLS 25 §5.1.6.1).
    fn are_disjoint(&mut self, a: ClassType, b: ClassType) -> Answer {
        if let Some(&known) = self.known.get(&(a, b)) {
            return Ok(known);
        }
        // A class file could permit its own supertype. The pair is not disjoint then.
        self.known.insert((a, b), false);
        let classes = self.classes;
        if is_class_subtype(classes, a, b)? || is_class_subtype(classes, b, a)? {
            return Ok(false);
        }
        let (record_a, record_b) = (class_record(classes, a)?, class_record(classes, b)?);
        let is_interface =
            |record: Option<&ClassFileRecord>| record.is_some_and(ClassFileRecord::is_interface);
        let is_final =
            |record: Option<&ClassFileRecord>| record.is_some_and(|it| it.flags & ACC_FINAL != 0);
        let are_disjoint = !is_interface(record_a) && !is_interface(record_b)
            || is_final(record_a)
            || is_final(record_b)
            || self.is_each_permitted_disjoint(record_a, b)?
            || self.is_each_permitted_disjoint(record_b, a)?;
        self.known.insert((a, b), are_disjoint);
        Ok(are_disjoint)
    }

    /// Whether `sealed` is sealed and each of its permitted types is disjoint from
    /// `other`. One that is missing or that the source declares is not.
    fn is_each_permitted_disjoint(
        &mut self,
        sealed: Option<&ClassFileRecord>,
        other: ClassType,
    ) -> Answer {
        let permitted = sealed.map_or(&[][..], |it| it.permitted.as_slice());
        for name in permitted {
            if self.classes.find(name).is_some() {
                return Ok(false);
            }
            let Some(class) = self.classes.library().find(name)? else {
                return Ok(false);
            };
            if !self.are_disjoint(ClassType::Library(class), other)? {
                return Ok(false);
            }
        }
        Ok(!permitted.is_empty())
    }
}

/// The class file of a class, or `None` for one that the source declares.
fn class_record<'c>(
    classes: &'c ClassTable<'_>,
    class: ClassType,
) -> Result<Option<&'c ClassFileRecord>, LibraryError> {
    let library = classes.library();
    match class {
        ClassType::Library(class) => Ok(Some(library.record(class))),
        ClassType::String => Ok(Some(library.record(library.require(JAVA_LANG_STRING)?))),
        _ => Ok(None),
    }
}

/// JLS 25 §15.12.2.2 strict invocation applicability / parameter specificity.
pub(super) fn is_strict_applicable(classes: &ClassTable<'_>, arg: Type, param: Type) -> Answer {
    match (arg, param) {
        (Type::Primitive(a), Type::Primitive(p)) => Ok(primitive_widens_to(a, p)),
        (a, p) if a.is_reference_or_null() && p.is_reference_or_null() => {
            is_reference_subtype(classes, a, p)
        }
        _ => Ok(false),
    }
}

/// Whether `ty` is an interface of the library.
pub(super) fn is_interface(classes: &ClassTable<'_>, ty: Type) -> bool {
    matches!(ty, Type::Class(ClassType::Library(class))
        if classes.library().record(class).is_interface())
}

/// Whether `ty` is one of the classes that box a primitive value.
pub(super) fn is_wrapper(classes: &ClassTable<'_>, ty: Type) -> bool {
    let Type::Class(ClassType::Library(class)) = ty else {
        return false;
    };
    matches!(
        classes.library().record(class).name.as_str(),
        "java/lang/Boolean"
            | "java/lang/Byte"
            | "java/lang/Short"
            | "java/lang/Character"
            | "java/lang/Integer"
            | "java/lang/Long"
            | "java/lang/Float"
            | "java/lang/Double"
    )
}

/// Whether a conversion between these types could be a boxing or unboxing
/// conversion, which is unsupported.
pub(super) fn could_box(classes: &ClassTable<'_>, a: Type, b: Type) -> bool {
    let reference = match (a, b) {
        (Type::Primitive(_), reference) | (reference, Type::Primitive(_)) => reference,
        _ => return false,
    };
    match reference {
        Type::Class(
            ClassType::Object | ClassType::Serializable | ClassType::CloneableSerializable,
        ) => true,
        Type::Class(ClassType::Library(class)) => {
            let record = classes.library().record(class);
            record.is_interface()
                || record.name == "java/lang/Number"
                || is_wrapper(classes, reference)
        }
        _ => false,
    }
}

/// Type of a reference conditional (JLS 25 §15.25.3), or `None` if it is
/// unsupported. Array operands merge one dimension at a time, so `int[][]` and
/// `long[][]` yield an array whose component is `Object & Cloneable & Serializable`.
pub(crate) fn conditional_reference_type(
    classes: &ClassTable<'_>,
    a: Type,
    b: Type,
) -> Result<Option<Type>, LibraryError> {
    if a == Type::Null {
        return Ok(Some(b));
    }
    if b == Type::Null {
        return Ok(Some(a));
    }
    let has_library_type = uses_library(a) || uses_library(b);
    let (mut x, mut y) = (a, b);
    let mut shared_dims = 0u8;
    let merged = loop {
        if is_reference_subtype(classes, x, y)? {
            break y;
        }
        if is_reference_subtype(classes, y, x)? {
            break x;
        }
        if has_library_type {
            return Ok(None);
        }
        match (x, y) {
            (Type::Array(ax), Type::Array(ay)) => {
                (x, y) = (ax.component_type(), ay.component_type());
                if x.as_primitive().is_some() || y.as_primitive().is_some() {
                    break Type::cloneable_serializable();
                }
                shared_dims += 1;
            }
            // A source class implements no interface.
            (Type::Class(ClassType::Source(_)), _) | (_, Type::Class(ClassType::Source(_))) => {
                break Type::object();
            }
            // `String` against an array or another array's common supertype.
            _ => break Type::serializable(),
        }
    };
    Ok(Some(wrap_dims(merged, shared_dims)))
}

/// Add `extra` array dimensions around a reference type.
fn wrap_dims(ty: Type, extra: u8) -> Type {
    let (element, dims) = match ty {
        Type::Class(class) => (class.into(), 0),
        Type::Array(array) => (array.element(), array.dims()),
        Type::Void | Type::Null | Type::Primitive(_) => {
            panic!("cannot add array dimensions to {ty:?}")
        }
    };
    let total = dims
        .checked_add(extra)
        .expect("merged array type exceeds the dimensions of its operands");
    NonZeroU8::new(total).map_or(ty, |dims| Type::array(element, dims))
}
