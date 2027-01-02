//! Conversions of values (JLS 25 §5).

use super::library_member::TypeError;
use super::relation::{
    CallTypes, Distinctness, Relation, compare_parameterizations, is_checked, written_erasures,
};
use super::subtyping::{
    PRIMITIVE_TYPES, boxed_value, is_castable, is_comparable_by_class, is_reference_subtype, parts,
    unboxed_type,
};
use super::{Conversion, PrimitiveConstant, UseConversion, primitive_widens_to};
use crate::library::LibraryError;
use crate::primitive::PrimitiveType;
use crate::source_type::{
    Capture, Certain, SourceType, TypeArguments, Unknown, UpperType, any_holds,
};
use crate::types::{ClassTable, Type};
use std::iter;

/// How the arguments of a call are matched with the parameters of a method.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    /// One to one, without boxing and unboxing (JLS 25 §15.12.2.2).
    Strict,
    /// One to one (§15.12.2.3).
    Loose,
    /// The last parameter takes any number of arguments (§15.12.2.4).
    VariableArity,
}

/// Where a value converts, which decides the conversions that are permitted.
#[derive(Clone, Copy)]
pub(super) enum Context<'a, 'c, 'l> {
    /// An assignment (JLS 25 §5.2) of an expression with this value if it is a constant. If the
    /// classes permit it, type arguments that are not known do, too.
    Assignment(Option<PrimitiveConstant>, Holder),
    /// An argument of a call in a phase of the selection of the method (§5.3), or an assignment to
    /// a type variable, as in the loose phase.
    Invocation(&'a CallTypes<'c, 'l>, Phase),
    /// A cast (§5.5). Type arguments are compared on a path through a lower bound, if the cast
    /// narrows, and if the target has some.
    Cast,
}

/// What holds the variable of an assignment. The captures of its type count for paths through lower
/// bounds, beside those of the assigned value.
#[derive(Clone, Copy)]
pub(super) enum Holder {
    /// No value whose type counts holds the variable, or there is none, as for a cast.
    None,
    /// The type of the value before the dot, if the field is a member of one, and its capture.
    Object(Option<SourceType>, Option<Capture>),
    /// An array with elements of this type.
    ArrayOf(SourceType),
}

impl Holder {
    /// The comparison for `values` that are assigned to the variable.
    pub(super) fn types<'c, 'l>(
        self,
        classes: &'c ClassTable<'l>,
        values: impl Iterator<Item = SourceType>,
    ) -> CallTypes<'c, 'l> {
        let (object, capture, array) = match self {
            Self::None => (None, None, None),
            Self::Object(object, capture) => (object, capture, None),
            Self::ArrayOf(element) => {
                let array = element.array(1).expect("the element is in an array");
                (None, None, Some(array))
            }
        };
        let types = values.chain(array);
        CallTypes::new(classes, object, capture.into_iter().collect(), types)
    }
}

/// How a value converts to a type.
#[derive(Clone, Copy)]
pub(super) struct Converted {
    /// `Relation::SUBTYPE` if the value converts by boxing, unboxing, a checked cast, or an
    /// assignment that the classes permit, too.
    relation: Relation,
    /// What happens to the value if it converts. Nothing for a reference that stays as it is.
    pub(super) step: Option<UseConversion>,
}

impl Converted {
    const NO: Self = Self::without_step(Relation::NO);

    const fn without_step(relation: Relation) -> Self {
        Self {
            relation,
            step: None,
        }
    }

    const fn by(step: UseConversion) -> Self {
        Self {
            relation: Relation::SUBTYPE,
            step: Some(step),
        }
    }

    /// Whether the value converts. This can be open if the value could need a path through a lower
    /// bound, or if the type arguments of a narrowing cast leave it open.
    pub(super) fn is_permitted(self) -> Certain {
        self.relation.converts()
    }
}

/// How a value of the type `source` converts to `target` in `context`. Only an `Invocation` can have
/// a type variable or an array of one as its target.
#[inline]
pub(super) fn conversion(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: SourceType,
    context: Context<'_, '_, '_>,
) -> Result<Converted, LibraryError> {
    match (source.as_primitive(), target.as_primitive()) {
        (Some(source), Some(target)) => {
            let value = match context {
                Context::Cast => primitive_cast(source, target),
                Context::Assignment(constant, _) => primitive_conversion(source, target, constant),
                Context::Invocation(..) => primitive_conversion(source, target, None),
            };
            Ok(value.map_or(Converted::NO, |it| {
                Converted::by(UseConversion::Primitive(it))
            }))
        }
        (Some(primitive), None) => boxing(classes, primitive, target, context),
        (None, Some(primitive)) => unboxing(classes, source, primitive, context),
        (None, None) => of_reference(classes, source, target, context),
    }
}

/// What happens to a value of which it is known that it converts.
#[inline]
pub(super) fn step_of_permitted(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: SourceType,
    context: Context<'_, '_, '_>,
) -> Result<Option<UseConversion>, LibraryError> {
    if source.is_reference_or_null() && target.is_reference() {
        return Ok(None);
    }
    let found = conversion(classes, source, target, context)?;
    let converts = found.relation.converts();
    assert_eq!(converts, Ok(true), "the value converts to the type");
    Ok(found.step)
}

/// Whether a value of the type `source` is of the type `target` after `step`, whatever type
/// arguments it has.
pub(super) fn fits_after(
    classes: &ClassTable<'_>,
    step: Option<UseConversion>,
    source: SourceType,
    target: SourceType,
) -> Result<bool, LibraryError> {
    let value = match step {
        Some(UseConversion::Primitive(_) | UseConversion::Unboxing { .. }) => return Ok(true),
        Some(UseConversion::Cast(_)) => unreachable!("an argument has no such step"),
        Some(UseConversion::Boxing { wrapper, .. }) => SourceType::erased(wrapper),
        None => source,
    };
    let target = UpperType::of_target(target);
    is_reference_subtype(classes, classes.upper(value), target)
}

/// `step` with a cast of the reference that results to `target`.
pub(super) fn with_cast(step: Option<UseConversion>, target: Type) -> UseConversion {
    match step {
        None => UseConversion::Cast(target),
        Some(UseConversion::Boxing { value, wrapper, .. }) => UseConversion::Boxing {
            value,
            wrapper,
            cast: Some(target),
        },
        Some(
            UseConversion::Cast(_) | UseConversion::Primitive(_) | UseConversion::Unboxing { .. },
        ) => unreachable!("the value is a reference without a cast"),
    }
}

/// How an argument of the type `source` converts to the parameter type `target` in `phase`.
pub(super) fn argument_relation(
    call: &CallTypes<'_, '_>,
    source: SourceType,
    target: SourceType,
    phase: Phase,
) -> Result<Relation, LibraryError> {
    let context = Context::Invocation(call, phase);
    Ok(conversion(call.classes(), source, target, context)?.relation)
}

/// The conversion of a primitive value without a cast: identity, widening, or narrowing of a
/// constant that fits.
#[inline]
fn primitive_conversion(
    source: PrimitiveType,
    target: PrimitiveType,
    constant: Option<PrimitiveConstant>,
) -> Option<Conversion> {
    let is_permitted =
        primitive_widens_to(source, target) || narrows_constant(source, target, constant);
    is_permitted.then(|| Conversion::new(source, target))
}

/// The conversion of a primitive value by a cast.
fn primitive_cast(source: PrimitiveType, target: PrimitiveType) -> Option<Conversion> {
    (source.is_numeric() == target.is_numeric()).then(|| Conversion::new(source, target))
}

/// Whether an assignment narrows a constant expression of the type `source` with this value to
/// `target` (JLS 25 §5.2).
pub(super) fn narrows_constant(
    source: PrimitiveType,
    target: PrimitiveType,
    constant: Option<PrimitiveConstant>,
) -> bool {
    use PrimitiveType::{Boolean, Byte, Char, Double, Float, Int, Long, Short};
    if !matches!(source, Byte | Short | Char | Int) {
        return false;
    }
    let Some(value) = constant.and_then(PrimitiveConstant::as_int_value) else {
        return false;
    };
    match target {
        Byte => i8::try_from(value).is_ok(),
        Short => i16::try_from(value).is_ok(),
        Char => u16::try_from(value).is_ok(),
        Boolean | Int | Long | Float | Double => false,
    }
}

/// The conversion of a primitive value to a type that is not primitive (JLS 25 §5.1.7).
fn boxing(
    classes: &ClassTable<'_>,
    source: PrimitiveType,
    target: SourceType,
    context: Context<'_, '_, '_>,
) -> Result<Converted, LibraryError> {
    let upper = UpperType::of(target);
    // This saves the search for the wrapper class.
    let is_no_class = upper.is_some_and(|it| !it.is_class_or_intersection());
    let is_excluded = match context {
        Context::Invocation(_, Phase::Strict) => true,
        Context::Invocation(call, _) => is_no_class && !call.can_have_path(source.into()),
        Context::Assignment(_, holder) => {
            is_no_class && paths_from(classes, source.into(), holder).is_none()
        }
        Context::Cast => is_no_class,
    };
    if is_excluded {
        return Ok(Converted::NO);
    }
    let boxed = |value: PrimitiveType, wrapper, relation| Converted {
        relation,
        step: Some(UseConversion::Boxing {
            value: Conversion::new(source, value),
            wrapper,
            cast: None,
        }),
    };
    let wrapper = classes.class_type(source.wrapper_name())?;
    let own = SourceType::erased(wrapper);
    let by_class = |target| erased_relation(classes, own, UpperType::of_target(target));
    let (constant, holder) = match context {
        Context::Invocation(call, _) => {
            return Ok(boxed(source, wrapper, call.relation(own, target)?));
        }
        // A cast permits no narrowing after boxing.
        Context::Cast => {
            let mut relation = by_class(target)?;
            if relation == Relation::SUBTYPE {
                relation = relation_of_arguments(classes, own, target, Holder::None)?;
            }
            return Ok(boxed(source, wrapper, relation));
        }
        Context::Assignment(constant, holder) => (constant, holder),
    };
    if by_class(target)? == Relation::SUBTYPE {
        let relation = relation_of_arguments(classes, own, target, holder)?;
        return Ok(boxed(source, wrapper, relation));
    }
    if let Some(value) = upper.and_then(|it| unboxed_type(classes, it))
        && narrows_constant(source, value, constant)
    {
        let wrapper = classes.class_type(value.wrapper_name())?;
        return Ok(boxed(value, wrapper, Relation::SUBTYPE));
    }
    let step = boxed(source, wrapper, Relation::NO).step;
    after_path(classes, own, target, holder, step)
}

/// Whether the reference or `null` type `from` is a subtype of `to`, without type arguments.
fn erased_relation(
    classes: &ClassTable<'_>,
    from: SourceType,
    to: UpperType,
) -> Result<Relation, LibraryError> {
    Ok(if is_reference_subtype(classes, classes.upper(from), to)? {
        Relation::SUBTYPE
    } else {
        Relation::NO
    })
}

/// The conversion of a reference or `null` to a primitive type (JLS 25 §5.1.8).
fn unboxing(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: PrimitiveType,
    context: Context<'_, '_, '_>,
) -> Result<Converted, LibraryError> {
    if let Context::Invocation(_, Phase::Strict) = context {
        return Ok(Converted::NO);
    }
    // A path can lead from a type variable to another wrapper class than that of its bound.
    let asks_paths = matches!(context, Context::Cast) && source.has_members_of_bounds();
    if !asks_paths
        && let Some((wrapper, value)) = boxed_value(classes, source)
        && primitive_widens_to(value, target)
    {
        return Ok(Converted::by(UseConversion::Unboxing {
            wrapper,
            value: Conversion::new(value, target),
            is_checked: false,
        }));
    }
    match context {
        Context::Invocation(call, _)
            if source != SourceType::Null && call.can_have_path(source) =>
        {
            unboxing_after_path(call, source, target)
        }
        Context::Assignment(_, holder) if source != SourceType::Null => {
            unboxing_by_path(classes, source, target, holder)
        }
        Context::Cast if source != SourceType::Null => unboxing_in_cast(classes, source, target),
        Context::Assignment(..) | Context::Invocation(..) | Context::Cast => Ok(Converted::NO),
    }
}

/// The conversion of `unboxing_after_path` for a value that a variable of `holder` takes.
fn unboxing_by_path(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: PrimitiveType,
    holder: Holder,
) -> Result<Converted, LibraryError> {
    let paths = paths_from(classes, source, holder);
    paths.map_or(Ok(Converted::NO), |it| {
        unboxing_after_path(&it, source, target)
    })
}

/// The cast of a reference to a primitive type (JLS 25 §5.5). It widens to a wrapper class that is
/// a supertype, or narrows to that of `target`. A subtype of a wrapper class does not narrow to
/// another one, because their supertypes `Comparable` have distinct type arguments (§4.5.1,
/// §5.1.6.1).
#[inline(never)]
fn unboxing_in_cast(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: PrimitiveType,
) -> Result<Converted, LibraryError> {
    let unboxing = |wrapper, value, is_checked| {
        Converted::by(UseConversion::Unboxing {
            wrapper,
            value: Conversion::new(value, target),
            is_checked,
        })
    };
    let own = boxed_value(classes, source).filter(|it| primitive_widens_to(it.1, target));
    let mut found = own.map(|(wrapper, value)| unboxing(wrapper, value, false));
    let open = |reason| Converted::without_step(Relation::unknown(reason));
    // Why it is not known whether the class of `target` is a supertype.
    let mut open_target = None;
    let paths = Holder::None.types(classes, iter::once(source));
    if paths.can_have_path(source) {
        for value in PRIMITIVE_TYPES {
            if !primitive_widens_to(value, target) || own.is_some_and(|it| it.1 == value) {
                continue;
            }
            let wrapper = classes.class_type(value.wrapper_name())?;
            let to = UpperType::erased(wrapper);
            match paths.with_paths(Relation::NO, source, to).converts() {
                Ok(false) => {}
                Ok(true) if found.is_none() => found = Some(unboxing(wrapper, value, true)),
                // The rules have no order for two classes.
                Ok(true) => return Ok(open(Unknown::LowerBound)),
                Err(reason) if value == target => open_target = Some(reason),
                Err(reason) => return Ok(open(reason)),
            }
        }
    }
    if let Some(found) = found {
        return Ok(open_target.map_or(found, open));
    }
    let wrapper = classes.class_type(target.wrapper_name())?;
    Ok(
        match permits_cast(classes, source, UpperType::erased(wrapper))? {
            Ok(true) => unboxing(wrapper, target, true),
            Ok(false) => open_target.map_or(Converted::NO, open),
            Err(reason) => open(reason),
        },
    )
}

/// A widening reference conversion to a wrapper class, to which only a path leads, and then an
/// unboxing conversion (JLS 25 §5.2, §5.3). If the paths lead to several such classes, each
/// of them is permitted, and that of `target` comes first.
#[inline(never)]
fn unboxing_after_path(
    call: &CallTypes<'_, '_>,
    source: SourceType,
    target: PrimitiveType,
) -> Result<Converted, LibraryError> {
    let mut found = Relation::NO;
    let others = PRIMITIVE_TYPES.into_iter().filter(|&it| it != target);
    for value in iter::once(target).chain(others) {
        if !primitive_widens_to(value, target) {
            continue;
        }
        let wrapper = call.classes().class_type(value.wrapper_name())?;
        let relation = call.with_paths(Relation::NO, source, UpperType::erased(wrapper));
        if relation.converts() == Ok(true) {
            return Ok(Converted::by(UseConversion::Unboxing {
                wrapper,
                value: Conversion::new(value, target),
                is_checked: true,
            }));
        }
        found = found.or(relation);
    }
    Ok(Converted::without_step(found))
}

/// The conversion of a reference or `null` to a reference type.
#[inline]
fn of_reference(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: SourceType,
    context: Context<'_, '_, '_>,
) -> Result<Converted, LibraryError> {
    if let Context::Invocation(call, _) = context {
        return Ok(Converted::without_step(call.relation(source, target)?));
    }
    let to = UpperType::of_target(target);
    let found = erased_relation(classes, source, to)?;
    // No narrowing conversion exists to a supertype (JLS 25 §5.1.6.1), so a path decides first.
    if matches!(context, Context::Cast) && found == Relation::NO {
        let is_subtype = is_below_by_path(classes, source, target)?;
        if is_subtype != Ok(false) {
            return Ok(Converted::without_step(Relation::of_subtype(is_subtype)));
        }
    }
    // The verifier gives `null` no class, so its cast is kept.
    if matches!(context, Context::Cast) && (found == Relation::NO || source == SourceType::Null) {
        match permits_cast(classes, source, to)? {
            Ok(true) => return Ok(Converted::by(UseConversion::Cast(target.erasure(classes)))),
            Ok(false) => {}
            Err(reason) => return Ok(Converted::without_step(Relation::unknown(reason))),
        }
    }
    if let Context::Assignment(_, holder) = context {
        if found == Relation::NO {
            return after_path(classes, source, target, holder, None);
        }
        let found = relation_of_arguments(classes, source, target, holder)?;
        return Ok(Converted::without_step(found));
    }
    if target.arguments() != TypeArguments::None {
        return cast_to_arguments(classes, source, target);
    }
    Ok(Converted::without_step(found))
}

/// The cast of a reference of the type `source` to a supertype of its class with the type arguments
/// of `target` (JLS 25 §5.5). It widens, or it narrows from each part of an intersection type if
/// no type arguments are provably distinct (§5.1.6.1).
#[inline(never)]
fn cast_to_arguments(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: SourceType,
) -> Result<Converted, LibraryError> {
    let types = Holder::None.types(classes, iter::once(source));
    let is_subtype = types.relation(source, target)?.is_subtype();
    if is_subtype == Ok(true) {
        return Ok(Converted::without_step(Relation::SUBTYPE));
    }
    let to = UpperType::of_target(target);
    let mut narrows = permits_cast(classes, source, to)?;
    for part in parts(classes, classes.upper(source)).unwrap_or_default() {
        if !is_castable(classes, part, to)? {
            narrows = Ok(false);
        }
    }
    // An unchecked conversion to a supertype of the erasure needs no test (§5.1.6.2, §5.1.6.3).
    let mut is_tested = target.is_array() || classes.types().is_reifiable(target);
    if !is_tested && let Some((capture, position)) = classes.types().captured_variable(source) {
        // The erasure is that of the leftmost bound (§4.6).
        match written_erasures(classes, &capture, position) {
            Ok(bounds) => is_tested = !is_reference_subtype(classes, bounds[0], to)?,
            Err(TypeError::Library(error)) => return Err(error),
            Err(TypeError::NoType(_)) if narrows == Ok(true) => {
                narrows = Err(Unknown::TypeArguments);
            }
            Err(TypeError::NoType(_)) => {}
        }
    }
    // A value need not have the class of its type, but a checked conversion tests the class. A
    // class file that only this question needs may be missing.
    if !is_tested && narrows == Ok(true) {
        is_tested = matches!(is_checked(classes, source, target), Ok(Ok(true)));
    }
    Ok(Converted {
        relation: Relation::of_subtype(any_holds([is_subtype, narrows])),
        step: is_tested.then(|| UseConversion::Cast(target.erasure(classes))),
    })
}

/// `Relation::NO` if the type arguments prevent an assignment of a reference or `null` to a
/// variable of `holder` (JLS 25 §5.2), or the cast of a boxed value (§5.5), that the classes
/// permit, and otherwise `Relation::SUBTYPE`, also if that is not known. Only an error depends on
/// it.
#[inline]
fn relation_of_arguments(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: SourceType,
    holder: Holder,
) -> Result<Relation, LibraryError> {
    if source == SourceType::Null || target.arguments() == TypeArguments::None {
        return Ok(Relation::SUBTYPE);
    }
    compare_assigned(classes, source, target, holder)
}

/// `relation_of_arguments` for a target that has type arguments.
#[inline(never)]
fn compare_assigned(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: SourceType,
    holder: Holder,
) -> Result<Relation, LibraryError> {
    let types = holder.types(classes, iter::once(source));
    let found = types.relation(source, target)?;
    Ok(if found.converts() == Ok(false) {
        Relation::NO
    } else {
        Relation::SUBTYPE
    })
}

/// Whether the classes and type arguments permit a cast of a reference from `source` to `target`
/// (JLS 25 §5.1.6.1). They do if the type arguments are not known. The virtual machine checks the
/// class.
#[inline(never)]
pub(super) fn permits_cast(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: UpperType,
) -> Result<Certain, LibraryError> {
    let source = classes.upper(source);
    if !is_castable(classes, source, target)? {
        return Ok(Ok(false));
    }
    Ok(match compare_parameterizations(classes, source, target) {
        Distinctness::Compatible | Distinctness::NotKnown => Ok(true),
        Distinctness::Open => Err(Unknown::TypeArguments),
        Distinctness::Distinct => Ok(false),
    })
}

/// Whether a cast that compares the classes and type arguments permits `==` for two reference or
/// `null` operands (JLS 25 §5.1.6.1, §15.21.3). Unless this is certain, the operands are also valid
/// if one type is a subtype of the other.
pub(super) fn reference_comparison(
    classes: &ClassTable<'_>,
    a: UpperType,
    b: UpperType,
) -> Result<Certain, LibraryError> {
    // Equal types without type arguments need no question about their supertypes.
    if a == b && a.arguments() == TypeArguments::None {
        return Ok(Ok(true));
    }
    if !is_castable(classes, a, b)? {
        return Ok(Ok(false));
    }
    Ok(match compare_parameterizations(classes, a, b) {
        Distinctness::Compatible => Ok(true),
        Distinctness::NotKnown if is_comparable_by_class(classes, a, b)? => Ok(true),
        Distinctness::NotKnown | Distinctness::Open => Err(Unknown::TypeArguments),
        Distinctness::Distinct => Ok(false),
    })
}

/// How a reference of the type `source`, which results from `step`, converts in an assignment to a
/// variable of `holder` if its class is no subclass of `target`. Only a path through a lower bound
/// permits this. The reference is then cast, except for an element of an array, which the virtual
/// machine checks when it stores it (JLS 25 §15.26.1).
#[inline(never)]
fn after_path(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: SourceType,
    holder: Holder,
    step: Option<UseConversion>,
) -> Result<Converted, LibraryError> {
    let Some(paths) = paths_from(classes, source, holder) else {
        return Ok(Converted::NO);
    };
    let is_element = matches!(holder, Holder::ArrayOf(_));
    Ok(Converted {
        relation: paths.relation(source, target)?,
        step: if is_element {
            step
        } else {
            Some(with_cast(step, target.erasure(classes)))
        },
    })
}

/// Whether there can be a path through a lower bound from the type `source` of a value. This needs
/// no class at the end of the path.
pub(super) fn has_paths(classes: &ClassTable<'_>, source: SourceType) -> bool {
    paths_from(classes, source, Holder::None).is_some()
}

/// Whether a path through a lower bound makes the reference type `source` a subtype of `target`, if
/// their classes alone do not.
pub(super) fn is_below_by_path(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: SourceType,
) -> Result<Certain, LibraryError> {
    let paths = Holder::None.types(classes, iter::once(source));
    if !paths.can_have_path(source) {
        return Ok(Ok(false));
    }
    Ok(paths.relation(source, target)?.is_subtype())
}

/// The comparison for a value of the type `source` that a variable of `holder` or another use
/// takes, if there can be a path through a lower bound.
#[inline(never)]
fn paths_from<'c, 'l>(
    classes: &'c ClassTable<'l>,
    source: SourceType,
    holder: Holder,
) -> Option<CallTypes<'c, 'l>> {
    let paths = holder.types(classes, iter::once(source));
    paths.can_have_path(source).then_some(paths)
}
