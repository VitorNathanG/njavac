//! Subtyping, casts and least upper bounds of reference types, and the types that wrapper classes
//! box.

use std::cmp::Ordering;
use std::mem::discriminant;

use super::relation::hidden_in;
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::library::{
    ACC_FINAL, Access, CLONEABLE, ClassFileRecord, LibraryError, Origin, SERIALIZABLE, View,
};
use crate::primitive::PrimitiveType;
use crate::source_type::{
    ClassType, ClassUse, Intersection, IntersectionId, JAVA_LANG_OBJECT, SourceElement, SourceType,
    TypeArgument, TypeArguments, UpperType, arguments_of,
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
pub(super) fn parts(classes: &ClassTable<'_>, ty: UpperType) -> Option<Vec<UpperType>> {
    ty.intersection()
        .map(|(id, dims)| arrays_of_parts(classes, id, dims))
}

/// A function of its own keeps `parts` small enough to be inlined.
#[inline(never)]
fn arrays_of_parts(classes: &ClassTable<'_>, id: IntersectionId, dims: u8) -> Vec<UpperType> {
    let array = |part: ClassUse| {
        let part = SourceType::with_dims(part.into(), dims);
        UpperType::of(part).expect("each part is a class")
    };
    classes.intersection(id).parts().map(array).collect()
}

/// Reference subtyping (JLS 25 §4.10.2, §4.10.3) over `null`, classes, intersections, and arrays.
/// Type arguments are not compared.
pub(super) fn is_reference_subtype(
    classes: &ClassTable<'_>,
    sub: UpperType,
    sup: UpperType,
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
    is_erased_subtype(
        classes,
        sub.ty().erasure(classes),
        sup.ty().erasure(classes),
    )
}

/// The class of `ty` or of its element. An intersection has several.
pub(super) fn class_of(ty: UpperType) -> Option<ClassType> {
    match ty.ty() {
        SourceType::Class(class, _) => Some(class),
        SourceType::Array(array) => match array.element() {
            SourceElement::Class(class) => Some(class.class),
            _ => None,
        },
        _ => None,
    }
}

/// How `ty`, or its element, sees `class`, which is its class or a supertype of it. The parts of
/// an intersection that have the class must agree.
fn view(classes: &ClassTable<'_>, ty: UpperType, class: ClassType) -> Result<View, LibraryError> {
    if let Some(parts) = parts(classes, ty) {
        let mut seen = None;
        for part in parts {
            let part_class = class_of(part).expect("each part is a class");
            if !is_class_subtype(classes, part_class, class)? {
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
    if own_class == class {
        return classes.own_view(ty);
    }
    let name = class.internal_name(classes);
    let mut supertypes = classes.supertypes(own_class)?.iter();
    let position = supertypes.position(|it| it.record.name == name);
    let view = position.map(|it| classes.seen(ty, it)).transpose()?;
    Ok(view.map_or(View::NotRaw, |(view, _)| view))
}

/// Whether `ty` is a class of the library or an array of one.
pub(super) fn uses_library(ty: UpperType) -> bool {
    matches!(class_of(ty), Some(ClassType::Library(_)))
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
    a: UpperType,
    b: UpperType,
) -> Result<Support, LibraryError> {
    if a == UpperType::NULL || b == UpperType::NULL {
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
    let has_raw = match generic_class(classes, wider)? {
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
    a: UpperType,
    b: UpperType,
) -> Option<(Vec<UpperType>, UpperType)> {
    let of = |ty, other| parts(classes, ty).map(|parts| (parts, other));
    of(a, b).or_else(|| of(b, a))
}

/// The class with type parameters that `ty` is or has as array element.
fn generic_class(
    classes: &ClassTable<'_>,
    ty: UpperType,
) -> Result<Option<ClassType>, LibraryError> {
    let Some(class) = class_of(ty) else {
        return Ok(None);
    };
    Ok(classes.is_generic(class)?.then_some(class))
}

/// Whether a cast converts a value of the class, interface, intersection, array, or `null` type
/// `from` to `to` (JLS 25 §5.5). Type arguments are not known here, so they are not
/// compared.
pub(super) fn is_castable(classes: &ClassTable<'_>, from: UpperType, to: UpperType) -> Answer {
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
    if let (Some(from), Some(to)) = (from.component_type(), to.component_type()) {
        // Primitive component types have no subtypes, so they must be equal.
        return Ok(from == to || is_castable(classes, from, to)?);
    }
    // The parts of an intersection were compared.
    let (Some(from), Some(to)) = (from.as_class(), to.as_class()) else {
        return Ok(false);
    };
    let mut disjointness = Disjointness {
        classes,
        known: FxHashMap::default(),
    };
    Ok(!disjointness.are_disjoint(from.class, to.class)?)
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

/// Whether `ty` is an interface or an array of one. The virtual machine accepts each object, or
/// each array of references, for it.
pub(super) fn is_of_interface(classes: &ClassTable<'_>, ty: Type) -> bool {
    match ty {
        Type::Class(class) => is_interface(classes, class),
        Type::Array(array) => match array.element() {
            ArrayElement::Class(class) => is_interface(classes, class),
            ArrayElement::Primitive(_) => false,
        },
        _ => false,
    }
}

pub(super) fn is_interface(classes: &ClassTable<'_>, class: ClassType) -> bool {
    match class {
        ClassType::Library(class) => classes.library().record(class).is_interface(),
        ClassType::Source(class) => classes.is_interface(class),
        _ => false,
    }
}

pub(super) const PRIMITIVE_TYPES: [PrimitiveType; 8] = [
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
pub(super) fn unboxed_type(classes: &ClassTable<'_>, ty: UpperType) -> Option<PrimitiveType> {
    let ClassType::Library(class) = ty.as_class()?.class else {
        return None;
    };
    let name = classes.types().library_class_name(class);
    let mut types = PRIMITIVE_TYPES.into_iter();
    types.find(|it| it.wrapper_name() == name)
}

/// The wrapper class that the value of the type `ty` has, and the type that it boxes. The value of
/// a type variable is unboxed like one of its bound.
pub(super) fn boxed_value(
    classes: &ClassTable<'_>,
    ty: SourceType,
) -> Option<(ClassType, PrimitiveType)> {
    let upper = classes.upper(ty);
    Some((upper.as_class()?.class, unboxed_type(classes, upper)?))
}

/// The least upper bound (JLS 25 §4.10.4) of reference or `null` types, or `None` if its class, or
/// the only interface, is one of the JDK that the code cannot name. Arrays merge one dimension at
/// a time, so `int[][]` and `long[][]` yield an array of `Object & Cloneable & Serializable`.
pub(crate) fn least_upper_bound(
    classes: &ClassTable<'_>,
    types: &[UpperType],
) -> Result<Option<UpperType>, LibraryError> {
    let mut types = types.to_vec();
    types.retain(|&it| it != UpperType::NULL);
    let Some(&first) = types.first() else {
        return Ok(Some(UpperType::NULL));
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
    let component = |ty: &UpperType| {
        let component = ty.component_type()?;
        component.as_primitive().is_none().then_some(component)
    };
    if let Some(components) = types.iter().map(component).collect::<Option<Vec<_>>>() {
        let bound = least_upper_bound(classes, &components)?;
        let array = |it: UpperType| it.array(1).expect("a component is in an array");
        return Ok(bound.map(array));
    }
    let mut minimal = Vec::new();
    for class in minimal_classes(classes, &shared_supertypes(classes, &types)?)? {
        let part = with_common_arguments(classes, UpperType::erased(class), &types)?;
        minimal.push(part.as_class().expect("each supertype is a class"));
    }
    let intersection = intersection_of(classes, minimal);
    let class = intersection.class;
    let record = classes.record(class.class)?;
    if record.origin == Origin::Jdk && !classes.is_accessible(class.class, Access::outside(""))? {
        return Ok(None);
    }
    if intersection.interfaces.is_empty() {
        return Ok(Some(class.into()));
    }
    let id = classes.add_intersection(intersection)?;
    Ok(Some(id.into()))
}

/// Each class or interface of `candidates` once that is no supertype of another one.
fn minimal_classes(
    classes: &ClassTable<'_>,
    candidates: &[ClassType],
) -> Result<Vec<ClassType>, LibraryError> {
    let mut minimal = Vec::with_capacity(candidates.len());
    for &class in candidates {
        let mut is_implied = minimal.contains(&class);
        for &other in candidates {
            is_implied |= other != class && is_class_subtype(classes, other, class)?;
        }
        if !is_implied {
            minimal.push(class);
        }
    }
    Ok(minimal)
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

/// The type of a conditional expression whose operands both have the type `ty`. The type arguments
/// that the capture of `? super` gives are not known (JLS 25 §15.25.3).
pub(super) fn type_of_two_values(
    classes: &ClassTable<'_>,
    ty: UpperType,
) -> Result<UpperType, LibraryError> {
    // Two parts with one supertype must hide the same, or its type arguments are lost.
    let hidden = || hidden_in(classes, [ty.ty()]);
    let without_variables = |ty: UpperType| {
        let TypeArguments::Known(id) = ty.arguments() else {
            return ty;
        };
        let levels = classes.types().arguments(id);
        if arguments_of(&levels).all(|it| !matches!(it, TypeArgument::Super(_))) {
            ty
        } else {
            ty.with_arguments(TypeArguments::Given(hidden()))
        }
    };
    let SourceType::Intersection(id) = ty.ty() else {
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
    Ok(id.into())
}

/// The type of a conditional expression of which an operand has a type variable as its type, or an
/// array of one, and both have values of the type `ty`. The types of the operands are different, so
/// it has one part for each class of `ty` that is no supertype of another one, with type arguments
/// that are not known (JLS 25 §4.10.4).
pub(super) fn type_of_two_variables(
    classes: &ClassTable<'_>,
    ty: UpperType,
) -> Result<UpperType, LibraryError> {
    let hidden = || hidden_in(classes, [ty.ty()]);
    let without_arguments = |it: TypeArguments| match it {
        TypeArguments::Known(_) => TypeArguments::Given(hidden()),
        TypeArguments::None | TypeArguments::Given(_) | TypeArguments::Perhaps(_) => it,
    };
    let Some((id, dims)) = ty.intersection() else {
        return Ok(ty.with_arguments(without_arguments(ty.arguments())));
    };
    let parts: Vec<ClassUse> = classes.intersection(id).parts().collect();
    let erased: Vec<ClassType> = parts.iter().map(|it| it.class).collect();
    let mut minimal = Vec::new();
    for class in minimal_classes(classes, &erased)? {
        let part = parts.iter().find(|it| it.class == class);
        let arguments = part.expect("the class is that of a part").arguments;
        minimal.push(ClassUse {
            class,
            arguments: without_arguments(arguments),
        });
    }
    let intersection = intersection_of(classes, minimal);
    let of_values = if intersection.interfaces.is_empty() {
        intersection.class.into()
    } else {
        classes.add_intersection(intersection)?.into()
    };
    Ok(UpperType::array(of_values, dims).expect("the operands have these dimensions"))
}

/// `ty`, which all `types` have as a supertype after erasure, as they see it: raw if each of them
/// sees a raw type, and with type arguments if none does.
fn with_common_arguments(
    classes: &ClassTable<'_>,
    ty: UpperType,
    types: &[UpperType],
) -> Result<UpperType, LibraryError> {
    let Some(class) = class_of(ty) else {
        return Ok(ty);
    };
    if !classes.has_raw_type(class)? {
        return Ok(ty);
    }
    let mut views = Vec::with_capacity(types.len());
    for &it in types {
        views.push(view(classes, it, class)?);
    }
    let all_are = |view: View| views.iter().all(|&it| it == view);
    let hidden = hidden_in(classes, types.iter().map(|it| it.ty()));
    Ok(ty.with_arguments(if all_are(View::Raw) {
        TypeArguments::None
    } else if all_are(View::NotRaw) {
        TypeArguments::Given(hidden)
    } else {
        TypeArguments::Perhaps(hidden)
    }))
}

/// The erased classes and interfaces that are supertypes of all `types`.
fn shared_supertypes(
    classes: &ClassTable<'_>,
    types: &[UpperType],
) -> Result<Vec<ClassType>, LibraryError> {
    let has_none = |ty: &UpperType| {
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
