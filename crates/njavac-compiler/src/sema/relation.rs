//! How reference types convert to types with type arguments (JLS 25 §4.5.1, §4.10.2, §5.1.9).

mod call_types;
mod checked;
mod distinct;
mod well_formed;

pub(super) use self::call_types::{
    CallTypes, can_be_below_lower_bound, can_exceed_upper_bounds, can_reach_other_class, hidden_in,
    permits_other_classes,
};
use self::call_types::{Mark, Pairs, Search, can_be_before_unchecked, known_erasure};
pub(super) use self::checked::is_checked;
pub(super) use self::distinct::{Distinctness, compare_parameterizations};
pub(super) use self::well_formed::{IllFormed, check_type_arguments};
use super::library_member::{NoType, TypeError};
use super::subtyping::{class_of, is_interface, is_reference_subtype, parts, unboxed_type};
use crate::library::{
    LibraryError, SeenSupertype, Supertype, View, arguments_in_scope, bounds_of_parameter,
    has_raw_chain, types_in_supertype, types_of_parameters,
};
use crate::source_type::{
    Capture, CaptureId, Certain, ClassType, ClassUse, Hidden, LevelArguments, SourceElement,
    SourceType, Substitution, TypeArgument, TypeArguments, TypeTable, Unknown, UpperType, all_hold,
    any_holds, arguments_of, both, known_if, paired, take_work,
};
use crate::types::ClassTable;

/// How many types one question can compare and produce, where two types that must be equal count as
/// one. The supertypes of a class can have ever larger type arguments, so that a comparison need
/// not end.
const MAX_WORK: usize = 4096;

/// How many questions about supertypes can be open inside each other. One more has no answer, and
/// those beside it still have theirs.
const MAX_DEPTH: usize = 50;

/// How a type converts to another one: as a reference without a cast (JLS 25 §5.3), or by the step
/// that is found with this answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Relation {
    is_subtype: Certain,
    /// Whether it is a subtype, or a permitted chain of conversions with an unchecked one leads to
    /// the type.
    converts: Certain,
}

impl Relation {
    pub(super) const SUBTYPE: Self = Self::of_subtype(Ok(true));
    /// No subtype, but a permitted chain with an unchecked conversion leads to the type.
    pub(super) const UNCHECKED: Self = Self {
        is_subtype: Ok(false),
        converts: Ok(true),
    };
    pub(super) const NO: Self = Self::of_subtype(Ok(false));

    /// The relation if only a subtype converts.
    pub(super) const fn of_subtype(is_subtype: Certain) -> Self {
        Self {
            is_subtype,
            converts: is_subtype,
        }
    }

    pub(super) const fn unknown(reason: Unknown) -> Self {
        Self::of_subtype(Err(reason))
    }

    /// That of a type that converts, but it is not known whether it is a subtype.
    pub(super) const fn converting(reason: Unknown) -> Self {
        Self {
            is_subtype: Err(reason),
            converts: Ok(true),
        }
    }

    /// That of a type that is no subtype, but it is not known whether it converts.
    const fn with_open_conversion(reason: Unknown) -> Self {
        Self {
            is_subtype: Ok(false),
            converts: Err(reason),
        }
    }

    /// Whether the type is a subtype.
    pub(super) fn is_subtype(self) -> Certain {
        self.is_subtype
    }

    /// Whether the type converts.
    pub(super) fn converts(self) -> Certain {
        self.converts
    }

    /// The relation to an array of a type with type arguments, if this one is no certain
    /// conversion. `reaches_raw` tells whether the type is a subtype of the array of the raw type.
    /// An unchecked conversion leads from there to the target, and the target is a subtype of it.
    fn through_raw_array(self, reaches_raw: Certain) -> Self {
        if reaches_raw == Ok(false) {
            return Self::NO;
        }
        Self {
            is_subtype: self.is_subtype,
            converts: reaches_raw,
        }
    }

    /// The answers for two ways of which one is enough, as for two parts of an intersection type.
    pub(super) fn or(self, other: Self) -> Self {
        Self {
            is_subtype: any_holds([self.is_subtype, other.is_subtype]),
            converts: any_holds([self.converts, other.converts]),
        }
    }

    /// That of two conversions together, both of which are needed: to two parts of an intersection
    /// type, or of two arguments.
    pub(super) fn and(self, other: Self) -> Self {
        Self {
            is_subtype: all_hold([self.is_subtype, other.is_subtype]),
            converts: all_hold([self.converts, other.converts]),
        }
    }
}

/// How the reference or `null` type `from` converts to the reference type `to`.
pub(super) fn relation(
    classes: &ClassTable<'_>,
    from: UpperType,
    to: UpperType,
) -> Result<Relation, LibraryError> {
    if !is_reference_subtype(classes, from, to)? {
        return Ok(Relation::NO);
    }
    if from == UpperType::NULL {
        return Ok(Relation::SUBTYPE);
    }
    if to.arguments() == TypeArguments::None {
        return match parts(classes, to) {
            Some(parts) => relation_to_parts(classes, from, &parts),
            // The type is raw or not generic.
            None => Ok(Relation::SUBTYPE),
        };
    }
    relation_to_arguments(classes, from, to)
}

#[inline(never)]
fn relation_to_parts(
    classes: &ClassTable<'_>,
    from: UpperType,
    parts: &[UpperType],
) -> Result<Relation, LibraryError> {
    let mut found = Relation::SUBTYPE;
    for &part in parts {
        found = found.and(relation(classes, from, part)?);
    }
    Ok(found)
}

/// `relation` to a type with type arguments, or that can have some, of whose erasure `from` is a
/// subtype.
#[inline(never)]
fn relation_to_arguments(
    classes: &ClassTable<'_>,
    from: UpperType,
    to: UpperType,
) -> Result<Relation, LibraryError> {
    let of_class = |ty: UpperType| {
        let class = class_of(ty).expect("a class or an array of one can have type arguments");
        class_use(class, ty.ty())
    };
    let of_part = |part: UpperType| {
        Question::new(classes).of_classes(of_class(part), of_class(to), to.is_array())
    };
    let Some(parts) = parts(classes, from) else {
        return of_part(from);
    };
    let mut found = Relation::NO;
    for part in parts {
        if is_reference_subtype(classes, part, to)? {
            found = found.or(of_part(part)?);
        }
    }
    Ok(found)
}

/// Whether `own` is a subtype of `other`, or an unchecked conversion leads to one (JLS 25 §4.10.2,
/// §5.1.9), for the results of two methods. Paths through lower bounds count only inside the type
/// arguments. The erasure of `own` is a subtype of that of `other`, which has type arguments. If
/// both are of one class, `own` has some, too.
pub(super) fn converts_unchecked(
    classes: &ClassTable<'_>,
    own: SourceType,
    other: SourceType,
) -> Result<Certain, LibraryError> {
    let mut question = Question {
        paths: Some(Box::new(Paths::new(Pairs::none()))),
        ..Question::new(classes)
    };
    question.converts_unchecked(own, other)
}

/// The bounds that give a value the type of a captured type variable (JLS 25 §4.4, §4.9): one that
/// stands for all, or several that an intersection type has. The others can have more members. No
/// intersection type can have two classes. Bounds that give one supertype different type arguments
/// are unsupported, unless all are interfaces whose members are known. So is an array as one of
/// several bounds, and a wrapper class, because the value would be unboxed.
pub(super) fn bounds_of_value(
    classes: &ClassTable<'_>,
    capture: &Capture,
    position: usize,
) -> Result<Vec<SourceType>, TypeError> {
    let mut question = Question::new(classes);
    let written = question.written_bounds(capture, position)?;
    let bounds = question.least_bounds(&written)?;
    let mut can_differ = false;
    if bounds.len() > 1 {
        // The result `T` of a method has all written bounds, and can be below the lower bound of
        // another type variable. If one of these leads to more types than the bounds alone do, the
        // members of the bounds are not all that count.
        let mut written = written.iter();
        let has_more_types = written
            .any(|&it| can_be_before_unchecked(classes, it, &mut question.work))
            || !Pairs::of_capture(classes, *capture).is_empty();
        if bounds.iter().all(|&it| is_interface_bound(classes, it)) {
            // A bound that is a type variable has members that are not given here.
            let mut direct = question.upper_bounds(capture, position).into_iter();
            let is_variable =
                |it: Result<SourceType, _>| it.is_ok_and(|it| it.is_of_type_variable());
            can_differ = !has_more_types && !direct.any(is_variable);
        } else if !has_more_types {
            for &own in &bounds {
                if question.replaces_others(own, &bounds, (*capture, position))? {
                    return Ok(vec![own]);
                }
            }
        }
        let mut classes_among = 0;
        for &bound in &bounds {
            let ty = erased(classes, bound)??;
            if bound.is_array() || unboxed_type(classes, ty).is_some() {
                return Err(NoType::Unsupported.into());
            }
            let class = class_of(ty).expect("a bound is a class or interface");
            classes_among += usize::from(!classes.record(class)?.is_interface());
        }
        if classes_among > 1 {
            return Err(NoType::Unsupported.into());
        }
    }
    for (at, &bound) in bounds.iter().enumerate() {
        for &other in &bounds[at + 1..] {
            if !question.agree_on_supertypes([bound, other])?? && !can_differ {
                return Err(NoType::Unsupported.into());
            }
        }
    }
    Ok(bounds)
}

/// The bounds of a captured type variable that can give a value members other than those of
/// `Object`.
pub(super) struct MemberBounds {
    /// Each one once, with the bounds of another type variable in its place. An array has only the
    /// members of `Object`, so it has no class here.
    pub(super) classes: Vec<Option<ClassUse>>,
    /// Whether another type variable is among the bounds, that of the wildcard included.
    pub(super) has_variable: bool,
}

pub(super) fn member_bounds(
    classes: &ClassTable<'_>,
    capture: &Capture,
    position: usize,
) -> Result<MemberBounds, TypeError> {
    let upper = Question::new(classes).upper_bounds(capture, position);
    let has_variable = upper
        .into_iter()
        .any(|it| it.is_ok_and(SourceType::is_type_variable));
    let mut bounds: Vec<SourceType> = Vec::new();
    for bound in Question::new(classes).written_bounds(capture, position)? {
        if bound != SourceType::object() && !bounds.contains(&bound) {
            bounds.push(bound);
        }
    }
    let class = |bound: SourceType| -> Result<Option<ClassUse>, TypeError> {
        let class = erased(classes, bound)??.as_class();
        Ok(class.map(|it| class_use(it.class, bound)))
    };
    Ok(MemberBounds {
        classes: bounds.into_iter().map(class).collect::<Result<_, _>>()?,
        has_variable,
    })
}

/// Whether the bound `ty` of a type variable is known to be an interface.
fn is_interface_bound(classes: &ClassTable<'_>, ty: SourceType) -> bool {
    let class = erased(classes, ty).ok().and_then(|it| class_of(it.ok()?));
    !ty.is_array() && class.is_some_and(|it| is_interface(classes, it))
}

/// The erasures of the bounds of a captured type variable as they are written, with those of
/// another type variable in its place. The first one is its own erasure (JLS 25 §4.6).
pub(super) fn written_erasures(
    classes: &ClassTable<'_>,
    capture: &Capture,
    position: usize,
) -> Result<Vec<UpperType>, TypeError> {
    let bounds = Question::new(classes).written_bounds(capture, position)?;
    let erasure = |bound| Ok(erased(classes, bound)??);
    bounds.into_iter().map(erasure).collect()
}

/// Two bounds of a type variable in the capture of `ty` that have no greatest lower bound, if it is
/// known that there are some. The capture is then an error (JLS 25 §5.1.10).
pub(super) fn conflict_in_capture(
    classes: &ClassTable<'_>,
    ty: ClassUse,
) -> Option<[UpperType; 2]> {
    let TypeArguments::Known(arguments) = ty.arguments else {
        return None;
    };
    let levels = classes.types().arguments(arguments);
    // A type variable without an upper bound of its own has those of a declaration.
    let is_bounded = |it: &TypeArgument| matches!(it, TypeArgument::Extends(_));
    if !arguments_of(&levels).any(|it| is_bounded(&it)) {
        return None;
    }
    let capture = Capture {
        id: Question::new(classes).new_capture(),
        class: ty.class,
        arguments,
    };
    // A type can be below another one through a type variable between them (JLS 25 §4.10.2).
    let has_lower_bound = has_lower_bound(&levels);
    let class = known_class(classes, ty.class).ok()?;
    let arguments = arguments_in_scope(class, &levels).ok()?;
    let mut bounded = (0..arguments.len()).filter(|&at| is_bounded(&arguments[at]));
    bounded.find_map(|position| {
        let [bound, other] = conflict_in_bounds(classes, &capture, position).ok()??;
        // For two classes only their declarations count (§5.1.10).
        let is_certain = !has_lower_bound || !bound.is_array() && !other.is_array();
        is_certain.then_some([bound, other])
    })
}

/// Two bounds of a captured type variable that have no greatest lower bound if no path connects
/// them: classes or arrays of which neither is a subtype of the other (JLS 25 §4.9, §5.1.10). The
/// type arguments do not count, as in §5.1.10: the bounds `Color` and `Enum<E>` of the type
/// variable `E` are no conflict. It is an error if there are none that are known, and not all are
/// known.
fn conflict_in_bounds(
    classes: &ClassTable<'_>,
    capture: &Capture,
    position: usize,
) -> Result<Option<[UpperType; 2]>, TypeError> {
    let bounds = written_erasures(classes, capture, position)?;
    // Each type is below `Object`, which stands for the class of an interface.
    let has_class = |it: &UpperType| {
        it.is_array() || class_of(*it).is_some_and(|it| !is_interface(classes, it))
    };
    let bounds: Vec<_> = bounds.into_iter().filter(has_class).collect();
    let are_related = |a, b| -> Result<bool, LibraryError> {
        Ok(is_reference_subtype(classes, a, b)? || is_reference_subtype(classes, b, a)?)
    };
    let mut is_known = Ok(None);
    for (at, &bound) in bounds.iter().enumerate() {
        for &before in &bounds[..at] {
            match are_related(before, bound) {
                Ok(true) => {}
                Ok(false) => return Ok(Some([before, bound])),
                Err(error) => is_known = Err(error.into()),
            }
        }
    }
    is_known
}

/// The erasure of a captured type variable, or of an array of it with `dims` dimensions, for a
/// parameter with the type `declared` in the descriptor: that of the leftmost bound (JLS 25 §4.6).
/// If the descriptor has a class of which that is no subtype, the next bound that is one counts,
/// because the virtual machine takes no other array there.
pub(super) fn erasure_of_variable(
    classes: &ClassTable<'_>,
    declared: UpperType,
    dims: u8,
    capture: &Capture,
    position: usize,
) -> Result<SourceType, TypeError> {
    let bounds = written_erasures(classes, capture, position)?;
    // Each reference passes for one of an interface (JVMS 25 §4.10.1.2).
    let takes_all = class_of(declared).is_some_and(|it| {
        is_interface(classes, it) && UpperType::erased(it).array(dims) == Ok(declared)
    });
    for bound in bounds {
        let erasure = bound.array(dims)?;
        if takes_all || is_reference_subtype(classes, erasure, declared)? {
            return Ok(erasure.ty());
        }
    }
    Err(Unknown::Mismatch.into())
}

/// The lower bound of a captured type variable, or nothing for the null type.
pub(super) fn lower_bound(
    classes: &ClassTable<'_>,
    capture: &Capture,
    position: usize,
) -> Result<Option<SourceType>, Unknown> {
    let wildcard = wildcard(classes, capture, position)?;
    Ok(match wildcard {
        TypeArgument::Super(bound) => Some(bound),
        TypeArgument::Unbounded | TypeArgument::Extends(_) | TypeArgument::Exact(_) => None,
    })
}

/// Whether bounds that are type variables lead from `from` to `to`, which is a type variable or an
/// array of one, or both are one type (JLS 25 §4.10.2, §4.10.3).
fn has_variable_bound(classes: &ClassTable<'_>, from: SourceType, to: SourceType) -> Certain {
    let mut question = Question::new(classes);
    let mut open = vec![from];
    let mut found = Ok(false);
    while let Some(ty) = open.pop() {
        if ty == to {
            return Ok(true);
        }
        if let Some((capture, position)) = classes.types().captured_variable(ty) {
            for bound in question.upper_bounds(&capture, position) {
                match bound.and_then(|it| it.array(ty.dims())) {
                    Ok(bound) => open.push(bound),
                    Err(reason) => found = any_holds([found, Err(reason)]),
                }
            }
        }
    }
    found
}

/// The type `ty`, or that of its elements, as one of the class `class`, which is its class or that
/// of its bound. The type arguments of a bound are not known.
fn class_use(class: ClassType, ty: SourceType) -> ClassUse {
    ClassUse {
        class,
        arguments: match ty.element().0 {
            SourceElement::Class(it) => it.arguments,
            _ => TypeArguments::Given(Hidden::LowerBound),
        },
    }
}

/// A type on the left side of a comparison. Its supertypes are those of its capture (JLS 25
/// §4.10.2).
#[derive(Clone, Copy)]
struct Start {
    /// The type itself, without a capture. Nothing for a value if its capture is not known, as it has
    /// the captured type, or if no unchecked conversion can follow, as in a type argument.
    written: Option<SourceType>,
    /// The type with the type variables of its own capture in place of its wildcards (§5.1.10). It
    /// can keep the wildcards if none of these variables `can_be_named`, and keeps them if the capture
    /// is not known.
    ty: SourceType,
}

impl Start {
    fn array(self, dims: u8) -> Result<Self, Unknown> {
        Ok(Self {
            written: self.written.map(|it| it.array(dims)).transpose()?,
            ty: self.ty.array(dims)?,
        })
    }
}

/// `ty`, or the type of its elements, with the type variables of the capture `id` in place of its
/// wildcards. Nothing if it has none, or if the class does not tell its type parameters.
fn captured_form(
    classes: &ClassTable<'_>,
    ty: SourceType,
    id: CaptureId,
) -> Option<(Capture, SourceType)> {
    let SourceElement::Class(ClassUse {
        class,
        arguments: TypeArguments::Known(arguments),
    }) = ty.element().0
    else {
        return None;
    };
    let table = classes.types();
    if !has_wildcards(&table.arguments(arguments)) {
        return None;
    }
    let supertype = known_class(classes, class).ok()?;
    let types = types_of_parameters(table, supertype, ty.arguments(), id).ok()?;
    let captured = supertype.arguments_with(table, &types).ok()?;
    let capture = Capture {
        id,
        class,
        arguments,
    };
    Some((capture, ty.with_arguments(captured)))
}

/// Whether another type on a path can name a type variable of the capture of `ty`. Without a lower
/// bound, no pair has one.
fn can_be_named(classes: &ClassTable<'_>, ty: SourceType) -> bool {
    match ty.arguments() {
        TypeArguments::Known(arguments) => has_lower_bound(&classes.types().arguments(arguments)),
        _ => false,
    }
}

/// The question whether `ty` is a subtype of `other`, while it waits for an answer.
#[derive(Clone)]
struct OpenQuestion {
    ty: SourceType,
    other: SourceType,
    /// The pairs that counted for it when it came to the questions after it.
    counted: Mark,
}

/// The paths through lower bounds that count for a comparison.
#[derive(Clone)]
struct Paths {
    /// Those that a path can use: at the start those of the types in the question, then also those
    /// of the bounds that a path has reached.
    pairs: Pairs,
    /// The questions that wait for the answer of this one. What counted for them counts for it, too.
    open: Vec<OpenQuestion>,
}

impl Paths {
    fn new(pairs: Pairs) -> Self {
        Self {
            pairs,
            open: Vec::new(),
        }
    }

    /// The answer if the question whether `ty` is a subtype of `other` waits for itself. A path that
    /// needs itself is none. If more pairs count by now, that is certain only if each of them has an
    /// equal one, up to the names of type variables that neither type can mention.
    fn repeated(&self, ty: SourceType, other: SourceType) -> Option<Certain> {
        let open = self.open.iter();
        let same = || open.clone().filter(|it| (it.ty, it.other) == (ty, other));
        if same().any(|it| self.pairs.has_only_copies_since(it.counted)) {
            return Some(Ok(false));
        }
        // It could go on like this.
        (same().count() > 1).then_some(Err(Unknown::LowerBound))
    }
}

/// The comparison of two types, with the work that is left for it. If a limit is reached, there is
/// no answer: that on the work ends the whole comparison, and that on the depth only the part that
/// is too deep.
struct Question<'c, 'l> {
    classes: &'c ClassTable<'l>,
    /// How many types it has captured.
    captures: u32,
    work: usize,
    depth: usize,
    /// What can change a "no", for a call, an assignment or the results of two methods.
    paths: Option<Box<Paths>>,
}

impl<'c, 'l> Question<'c, 'l> {
    fn new(classes: &'c ClassTable<'l>) -> Self {
        Self {
            classes,
            captures: 0,
            work: MAX_WORK,
            depth: 0,
            paths: None,
        }
    }

    fn new_capture(&mut self) -> CaptureId {
        self.captures += 1;
        CaptureId::Comparison(self.captures)
    }

    /// The result of `change` for the pairs, if pairs count here. A comparison that it makes numbers
    /// its captures after those of this question, as types can name both.
    fn with_pairs<R>(
        &mut self,
        change: impl FnOnce(&'c ClassTable<'l>, &mut Pairs) -> R,
    ) -> Option<R> {
        let pairs = &mut self.paths.as_mut()?.pairs;
        pairs.comparisons = self.captures;
        let result = change(self.classes, pairs);
        self.captures = pairs.comparisons;
        Some(result)
    }

    /// `ty` with the type variables of a capture of its own, if one of them `can_be_named`. Its pairs
    /// count from now on, if pairs count here.
    fn capture_with_pairs(&mut self, ty: SourceType) -> SourceType {
        let captured = self.with_pairs(|classes, pairs| {
            if pairs.are_followed() {
                Some(pairs.capture(classes, ty))
            } else {
                pairs.add(classes, ty);
                None
            }
        });
        if let Some(captured) = captured.flatten() {
            return captured;
        }
        self.capture_without_pairs(ty)
    }

    /// `ty` with the type variables of a capture of its own, if one of them `can_be_named`.
    fn capture_without_pairs(&mut self, ty: SourceType) -> SourceType {
        if !can_be_named(self.classes, ty) {
            return ty;
        }
        let id = self.new_capture();
        captured_form(self.classes, ty, id).map_or(ty, |it| it.1)
    }

    /// A value of the type `ty`, which has the captured type (JLS 25 §6.5.6.1).
    fn value(&mut self, ty: SourceType) -> Start {
        let id = self.new_capture();
        let captured = captured_form(self.classes, ty, id).map(|it| it.1);
        let is_unknown = captured.is_none()
            && matches!(ty.arguments(), TypeArguments::Known(_))
            && can_have_own_wildcard(self.classes, ty);
        let ty = captured.unwrap_or(ty);
        Start {
            written: (!is_unknown).then_some(ty),
            ty,
        }
    }

    /// The parts of `ty` if it is an intersection type, or the bounds if it is a type variable or an
    /// array of one. If its pairs count, they have the captures of these.
    fn bounds_of(&mut self, ty: SourceType) -> Vec<Result<Start, Unknown>> {
        let known = self.paths.as_ref().and_then(|it| it.pairs.bounds_of(ty));
        let bounds = match known {
            Some(bounds) => bounds.to_vec(),
            None => {
                let bounds = written_bounds_of(self.classes, ty, &mut self.work);
                let starts = bounds.into_iter().map(|it| {
                    let written = it?;
                    Ok(Start {
                        written: Some(written),
                        ty: self.capture_without_pairs(written),
                    })
                });
                starts.collect()
            }
        };
        if self.variable(ty).is_none() {
            return bounds;
        }
        let arrays = bounds.into_iter().map(|it| it?.array(ty.dims()));
        arrays.collect()
    }

    /// `start`, or its bounds and parts in its place, down to types that have none. An array of a
    /// type variable stays among them.
    fn least_starts(&mut self, start: Start) -> Result<Vec<Start>, Unknown> {
        let mut found = Vec::new();
        let mut open = vec![start];
        while let Some(start) = open.pop() {
            take_work(&mut self.work)?;
            let bounds = self.bounds_of(start.ty);
            if bounds.is_empty() || start.ty.is_array() {
                found.push(start);
            } else {
                let bounds: Result<Vec<_>, _> = bounds.into_iter().rev().collect();
                open.extend(bounds?);
            }
        }
        Ok(found)
    }

    /// How a type of the class `from` converts to one of `to`, which is the same class or a
    /// supertype of it and can have type arguments, or an array of the first to one of the second
    /// with as many dimensions.
    fn of_classes(
        &mut self,
        from: ClassUse,
        to: ClassUse,
        are_arrays: bool,
    ) -> Result<Relation, LibraryError> {
        let classes = self.classes;
        let position = if from.class == to.class {
            None
        } else {
            let types = classes.supertypes(from.class)?;
            let Some(position) = position_in(classes, types, to.class) else {
                // An array has more supertypes, and a class file can give these type arguments.
                return Ok(Relation::unknown(Unknown::Mismatch));
            };
            Some(position)
        };
        let view = match position {
            None => classes.own_view(from)?,
            Some(position) => classes.seen(from, position)?.0,
        };
        Ok(match view {
            View::Raw => {
                // No array is a parameterized type, so each one on the way is permitted.
                let converts = match position {
                    Some(position) if !are_arrays => self.has_permitted_chain(from, position)?,
                    _ => Ok(true),
                };
                // If the target is raw, this is a subtype.
                let is_subtype = match to.arguments {
                    TypeArguments::Perhaps(_) => Err(Unknown::TypeArguments),
                    _ => Ok(false),
                };
                Relation {
                    is_subtype,
                    converts: any_holds([is_subtype, converts]),
                }
            }
            View::NotRaw => Relation::of_subtype(self.has_contained_arguments(from, position, to)?),
            // The class files give the supertype no type, so not even `?` contains its arguments.
            View::Undecided(Unknown::Mismatch) => Relation::unknown(Unknown::Mismatch),
            View::Undecided(reason) => match self.has_contained_arguments(from, position, to)? {
                Ok(true) => Relation::converting(reason),
                Ok(false) => Relation::unknown(reason),
                Err(other) => Relation::unknown(reason.min(other)),
            },
        })
    }

    /// Whether an unchecked conversion can follow the widening of `from` to its supertype at
    /// `position`, which is raw: no type on the way, each a direct supertype of the one before, is
    /// then a parameterized type (JLS 25 §5.2, §5.3).
    fn has_permitted_chain(
        &self,
        from: ClassUse,
        position: usize,
    ) -> Result<Certain, LibraryError> {
        let classes = self.classes;
        let is_start_permitted = match from.arguments {
            TypeArguments::None => Ok(true),
            TypeArguments::Perhaps(_) => Err(Unknown::TypeArguments),
            TypeArguments::Given(_) | TypeArguments::Known(_) => return Ok(Ok(false)),
        };
        let chain = has_raw_chain(classes.supertypes(from.class)?, position);
        Ok(all_hold([is_start_permitted, chain]))
    }

    /// Whether the type `from`, if it is not raw, has type arguments for the class `to` that those
    /// of `to` contain. The class is at `position` of the supertypes, or is that of `from`. The
    /// wildcards of `from` stand for the type variables of a new capture.
    fn has_contained_arguments(
        &mut self,
        from: ClassUse,
        position: Option<usize>,
        to: ClassUse,
    ) -> Result<Certain, LibraryError> {
        // The type is raw or has `?` for all type arguments.
        if matches!(to.arguments, TypeArguments::Perhaps(_)) {
            return Ok(Ok(true));
        }
        let table = self.classes.types();
        let to_levels = match table.levels_of(to.arguments) {
            Ok(levels) => levels,
            Err(reason) => return Ok(Err(reason)),
        };
        if arguments_of(&to_levels).all(|it| it == TypeArgument::Unbounded) {
            return Ok(Ok(true));
        }
        let classes = self.classes;
        let Some(position) = position else {
            return Ok(self.has_contained_arguments_of_one(from, to.arguments));
        };
        let types = classes.supertypes(from.class)?;
        let given = ClassUse {
            arguments: TypeArguments::Given(Hidden::Nothing),
            ..from
        };
        let (_, seen) = classes.seen(given, position)?;
        let own = self.types_through(from, seen)?;
        let others = arguments_in_scope(&types[position], &to_levels);
        let (own, others) = match both(own, others) {
            Ok(both) => both,
            Err(reason) => return Ok(Err(reason)),
        };
        let pairs = own.types().zip(others);
        Ok(all_hold(
            pairs.map(|(ty, other)| self.contains_type(other, ty)),
        ))
    }

    /// `has_contained_arguments` for two types of one class.
    fn has_contained_arguments_of_one(&mut self, from: ClassUse, to: TypeArguments) -> Certain {
        let classes = self.classes;
        let table = classes.types();
        let (from_levels, to_levels) = (table.levels_of(from.arguments)?, table.levels_of(to)?);
        let pairs = paired(&from_levels, &to_levels)?;
        if !has_wildcards(&from_levels) {
            return all_hold(pairs.map(|(own, other)| match own {
                TypeArgument::Exact(ty) => self.contains_type(other, ty),
                _ => unreachable!("no type argument is a wildcard"),
            }));
        }
        // No type that was there before is the type variable of a new capture, and without a lower
        // bound none but itself is a subtype of it.
        let has_lower_bound = has_lower_bound(&from_levels);
        let is_excluded = |(own, other): (TypeArgument, TypeArgument)| match (own, other) {
            (TypeArgument::Exact(_), _) => false,
            (_, TypeArgument::Exact(_)) => true,
            (_, TypeArgument::Super(_)) => !has_lower_bound,
            (_, TypeArgument::Unbounded | TypeArgument::Extends(_)) => false,
        };
        if paired(&from_levels, &to_levels)?.any(is_excluded) {
            return Ok(false);
        }
        let id = self.new_capture();
        let captured = known_class(classes, from.class).and_then(|class| {
            let own = types_of_parameters(table, class, from.arguments, id)?;
            Ok((own, arguments_in_scope(class, &to_levels)?))
        });
        match captured {
            Ok((own, others)) => {
                let pairs = own.types().zip(others);
                all_hold(pairs.map(|(ty, other)| self.contains_type(other, ty)))
            }
            Err(reason) => all_hold(pairs.map(|(own, other)| match own {
                TypeArgument::Exact(ty) => self.contains_type(other, ty),
                _ => self.contains_wildcard(other, own, reason),
            })),
        }
    }

    /// The function `converts_unchecked`.
    fn converts_unchecked(
        &mut self,
        own: SourceType,
        other: SourceType,
    ) -> Result<Certain, LibraryError> {
        let (SourceElement::Class(own_use), SourceElement::Class(other_use)) =
            (own.element().0, other.element().0)
        else {
            return Ok(Err(Unknown::TypeArguments));
        };
        let table = self.classes.types();
        let levels = both(
            table.levels_of(own_use.arguments),
            table.levels_of(other_use.arguments),
        );
        let (own_levels, other_levels) = match levels {
            Ok(both) => both,
            Err(reason) => return Ok(Err(reason)),
        };
        let (class, other_class) = (own_use.class, other_use.class);
        // Only malformed types differ here, such as arrays and a `Cloneable` with type arguments.
        if own.dims() != other.dims() {
            return Ok(Err(Unknown::Mismatch));
        }
        let classes = self.classes;
        if class == other_class {
            return Ok(self.has_contained_arguments_of_one(own_use, other_use.arguments));
        }
        let id = self.new_capture();
        classes.read(class)?;
        let types = classes.supertypes(class)?;
        // An array has more supertypes, and a class file can give these type arguments.
        let Some(position) = position_in(classes, types, other_class) else {
            return Ok(Err(Unknown::Mismatch));
        };
        let name_length = other_class.internal_name(classes).len();
        let is_raw = own_levels.is_empty() && classes.has_raw_type(class)?;
        let seen = types_in_supertype(table, types, own_use.arguments, position, id);
        let arguments = arguments_in_scope(&types[position], &other_levels);
        let (seen, arguments) = match both(seen, arguments) {
            Ok(both) => both,
            Err(reason) => return Ok(Err(reason)),
        };
        // The type with type arguments can be below the lower bound of a type variable of its
        // capture, and so a subtype of the bounds of the type parameter (JLS 25 §4.10.2, §5.1.10).
        let has_more_supertypes = is_raw && types[0].has_bounded_parameter();
        let without_bounds = |found: Certain| {
            if has_more_supertypes && found == Ok(false) {
                Err(Unknown::TypeArguments)
            } else {
                found
            }
        };
        let Some(seen) = seen else {
            // The text leaves open what holds if only an enclosing class has type parameters.
            let is_generic = other_levels.iter().any(|it| it.name_length == name_length);
            return Ok(without_bounds(known_if(is_generic, false)));
        };
        let seen: Vec<_> = seen.types().zip(arguments).collect();
        if is_raw && !classes.is_generic(class)? {
            // The text leaves open what holds if only an enclosing class has type parameters.
            return Ok(Err(Unknown::TypeArguments));
        }
        if is_raw {
            return Ok(without_bounds(self.can_be_contained(&types[0], &seen)));
        }
        Ok(all_hold(
            seen.into_iter()
                .map(|(ty, argument)| self.contains_type(argument, ty)),
        ))
    }

    /// Whether there are types for the type parameters in scope in `class` with which each type is
    /// contained in the type argument beside it.
    fn can_be_contained(
        &mut self,
        class: &Supertype,
        seen: &[(SourceType, TypeArgument)],
    ) -> Certain {
        use TypeArgument::{Exact, Unbounded};
        let table = self.classes.types();
        let needed = seen.iter().copied();
        let needed = needed.filter(|&(_, argument)| argument != Unbounded);
        all_hold(needed.clone().enumerate().map(|(at, (ty, argument))| {
            if class.is_unbounded_parameter(table, ty) {
                let same = needed.clone().take(at).filter(|&(other, _)| other == ty);
                return all_hold(same.map(|(_, other)| match (argument, other) {
                    (Exact(ty), Exact(other)) => self.are_equal(ty, other),
                    _ => Err(Unknown::TypeArguments),
                }));
            }
            // The type parameters in it become unknown types.
            let ty = table.replace_within(&Substitution::new(), ty, &mut self.work)?;
            self.contains_type(argument, ty)
        }))
    }

    /// The capture and the position of the type variable that `ty` is or has as array element.
    fn variable(&self, ty: SourceType) -> Option<(Capture, usize)> {
        self.classes.types().captured_variable(ty)
    }

    /// Whether the type argument `argument` contains the wildcard `other` of a type whose capture is
    /// not known for the `reason`.
    fn contains_wildcard(
        &mut self,
        argument: TypeArgument,
        other: TypeArgument,
        reason: Unknown,
    ) -> Certain {
        use TypeArgument::{Extends, Super, Unbounded};
        match (argument, other) {
            (Unbounded, _) => Ok(true),
            // The type variable is between its bounds.
            (Extends(_), Extends(bound)) | (Super(_), Super(bound)) => {
                any_holds([self.contains_type(argument, bound), Err(reason)])
            }
            _ => Err(reason),
        }
    }

    /// Whether the type argument `argument` contains the type `ty` (JLS 25 §4.5.1).
    fn contains_type(&mut self, argument: TypeArgument, ty: SourceType) -> Certain {
        match argument {
            TypeArgument::Unbounded => Ok(true),
            TypeArgument::Exact(own) => self.are_equal(ty, own),
            TypeArgument::Extends(bound) => self.is_subtype(ty, bound),
            TypeArgument::Super(bound) => self.is_subtype(bound, ty),
        }
    }

    /// Whether `ty` is a subtype of `other`. It is not known if a class file is missing or damaged,
    /// or if it stays open whether a path changes a "no".
    fn is_subtype(&mut self, ty: SourceType, other: SourceType) -> Certain {
        // This needs no class file.
        if self.are_equal(ty, other) == Ok(true) {
            return Ok(true);
        }
        if self.depth == MAX_DEPTH {
            return Err(Unknown::Limit);
        }
        take_work(&mut self.work)?;
        let repeated = self.paths.as_ref().and_then(|it| it.repeated(ty, other));
        if let Some(answer) = repeated {
            return answer;
        }
        self.depth += 1;
        let found = self.ask(ty, |question, start| {
            if let Some(paths) = &mut question.paths {
                paths.open.push(OpenQuestion {
                    ty,
                    other,
                    counted: paths.pairs.mark(),
                });
            }
            let mut found = question.step_between(start, other).is_subtype();
            if found != Ok(true) && question.can_have_path(ty) {
                let of_path = question.path_between(start, other, found);
                // The reason that is known without a path stays.
                if found == Ok(false) || of_path.is_ok() {
                    found = of_path;
                }
            }
            if let Some(paths) = &mut question.paths {
                paths.open.pop();
            }
            found
        });
        self.depth -= 1;
        found
    }

    /// The answer of `ask` for a question of its own, with the captured `ty` at the start. The pairs
    /// of `ty` count only for it.
    fn ask<R>(&mut self, ty: SourceType, ask: impl FnOnce(&mut Self, SourceType) -> R) -> R {
        let mark = self.paths.as_mut().map(|it| it.pairs.start_question());
        let start = self.capture_with_pairs(ty);
        let answer = ask(self, start);
        if let (Some(paths), Some(mark)) = (&mut self.paths, mark) {
            paths.pairs.reset(mark);
        }
        answer
    }

    /// Whether a path can lead away from `ty`, or from a bound of it if it is a type variable.
    fn can_have_path(&mut self, ty: SourceType) -> bool {
        let classes = self.classes;
        let has_path = |question: &Self, ty: Option<UpperType>| {
            let paths = question.paths.as_ref();
            paths.is_some_and(|it| it.pairs.can_have_path(classes, ty, false))
        };
        if !has_path(self, None) {
            return false;
        }
        let Some((capture, position)) = self.variable(ty) else {
            return has_path(self, known_erasure(classes, ty));
        };
        let Ok(bounds) = self.written_bounds(&capture, position) else {
            return true;
        };
        bounds.into_iter().any(|bound| {
            let bound = bound.array(ty.dims()).ok();
            has_path(self, bound.and_then(|it| known_erasure(classes, it)))
        })
    }

    /// Whether `ty` is a subtype of `other`, where a path is possible. `found` is the answer
    /// without one, which is no certain "yes".
    fn path_between(&mut self, ty: SourceType, other: SourceType, found: Certain) -> Certain {
        let paths = self.paths.as_ref().filter(|it| it.pairs.are_followed());
        let Some(paths) = paths else {
            return found.and(Err(Unknown::LowerBound));
        };
        let paths = paths.clone();
        let question = Question {
            paths: Some(paths),
            ..*self
        };
        let start = Start { written: None, ty };
        let (found, question) = Search::of_question(question, start, found).into_answer(other);
        self.captures = question.captures;
        self.work = question.work;
        // The bounds that the path has reached count only for it.
        if let (Some(paths), Some(used)) = (&mut self.paths, &question.paths) {
            paths.pairs.continue_from(&used.pairs);
        }
        found
    }

    /// Whether `ty` is a subtype of the lower bound of a captured type variable, or an array of
    /// one with `dims` dimensions of an array of it.
    fn is_below_variable(
        &mut self,
        ty: SourceType,
        capture: &Capture,
        position: usize,
        dims: u8,
    ) -> Certain {
        let is_no_subtype = match ty.element().0 {
            SourceElement::Unknown(_) => Err(Unknown::TypeArguments),
            _ => Ok(false),
        };
        let Some(component) = ty.component(dims) else {
            return is_no_subtype;
        };
        match wildcard(self.classes, capture, position)? {
            TypeArgument::Super(bound) => self.is_subtype(component, bound),
            _ => is_no_subtype,
        }
    }

    /// The function `upper_bounds` with the work of this question.
    fn upper_bounds(
        &mut self,
        capture: &Capture,
        position: usize,
    ) -> Vec<Result<SourceType, Unknown>> {
        upper_bounds(self.classes, capture, position, &mut self.work)
    }

    /// The upper bounds of a captured type variable as they are written, with those of another
    /// type variable in its place.
    fn written_bounds(
        &mut self,
        capture: &Capture,
        position: usize,
    ) -> Result<Vec<SourceType>, Unknown> {
        let mut written = Vec::new();
        let mut open = self.upper_bounds(capture, position);
        open.reverse();
        while let Some(bound) = open.pop() {
            let bound = bound?;
            take_work(&mut self.work)?;
            if !bound.is_array()
                && let Some((capture, position)) = self.variable(bound)
            {
                let bounds = self.upper_bounds(&capture, position);
                open.extend(bounds.into_iter().rev());
            } else {
                written.push(bound);
            }
        }
        Ok(written)
    }

    /// The bounds in `written` without those of which another one is a subtype.
    fn least_bounds(&mut self, written: &[SourceType]) -> Result<Vec<SourceType>, Unknown> {
        let mut least: Vec<SourceType> = Vec::new();
        for &bound in written {
            let mut is_needed = true;
            for &known in &least {
                is_needed &= !self.is_subtype(known, bound)?;
            }
            if is_needed {
                let mut kept = Vec::with_capacity(least.len() + 1);
                for known in least {
                    if !self.is_subtype(bound, known)? {
                        kept.push(known);
                    }
                }
                kept.push(bound);
                least = kept;
            }
        }
        Ok(least)
    }

    /// Whether the bound `own` alone gives a value its type, among all `bounds` of the variable.
    /// Each other one is then a supertype of `own`, except that it has the type variable as a type
    /// argument where `own` has itself. For `T extends Comparable<T>` and `? extends Integer`, the
    /// bounds are `Comparable<T>` and `Integer`, a subclass of `Comparable<Integer>`. A value of
    /// the type `T` has the type `Integer`, because its class has one parameterization of
    /// `Comparable` (JLS 25 §4.4, §8.1.5).
    fn replaces_others(
        &mut self,
        own: SourceType,
        bounds: &[SourceType],
        variable: (Capture, usize),
    ) -> Result<bool, LibraryError> {
        let classes = self.classes;
        let Ok(own_type) = erased(classes, own)? else {
            return Ok(false);
        };
        let Some(ClassUse {
            class: own_class, ..
        }) = own_type.as_class()
        else {
            return Ok(false);
        };
        for &other in bounds.iter().filter(|it| **it != own) {
            let Ok(other_type) = erased(classes, other)? else {
                return Ok(false);
            };
            let Some(ClassUse { class, .. }) = other_type.as_class() else {
                return Ok(false);
            };
            let supertypes = classes.supertypes(own_class)?;
            let Some(at) = position_in(classes, supertypes, class) else {
                return Ok(false);
            };
            let given = self.types_for_supertype(class_use(own_class, own), at)?;
            let named = self.types_for_supertype(class_use(class, other), 0)?;
            let Ok((given, named)) = both(given, named) else {
                return Ok(false);
            };
            for (given, named) in given.types().zip(named.types()) {
                let is_variable = !named.is_array() && self.variable(named) == Some(variable);
                let expected = if is_variable { own } else { named };
                if self.are_equal(given, expected) != Ok(true) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Whether no generic class or interface is a supertype of both types with different type
    /// arguments (JLS 25 §4.4). A type argument that is not known leaves this open.
    fn agree_on_supertypes(&mut self, [a, b]: [SourceType; 2]) -> Result<Certain, LibraryError> {
        let classes = self.classes;
        let (a_type, b_type) = (erased(classes, a)?, erased(classes, b)?);
        let (a_type, b_type) = match both(a_type, b_type) {
            Ok(both) => both,
            Err(reason) => return Ok(Err(reason)),
        };
        let (Some(a_class), Some(b_class)) = (class_of(a_type), class_of(b_type)) else {
            return Ok(Err(Unknown::Mismatch));
        };
        let (a, b) = (class_use(a_class, a), class_use(b_class, b));
        let mut agree = true;
        for positions in shared_positions(classes, a_class, b_class)? {
            let (at, other_at) = positions?;
            let is_raw = |ty, at| Ok(classes.seen(ty, at)?.0 == View::Raw);
            // A class has one raw type (JLS 25 §4.8).
            if is_raw(a, at)? && is_raw(b, other_at)? {
                continue;
            }
            let own = self.types_for_supertype(a, at)?;
            let others = self.types_for_supertype(b, other_at)?;
            let (own, others) = match both(own, others) {
                Ok(both) => both,
                Err(reason) => return Ok(Err(reason)),
            };
            for (a, b) in own.types().zip(others.types()) {
                match self.are_equal(a, b) {
                    Ok(is_equal) => agree &= is_equal,
                    Err(reason) => return Ok(Err(reason)),
                }
            }
        }
        Ok(Ok(agree))
    }

    /// The types that the capture of `from` gives the type parameters in scope in the supertype that
    /// its class sees as `seen`. One that needs a type argument of `from` that is not known is an
    /// unknown type.
    fn types_through(
        &mut self,
        from: ClassUse,
        seen: &SeenSupertype,
    ) -> Result<Result<Substitution, Unknown>, LibraryError> {
        let classes = self.classes;
        let class = &classes.supertypes(from.class)?[0];
        let id = self.new_capture();
        let own = types_of_parameters(classes.types(), class, from.arguments, id);
        let own = own.unwrap_or_default();
        Ok(types_seen(classes.types(), &own, seen, &mut self.work))
    }

    /// The types that the capture of `from` gives the type parameters in scope in its supertype at
    /// `position`, if all its type arguments are known.
    fn types_for_supertype(
        &mut self,
        from: ClassUse,
        position: usize,
    ) -> Result<Result<Substitution, Unknown>, LibraryError> {
        let class = &self.classes.supertypes(from.class)?[0];
        let id = self.new_capture();
        let (view, seen) = self.classes.seen(from, position)?;
        match view {
            View::NotRaw => {}
            View::Raw => return Ok(Err(Unknown::TypeArguments)),
            View::Undecided(reason) => return Ok(Err(reason)),
        }
        let table = self.classes.types();
        let own = types_of_parameters(table, class, from.arguments, id);
        Ok(own.and_then(|own| types_seen(table, &own, seen, &mut self.work)))
    }

    /// How `from` converts to `to`, or a part of `from` if it is an intersection type, or a bound if
    /// it is a type variable. A path between both does not count, but one that a type argument needs
    /// does. The types on the way have the captures of `from`.
    fn step(&mut self, from: SourceType, to: SourceType) -> Relation {
        if self.work == 0 {
            return Relation::unknown(Unknown::Limit);
        }
        if self.are_equal(from, to) == Ok(true) {
            return Relation::SUBTYPE;
        }
        self.step_between(from, to)
    }

    /// `step` for two types that are not certainly equal.
    fn step_between(&mut self, from: SourceType, to: SourceType) -> Relation {
        let mut found = Relation::NO;
        let bounds = if self.has_bounds(from) {
            // This needs no bound.
            if self.takes_objects(to, from.dims()) {
                return Relation::SUBTYPE;
            }
            if take_work(&mut self.work).is_err() {
                return Relation::unknown(Unknown::Limit);
            }
            self.bounds_of(from)
        } else {
            Vec::new()
        };
        for bound in &bounds {
            found = found.or(match bound {
                Ok(bound) => {
                    let is_nested = self.has_bounds(bound.ty);
                    // The bounds of malformed signatures can form a cycle.
                    if is_nested && self.depth == MAX_DEPTH {
                        Relation::unknown(Unknown::Limit)
                    } else {
                        self.depth += usize::from(is_nested);
                        let found = self.step(bound.ty, to);
                        self.depth -= usize::from(is_nested);
                        found
                    }
                }
                Err(reason) => Relation::unknown(*reason),
            });
            if found == Relation::SUBTYPE {
                return found;
            }
        }
        if let Some((capture, position)) = self.variable(to) {
            let lower = self.is_below_variable(from, &capture, position, to.dims());
            return found.or(Relation::of_subtype(lower));
        }
        if !bounds.is_empty() {
            return if bounds.len() > 1 && found.converts() == Ok(true) {
                self.with_each_bound(found, bounds, to)
            } else {
                found
            };
        }
        let found = self.of_types(from, to);
        found.unwrap_or(Relation::unknown(Unknown::ClassFile))
    }

    /// The relation `found` to `to`, to which one of `bounds` converts. No unchecked conversion
    /// leads to an inner class without type parameters of its own (JLS 25 §5.1.9), but that from
    /// its raw type is taken for one. This needs that no bound gives the enclosing class other type
    /// arguments.
    /// Outside `step_between`, whose stack frame repeats for nested bounds.
    #[inline(never)]
    fn with_each_bound(
        &mut self,
        found: Relation,
        bounds: Vec<Result<Start, Unknown>>,
        to: SourceType,
    ) -> Relation {
        let fits = self.fits_type_arguments(bounds, to);
        let fits = fits.unwrap_or(Err(Unknown::ClassFile));
        Relation {
            converts: any_holds([found.is_subtype, fits]),
            ..found
        }
    }

    /// Whether each of the bounds `open` that has the class of `to` is raw there or has type
    /// arguments that fit, if that is an inner class without type parameters of its own.
    fn fits_type_arguments(
        &mut self,
        mut open: Vec<Result<Start, Unknown>>,
        to: SourceType,
    ) -> Result<Certain, LibraryError> {
        let classes = self.classes;
        let target = match erased(classes, to)? {
            Ok(target) => target,
            Err(reason) => return Ok(Err(reason)),
        };
        let Some(class) = class_of(target) else {
            return Ok(Ok(true));
        };
        if classes.is_generic(class)? || !classes.has_raw_type(class)? {
            return Ok(Ok(true));
        }
        let mut all = Ok(true);
        while let Some(bound) = open.pop() {
            let bound = match bound.and_then(|it| take_work(&mut self.work).map(|()| it)) {
                Ok(bound) => bound.ty,
                Err(reason) => {
                    all = all_hold([all, Err(reason)]);
                    continue;
                }
            };
            // Another type variable stands for its bounds.
            let bounds = self.bounds_of(bound);
            if !bounds.is_empty() {
                open.extend(bounds);
                continue;
            }
            let fits = match erased(classes, bound)? {
                Ok(ty) if !is_reference_subtype(classes, ty, target)? => continue,
                Ok(ty) => match class_of(ty) {
                    // Between arrays, the types on the way to a raw one do not matter.
                    Some(from) => self
                        .of_classes(class_use(from, bound), class_use(class, to), true)?
                        .converts(),
                    None => Err(Unknown::Mismatch),
                },
                Err(reason) => Err(reason),
            };
            all = all_hold([all, fits]);
        }
        Ok(all)
    }

    /// Whether `ty` is a type variable, an array of one, or an intersection type.
    fn has_bounds(&self, ty: SourceType) -> bool {
        self.variable(ty).is_some()
            || UpperType::of(ty).is_some_and(|it| it.intersection().is_some())
    }

    /// `step` for a question of its own, whose start is not on the paths of the search.
    fn step_apart(&mut self, from: SourceType, to: SourceType) -> Relation {
        if self.are_equal(from, to) == Ok(true) {
            return Relation::SUBTYPE;
        }
        self.ask(from, |question, start| question.step(start, to))
    }

    /// Whether each reference type, or each array of one with `dims` dimensions, is a subtype of `ty`.
    fn takes_objects(&self, ty: SourceType, dims: u8) -> bool {
        let classes = self.classes;
        erased(classes, ty).is_ok_and(|ty| {
            ty.is_ok_and(|it| is_reference_subtype(classes, array_of_objects(dims), it) == Ok(true))
        })
    }

    fn of_types(&mut self, from: SourceType, to: SourceType) -> Result<Relation, LibraryError> {
        let classes = self.classes;
        let to_erased = match erased(classes, to)? {
            Ok(ty) => ty,
            Err(reason) => return Ok(Relation::unknown(reason)),
        };
        let from_erased = match erased(classes, from)? {
            Ok(ty) => ty,
            Err(reason) => {
                // An unknown reference type is certainly a subtype only of what `Object` is one of,
                // and an array of it only of what an array of `Object` is one of.
                let objects = array_of_objects(from.dims());
                return Ok(if is_reference_subtype(classes, objects, to_erased)? {
                    Relation::SUBTYPE
                } else {
                    Relation::unknown(reason)
                });
            }
        };
        if !is_reference_subtype(classes, from_erased, to_erased)? {
            return Ok(Relation::NO);
        }
        if !to.has_arguments() {
            return Ok(Relation::SUBTYPE);
        }
        // A class file can give a class type arguments that has no type parameters.
        let (Some(from_class), Some(to_class)) = (class_of(from_erased), class_of(to_erased))
        else {
            return Ok(Relation::unknown(Unknown::Mismatch));
        };
        if !classes.has_raw_type(to_class)? {
            return Ok(Relation::unknown(Unknown::Mismatch));
        }
        self.of_classes(
            class_use(from_class, from),
            class_use(to_class, to),
            to.is_array(),
        )
    }

    /// Whether both are one type (JLS 25 §4.3.4).
    fn are_equal(&mut self, a: SourceType, b: SourceType) -> Certain {
        take_work(&mut self.work)?;
        self.classes.types().equals(a, b)
    }
}

/// The position of `class` among the supertypes `types`.
pub(super) fn position_in(
    classes: &ClassTable<'_>,
    types: &[Supertype],
    class: ClassType,
) -> Option<usize> {
    let name = class.internal_name(classes);
    types.iter().position(|it| it.record.name == name)
}

/// The positions among the supertypes of `a` and of `b` of each type that both have and that can be
/// raw or have type arguments.
fn shared_positions<'c>(
    classes: &'c ClassTable<'_>,
    a: ClassType,
    b: ClassType,
) -> Result<impl Iterator<Item = Result<(usize, usize), LibraryError>> + 'c, LibraryError> {
    let (types, others) = (classes.supertypes(a)?, classes.supertypes(b)?);
    Ok(types.iter().enumerate().filter_map(move |(at, ty)| {
        let name = &ty.record.name;
        let other_at = others.iter().position(|it| it.record.name == *name)?;
        let class = classes.class_type(name);
        match class.and_then(|it| classes.has_raw_type(it)) {
            Ok(has_raw_type) => has_raw_type.then_some(Ok((at, other_at))),
            Err(error) => Some(Err(error)),
        }
    }))
}

/// The types of the type parameters in scope in the supertype that a class sees as `seen`. `own` are
/// those of the class. One that is missing there gives an unknown type.
fn types_seen(
    table: &TypeTable,
    own: &Substitution,
    seen: &SeenSupertype,
    left: &mut usize,
) -> Result<Substitution, Unknown> {
    let seen = seen.substitution.as_ref().map_err(|it| *it)?;
    seen.try_map(|ty| table.replace_within(own, ty, left))
}

/// The parts of `ty` if it is an intersection type, or the bounds of the type variable that it is or
/// has as element.
fn written_bounds_of(
    classes: &ClassTable<'_>,
    ty: SourceType,
    left: &mut usize,
) -> Vec<Result<SourceType, Unknown>> {
    if let Some((capture, position)) = classes.types().captured_variable(ty) {
        return upper_bounds(classes, &capture, position, left);
    }
    let parts = UpperType::of(ty).and_then(|it| parts(classes, it));
    parts.into_iter().flatten().map(|it| Ok(it.ty())).collect()
}

/// Whether a type argument is a wildcard.
fn has_wildcards(levels: &[LevelArguments]) -> bool {
    arguments_of(levels).any(|it| !matches!(it, TypeArgument::Exact(_)))
}

/// Whether a type argument of `ty` is a wildcard, or this is not known.
fn can_have_own_wildcard(classes: &ClassTable<'_>, ty: SourceType) -> bool {
    let levels = classes.types().levels_of(ty.arguments());
    levels.map_or(true, |it| has_wildcards(&it))
}

/// Whether a type argument has a lower bound.
fn has_lower_bound(levels: &[LevelArguments]) -> bool {
    arguments_of(levels).any(|it| matches!(it, TypeArgument::Super(_)))
}

/// The wildcard for which a captured type variable stands.
fn wildcard(
    classes: &ClassTable<'_>,
    capture: &Capture,
    position: usize,
) -> Result<TypeArgument, Unknown> {
    let class = known_class(classes, capture.class)?;
    let levels = classes.types().arguments(capture.arguments);
    let arguments = arguments_in_scope(class, &levels)?;
    arguments.get(position).copied().ok_or(Unknown::Mismatch)
}

/// The upper bounds of a captured type variable (JLS 25 §5.1.10), first that of the wildcard. The
/// last one is the reason if the declared ones are not known. They take work from `left`.
fn upper_bounds(
    classes: &ClassTable<'_>,
    capture: &Capture,
    position: usize,
    left: &mut usize,
) -> Vec<Result<SourceType, Unknown>> {
    let mut bounds = Vec::new();
    if let Ok(TypeArgument::Extends(bound)) = wildcard(classes, capture, position) {
        bounds.push(Ok(bound));
    }
    let arguments = TypeArguments::Known(capture.arguments);
    let declared = known_class(classes, capture.class).and_then(|class| {
        bounds_of_parameter(
            classes.types(),
            class,
            arguments,
            position,
            capture.id,
            left,
        )
    });
    match declared {
        Ok(declared) => bounds.extend(declared.into_iter().map(Ok)),
        Err(reason) => bounds.push(Err(reason)),
    }
    bounds
}

pub(super) fn known_class<'c>(
    classes: &'c ClassTable<'_>,
    class: ClassType,
) -> Result<&'c Supertype, Unknown> {
    let types = classes.read(class);
    let types = types.and_then(|()| classes.supertypes(class));
    types.map_or(Err(Unknown::ClassFile), |it| Ok(&it[0]))
}

/// `Object`, or an array of it with `dims` dimensions.
fn array_of_objects(dims: u8) -> UpperType {
    let array = UpperType::object().array(dims);
    array.expect("a type has as many dimensions")
}

/// The type without its type arguments.
fn erased(
    classes: &ClassTable<'_>,
    ty: SourceType,
) -> Result<Result<UpperType, Unknown>, LibraryError> {
    let Some(erasure) = classes.types().erasure(ty, &[]) else {
        return Ok(Err(Unknown::TypeArguments));
    };
    read_erased(classes, erasure)
}

/// Whether it is known that the erased type `ty` is a subtype of `other`. It is not if a class file
/// is missing or damaged.
pub(super) fn is_known_subtype(
    classes: &ClassTable<'_>,
    ty: SourceType,
    other: SourceType,
) -> bool {
    let is_subtype = || {
        let Ok(other) = read_erased(classes, other)? else {
            return Ok(false);
        };
        // This needs no class file of `ty`.
        if other == UpperType::object() {
            return Ok(true);
        }
        match read_erased(classes, ty)? {
            Ok(ty) => is_reference_subtype(classes, ty, other),
            Err(_) => Ok(false),
        }
    };
    ty == other || is_subtype().is_ok_and(|it: bool| it)
}

/// The erased type `ty` after its class is read.
fn read_erased(
    classes: &ClassTable<'_>,
    ty: SourceType,
) -> Result<Result<UpperType, Unknown>, LibraryError> {
    let Some(ty) = UpperType::of(ty) else {
        return Ok(Err(Unknown::TypeArguments));
    };
    if let Some(class) = class_of(ty) {
        classes.read(class)?;
    }
    Ok(Ok(ty))
}

#[cfg(test)]
mod tests {
    use super::Question;
    use super::{Relation, Unknown};
    use crate::library::Library;
    use crate::sema::library_member::{MemberView, parameter_types};
    use crate::source_type::Unknown::{ClassFile, Limit, Mismatch, TypeArguments as Arguments};
    use crate::source_type::{ClassUse, Hidden, Intersection, SourceType, TypeArguments};
    use crate::test_library::class_files::{class_path, erased};
    use crate::types::ClassTable;

    const SUBTYPE: Relation = Relation::SUBTYPE;
    const UNCHECKED: Relation = Relation::UNCHECKED;
    const NO: Relation = Relation::NO;

    fn unknown(reason: Unknown) -> Relation {
        Relation::unknown(reason)
    }

    fn converting(reason: Unknown) -> Relation {
        Relation::converting(reason)
    }

    fn open(reason: Unknown) -> Relation {
        Relation::with_open_conversion(reason)
    }

    fn relation(classes: &ClassTable<'_>, from: SourceType, to: SourceType) -> Relation {
        super::relation(classes, classes.upper(from), classes.upper(to)).unwrap()
    }

    const CLASSES: &str = "
        interface Coll = <E:{O}>{O}
        interface List : - Coll = <E:{O}>{O}LColl<TE;>;
        class Names : - List = {O}LList<{S}>;
        class RawNames : - List
        class Mid : - List = <T:{O}>{O}LList;
        class Below : Mid = LMid<{I}>;
        class BelowRaw : Mid
        class Low : Below = <T:{O}>LBelow;
        class BelowRaws : RawNames
        class Direct : Mid Coll = LMid<{I}>;LColl;
        class Misfit : Mid Coll = LMid<{I}{I}>;LColl;
        class Gone$In : - List
        class Gone$Of : Mid = LMid<{I}>;
        class Fixed : - Coll = <T:{O}>{O}LColl<{S}>;
        class Rows : - Coll = <E:{O}>{O}LColl<LList<TE;>;>;
        class Grid : - Coll = <E:{O}>{O}LColl<[TE;>;
        class Outer = <T:{O}>{O}
        class Outer$In
        class Outer$Sub : Mid = LMid<{I}>;
        class OfIn : Outer$In = LOuter<{S}>.In;
        class RawIn : Outer$In
        class Outer$Gen = <U:{O}>{O}
        class OfGen : Outer$Gen = LOuter<{S}>.Gen<{I}>;
        class Lost : gone/Base
        interface N = <A:{O}B:{O}>{O}
        class Swap : - N = <A:{O}B:{O}>{O}LN<TB;TA;>;
        class TwoWays : - Coll List = {O}LColl<{I}>;LList<{S}>;
        class Deep : - N = <X:{O}>{O}LN<LN<-LDeep<LDeep<TX;>;>;-LDeep<LDeep<TX;>;>;>;LN<-LDeep<LDeep<TX;>;>;-LDeep<LDeep<TX;>;>;>;>;
        class Chain : - Coll = <X:{O}>{O}LColl<LColl<-LChain<LChain<TX;>;>;>;>;
        class Num = <T:Ljava/lang/Number;>{O}
        class Two = <T:Ljava/lang/Number;:{C}>{O}
        class Recs : - Coll = <T::Ljava/lang/Comparable<TT;>;>{O}LColl<TT;>;
        class Par = <A:Ljava/lang/Number;B:TA;>{O}
        class Lists = <T::LList<{S}>;>{O}
        class Flip : - N = <A:Ljava/lang/Number;B::{C}>{O}LN<TB;TA;>;
        class Wide : Num = <T:{O}>LNum<TT;>;
        class Out = <A:Ljava/lang/Number;B::{C}>{O}
        class Out$In = <U::LList<*>;>{O}
        class Broken : gone/Base = <T:{O}>Lgone/Base;
        class Far = <T:LGone;>{O}
        class FarColl : - Coll = <T:LGone;>{O}LColl<TT;>;
        class Hide = <T:{O}U::LList<TT;>;>{O}
        class Hide$In = <T:{O}>{O}
        class Sink = <T:{O}U::LList<-LColl<+TT;>;>;>{O}
        class Loop = <T::Ljava/lang/Comparable<-LLoop<+Ljava/lang/Comparable<-LLoop<*>;>;>;>;>{O}
        class Use";

    /// The library with a class `Use` that has one method for each of `pairs` of signatures, and
    /// the types of the parameters of each.
    fn with_types(
        pairs: &[(&str, &str)],
        check: impl Fn(&ClassTable<'_>, &[(SourceType, SourceType)]),
    ) {
        let mut text = CLASSES.to_owned();
        for (position, (from, to)) in pairs.iter().enumerate() {
            let erased = format!("{}{}", erased(from), erased(to));
            text += &format!("\n m{position}({erased})V = ({from}{to})V");
        }
        let (_root, library): (_, Library) = class_path(&text);
        let classes = ClassTable::new(&library);
        let class = classes.class_type("Use").unwrap();
        let methods = classes.record(class).unwrap().methods();
        let methods = methods.iter().filter(|it| it.name != "<init>");
        let types = methods.map(|method| {
            let types = parameter_types(&classes, method, MemberView::DECLARED).unwrap();
            let types = types.expect("the types are known");
            let [from, to] = types[..] else {
                panic!("{}: two parameters", method.name);
            };
            (from.ty, to.ty)
        });
        check(&classes, &types.collect::<Vec<_>>());
    }

    #[test]
    fn type_arguments_decide_how_a_type_converts() {
        let rows = [
            // Each cell of containment.
            ("LList<{S}>;", "LList<*>;", SUBTYPE),
            ("LList<+{S}>;", "LList<*>;", SUBTYPE),
            ("LList<-{S}>;", "LList<*>;", SUBTYPE),
            ("LList<{S}>;", "LList<{S}>;", SUBTYPE),
            ("LList<{S}>;", "LList<{I}>;", NO),
            ("LList<{S}>;", "LList<{C}>;", NO),
            ("LList<+{S}>;", "LList<{S}>;", NO),
            ("LList<*>;", "LList<{S}>;", NO),
            ("LList<-{S}>;", "LList<{S}>;", NO),
            ("LList<-{S}>;", "LList<{C}>;", NO),
            ("LList<{S}>;", "LList<+{C}>;", SUBTYPE),
            ("LList<{I}>;", "LList<+{C}>;", NO),
            ("LList<+{S}>;", "LList<+{C}>;", SUBTYPE),
            ("LList<+{I}>;", "LList<+{C}>;", NO),
            ("LList<*>;", "LList<+{C}>;", NO),
            ("LList<-{S}>;", "LList<+{C}>;", NO),
            ("LList<{C}>;", "LList<-{S}>;", SUBTYPE),
            ("LList<{I}>;", "LList<-{S}>;", NO),
            ("LList<+{C}>;", "LList<-{S}>;", NO),
            ("LList<*>;", "LList<-{S}>;", NO),
            ("LList<-{S}>;", "LList<-{S}>;", SUBTYPE),
            ("LList<-{C}>;", "LList<-{S}>;", SUBTYPE),
            ("LList<-{S}>;", "LList<-{C}>;", NO),
            // A wildcard also has the bounds of the type parameter.
            ("LNum<*>;", "LNum<+Ljava/lang/Number;>;", SUBTYPE),
            ("LNum<-{I}>;", "LNum<+Ljava/lang/Number;>;", SUBTYPE),
            ("LNum<+{C}>;", "LNum<+Ljava/lang/Number;>;", SUBTYPE),
            ("LNum<*>;", "LNum<+Ljava/io/Serializable;>;", SUBTYPE),
            ("LNum<*>;", "LNum<+{I}>;", NO),
            ("LTwo<*>;", "LTwo<+Ljava/lang/Number;>;", SUBTYPE),
            ("LTwo<*>;", "LTwo<+{C}>;", SUBTYPE),
            ("LTwo<*>;", "LTwo<+{S}>;", NO),
            ("LLists<*>;", "LLists<+LColl<+{C}>;>;", SUBTYPE),
            ("LLists<+LList<*>;>;", "LLists<+LList<{S}>;>;", SUBTYPE),
            ("LLists<*>;", "LLists<+LList<{I}>;>;", NO),
            // The type parameters in a bound have the types of the capture.
            ("LRecs<*>;", "LRecs<+Ljava/lang/Comparable<*>;>;", SUBTYPE),
            ("LRecs<*>;", "LRecs<+Ljava/lang/Comparable<{I}>;>;", NO),
            ("LRecs<*>;", "LRecs<+{I}>;", NO),
            ("LPar<**>;", "LPar<*+Ljava/lang/Number;>;", SUBTYPE),
            ("LPar<**>;", "LPar<*+{I}>;", NO),
            // A path through the lower bound, which this question does not ask for, leads to the first one.
            ("LPar<*-{I}>;", "LPar<-{I}*>;", NO),
            ("LPar<*-{I}>;", "LPar<{S}*>;", NO),
            ("LPar<{I}-{I}>;", "LPar<{S}*>;", NO),
            ("LPar<*-{I}>;", "LPar<*-{I}>;", SUBTYPE),
            ("LPar<*-{I}>;", "LPar<+Ljava/lang/Number;*>;", SUBTYPE),
            ("LBroken<-{S}>;", "LBroken<-{I}>;", unknown(ClassFile)),
            ("LSink<{O}*>;", "LSink<{O}+LList<-LColl<*>;>;>;", SUBTYPE),
            // The bounds are those of the class that names the wildcard.
            ("LFlip<**>;", "LN<+{C}+Ljava/lang/Number;>;", SUBTYPE),
            ("LFlip<**>;", "LN<+Ljava/lang/Number;*>;", NO),
            ("LWide<*>;", "LNum<+Ljava/lang/Number;>;", NO),
            (
                "LOut<**>.In<*>;",
                "LOut<+Ljava/lang/Number;+{C}>.In<+LList<*>;>;",
                SUBTYPE,
            ),
            ("LOut<**>.In<*>;", "LOut<+{C}*>.In<*>;", NO),
            // The bound names the type parameter that the inner class hides.
            (
                "LHide<{S}*>.In<{I}>;",
                "LHide<{S}+LList<{S}>;>.In<{I}>;",
                SUBTYPE,
            ),
            (
                "LHide<{S}*>.In<{I}>;",
                "LHide<{S}+LList<{I}>;>.In<{I}>;",
                NO,
            ),
            // Each nested type and each element of an array is captured.
            (
                "LList<LNum<*>;>;",
                "LList<+LNum<+Ljava/lang/Number;>;>;",
                SUBTYPE,
            ),
            (
                "LList<LNum<+Ljava/lang/Number;>;>;",
                "LList<-LNum<*>;>;",
                SUBTYPE,
            ),
            ("[LNum<*>;", "[LNum<+Ljava/lang/Number;>;", SUBTYPE),
            // The bound repeats the question.
            (
                "LLoop<*>;",
                "LLoop<+Ljava/lang/Comparable<-LLoop<*>;>;>;",
                unknown(Limit),
            ),
            // Equal types inside an argument.
            ("LList<LList<{S}>;>;", "LList<LList<{S}>;>;", SUBTYPE),
            ("LList<LList<{S}>;>;", "LList<LList<*>;>;", NO),
            ("LList<LList<*>;>;", "LList<LList<{S}>;>;", NO),
            ("LList<LList<{S}>;>;", "LList<LColl<{S}>;>;", NO),
            ("LList<LList<+{S}>;>;", "LList<LList<+{S}>;>;", SUBTYPE),
            ("LList<LList<+{S}>;>;", "LList<LList<+{C}>;>;", NO),
            ("LList<LList<*>;>;", "LList<LList<+{C}>;>;", NO),
            ("LList<LList<+{C}>;>;", "LList<LList<*>;>;", NO),
            ("LList<LList<*>;>;", "LList<LList<-{S}>;>;", NO),
            ("LList<LList<-{S}>;>;", "LList<LList<-{C}>;>;", NO),
            ("LList<LList<-{S}>;>;", "LList<LList<{S}>;>;", NO),
            ("LList<LList<{S}>;>;", "LList<LList<-{S}>;>;", NO),
            ("LList<LList<{I}>;>;", "LList<LList<-{S}>;>;", NO),
            ("LList<LList;>;", "LList<LList<{S}>;>;", NO),
            ("LList<LList<{S}>;>;", "LList<LList;>;", NO),
            // Subtypes inside an argument. An unchecked conversion does not count.
            ("LList<LNames;>;", "LList<+LColl<{S}>;>;", SUBTYPE),
            ("LList<LNames;>;", "LList<+LColl<{I}>;>;", NO),
            ("LList<LList;>;", "LList<+LList<{S}>;>;", NO),
            ("LList<LList<{S}>;>;", "LList<+LList;>;", SUBTYPE),
            ("LList<LColl<{S}>;>;", "LList<-LNames;>;", SUBTYPE),
            ("LList<[I>;", "LList<+[I>;", SUBTYPE),
            ("LList<[{S}>;", "LList<+[{C}>;", SUBTYPE),
            ("LList<[{S}>;", "LList<+[I>;", NO),
            // Supertypes name, pass on, and wrap type arguments.
            ("LNames;", "LColl<{S}>;", SUBTYPE),
            ("LNames;", "LColl<{I}>;", NO),
            ("LList<{S}>;", "LColl<{S}>;", SUBTYPE),
            ("LList<+{S}>;", "LColl<+{C}>;", SUBTYPE),
            ("LList<-{C}>;", "LColl<-{S}>;", SUBTYPE),
            ("LList<*>;", "LColl<{S}>;", NO),
            ("LFixed<{I}>;", "LColl<{S}>;", SUBTYPE),
            ("LRows<{S}>;", "LColl<LList<{S}>;>;", SUBTYPE),
            ("LRows<{S}>;", "LColl<LList<{I}>;>;", NO),
            ("LRows<+{S}>;", "LColl<LList<{S}>;>;", NO),
            ("LRows<+{S}>;", "LColl<LColl<{S}>;>;", NO),
            ("LRows<+{S}>;", "LColl<+LColl<*>;>;", SUBTYPE),
            ("LGrid<{S}>;", "LColl<[{S}>;", SUBTYPE),
            ("LGrid<+{S}>;", "LColl<+[{C}>;", SUBTYPE),
            ("LGrid<+{S}>;", "LColl<+[{O}>;", SUBTYPE),
            ("LGrid<+{S}>;", "LColl<+Ljava/io/Serializable;>;", SUBTYPE),
            ("LSwap<{S}{I}>;", "LN<{I}{S}>;", SUBTYPE),
            ("LSwap<{S}{I}>;", "LN<{S}{I}>;", NO),
            // Every type argument counts.
            ("LN<{I}{S}>;", "LN<*{S}>;", SUBTYPE),
            ("LN<{S}{S}>;", "LN<{S}{I}>;", NO),
            ("LN<+{I}{S}>;", "LN<+{C}{I}>;", NO),
            // Two ways give one supertype different type arguments.
            ("LTwoWays;", "LColl<{S}>;", unknown(Mismatch)),
            ("LTwoWays;", "LColl<*>;", SUBTYPE),
            // Raw types.
            ("LList;", "LList<{S}>;", UNCHECKED),
            ("LList;", "LList<*>;", UNCHECKED),
            ("LList;", "LColl<{S}>;", UNCHECKED),
            ("LRawNames;", "LColl<{S}>;", UNCHECKED),
            // No parameterized type can be before the raw one.
            ("LMid;", "LColl<{S}>;", UNCHECKED),
            ("LMid<{I}>;", "LColl<{S}>;", NO),
            ("LMid<*>;", "LColl<*>;", NO),
            ("LBelow;", "LColl<{S}>;", NO),
            ("LBelowRaw;", "LColl<{S}>;", UNCHECKED),
            ("LLow;", "LColl<{S}>;", NO),
            ("LBelowRaws;", "LColl<{S}>;", UNCHECKED),
            ("LOuter<{S}>.Sub;", "LColl<{S}>;", NO),
            ("LOuter$Sub;", "LColl<{S}>;", UNCHECKED),
            // One of two ways to the raw `Coll` is enough, but only one leads to `List`.
            ("LDirect;", "LColl<{S}>;", UNCHECKED),
            ("LDirect;", "LList<{S}>;", NO),
            ("LMisfit;", "LColl<{S}>;", UNCHECKED),
            ("LMisfit;", "LList<{S}>;", open(Mismatch)),
            // `Gone` perhaps has type parameters.
            ("LGone$In;", "LColl<{S}>;", UNCHECKED),
            ("LGone$Of;", "LColl<{S}>;", open(ClassFile)),
            // No array is a parameterized type.
            ("[LMid<{I}>;", "[LColl<{S}>;", UNCHECKED),
            // The supertypes of a raw type are erased.
            ("LFixed;", "LColl<{S}>;", UNCHECKED),
            ("LList<{S}>;", "LList;", SUBTYPE),
            ("LColl;", "LList<{S}>;", NO),
            // Arrays.
            ("[LNames;", "[LColl<{S}>;", SUBTYPE),
            ("[LList<{I}>;", "[LList<{S}>;", NO),
            ("[LList;", "[LList<{S}>;", UNCHECKED),
            ("[[LList<{S}>;", "[LList<{S}>;", NO),
            // Inner classes.
            ("LOuter<{S}>.In;", "LOuter<{S}>.In;", SUBTYPE),
            ("LOuter<{I}>.In;", "LOuter<{S}>.In;", NO),
            ("LOuter$In;", "LOuter<{S}>.In;", UNCHECKED),
            ("LOfIn;", "LOuter<{S}>.In;", SUBTYPE),
            ("LOfIn;", "LOuter<{I}>.In;", NO),
            ("LRawIn;", "LOuter<{S}>.In;", UNCHECKED),
            ("LOuter<{S}>.Gen<{I}>;", "LOuter<{S}>.Gen<{I}>;", SUBTYPE),
            ("LOuter<{S}>.Gen<{I}>;", "LOuter<{S}>.Gen<{S}>;", NO),
            ("LOfGen;", "LOuter<{S}>.Gen<{I}>;", SUBTYPE),
            ("LOfGen;", "LOuter<{I}>.Gen<{S}>;", NO),
            // A class file is needed only if the types are not equal.
            ("LList<LGone;>;", "LList<LGone;>;", SUBTYPE),
            ("LList<LGone;>;", "LList<+LGone;>;", SUBTYPE),
            ("LList<LGone;>;", "LList<{S}>;", NO),
            ("LList<LGone;>;", "LList<+{C}>;", unknown(ClassFile)),
            (
                "LList<LGone<{S}>;>;",
                "LList<LGone<{S}{S}>;>;",
                unknown(Mismatch),
            ),
            ("LList<LLost;>;", "LList<+{C}>;", unknown(ClassFile)),
            // The bounds are needed only if that of the wildcard is no subtype.
            ("LBroken<{S}>;", "LBroken<{S}>;", SUBTYPE),
            ("LBroken<+{S}>;", "LBroken<+{C}>;", SUBTYPE),
            ("LBroken<*>;", "LBroken<+{C}>;", unknown(ClassFile)),
            // No type is below a type variable without a lower bound, and none is equal to it.
            ("LBroken<*>;", "LBroken<-{I}>;", NO),
            ("LBroken<*>;", "LBroken<{S}>;", NO),
            ("LFar<+{S}>;", "LFar<+{C}>;", SUBTYPE),
            ("LFar<*>;", "LFar<+{C}>;", unknown(ClassFile)),
            // The class has two larger types as supertypes in each step.
            (
                "LDeep<{S}>;",
                "LN<-LDeep<LDeep<{S}>;>;-LDeep<LDeep<{S}>;>;>;",
                unknown(Limit),
            ),
            // The class has one such supertype. What is beside it still decides.
            (
                "LChain<{S}>;",
                "LColl<-LChain<LChain<{S}>;>;>;",
                unknown(Limit),
            ),
            (
                "LN<LChain<{S}>;{I}>;",
                "LN<+LColl<-LChain<LChain<{S}>;>;>;{S}>;",
                NO,
            ),
        ];
        let pairs = rows.map(|(from, to, _)| (from, to));
        with_types(&pairs, |classes, types| {
            let mut wrong = Vec::new();
            for (row, &(from, to)) in rows.iter().zip(types) {
                let found = relation(classes, from, to);
                if found != row.2 {
                    wrong.push((row, found));
                }
            }
            assert!(wrong.is_empty(), "{wrong:#?}");
        });
    }

    #[test]
    fn wildcards_can_be_nested_to_a_limit() {
        for (levels, expected) in [(50, SUBTYPE), (51, unknown(Limit))] {
            let nested = |end: &str| {
                let (open, close) = ("LList<+".repeat(levels), ">;".repeat(levels));
                format!("{open}{end}{close}")
            };
            let (from, to) = (nested("{S}"), nested("{C}"));
            with_types(&[(&from, &to)], |classes, types| {
                let (from, to) = types[0];
                assert_eq!(relation(classes, from, to), expected, "{levels}");
            });
        }
    }

    #[test]
    fn the_type_arguments_of_a_bound_are_not_known() {
        with_types(&[("LList<{S}>;", "LList;")], |classes, types| {
            let class = ClassUse {
                class: classes.class_type("Lists").unwrap(),
                arguments: TypeArguments::Given(Hidden::Nothing),
            };
            let (_, seen) = classes.seen(class, 0).unwrap();
            let parameter = seen.substitution.as_ref().unwrap().at(0);
            let (of_strings, raw) = types[0];
            for (to, expected) in [(of_strings, Err(Arguments)), (raw, Ok(true))] {
                let found = Question::new(classes).is_subtype(parameter, to);
                assert_eq!(found, expected, "{to:?}");
            }
        });
    }

    #[test]
    fn types_without_known_arguments_convert_as_far_as_it_is_certain() {
        const GIVEN: TypeArguments = TypeArguments::Given(Hidden::Nothing);
        const PERHAPS: TypeArguments = TypeArguments::Perhaps(Hidden::Nothing);
        const RAW: TypeArguments = TypeArguments::None;
        let pairs = [
            ("LList<{S}>;", "LList<{S}>;"),
            ("LList<{S}>;", "LList<*>;"),
            ("LFixed<{S}>;", "LColl<{S}>;"),
            ("LFixed<{S}>;", "LColl<{I}>;"),
            ("LList<{S}>;", "LColl<{S}>;"),
            ("LMid<{I}>;", "LColl<{S}>;"),
            ("[LMid<{I}>;", "[LColl<{S}>;"),
        ];
        with_types(&pairs, |classes, types| {
            for (at, own, other, expected) in [
                (0, GIVEN, None, unknown(Arguments)),
                (0, GIVEN, Some(PERHAPS), SUBTYPE),
                (0, GIVEN, Some(RAW), SUBTYPE),
                (0, RAW, Some(PERHAPS), converting(Arguments)),
                (0, RAW, Some(GIVEN), UNCHECKED),
                (0, PERHAPS, None, unknown(Arguments)),
                (0, PERHAPS, Some(GIVEN), unknown(Arguments)),
                (0, PERHAPS, Some(PERHAPS), converting(Arguments)),
                (0, PERHAPS, Some(RAW), SUBTYPE),
                (1, GIVEN, None, SUBTYPE),
                (1, PERHAPS, None, converting(Arguments)),
                // The raw type sees a raw supertype, and each other one `Coll<String>`.
                (2, GIVEN, None, SUBTYPE),
                (2, PERHAPS, None, converting(Arguments)),
                (3, GIVEN, None, NO),
                (3, PERHAPS, None, unknown(Arguments)),
                // The class passes on an argument that is not known.
                (4, GIVEN, None, unknown(Arguments)),
                // The raw type is a supertype, but the other one is before it.
                (5, GIVEN, None, NO),
                (5, GIVEN, Some(PERHAPS), unknown(Arguments)),
                (5, RAW, Some(PERHAPS), converting(Arguments)),
                (5, PERHAPS, None, open(Arguments)),
                (5, PERHAPS, Some(PERHAPS), unknown(Arguments)),
                (6, GIVEN, Some(PERHAPS), converting(Arguments)),
            ] {
                let (from, to) = types[at];
                let to = other.map_or(to, |it| to.with_arguments(it));
                let found = relation(classes, from.with_arguments(own), to);
                assert_eq!(found, expected, "{at}: {own:?} {other:?}");
            }
            assert_eq!(relation(classes, SourceType::Null, types[0].1), SUBTYPE);
        });
    }

    #[test]
    fn one_part_of_an_intersection_is_enough() {
        let raw = "LRawNames;";
        let integers = "LColl<+Ljava/lang/Comparable<{I}>;>;";
        let rows: &[(&str, &str, &str, Relation)] = &[
            (raw, "LNames;", "LColl<{S}>;", SUBTYPE),
            (raw, "LNames;", "LColl<{I}>;", UNCHECKED),
            (raw, "LFarColl<*>;", integers, converting(ClassFile)),
            ("LNames;", "LFarColl<*>;", integers, unknown(ClassFile)),
            ("LNames;", "LList<{I}>;", "LColl<{C}>;", NO),
        ];
        let pairs: Vec<_> = rows
            .iter()
            .flat_map(|(a, b, to, _)| [(*a, *to), (*b, *to)])
            .collect();
        with_types(&pairs, |classes, types| {
            for (row, types) in rows.iter().zip(types.chunks(2)) {
                let part = |ty| -> ClassUse { classes.upper(ty).as_class().unwrap() };
                for (a, b) in [(0, 1), (1, 0)] {
                    let intersection = Intersection {
                        class: part(types[a].0),
                        interfaces: vec![part(types[b].0)],
                    };
                    let id = classes.add_intersection(intersection).unwrap();
                    let from = SourceType::Intersection(id);
                    let found = relation(classes, from, types[0].1);
                    assert_eq!(found, row.3, "{row:?}");
                }
            }
        });
    }

    #[test]
    fn a_type_converts_to_each_part_of_an_intersection() {
        let raw = "LRawNames;";
        let integers = "LColl<+Ljava/lang/Comparable<{I}>;>;";
        let rows: &[(&str, &str, &str, Relation)] = &[
            ("LNames;", "LColl<{S}>;", "LColl<*>;", SUBTYPE),
            (raw, "LColl<{S}>;", "LColl<{I}>;", UNCHECKED),
            ("LNames;", "LColl<{S}>;", "LColl<{I}>;", NO),
            ("LFarColl<*>;", "LColl<*>;", integers, unknown(ClassFile)),
        ];
        let pairs: Vec<_> = rows
            .iter()
            .flat_map(|(from, a, b, _)| [(*from, *a), (*from, *b)])
            .collect();
        with_types(&pairs, |classes, types| {
            for (row, types) in rows.iter().zip(types.chunks(2)) {
                let part = |ty| -> ClassUse { classes.upper(ty).as_class().unwrap() };
                for (a, b) in [(0, 1), (1, 0)] {
                    let intersection = Intersection {
                        class: part(types[a].1),
                        interfaces: vec![part(types[b].1)],
                    };
                    let id = classes.add_intersection(intersection).unwrap();
                    let to = SourceType::Intersection(id);
                    let found = relation(classes, types[0].0, to);
                    assert_eq!(found, row.3, "{row:?}");
                    // Each part of the target has its own part of the source.
                    assert_eq!(relation(classes, to, to), SUBTYPE, "{row:?}");
                }
            }
        });
    }

    #[test]
    fn the_answers_for_two_parts_give_one() {
        let is_no_subtype = Relation {
            is_subtype: Ok(false),
            converts: Err(Limit),
        };
        for (a, b, or, and) in [
            (SUBTYPE, SUBTYPE, SUBTYPE, SUBTYPE),
            (SUBTYPE, UNCHECKED, SUBTYPE, UNCHECKED),
            (SUBTYPE, converting(Limit), SUBTYPE, converting(Limit)),
            (SUBTYPE, unknown(Limit), SUBTYPE, unknown(Limit)),
            (SUBTYPE, NO, SUBTYPE, NO),
            (converting(Limit), UNCHECKED, converting(Limit), UNCHECKED),
            (converting(Limit), NO, converting(Limit), NO),
            (UNCHECKED, unknown(Limit), converting(Limit), is_no_subtype),
            (UNCHECKED, NO, UNCHECKED, NO),
            (unknown(Limit), NO, unknown(Limit), NO),
            // Of two reasons, the first one counts that leaves the answer open.
            (
                converting(Limit),
                converting(Arguments),
                converting(Limit),
                converting(Limit),
            ),
            (
                unknown(Mismatch),
                unknown(ClassFile),
                unknown(Mismatch),
                unknown(Mismatch),
            ),
            (
                converting(Arguments),
                unknown(Limit),
                converting(Limit),
                unknown(Limit),
            ),
        ] {
            assert_eq!((a.or(b), a.and(b)), (or, and), "{a:?} {b:?}");
            assert_eq!((b.or(a), b.and(a)), (or, and), "{b:?} {a:?}");
        }
    }
}
