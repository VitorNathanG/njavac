//! The comparisons of types for a call, where the lower bound of a captured type variable counts.
//!
//! The type variable of `? super L` is above `L` and below the declared bounds of its type
//! parameter (JLS 25 §4.10.2, §5.1.10). So `L` is a subtype of these bounds, also if its class
//! tells otherwise. The comparison of two types does not follow this. For a call, a "no" that can
//! depend on it becomes a missing answer, so that no other method is selected in its place. The
//! results of two methods are compared in the same way.

use std::cell::OnceCell;

use super::{MAX_WORK, Question, Relation, erased, has_variable_bound, known_class, relation_in};
use crate::fxhash::FxHashSet;
use crate::library::{LibraryError, arguments_in_scope, bounds_of_parameter};
use crate::sema::primitive_widens_to;
use crate::sema::subtyping::{
    class_of, is_loosely_applicable, is_reference_subtype, is_strict_applicable, parts,
    unboxed_type,
};
use crate::source_type::{
    Capture, CaptureId, Hidden, SourceElement, SourceType, TypeArgument, TypeArguments, Unknown,
    UpperType, any_holds, arguments_of,
};
use crate::types::ClassTable;

/// The numbers of the types that a search for pairs captures are above this one. The comparison that
/// needs the pairs counts from one and can be about types that it has captured.
const CAPTURES_BEFORE: u32 = 1 << 30;

/// How the arguments of a call are matched with the parameters of a method.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::sema) enum Phase {
    /// One to one, without boxing and unboxing (JLS 25 §15.12.2.2).
    Strict,
    /// One to one (§15.12.2.3).
    Loose,
    /// The last parameter takes any number of arguments (§15.12.2.4).
    VariableArity,
}

/// The types that a call captures, with the comparisons for it.
pub(in crate::sema) struct CallTypes<'c, 'l> {
    classes: &'c ClassTable<'l>,
    /// Nothing outside a call, where each answer stays.
    captured: Option<Vec<SourceType>>,
    pairs: OnceCell<Vec<Pair>>,
}

impl<'c, 'l> CallTypes<'c, 'l> {
    /// For a call that captures those of `types` with wildcards.
    pub(in crate::sema) fn of_call(
        classes: &'c ClassTable<'l>,
        types: impl Iterator<Item = SourceType>,
    ) -> Self {
        Self {
            classes,
            captured: Some(types.filter(|&it| can_have_wildcards(it)).collect()),
            pairs: OnceCell::new(),
        }
    }

    /// For a use that selects no method.
    pub(in crate::sema) fn outside_call(classes: &'c ClassTable<'l>) -> Self {
        Self {
            classes,
            captured: None,
            pairs: OnceCell::new(),
        }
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
        let pairs = || self.pairs_for(from);
        let found = relation_in(self.classes, self.classes.upper(from), to_upper, &pairs)?;
        Ok(self.with_paths(found, from, to_upper))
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
                let from = End::Type(self.classes.upper(from));
                let has_path =
                    pairs.is_some_and(|it| it.has_path(self.classes, from, End::Variable));
                if has_path {
                    Err(Unknown::LowerBound)
                } else {
                    Ok(false)
                }
            }
            Err(reason) => Err(reason),
        };
        let has_bound = has_variable_bound(self.classes, from, to);
        Ok(match any_holds([has_bound, is_below_lower_bound]) {
            Ok(true) => Relation::Subtype,
            Ok(false) => Relation::No,
            Err(reason) => Relation::Undecided(reason),
        })
    }

    /// How an argument of type `from` converts to the parameter type `to` in `phase` (JLS 25
    /// §5.3). Boxing and unboxing do not count as unchecked.
    pub(in crate::sema) fn argument_relation(
        &self,
        from: SourceType,
        to: SourceType,
        phase: Phase,
    ) -> Result<Relation, LibraryError> {
        let classes = self.classes;
        let without_arguments =
            UpperType::of(to).filter(|it| it.arguments() == TypeArguments::None);
        let Some(to) = without_arguments else {
            return match self.boxed(from, phase)? {
                Some(from) => self.relation(from, to),
                None => Ok(Relation::No),
            };
        };
        let upper = classes.upper(from);
        let converts = match phase {
            Phase::Strict => is_strict_applicable(classes, upper, to)?,
            Phase::Loose | Phase::VariableArity => is_loosely_applicable(classes, upper, to)?,
        };
        if converts {
            return Ok(Relation::Subtype);
        }
        // This saves the search for the wrapper class.
        if !self.can_have_path(from) {
            return Ok(Relation::No);
        }
        // No conversion unboxes after boxing.
        if to.as_primitive().is_some() && (phase == Phase::Strict || from.as_primitive().is_some())
        {
            return Ok(Relation::No);
        }
        Ok(match self.boxed(from, phase)? {
            Some(from) => self.with_paths(Relation::No, from, to),
            None => Relation::No,
        })
    }

    /// The reference type that an argument of type `from` has in `phase`. Nothing for a primitive
    /// type in the phase without boxing.
    fn boxed(&self, from: SourceType, phase: Phase) -> Result<Option<SourceType>, LibraryError> {
        let Some(primitive) = from.as_primitive() else {
            return Ok(Some(from));
        };
        if phase == Phase::Strict {
            return Ok(None);
        }
        let wrapper = self.classes.class_type(primitive.wrapper_name())?;
        Ok(Some(SourceType::erased(wrapper)))
    }

    /// The answer `found` for `from` and `to`, or a weaker one if a path between them can change it.
    fn with_paths(&self, found: Relation, from: SourceType, to: UpperType) -> Relation {
        let changed = match found {
            Relation::No => Relation::Undecided(Unknown::LowerBound),
            Relation::Unchecked => Relation::Either(Unknown::LowerBound),
            Relation::Subtype | Relation::Either(_) | Relation::Undecided(_) => return found,
        };
        if from == SourceType::Null || !self.can_have_path(from) {
            return found;
        }
        let pairs = self.pairs_for(from);
        let (from, to) = (End::Type(self.classes.upper(from)), End::Type(to));
        if pairs.is_some_and(|it| it.has_path(self.classes, from, to)) {
            changed
        } else {
            found
        }
    }

    /// Whether there can be a pair for a question with `from` on the left. Most calls have none.
    fn can_have_path(&self, from: SourceType) -> bool {
        let captured = self.captured.as_ref();
        captured.is_some_and(|it| !it.is_empty() || can_have_wildcards(from))
    }

    /// The pairs for a question with `from` on the left. Nothing outside a call.
    fn pairs_for(&self, from: SourceType) -> Option<Pairs> {
        let captured = self.captured.as_ref()?;
        let of_call = self
            .pairs
            .get_or_init(|| Pairs::of_types(self.classes, captured.iter().copied()).found);
        let mut pairs = Pairs::new(of_call.clone());
        if !captured.contains(&from) {
            pairs.add_type(self.classes, from);
        }
        Some(pairs)
    }
}

/// The erasures of the lower bound and of a declared bound of one type variable, where it is not
/// certain that the first is a subtype of the second. One that is a type variable or an array of
/// one, or that is not known, is missing: it can be each type.
#[derive(Clone, Copy)]
struct Pair {
    lower: Option<UpperType>,
    upper: Option<UpperType>,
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
pub(super) struct Pairs {
    found: Vec<Pair>,
    /// The types with `? super` whose pairs are among `found`.
    visited: Vec<Capture>,
    /// The number of the last type that the search has captured.
    captures: u32,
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
        let mut pairs = Self::new(Vec::new());
        pairs.add(classes, ty);
        pairs
    }

    /// The pairs of the captures of `types`.
    fn of_types(classes: &ClassTable<'_>, types: impl IntoIterator<Item = SourceType>) -> Self {
        let mut pairs = Self::new(Vec::new());
        for ty in types {
            pairs.add_type(classes, ty);
        }
        pairs
    }

    fn new(found: Vec<Pair>) -> Self {
        Self {
            found,
            visited: Vec::new(),
            captures: CAPTURES_BEFORE,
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
        let is_start = |pair: &Pair| match (pair.lower, from) {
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
                .any(|it| it.upper.is_none_or(UpperType::is_array));
        let is_end = |pair: &Pair| match (pair.upper, to) {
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
            Some((capture, position)) => match question.wildcard(&capture, position) {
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

    /// Add the pairs of the classes with type arguments that `ty` is or has as array element. For a
    /// type variable these are the pairs of its capture and of its bounds.
    fn add_type(&mut self, classes: &ClassTable<'_>, ty: SourceType) {
        let upper = UpperType::of(ty);
        if upper.is_none() {
            self.add(classes, ty);
            self.add_type(classes, classes.upper(ty).ty());
            return;
        }
        if let Some(parts) = upper.and_then(|it| parts(classes, it)) {
            for part in parts {
                self.add_type(classes, part.ty());
            }
            return;
        }
        self.add(classes, ty);
    }

    /// Add the pairs of the capture of `ty`, of those that it mentions, and of the bounds in the
    /// pairs. The bounds can have ever larger types. If that is too much work, a pair of
    /// unknown types stands for the others.
    pub(super) fn add(&mut self, classes: &ClassTable<'_>, ty: SourceType) {
        let mut open = vec![Open::Type(ty)];
        let table = classes.types();
        let mut seen = FxHashSet::default();
        while let Some(next) = open.pop() {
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
                            id: CaptureId::Comparison(self.captures),
                            class,
                            arguments,
                        }
                    }
                    _ => match table.captured_variable(ty) {
                        Some((capture, _)) => capture,
                        None => continue,
                    },
                },
            };
            if !seen.insert(capture.id) {
                continue;
            }
            if table.has_hidden_bound(capture.arguments) {
                self.add_unknown();
            }
            let levels = table.arguments(capture.arguments);
            let has_lower_bound =
                arguments_of(&levels).any(|it| matches!(it, TypeArgument::Super(_)));
            // Two captures of one type have the same pairs.
            let is_same =
                |it: &Capture| it.class == capture.class && it.arguments == capture.arguments;
            if has_lower_bound && self.visited.iter().any(is_same) {
                continue;
            }
            let Some(work) = self.work.checked_sub(1) else {
                self.add_unknown();
                return;
            };
            self.work = work;
            let mentioned = table.captures_in(capture.arguments).into_iter();
            open.extend(mentioned.map(Open::Capture));
            if has_lower_bound {
                self.add_capture(classes, &capture, &mut open);
                self.visited.push(capture);
            }
        }
    }

    /// Add a pair of unknown types, which stands for all that the search does not find.
    fn add_unknown(&mut self) {
        self.found.push(Pair {
            lower: None,
            upper: None,
        });
    }

    /// Add the pairs of `capture`, which has a lower bound, and the bounds in them to `open`.
    fn add_capture(&mut self, classes: &ClassTable<'_>, capture: &Capture, open: &mut Vec<Open>) {
        let levels = classes.types().arguments(capture.arguments);
        let class = known_class(classes, capture.class);
        let in_scope = class.ok().and_then(|class| {
            let arguments = arguments_in_scope(class, &levels).ok()?;
            Some((class, arguments))
        });
        let Some((class, arguments)) = in_scope else {
            self.add_unknown();
            return;
        };
        for (position, argument) in arguments.into_iter().enumerate() {
            let TypeArgument::Super(lower) = argument else {
                continue;
            };
            let bounds = bounds_of_parameter(
                classes.types(),
                class,
                TypeArguments::Known(capture.arguments),
                position,
                capture.id,
                &mut self.work,
            );
            let Ok(bounds) = bounds else {
                // The bounds are too much work, and so are the pairs of their types.
                self.add_unknown();
                return;
            };
            for bound in bounds {
                let upper = known_erasure(classes, bound);
                // `Object` needs no class file of the lower bound.
                if upper == Some(UpperType::object())
                    || self.is_certain_subtype(classes, lower, bound)
                {
                    continue;
                }
                self.found.push(Pair {
                    lower: known_erasure(classes, lower),
                    upper,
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
            captures: self.captures,
            work: self.work,
            ..Question::new(classes)
        };
        let found = question.is_subtype(ty, other);
        self.captures = question.captures;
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
    let pairs = Pairs::of_types(classes, types);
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
