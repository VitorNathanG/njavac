//! Conversions between reference types, and between primitive and reference types.

use std::cmp::Ordering;

use super::{SourceType, TypeArguments, primitive_widens_to};
use crate::ast::{ArrayElement, ClassTable, ClassType, PrimitiveType, Type};
use crate::fxhash::FxHashMap;
use crate::library::{
    ACC_FINAL, Access, CLONEABLE, ClassFileRecord, LibraryClassId, LibraryError, Origin,
    SERIALIZABLE, Supertype, View,
};

type Answer = Result<bool, LibraryError>;

fn has_supertype(classes: &ClassTable<'_>, class: ClassType, supertype: &str) -> Answer {
    let supertypes = classes.supertypes(class)?;
    Ok(supertypes.iter().any(|it| it.record.name == supertype))
}

pub(crate) fn is_class_subtype(classes: &ClassTable<'_>, sub: ClassType, sup: ClassType) -> Answer {
    if sub == sup || sup == ClassType::Object {
        return Ok(true);
    }
    match (sub, sup) {
        // `String` is final.
        (ClassType::Object, _) | (_, ClassType::Object | ClassType::String) => Ok(false),
        (ClassType::Source(sub), _) if !classes.has_supertypes(sub) => Ok(false),
        // The JDK extends no class of a program.
        (ClassType::String, ClassType::Source(_)) => Ok(false),
        (ClassType::Library(sub), ClassType::Source(_))
            if classes.library().record(sub).origin == Origin::Jdk =>
        {
            Ok(false)
        }
        (ClassType::String | ClassType::CloneableSerializable, ClassType::Serializable) => Ok(true),
        (
            ClassType::Serializable | ClassType::CloneableSerializable,
            ClassType::Library(_) | ClassType::Source(_),
        ) => {
            let sup = sup.internal_name(classes);
            Ok(sup == SERIALIZABLE || sub == ClassType::CloneableSerializable && sup == CLONEABLE)
        }
        (ClassType::String | ClassType::Serializable, ClassType::CloneableSerializable) => {
            Ok(false)
        }
        (_, ClassType::Library(_) | ClassType::Source(_)) => {
            has_supertype(classes, sub, sup.internal_name(classes))
        }
        (_, ClassType::Serializable) => has_supertype(classes, sub, SERIALIZABLE),
        (_, ClassType::CloneableSerializable) => {
            Ok(has_supertype(classes, sub, SERIALIZABLE)?
                && has_supertype(classes, sub, CLONEABLE)?)
        }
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

/// Subtyping of erased types (JLS 25 §4.10.2, §4.10.3) over `null`, classes, and arrays.
pub(super) fn is_erased_subtype(classes: &ClassTable<'_>, sub: Type, sup: Type) -> Answer {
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

/// Reference subtyping (JLS 25 §4.10.2, §4.10.3) over `null`, classes, and arrays.
pub(super) fn is_reference_subtype(
    classes: &ClassTable<'_>,
    sub: SourceType,
    sup: SourceType,
) -> Answer {
    is_erased_subtype(classes, sub.erasure(), sup.erasure())
}

/// Whether it is not known if `ty`, which the source names, or its element is raw or has type
/// arguments: the name of an inner class of a generic class can stand for both (JLS 25 §4.8).
/// The supertypes of the class are not needed, and their files can be missing.
pub(super) fn is_perhaps_raw(
    classes: &ClassTable<'_>,
    ty: SourceType,
) -> Result<bool, LibraryError> {
    let Some(class) = class_of(ty) else {
        return Ok(false);
    };
    let Some(record) = classes.record(class)? else {
        return Ok(false);
    };
    let library = classes.library().library();
    library.is_in_generic_class(record, &|name| classes.find(name).is_some())
}

/// The class of `ty` or of its element.
pub(super) fn class_of(ty: SourceType) -> Option<ClassType> {
    match ty {
        SourceType::Class(class, _) => Some(class),
        SourceType::Array(array) => match array.element() {
            ArrayElement::Class(class) => Some(class),
            ArrayElement::Primitive(_) => None,
        },
        SourceType::Void | SourceType::Null | SourceType::Primitive(_) => None,
    }
}

/// How `ty`, or its element, sees `class`, which is its class or a supertype of it.
fn view(
    classes: &ClassTable<'_>,
    ty: SourceType,
    class: LibraryClassId,
) -> Result<View, LibraryError> {
    let hierarchy = class_of(ty).map(|it| classes.hierarchy(it)).transpose()?;
    let name = &classes.library().record(class).name;
    Ok(hierarchy.flatten().map_or(View::NotRaw, |it| {
        let position = it.types.iter().position(|it| it.record.name == *name);
        let has_arguments = ty.arguments().are_given();
        position.map_or(View::NotRaw, |position| it.view(has_arguments, position))
    }))
}

/// Reference subtyping (JLS 25 §4.10.2, §4.10.3) that tells raw types from those with type
/// arguments: `List<?>` is a subtype of `List`, and not the reverse. Nothing if the class files
/// leave it open. Whether two types have different type arguments is not known.
pub(super) fn is_subtype(
    classes: &ClassTable<'_>,
    sub: SourceType,
    sup: SourceType,
) -> Result<Option<bool>, LibraryError> {
    if sub == sup {
        return Ok(Some(true));
    }
    if !is_reference_subtype(classes, sub, sup)? {
        return Ok(Some(false));
    }
    let class = match sup.arguments() {
        TypeArguments::None => None,
        TypeArguments::Unknown => library_class(sup),
    };
    let Some(class) = class else {
        return Ok(Some(true));
    };
    Ok(match view(classes, sub, class)? {
        View::Raw => Some(false),
        View::NotRaw => Some(true),
        View::Undecided => None,
    })
}

/// The class of the library that `ty` is or has as array element.
fn library_class(ty: SourceType) -> Option<LibraryClassId> {
    match class_of(ty)? {
        ClassType::Library(class) => Some(class),
        ClassType::Object
        | ClassType::String
        | ClassType::Serializable
        | ClassType::CloneableSerializable
        | ClassType::Source(_) => None,
    }
}

/// Whether `ty` is a class of the library or an array of one.
pub(super) fn uses_library(ty: SourceType) -> bool {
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
/// must convert to the other by casting. If the wider type is generic and neither operand
/// has it as a raw type, that depends on type arguments and is unsupported.
pub(super) fn reference_comparison(
    classes: &ClassTable<'_>,
    a: SourceType,
    b: SourceType,
) -> Result<Support, LibraryError> {
    if a == SourceType::Null || b == SourceType::Null {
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
    let has_raw = match generic_class(classes, wider) {
        None => true,
        Some(class) => {
            view(classes, a, class)? == View::Raw || view(classes, b, class)? == View::Raw
        }
    };
    Ok(if has_raw {
        Support::Valid
    } else {
        Support::Unsupported
    })
}

/// The class with type parameters that `ty` is or has as array element.
fn generic_class(classes: &ClassTable<'_>, ty: SourceType) -> Option<LibraryClassId> {
    library_class(ty).filter(|&it| classes.library().record(it).is_generic())
}

/// Whether a cast converts a value of the class, interface, array, or `null` type
/// `from` to `to` (JLS 25 §5.5). Type arguments are not known here, so they are not
/// compared.
pub(super) fn is_castable(classes: &ClassTable<'_>, from: SourceType, to: SourceType) -> Answer {
    if is_reference_subtype(classes, from, to)? || is_reference_subtype(classes, to, from)? {
        return Ok(true);
    }
    match (from, to) {
        (SourceType::Array(from), SourceType::Array(to)) => {
            // Primitive component types have no subtypes, so they must be equal.
            let (from, to) = (from.component_type(), to.component_type());
            Ok(from == to || is_castable(classes, from, to)?)
        }
        (SourceType::Class(from, _), SourceType::Class(to, _)) => {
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
        (SourceType::Class(_, _), SourceType::Array(_))
        | (SourceType::Array(_), SourceType::Class(_, _))
        | (SourceType::Void | SourceType::Null | SourceType::Primitive(_), _)
        | (_, SourceType::Void | SourceType::Null | SourceType::Primitive(_)) => Ok(false),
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
        let (record_a, record_b) = (classes.record(a)?, classes.record(b)?);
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

/// JLS 25 §15.12.2.2 strict invocation applicability / parameter specificity.
pub(super) fn is_strict_applicable(
    classes: &ClassTable<'_>,
    arg: SourceType,
    param: SourceType,
) -> Answer {
    match (arg.as_primitive(), param.as_primitive()) {
        (Some(arg), Some(param)) => Ok(primitive_widens_to(arg, param)),
        (None, None) => is_reference_subtype(classes, arg, param),
        (Some(_), None) | (None, Some(_)) => Ok(false),
    }
}

/// Whether an argument converts to a parameter in a loose invocation context, by boxing and
/// widening or by unboxing and widening (JLS 25 §5.3).
pub(super) fn is_loosely_applicable(
    classes: &ClassTable<'_>,
    arg: SourceType,
    param: SourceType,
) -> Answer {
    match (arg, param) {
        (SourceType::Primitive(value), SourceType::Class(_, _)) => {
            let wrapper = classes.class_type(value.wrapper_name())?;
            is_reference_subtype(classes, SourceType::class(wrapper), param)
        }
        (SourceType::Class(_, _), SourceType::Primitive(param)) => {
            Ok(unboxed_type(classes, arg).is_some_and(|it| primitive_widens_to(it, param)))
        }
        (SourceType::Void | SourceType::Null | SourceType::Array(_), _)
        | (_, SourceType::Void | SourceType::Null | SourceType::Array(_))
        | (SourceType::Primitive(_), SourceType::Primitive(_))
        | (SourceType::Class(_, _), SourceType::Class(_, _)) => {
            is_strict_applicable(classes, arg, param)
        }
    }
}

pub(super) fn is_interface(classes: &ClassTable<'_>, class: ClassType) -> bool {
    match class {
        ClassType::Library(class) => classes.library().record(class).is_interface(),
        ClassType::Source(class) => classes.is_interface(class),
        _ => false,
    }
}

const PRIMITIVE_TYPES: [PrimitiveType; 8] = [
    PrimitiveType::Boolean,
    PrimitiveType::Byte,
    PrimitiveType::Short,
    PrimitiveType::Char,
    PrimitiveType::Int,
    PrimitiveType::Long,
    PrimitiveType::Float,
    PrimitiveType::Double,
];

/// The type of the values that `ty` boxes, if it is a wrapper class (JLS 25 §5.1.8).
pub(super) fn unboxed_type(classes: &ClassTable<'_>, ty: SourceType) -> Option<PrimitiveType> {
    let ClassType::Library(class) = ty.as_class()?.class else {
        return None;
    };
    let name = classes.library().record(class).name.as_str();
    let mut types = PRIMITIVE_TYPES.into_iter();
    types.find(|it| it.wrapper_name() == name)
}

/// Type of a reference conditional (JLS 25 §15.25.3), or `None` if it is
/// unsupported. Array operands merge one dimension at a time, so `int[][]` and
/// `long[][]` yield an array whose component is `Object & Cloneable & Serializable`.
pub(crate) fn conditional_reference_type(
    classes: &ClassTable<'_>,
    a: SourceType,
    b: SourceType,
) -> Result<Option<SourceType>, LibraryError> {
    if a == SourceType::Null {
        return Ok(Some(b));
    }
    if b == SourceType::Null {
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
        match (x, y) {
            (SourceType::Array(ax), SourceType::Array(ay)) => {
                (x, y) = (ax.component_type(), ay.component_type());
                if x.as_primitive().is_some() || y.as_primitive().is_some() {
                    if has_library_type {
                        return Ok(None);
                    }
                    break SourceType::class(ClassType::CloneableSerializable);
                }
                shared_dims += 1;
            }
            (
                SourceType::Class(
                    x @ (ClassType::String | ClassType::Library(_) | ClassType::Source(_)),
                    _,
                ),
                SourceType::Class(
                    y @ (ClassType::String | ClassType::Library(_) | ClassType::Source(_)),
                    _,
                ),
            ) => match common_superclass(classes, &[x, y])? {
                Some(class) => break SourceType::class(class),
                None => return Ok(None),
            },
            _ if has_library_type => return Ok(None),
            // Against an array or the common supertype of arrays.
            (
                SourceType::Class(class @ ClassType::Source(class_id), _),
                SourceType::Class(_, _) | SourceType::Array(_),
            )
            | (
                SourceType::Class(_, _) | SourceType::Array(_),
                SourceType::Class(class @ ClassType::Source(class_id), _),
            ) => {
                if classes.is_interface(class_id)
                    || is_class_subtype(classes, class, ClassType::Serializable)?
                    || has_supertype(classes, class, CLONEABLE)?
                {
                    return Ok(None);
                }
                break SourceType::object();
            }
            // `String` against an array or another array's common supertype.
            (
                SourceType::Class(_, _) | SourceType::Array(_),
                SourceType::Class(_, _) | SourceType::Array(_),
            ) => break SourceType::class(ClassType::Serializable),
            (SourceType::Void | SourceType::Null | SourceType::Primitive(_), _)
            | (_, SourceType::Void | SourceType::Null | SourceType::Primitive(_)) => {
                unreachable!("the operands have reference types")
            }
        }
    };
    let merged = wrap_dims(merged, shared_dims);
    let Some(class) = generic_class(classes, merged) else {
        return Ok(Some(merged));
    };
    // It is raw only if both operands have the class as a raw type.
    let is_raw = view(classes, a, class)? == View::Raw && view(classes, b, class)? == View::Raw;
    Ok(Some(merged.with_arguments(if is_raw {
        TypeArguments::None
    } else {
        TypeArguments::Unknown
    })))
}

/// The least upper bound of classes of which none is a subtype of another, if it is a
/// class without type parameters whose values this compiler lets pass (JLS 25 §4.10.4).
pub(crate) fn common_superclass(
    classes: &ClassTable<'_>,
    all: &[ClassType],
) -> Result<Option<ClassType>, LibraryError> {
    if all.iter().any(|&it| is_interface(classes, it)) {
        return Ok(None);
    }
    let has_none = |class: &ClassType| matches!(class, ClassType::Source(class) if !classes.has_supertypes(*class));
    if all.iter().any(has_none) {
        return Ok(Some(ClassType::Object));
    }
    let (&first, rest) = all.split_first().expect("a bound of at least one class");
    let mut others = Vec::with_capacity(rest.len());
    for &class in rest {
        others.push(classes.supertypes(class)?);
    }
    let mut superclass = None;
    let mut interfaces = Vec::new();
    for ty in classes.supertypes(first)? {
        let record = &ty.record;
        let is_shared = |types: &[Supertype]| types.iter().any(|it| it.record.name == record.name);
        if !others.iter().all(|types| is_shared(types)) {
            continue;
        }
        if record.is_interface() {
            interfaces.push(record.name.as_str());
        } else if superclass.is_none() {
            // The superclasses are in order.
            superclass = Some(record);
        }
    }
    let class = match superclass {
        Some(record) => classes.class_type(&record.name)?,
        None => ClassType::Object,
    };
    for interface in interfaces {
        if !has_supertype(classes, class, interface)? {
            return Ok(None);
        }
    }
    let is_supported = match superclass {
        Some(record) if record.origin == Origin::Jdk => {
            let library = classes.library().library();
            library.is_accessible(&record.name, Access::outside(""))?
        }
        _ => true,
    };
    let is_generic = superclass.is_some_and(|it| it.is_generic());
    Ok((is_supported && !is_generic).then_some(class))
}

/// Add `extra` array dimensions around a reference type.
fn wrap_dims(ty: SourceType, extra: u8) -> SourceType {
    let (element, dims) = match ty {
        SourceType::Class(class, _) => (class.into(), 0),
        SourceType::Array(array) => (array.element(), array.dims()),
        SourceType::Void | SourceType::Null | SourceType::Primitive(_) => {
            panic!("cannot add array dimensions to {ty:?}")
        }
    };
    let total = dims
        .checked_add(extra)
        .expect("merged array type exceeds the dimensions of its operands");
    SourceType::with_dims(element, total)
}
