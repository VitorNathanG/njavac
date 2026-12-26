//! The comparisons of types for a call or an assignment to a type variable, where the lower bound of
//! a captured type variable counts.
//!
//! The type variable of `? super L` is above `L` and below the declared bounds of its type
//! parameter (JLS 25 §4.10.2, §5.1.10). So `L` is a subtype of these bounds, also if its class
//! tells otherwise. The comparison of two types does not follow this. For a call or an assignment to
//! a type variable, a "no" that can depend on it becomes a missing answer, so that no other method is
//! selected in its place. The results of two methods are compared in the same way.

use std::cell::OnceCell;

use super::{
    MAX_WORK, Question, Relation, class_use, erased, has_variable_bound, known_class, relation_in,
    upper_bounds, wildcard,
};
use crate::fxhash::FxHashSet;
use crate::library::{
    LibraryError, View, arguments_in_scope, bounds_with_types, types_of_parameters,
};
use crate::sema::primitive_widens_to;
use crate::sema::subtyping::{class_of, is_reference_subtype, parts, unboxed_type};
use crate::source_type::{
    ArgumentsId, Capture, CaptureId, Hidden, SourceElement, SourceType, TypeArgument,
    TypeArguments, Unknown, UpperType, any_holds, arguments_of,
};
use crate::types::ClassTable;

/// The types that a call or an assignment captures, with the comparisons for it.
pub(in crate::sema) struct CallTypes<'c, 'l> {
    classes: &'c ClassTable<'l>,
    captured: Vec<SourceType>,
    /// The captures of the receiver whose type variables the types of the methods name.
    of_receiver: Vec<Capture>,
    pairs: OnceCell<Pairs>,
}

impl<'c, 'l> CallTypes<'c, 'l> {
    /// For a call or an assignment. It captures the type of the `receiver`, the qualifier or the object
    /// of a field, and those of `others`, which are the arguments, or the value and the target. The types of the members
    /// name type variables of the captures `of_receiver`.
    pub(in crate::sema) fn new(
        classes: &'c ClassTable<'l>,
        receiver: Option<SourceType>,
        of_receiver: Vec<Capture>,
        others: impl Iterator<Item = SourceType>,
    ) -> Self {
        let is_captured = |ty: &SourceType| {
            of_receiver.iter().any(|it| {
                let arguments = TypeArguments::Known(it.arguments);
                *ty == SourceType::Class(it.class, arguments)
            })
        };
        let receiver = receiver.filter(|it| !is_captured(it));
        let types = receiver.into_iter().chain(others);
        Self {
            classes,
            captured: types.filter(|&it| can_have_wildcards(it)).collect(),
            of_receiver,
            pairs: OnceCell::new(),
        }
    }

    pub(in crate::sema) fn classes(&self) -> &'c ClassTable<'l> {
        self.classes
    }

    /// How the reference or `null` type `from` converts to the reference type `to`. Either can be a
    /// type variable.
    pub(in crate::sema) fn relation(
        &self,
        from: SourceType,
        to: SourceType,
    ) -> Result<Relation, LibraryError> {
        let Some(to_upper) = UpperType::of(to) else {
            return self.relation_to_variable(from, to);
        };
        // The last step of a path leads to one part of an intersection type.
        if let Some(parts) = parts(self.classes, to_upper) {
            let mut found = Relation::Subtype;
            for part in parts {
                found = found.and(self.relation(from, part.ty())?);
            }
            return Ok(found);
        }
        let pairs = || Some(self.pairs_for(from));
        let mut found = relation_in(self.classes, self.classes.upper(from), to_upper, &pairs)?;
        if found != Relation::Subtype && to_upper.arguments() != TypeArguments::None {
            found = found.or(self.relation_of_raw_bounds(from, to_upper)?);
        }
        Ok(if self.can_have_path(from) {
            self.with_paths(found, from, to_upper)
        } else {
            found
        })
    }

    /// The relation to `to` of the raw bounds of `from`, if it is a type variable or an array of one.
    /// A type variable is a direct subtype of each of its bounds (JLS 25 §4.10.2), also of a raw one
    /// above another bound that alone gives its values their type.
    fn relation_of_raw_bounds(
        &self,
        from: SourceType,
        to: UpperType,
    ) -> Result<Relation, LibraryError> {
        let Some((capture, position)) = self.classes.types().captured_variable(from) else {
            return Ok(Relation::No);
        };
        let bounds = Question::new(self.classes).written_bounds(&capture, position);
        let bounds = match bounds {
            Ok(bounds) => bounds,
            Err(reason) => return Ok(Relation::Undecided(reason)),
        };
        let mut found = Relation::No;
        for bound in bounds {
            if own_view(self.classes, bound) == View::NotRaw {
                continue;
            }
            let bound = match erased(self.classes, bound)? {
                Ok(_) => bound.array(from.dims()),
                Err(reason) => Err(reason),
            };
            found = found.or(match bound {
                Ok(bound) => relation_in(self.classes, self.classes.upper(bound), to, &|| None)?,
                Err(reason) => Relation::Undecided(reason),
            });
        }
        Ok(found)
    }

    /// `relation` to a type variable or an array of one. No unchecked conversion ends there (JLS 25
    /// §5.1.9).
    #[inline(never)]
    fn relation_to_variable(
        &self,
        from: SourceType,
        to: SourceType,
    ) -> Result<Relation, LibraryError> {
        if from == SourceType::Null {
            return Ok(Relation::Subtype);
        }
        let is_below_lower_bound = match self.classes.types().lower_type(to) {
            Ok(Some(lower)) => self.relation(from, lower)?.is_subtype(),
            Ok(None) => {
                let pairs = self.pairs_for(from);
                let start = End::Type(self.classes.upper(from));
                if pairs.has_path(self.classes, start, End::Variable)
                    && pairs.connects(self.classes, from, to)
                {
                    Err(Unknown::LowerBound)
                } else {
                    Ok(false)
                }
            }
            Err(reason) => Err(reason),
        };
        let has_bound = has_variable_bound(self.classes, from, to);
        Ok(Relation::of_subtype(any_holds([
            has_bound,
            is_below_lower_bound,
        ])))
    }

    /// The answer `found` for `from` and `to`, or a weaker one if a path between them can change it.
    /// Asked only if there can be a path.
    pub(in crate::sema) fn with_paths(
        &self,
        found: Relation,
        from: SourceType,
        to: UpperType,
    ) -> Relation {
        let changed = match found {
            Relation::No => Relation::Undecided(Unknown::LowerBound),
            Relation::Unchecked => Relation::Either(Unknown::LowerBound),
            Relation::Subtype | Relation::Either(_) | Relation::Undecided(_) => return found,
        };
        if from == SourceType::Null {
            return found;
        }
        let pairs = self.pairs_for(from);
        let (start, end) = (End::Type(self.classes.upper(from)), End::Type(to));
        if pairs.has_path(self.classes, start, end) && pairs.connects(self.classes, from, to.ty()) {
            changed
        } else {
            found
        }
    }

    /// Whether there can be a pair for a question with `from` on the left. Most calls have none.
    pub(in crate::sema) fn can_have_path(&self, from: SourceType) -> bool {
        !self.captured.is_empty() || !self.of_receiver.is_empty() || can_have_wildcards(from)
    }

    /// The pairs for a question with `from` on the left.
    fn pairs_for(&self, from: SourceType) -> Pairs {
        let of_all = || {
            let mut pairs = Pairs::new();
            let of_receiver = self.of_receiver.iter().map(|&it| Open::Capture(it));
            pairs.add_open(self.classes, of_receiver.collect());
            for &ty in &self.captured {
                pairs.add(self.classes, ty);
            }
            pairs
        };
        let mut pairs = self.pairs.get_or_init(of_all).clone();
        pairs.work = MAX_WORK;
        if !self.captured.contains(&from) {
            pairs.add(self.classes, from);
        }
        pairs
    }
}

/// Whether `ty`, or the type of its elements, is raw. Without type arguments, this is not known
/// without the class file.
fn own_view(classes: &ClassTable<'_>, ty: SourceType) -> View {
    let class = match ty.arguments() {
        TypeArguments::Given(_) | TypeArguments::Known(_) => None,
        TypeArguments::None | TypeArguments::Perhaps(_) => UpperType::of(ty).and_then(class_of),
    };
    let Some(class) = class else {
        return View::NotRaw;
    };
    let view = known_class(classes, class).map(|_| classes.own_view(class_use(class, ty)));
    match view {
        Ok(Ok(view)) => view,
        Ok(Err(_)) => View::Undecided(Unknown::ClassFile),
        Err(reason) => View::Undecided(reason),
    }
}

/// The lower bound and a declared bound of one type variable, where it is not certain that the
/// first is a subtype of the second, or the second can be raw.
#[derive(Clone, Copy)]
enum Pair {
    Known {
        lower: SourceType,
        upper: SourceType,
        /// Whether the lower bound is certainly a subtype of the declared one, which can then be raw.
        is_within: bool,
    },
    /// Stands for all pairs that the search does not find.
    Unknown,
}

impl Pair {
    /// The erasure of the lower bound. It is missing if it is a type variable or an array of one, or
    /// if it is not known: it can then be each type.
    fn lower(self, classes: &ClassTable<'_>) -> Option<UpperType> {
        match self {
            Pair::Known { lower, .. } => known_erasure(classes, lower),
            Pair::Unknown => None,
        }
    }

    /// `lower` for the declared bound.
    fn upper(self, classes: &ClassTable<'_>) -> Option<UpperType> {
        match self {
            Pair::Known { upper, .. } => known_erasure(classes, upper),
            Pair::Unknown => None,
        }
    }
}

/// A type at one end of a path.
#[derive(Clone, Copy)]
enum End {
    Type(UpperType),
    /// A type variable for whose bounds the question is asked, too. Apart from these, only a bound
    /// that names it leads from it or to it.
    Variable,
    Unknown,
}

/// What the search for pairs has not looked at yet.
enum Open {
    Type(SourceType),
    Capture(Capture),
}

/// The pairs that count for a comparison.
#[derive(Clone)]
pub(super) struct Pairs {
    found: Vec<Pair>,
    /// The types with `? super` whose pairs are among `found`.
    visited: Vec<Capture>,
    /// The number of the last type that the search has captured.
    captures: u32,
    /// That of the last type that a comparison has captured, here or in the question that has these
    /// pairs. The types can name its type variables.
    pub(super) comparisons: u32,
    /// The work that is left for the search.
    work: usize,
}

/// The number of pairs and of visited types at one time.
#[derive(Clone, Copy)]
pub(super) struct Mark {
    found: usize,
    visited: usize,
}

impl Pairs {
    /// The pairs for a comparison outside a call with `ty` on the left.
    pub(super) fn of_type(classes: &ClassTable<'_>, ty: SourceType) -> Self {
        let mut pairs = Self::new();
        pairs.add(classes, ty);
        pairs
    }

    /// The pairs of the captures of `types`.
    fn of_types(classes: &ClassTable<'_>, types: impl IntoIterator<Item = SourceType>) -> Self {
        let mut pairs = Self::new();
        for ty in types {
            pairs.add(classes, ty);
        }
        pairs
    }

    fn new() -> Self {
        Self {
            found: Vec::new(),
            visited: Vec::new(),
            captures: 0,
            comparisons: 0,
            work: MAX_WORK,
        }
    }

    pub(super) fn mark(&self) -> Mark {
        Mark {
            found: self.found.len(),
            visited: self.visited.len(),
        }
    }

    /// Forget what was added since `mark`.
    pub(super) fn reset(&mut self, mark: Mark) {
        self.found.truncate(mark.found);
        self.visited.truncate(mark.visited);
    }

    /// Whether type variables with lower bounds can lead from `from` to `to`: the first step goes
    /// to a lower bound, and the last one comes from a declared bound, perhaps of another type
    /// variable. Whether the steps between them connect is left open.
    fn has_path(&self, classes: &ClassTable<'_>, from: End, to: End) -> bool {
        let from_dims = match from {
            End::Type(from) => from.dims(),
            End::Variable | End::Unknown => 0,
        };
        let is_start = |pair: &Pair| match (pair.lower(classes), from) {
            (None, _) | (_, End::Unknown) => true,
            (_, End::Variable) => false,
            (Some(lower), End::Type(from)) => {
                (0..=from_dims).any(|it| fits(classes, Some(from), lower.array(it).ok()))
            }
        };
        if !self.found.iter().any(is_start) {
            return false;
        }
        // Else no step leads to more dimensions than those of `from`.
        let can_grow = !matches!(from, End::Type(_))
            || self
                .found
                .iter()
                .any(|it| it.upper(classes).is_none_or(UpperType::is_array));
        let is_end = |pair: &Pair| match (pair.upper(classes), to) {
            (None, _) | (_, End::Unknown) => true,
            (_, End::Variable) => false,
            (Some(upper), End::Type(to)) => {
                if let Some(to) = to.as_primitive() {
                    return unboxed_type(classes, upper)
                        .is_some_and(|it| primitive_widens_to(it, to));
                }
                // An array with more dimensions fits only if one more is enough.
                let most = if can_grow {
                    to.dims().saturating_add(1)
                } else {
                    from_dims
                };
                (0..=most).any(|it| fits(classes, upper.array(it).ok(), Some(to)))
            }
        };
        self.found.iter().any(is_end)
    }

    /// Whether a path from `from` to `to`, whose ends connect by their erasures, can also connect
    /// with the type arguments of each step. The steps are not compared for arrays and before an
    /// unboxing conversion.
    fn connects(self, classes: &ClassTable<'_>, from: SourceType, to: SourceType) -> bool {
        let mut rest = Vec::with_capacity(self.found.len());
        for &pair in &self.found {
            match pair {
                Pair::Known { lower, upper, .. } if !lower.is_array() && !upper.is_array() => {
                    rest.push((lower, upper));
                }
                Pair::Known { .. } | Pair::Unknown => return true,
            }
        }
        if from.is_array() || to.is_array() || !to.is_reference() {
            return true;
        }
        let mut question = Question {
            pairs: Some(self),
            ..Question::new(classes)
        };
        let mut open = vec![from];
        while let Some(ty) = open.pop() {
            // Only the last step can need an unchecked conversion (JLS 25 §5.3).
            if ty != from && question.step(ty, to).converts() != Ok(false) {
                return true;
            }
            rest.retain(|&(lower, upper)| {
                let is_next = question.step(ty, lower).is_subtype() != Ok(false);
                if is_next {
                    open.push(upper);
                }
                !is_next
            });
        }
        false
    }

    /// `has_path` for two types inside a comparison.
    pub(super) fn has_path_between(
        &self,
        question: &Question<'_, '_>,
        from: SourceType,
        to: SourceType,
    ) -> bool {
        let classes = question.classes;
        let end = |ty| known_erasure(classes, ty).map_or(End::Unknown, End::Type);
        let from = if question.variable(from).is_some() {
            End::Variable
        } else {
            end(from)
        };
        let to = match question.variable(to) {
            Some((capture, position)) => match wildcard(classes, &capture, position) {
                Ok(TypeArgument::Super(lower)) => {
                    let lower = lower.array(to.dims());
                    lower.map_or(End::Unknown, end)
                }
                Ok(_) => End::Variable,
                Err(_) => End::Unknown,
            },
            None => end(to),
        };
        self.has_path(classes, from, to)
    }

    /// Add the pairs of a type whose supertypes count: of its capture, of those that this mentions,
    /// of the bounds of a type variable, and of the bounds in the pairs. The bounds can have ever
    /// larger types. If that is too much work, a pair of unknown types stands for the others.
    pub(super) fn add(&mut self, classes: &ClassTable<'_>, ty: SourceType) {
        self.add_open(classes, vec![Open::Type(ty)]);
    }

    fn add_open(&mut self, classes: &ClassTable<'_>, mut open: Vec<Open>) {
        let table = classes.types();
        let mut seen = FxHashSet::default();
        let mut variables = FxHashSet::default();
        while let Some(next) = open.pop() {
            if let Open::Type(ty) = next
                && let Some(parts) = UpperType::of(ty).and_then(|it| parts(classes, it))
            {
                open.extend(parts.iter().map(|it| Open::Type(it.ty())));
                continue;
            }
            let capture = match next {
                Open::Capture(capture) => capture,
                Open::Type(ty) => match (UpperType::of(ty).and_then(class_of), ty.arguments()) {
                    (Some(_), TypeArguments::Given(hidden) | TypeArguments::Perhaps(hidden)) => {
                        if hidden == Hidden::LowerBound {
                            self.add_unknown();
                        }
                        continue;
                    }
                    (Some(class), TypeArguments::Known(arguments)) => {
                        self.captures += 1;
                        Capture {
                            id: CaptureId::Search(self.captures),
                            class,
                            arguments,
                        }
                    }
                    _ => {
                        let Some((capture, position)) = table.captured_variable(ty) else {
                            continue;
                        };
                        if variables.insert((capture, position)) {
                            for bound in upper_bounds(classes, &capture, position, &mut self.work) {
                                match bound {
                                    Ok(bound) => open.push(Open::Type(bound)),
                                    Err(_) => self.add_unknown(),
                                }
                            }
                        }
                        capture
                    }
                },
            };
            if !seen.insert(capture) {
                continue;
            }
            let levels = table.arguments(capture.arguments);
            let has_lower_bound =
                arguments_of(&levels).any(|it| matches!(it, TypeArgument::Super(_)));
            // Two captures that the search makes of one type have the same pairs.
            let is_search = |it: &Capture| matches!(it.id, CaptureId::Search(_));
            let is_same = |it: &Capture| {
                *it == capture
                    || is_search(&capture)
                        && is_search(it)
                        && it.class == capture.class
                        && it.arguments == capture.arguments
            };
            if has_lower_bound && self.visited.iter().any(is_same) {
                continue;
            }
            let Some(work) = self.work.checked_sub(1) else {
                self.add_unknown();
                return;
            };
            self.work = work;
            open.extend(self.mentioned_in(classes, capture.arguments));
            if has_lower_bound {
                self.add_capture(classes, &capture, &mut open);
                self.visited.push(capture);
            }
        }
    }

    /// The captures that `arguments` mention. If they hide one with a lower bound, a pair of
    /// unknown types is added for it.
    fn mentioned_in(&mut self, classes: &ClassTable<'_>, arguments: ArgumentsId) -> Vec<Open> {
        let table = classes.types();
        if table.has_hidden_bound(arguments) {
            self.add_unknown();
        }
        let captures = table.captures_in(arguments).into_iter();
        captures.map(Open::Capture).collect()
    }

    /// Add a pair of unknown types, which stands for all that the search does not find.
    fn add_unknown(&mut self) {
        self.found.push(Pair::Unknown);
    }

    /// Add the pairs of `capture`, which has a lower bound, and the bounds in them to `open`.
    fn add_capture(&mut self, classes: &ClassTable<'_>, capture: &Capture, open: &mut Vec<Open>) {
        let levels = classes.types().arguments(capture.arguments);
        let class = known_class(classes, capture.class);
        let in_scope = class.ok().and_then(|class| {
            let arguments = arguments_in_scope(class, &levels).ok()?;
            let known = TypeArguments::Known(capture.arguments);
            let types = types_of_parameters(classes.types(), class, known, capture.id).ok()?;
            Some((class, arguments, types))
        });
        let Some((class, arguments, types)) = in_scope else {
            self.add_unknown();
            return;
        };
        for (position, argument) in arguments.into_iter().enumerate() {
            let TypeArgument::Super(lower) = argument else {
                continue;
            };
            let bounds =
                bounds_with_types(classes.types(), class, &types, position, &mut self.work);
            let Ok(bounds) = bounds else {
                // The bounds are too much work, and so are the pairs of their types.
                self.add_unknown();
                return;
            };
            for bound in bounds {
                // `Object` needs no class file of the lower bound.
                if known_erasure(classes, bound) == Some(UpperType::object()) {
                    continue;
                }
                // The step to a bound that is certain exists without the type variable, too, so the
                // wildcards in it do not count. After a raw one, an unchecked conversion can follow,
                // which adds nothing if the lower bound is raw itself, or the same type.
                let is_within = self.is_certain_subtype(classes, lower, bound);
                let is_same = lower == bound && bound.arguments() == TypeArguments::None;
                if is_within
                    && (is_same
                        || own_view(classes, lower) == View::Raw
                        || own_view(classes, bound) == View::NotRaw)
                {
                    continue;
                }
                self.found.push(Pair::Known {
                    lower,
                    upper: bound,
                    is_within,
                });
                // The bounds of an unknown bound are not known.
                if matches!(bound.element().0, SourceElement::Unknown(_)) {
                    self.add_unknown();
                }
                open.push(Open::Type(bound));
            }
        }
    }

    /// Whether `ty` is a subtype of `other` without the pairs.
    fn is_certain_subtype(
        &mut self,
        classes: &ClassTable<'_>,
        ty: SourceType,
        other: SourceType,
    ) -> bool {
        let mut question = Question {
            captures: self.comparisons,
            work: self.work,
            ..Question::new(classes)
        };
        let found = question.is_subtype(ty, other);
        self.comparisons = question.captures;
        self.work = question.work;
        found == Ok(true)
    }
}

/// What a type can hide that has parts of `types` as type arguments that are not known.
pub(in crate::sema) fn hidden_in(
    classes: &ClassTable<'_>,
    types: impl IntoIterator<Item = SourceType>,
) -> Hidden {
    if Pairs::of_types(classes, types).found.is_empty() {
        Hidden::Nothing
    } else {
        Hidden::LowerBound
    }
}

/// Whether one of `types` can be a subtype of the lower bound of a type variable of their captures.
/// It then has supertypes that its class does not tell (JLS 25 §4.10.2).
pub(in crate::sema) fn can_be_below_lower_bound(
    classes: &ClassTable<'_>,
    types: [SourceType; 2],
) -> bool {
    let mut pairs = Pairs::of_types(classes, types);
    // The classes tell all that a raw bound above the lower bound permits.
    let is_outside = |pair: &Pair| {
        !matches!(
            pair,
            Pair::Known {
                is_within: true,
                ..
            }
        )
    };
    pairs.found.retain(is_outside);
    let is_below = |ty| pairs.has_path(classes, End::Type(classes.upper(ty)), End::Unknown);
    types.into_iter().any(is_below)
}

/// Whether there can be a wildcard in the type `ty` of an expression or a parameter, or behind it.
/// A type variable comes from one.
fn can_have_wildcards(ty: SourceType) -> bool {
    UpperType::of(ty).is_none_or(|it| it.intersection().is_some())
        || ty.arguments() != TypeArguments::None
}

/// The erasure of `ty`. Nothing for a type variable of a capture, and if a class file is missing
/// or damaged.
fn known_erasure(classes: &ClassTable<'_>, ty: SourceType) -> Option<UpperType> {
    erased(classes, ty).ok()?.ok()
}

/// Whether the erasure of `from` is a subtype of that of `to`, or this is not known.
fn fits(classes: &ClassTable<'_>, from: Option<UpperType>, to: Option<UpperType>) -> bool {
    let (Some(from), Some(to)) = (from, to) else {
        return true;
    };
    is_reference_subtype(classes, from, to) != Ok(false)
}
