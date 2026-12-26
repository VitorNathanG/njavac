//! Conversions of values (JLS 25 §5).

use super::relation::{CallTypes, Relation};
use super::subtyping::{
    PRIMITIVE_TYPES, boxed_value, is_castable, is_reference_subtype, unboxed_type,
};
use super::{Conversion, PrimitiveConstant, UseConversion, primitive_widens_to};
use crate::library::LibraryError;
use crate::primitive::PrimitiveType;
use crate::source_type::{SourceType, UpperType};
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
    /// An assignment (JLS 25 §5.2) of an expression with this value if it is a constant. Type
    /// arguments are not compared.
    Assignment(Option<PrimitiveConstant>),
    /// An argument of a call in a phase of the selection of the method (§5.3), or an assignment to
    /// a type variable, as in the loose phase.
    Invocation(&'a CallTypes<'c, 'l>, Phase),
    /// A cast (§5.5). Type arguments are not compared.
    Cast,
}

/// How a value converts to a type.
#[derive(Clone, Copy)]
pub(super) struct Converted {
    /// `Relation::SUBTYPE` if the value converts by boxing, unboxing or a checked cast, too: no
    /// unchecked conversion is needed.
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

    /// Whether the value converts, in a context that does not compare type arguments.
    pub(super) fn is_permitted(self) -> bool {
        let converts = self.relation.converts();
        converts.expect("without type arguments, the answer is known")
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
                Context::Assignment(constant) => primitive_conversion(source, target, constant),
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
        Some(UseConversion::Cast(_)) => unreachable!("only a cast context has this step"),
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
pub(super) fn primitive_conversion(
    source: PrimitiveType,
    target: PrimitiveType,
    constant: Option<PrimitiveConstant>,
) -> Option<Conversion> {
    let is_permitted =
        primitive_widens_to(source, target) || narrows_constant(source, target, constant);
    is_permitted.then(|| Conversion::new(source, target))
}

/// The conversion of a primitive value by a cast.
pub(super) fn primitive_cast(source: PrimitiveType, target: PrimitiveType) -> Option<Conversion> {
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
        Context::Assignment(_) | Context::Cast => is_no_class,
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
    let relation = match context {
        Context::Invocation(call, _) => call.relation(own, target)?,
        // A cast permits no narrowing after boxing.
        Context::Assignment(_) | Context::Cast => {
            erased_relation(classes, own, UpperType::of_target(target))?
        }
    };
    if relation == Relation::NO
        && let Context::Assignment(constant) = context
        && let Some(value) = upper.and_then(|it| unboxed_type(classes, it))
        && narrows_constant(source, value, constant)
    {
        let wrapper = classes.class_type(value.wrapper_name())?;
        return Ok(boxed(value, wrapper, Relation::SUBTYPE));
    }
    Ok(boxed(source, wrapper, relation))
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
    let own = boxed_value(classes, source);
    if let Some((wrapper, value)) = own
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
        // A cast can narrow the reference to the wrapper class first.
        Context::Cast if own.is_none() && source != SourceType::Null => {
            let wrapper = classes.class_type(target.wrapper_name())?;
            if !is_castable(classes, classes.upper(source), UpperType::erased(wrapper))? {
                return Ok(Converted::NO);
            }
            Ok(Converted::by(UseConversion::Unboxing {
                wrapper,
                value: Conversion::identity(target),
                is_checked: true,
            }))
        }
        Context::Assignment(_) | Context::Invocation(..) | Context::Cast => Ok(Converted::NO),
    }
}

/// A widening reference conversion to a wrapper class, to which only a path leads, and then an
/// unboxing conversion (JLS 25 §5.3). If the paths lead to several such classes, each of them is
/// permitted, and that of `target` comes first.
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
    // The verifier gives `null` no class, so its cast is kept.
    if matches!(context, Context::Cast)
        && (found == Relation::NO || source == SourceType::Null)
        && is_castable(classes, classes.upper(source), to)?
    {
        return Ok(Converted::by(UseConversion::Cast(target.erasure(classes))));
    }
    Ok(Converted::without_step(found))
}
