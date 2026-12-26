//! Conversions between reference types, and between primitive and reference types.

use std::cmp::Ordering;
use std::mem::discriminant;

use super::primitive_widens_to;
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::library::{
    ACC_FINAL, Access, CLONEABLE, ClassFileRecord, LibraryError, Origin, SERIALIZABLE, View,
};
use crate::primitive::PrimitiveType;
use crate::source_type::{
    ClassType, ClassUse, Intersection, IntersectionId, JAVA_LANG_OBJECT, LibraryClassId,
    SourceElement, SourceType, TypeArgument, TypeArguments, arguments_of,
};
use crate::types::{ArrayElement, ClassTable, Type};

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
        (_, ClassType::Library(_) | ClassType::Source(_)) => {
            has_supertype(classes, sub, sup.internal_name(classes))
        }
    }
}

/// Whether every array is a subtype of `sup`: it is an `Object`, `Cloneable`,
/// and `Serializable`.
fn is_array_supertype(classes: &ClassTable<'_>, sup: ClassType) -> bool {
    match sup {
        ClassType::Object => true,
        ClassType::Library(sup) => {
            matches!(
                classes.types().library_class_name(sup),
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

/// The types of the parts of an intersection type, or for an array with one as element the arrays
/// of the parts. Nothing for another type.
#[inline]
pub(super) fn parts(classes: &ClassTable<'_>, ty: SourceType) -> Option<Vec<SourceType>> {
    ty.intersection()
        .map(|(id, dims)| arrays_of_parts(classes, id, dims))
}

/// A function of its own keeps `parts` small enough to be inlined.
#[inline(never)]
fn arrays_of_parts(classes: &ClassTable<'_>, id: IntersectionId, dims: u8) -> Vec<SourceType> {
    let array = |part: ClassUse| SourceType::with_dims(part.into(), dims);
    classes.intersection(id).parts().map(array).collect()
}

/// Reference subtyping (JLS 25 §4.10.2, §4.10.3) over `null`, classes, intersections, and arrays.
/// Type arguments are not compared.
pub(super) fn is_reference_subtype(
    classes: &ClassTable<'_>,
    sub: SourceType,
    sup: SourceType,
) -> Answer {
    if let Some(sup_parts) = parts(classes, sup) {
        for part in sup_parts {
            if !is_reference_subtype(classes, sub, part)? {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    if let Some(sub_parts) = parts(classes, sub) {
        for part in sub_parts {
            if is_reference_subtype(classes, part, sup)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    is_erased_subtype(classes, sub.erasure(classes), sup.erasure(classes))
}

/// The class of `ty` or of its element. An intersection has several.
pub(super) fn class_of(ty: SourceType) -> Option<ClassType> {
    match ty {
        SourceType::Class(class, _) => Some(class),
        SourceType::Array(array) => match array.element() {
            SourceElement::Class(class) => Some(class.class),
            SourceElement::Primitive(_)
            | SourceElement::Intersection(_)
            | SourceElement::Variable(_)
            | SourceElement::Unknown => None,
        },
        SourceType::Void
        | SourceType::Null
        | SourceType::Primitive(_)
        | SourceType::Intersection(_)
        | SourceType::Variable(_)
        | SourceType::Unknown => None,
    }
}

/// How `ty`, or its element, sees `class`, which is its class or a supertype of it. The parts of
/// an intersection that have the class must agree.
pub(super) fn view(
    classes: &ClassTable<'_>,
    ty: SourceType,
    class: LibraryClassId,
) -> Result<View, LibraryError> {
    if let Some(parts) = parts(classes, ty) {
        let mut seen = None;
        for part in parts {
            let part_class = class_of(part).expect("each part is a class");
            if !is_class_subtype(classes, part_class, ClassType::Library(class))? {
                continue;
            }
            let mut part_view = view(classes, part, class)?;
            if let Some(other) = seen {
                let differs = discriminant(&part_view) != discriminant(&other);
                part_view = part_view.merge(other);
                if differs {
                    return Ok(part_view);
                }
            }
            seen = Some(part_view);
        }
        return Ok(seen.unwrap_or(View::NotRaw));
    }
    let Some(own_class) = class_of(ty) else {
        return Ok(View::NotRaw);
    };
    let ty = ClassUse {
        class: own_class,
        arguments: ty.arguments(),
    };
    if own_class == ClassType::Library(class) {
        return classes.own_view(ty);
    }
    let name = classes.types().library_class_name(class);
    let mut supertypes = classes.supertypes(own_class)?.iter();
    let position = supertypes.position(|it| it.record.name == name);
    let view = position.map(|it| classes.seen(ty, it)).transpose()?;
    Ok(view.map_or(View::NotRaw, |(view, _)| view))
}

/// The class of the library that `ty` is or has as array element.
pub(super) fn library_class(ty: SourceType) -> Option<LibraryClassId> {
    match class_of(ty)? {
        ClassType::Library(class) => Some(class),
        ClassType::Object | ClassType::String | ClassType::Source(_) => None,
    }
}

/// Whether `ty` is a class of the library or an array of one.
pub(super) fn uses_library(ty: SourceType) -> bool {
    library_class(ty).is_some()
}

/// What the language says about the two operands of `==`, in the order in which the answers for the
/// parts of an intersection win over each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Support {
    Valid,
    /// The program can be valid, but the compiler does not decide it.
    Unsupported,
    Invalid,
}

/// Whether `==` accepts two reference or `null` operands (JLS 25 §15.21.3): one type
/// must convert to the other by casting. If the wider type is generic and neither operand
/// has it as a raw type, that depends on type arguments and is unsupported. An intersection
/// compares each of its parts, unless one of the types is a subtype of the other.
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
    } else if let Some((parts, other)) = parts_and_other(classes, a, b) {
        let mut all = Support::Valid;
        for part in parts {
            all = all.max(reference_comparison(classes, part, other)?);
        }
        return Ok(all);
    } else if is_castable(classes, a, b)? {
        return Ok(Support::Valid);
    } else {
        return Ok(Support::Invalid);
    };
    if a.intersection().or(b.intersection()).is_some() {
        return Ok(Support::Valid);
    }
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

/// The parts of one of two types, if it is an intersection or an array of one, and the other type.
fn parts_and_other(
    classes: &ClassTable<'_>,
    a: SourceType,
    b: SourceType,
) -> Option<(Vec<SourceType>, SourceType)> {
    let of = |ty, other| parts(classes, ty).map(|parts| (parts, other));
    of(a, b).or_else(|| of(b, a))
}

/// The class with type parameters that `ty` is or has as array element.
fn generic_class(classes: &ClassTable<'_>, ty: SourceType) -> Option<LibraryClassId> {
    library_class(ty).filter(|&it| classes.library().record(it).is_generic())
}

/// Whether a cast converts a value of the class, interface, intersection, array, or `null` type
/// `from` to `to` (JLS 25 §5.5). Type arguments are not known here, so they are not
/// compared.
pub(super) fn is_castable(classes: &ClassTable<'_>, from: SourceType, to: SourceType) -> Answer {
    if is_reference_subtype(classes, from, to)? || is_reference_subtype(classes, to, from)? {
        return Ok(true);
    }
    if let Some((parts, other)) = parts_and_other(classes, from, to) {
        for part in parts {
            if !is_castable(classes, part, other)? {
                return Ok(false);
            }
        }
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
            Ok(!disjointness.are_disjoint(from, to)?)
        }
        (SourceType::Class(_, _), SourceType::Array(_))
        | (SourceType::Array(_), SourceType::Class(_, _))
        // The parts of an intersection were compared.
        | (SourceType::Intersection(_), _)
        | (_, SourceType::Intersection(_))
        | (SourceType::Void | SourceType::Null | SourceType::Primitive(_), _)
        | (_, SourceType::Void | SourceType::Null | SourceType::Primitive(_)) => Ok(false),
        (SourceType::Variable(_) | SourceType::Unknown, _)
        | (_, SourceType::Variable(_) | SourceType::Unknown) => {
            unreachable!("no expression has the type")
        }
    }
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
        let is_final = |record: &ClassFileRecord| record.flags & ACC_FINAL != 0;
        let are_disjoint = !record_a.is_interface() && !record_b.is_interface()
            || is_final(record_a)
            || is_final(record_b)
            || self.is_each_permitted_disjoint(record_a, b)?
            || self.is_each_permitted_disjoint(record_b, a)?;
        self.known.insert((a, b), are_disjoint);
        Ok(are_disjoint)
    }

    /// Whether `sealed` is sealed and each of its permitted types is disjoint from
    /// `other`. One that is missing or that the source declares is not.
    fn is_each_permitted_disjoint(&mut self, sealed: &ClassFileRecord, other: ClassType) -> Answer {
        for name in &sealed.permitted {
            if self.classes.find(name).is_some() {
                return Ok(false);
            }
            let Some(class) = self.classes.library().find(self.classes.types(), name)? else {
                return Ok(false);
            };
            if !self.are_disjoint(ClassType::Library(class), other)? {
                return Ok(false);
            }
        }
        Ok(!sealed.permitted.is_empty())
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
        (SourceType::Primitive(value), SourceType::Class(_, _) | SourceType::Intersection(_)) => {
            let wrapper = classes.class_type(value.wrapper_name())?;
            is_reference_subtype(classes, SourceType::erased(wrapper), param)
        }
        (SourceType::Class(_, _), SourceType::Primitive(param)) => {
            Ok(unboxed_type(classes, arg).is_some_and(|it| primitive_widens_to(it, param)))
        }
        (
            SourceType::Void
            | SourceType::Null
            | SourceType::Intersection(_)
            | SourceType::Array(_),
            _,
        )
        | (_, SourceType::Void | SourceType::Null | SourceType::Array(_))
        | (SourceType::Primitive(_), SourceType::Primitive(_))
        | (SourceType::Class(_, _), SourceType::Class(_, _) | SourceType::Intersection(_)) => {
            is_strict_applicable(classes, arg, param)
        }
        (SourceType::Variable(_) | SourceType::Unknown, _)
        | (_, SourceType::Variable(_) | SourceType::Unknown) => {
            unreachable!("no expression has the type")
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
    let name = classes.types().library_class_name(class);
    let mut types = PRIMITIVE_TYPES.into_iter();
    types.find(|it| it.wrapper_name() == name)
}

/// The least upper bound (JLS 25 §4.10.4) of reference or `null` types, or `None` if its class, or
/// the only interface, is one of the JDK that the code cannot name. Arrays merge one dimension at
/// a time, so `int[][]` and `long[][]` yield an array of `Object & Cloneable & Serializable`.
pub(crate) fn least_upper_bound(
    classes: &ClassTable<'_>,
    types: &[SourceType],
) -> Result<Option<SourceType>, LibraryError> {
    let mut types = types.to_vec();
    types.retain(|&it| it != SourceType::Null);
    let Some(&first) = types.first() else {
        return Ok(Some(SourceType::Null));
    };
    if types.iter().all(|&it| it == first) {
        return Ok(Some(first));
    }
    // The parts of an intersection have the type arguments that only its own operands gave them.
    let single = types.iter().filter(|it| it.intersection().is_none());
    'next: for &sup in single {
        for &sub in &types {
            if !is_reference_subtype(classes, sub, sup)? {
                continue 'next;
            }
        }
        return with_common_arguments(classes, sup, &types).map(Some);
    }
    let component = |ty: &SourceType| {
        let component = ty.as_array()?.component_type();
        component.is_reference().then_some(component)
    };
    if let Some(components) = types.iter().map(component).collect::<Option<Vec<_>>>() {
        let bound = least_upper_bound(classes, &components)?;
        return Ok(bound.map(SourceType::array_of));
    }
    let shared = shared_supertypes(classes, &types)?;
    let mut minimal = Vec::with_capacity(shared.len());
    for &class in &shared {
        let mut is_implied = false;
        for &other in &shared {
            is_implied |= other != class && is_class_subtype(classes, other, class)?;
        }
        if !is_implied {
            let part = with_common_arguments(classes, SourceType::erased(class), &types)?;
            minimal.push(part.as_class().expect("each supertype is a class"));
        }
    }
    let intersection = intersection_of(classes, minimal);
    let class = intersection.class;
    let record = classes.record(class.class)?;
    let library = classes.library().library();
    if record.origin == Origin::Jdk && !library.is_accessible(&record.name, Access::outside(""))? {
        return Ok(None);
    }
    if intersection.interfaces.is_empty() {
        return Ok(Some(class.into()));
    }
    let id = classes.add_intersection(intersection)?;
    Ok(Some(SourceType::Intersection(id)))
}

/// The intersection of the types `parts`, of which none is a supertype of another one and at most
/// one is a class. A single interface takes the place of the class.
pub(super) fn intersection_of(classes: &ClassTable<'_>, mut parts: Vec<ClassUse>) -> Intersection {
    let class = parts.iter().position(|it| !is_interface(classes, it.class));
    let class = match (class, &*parts) {
        (Some(position), _) => parts.remove(position),
        (None, &[_]) => parts.remove(0),
        (None, _) => ClassUse::erased(ClassType::Object),
    };
    parts.sort_by_key(|it| it.class.internal_name(classes));
    Intersection {
        class,
        interfaces: parts,
    }
}

/// The type of a conditional expression whose operands both have the type `ty` and are not `null`.
/// The type arguments that the capture of `? super` gives are not known (JLS 25 §4.10.4, §15.25.3).
pub(super) fn type_of_two_values(
    classes: &ClassTable<'_>,
    ty: SourceType,
) -> Result<SourceType, LibraryError> {
    let without_variables = |ty: SourceType| {
        let TypeArguments::Known(id) = ty.arguments() else {
            return ty;
        };
        let levels = classes.types().arguments(id);
        if arguments_of(&levels).all(|it| !matches!(it, TypeArgument::Super(_))) {
            ty
        } else {
            ty.with_arguments(TypeArguments::Given)
        }
    };
    let SourceType::Intersection(id) = ty else {
        return Ok(without_variables(ty));
    };
    let intersection = classes.intersection(id);
    let part = |it: ClassUse| ClassUse {
        class: it.class,
        arguments: without_variables(it.into()).arguments(),
    };
    let id = classes.add_intersection(Intersection {
        class: part(intersection.class),
        interfaces: intersection.interfaces.iter().copied().map(part).collect(),
    })?;
    Ok(SourceType::Intersection(id))
}

/// `ty`, which all `types` have as a supertype after erasure, as they see it: raw if each of them
/// sees a raw type, and with type arguments if none does.
fn with_common_arguments(
    classes: &ClassTable<'_>,
    ty: SourceType,
    types: &[SourceType],
) -> Result<SourceType, LibraryError> {
    let Some(class) = library_class(ty) else {
        return Ok(ty);
    };
    if !classes.has_raw_type(ClassType::Library(class))? {
        return Ok(ty);
    }
    let mut views = Vec::with_capacity(types.len());
    for &it in types {
        views.push(view(classes, it, class)?);
    }
    let all_are = |view: View| views.iter().all(|&it| it == view);
    Ok(ty.with_arguments(if all_are(View::Raw) {
        TypeArguments::None
    } else if all_are(View::NotRaw) {
        TypeArguments::Given
    } else {
        TypeArguments::Perhaps
    }))
}

/// The erased classes and interfaces that are supertypes of all `types`.
fn shared_supertypes(
    classes: &ClassTable<'_>,
    types: &[SourceType],
) -> Result<Vec<ClassType>, LibraryError> {
    let has_none = |ty: &SourceType| {
        let class = ty.as_class().and_then(|it| it.class.as_source());
        class.is_some_and(|it| !classes.has_supertypes(it))
    };
    if types.iter().any(has_none) {
        return Ok(vec![ClassType::Object]);
    }
    let mut shared: Option<Vec<&str>> = None;
    for &ty in types {
        let mut names = Vec::new();
        let of_type = parts(classes, ty).unwrap_or_else(|| vec![ty]);
        for part in of_type {
            match part.as_class() {
                Some(it) => {
                    let supertypes = classes.supertypes(it.class)?;
                    names.extend(supertypes.iter().map(|it| it.record.name.as_str()));
                }
                None => names.extend([JAVA_LANG_OBJECT, CLONEABLE, SERIALIZABLE]),
            }
        }
        match &mut shared {
            Some(shared) => shared.retain(|it| names.contains(it)),
            None => {
                let mut known = FxHashSet::default();
                names.retain(|&it| known.insert(it));
                shared = Some(names);
            }
        }
    }
    let shared = shared.into_iter().flatten();
    shared.map(|it| classes.class_type(it)).collect()
}
