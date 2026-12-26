//! The comparisons of types for a call, where the lower bound of a captured type variable counts.
//!
//! The type variable of `? super L` is above `L` and below the declared bounds of its type
//! parameter (JLS 25 §4.10.2, §5.1.10). So `L` is a subtype of these bounds, also if its class
//! tells otherwise. The comparison of two types does not follow this. For a call, a "no" that can
//! depend on it becomes a missing answer, so that no other method is selected in its place. The
//! results of two methods are compared in the same way.

use std::cell::OnceCell;

use super::{MAX_WORK, Question, Relation, erased, known_class, relation_in};
use crate::fxhash::FxHashSet;
use crate::library::{LibraryError, arguments_in_scope, bounds_of_parameter};
use crate::sema::library_member::LowerBound;
use crate::sema::primitive_widens_to;
use crate::sema::subtyping::{
    class_of, is_loosely_applicable, is_reference_subtype, is_strict_applicable, parts,
    unboxed_type,
};
use crate::source_type::{
    Capture, CaptureId, Certain, ResolvedElement, ResolvedType, SourceType, TypeArgument,
    TypeArguments, Unknown, captures_in,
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

    /// How the reference or `null` type `from` converts to the reference type `to`.
    pub(in crate::sema) fn relation(
        &self,
        from: SourceType,
        to: SourceType,
    ) -> Result<Relation, LibraryError> {
        // The last step of a path leads to one part of an intersection type.
        if let Some(parts) = parts(self.classes, to) {
            let mut found = Relation::Subtype;
            for part in parts {
                found = found.and(self.relation(from, part)?);
            }
            return Ok(found);
        }
        let found = relation_in(self.classes, from, to, &|| self.pairs_for(from))?;
        Ok(self.with_paths(found, from, to))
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
        if to.arguments() != TypeArguments::None {
            return match self.boxed(from, phase)? {
                Some(from) => self.relation(from, to),
                None => Ok(Relation::No),
            };
        }
        let converts = match phase {
            Phase::Strict => is_strict_applicable(classes, from, to)?,
            Phase::Loose | Phase::VariableArity => is_loosely_applicable(classes, from, to)?,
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

    /// Whether an argument of type `from` converts in `phase` to a type variable with the lower
    /// bound `lower`. No unchecked conversion ends at a type variable (JLS 25 §5.1.9).
    pub(in crate::sema) fn converts_to_variable(
        &self,
        from: SourceType,
        lower: LowerBound,
        phase: Phase,
    ) -> Result<Certain, LibraryError> {
        if from == SourceType::Null {
            return Ok(Ok(true));
        }
        match lower {
            LowerBound::Type(lower) => Ok(self.argument_relation(from, lower, phase)?.is_subtype()),
            LowerBound::Null => match self.boxed(from, phase)? {
                Some(from) => self.is_below_variable(from, lower),
                None => Ok(Ok(false)),
            },
        }
    }

    /// Whether the reference type `ty`, which is not the null type, is a subtype of a type variable
    /// with the lower bound `lower`.
    pub(in crate::sema) fn is_below_variable(
        &self,
        ty: SourceType,
        lower: LowerBound,
    ) -> Result<Certain, LibraryError> {
        match lower {
            LowerBound::Type(lower) => Ok(self.relation(ty, lower)?.is_subtype()),
            LowerBound::Null => {
                let pairs = self.pairs_for(ty);
                let has_path =
                    pairs.is_some_and(|it| it.has_path(self.classes, End::Type(ty), End::Variable));
                Ok(if has_path {
                    Err(Unknown::LowerBound)
                } else {
                    Ok(false)
                })
            }
        }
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
    fn with_paths(&self, found: Relation, from: SourceType, to: SourceType) -> Relation {
        let changed = match found {
            Relation::No => Relation::Undecided(Unknown::LowerBound),
            Relation::Unchecked => Relation::Either(Unknown::LowerBound),
            Relation::Subtype | Relation::Either(_) | Relation::Undecided(_) => return found,
        };
        if from == SourceType::Null || !self.can_have_path(from) {
            return found;
        }
        let pairs = self.pairs_for(from);
        if pairs.is_some_and(|it| it.has_path(self.classes, End::Type(from), End::Type(to))) {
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
        let of_call = self.pairs.get_or_init(|| {
            let mut pairs = Pairs::new(Vec::new());
            for &ty in captured {
                pairs.add_type(self.classes, ty);
            }
            pairs.found
        });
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
    lower: Option<SourceType>,
    upper: Option<SourceType>,
}

/// A type at one end of a path.
#[derive(Clone, Copy)]
enum End {
    Type(SourceType),
    /// A type variable for whose bounds the question is asked, too. Apart from these, only a bound
    /// that names it leads from it or to it.
    Variable,
    Unknown,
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
    pub(super) fn of_type(classes: &ClassTable<'_>, ty: ResolvedType) -> Self {
        let mut pairs = Self::new(Vec::new());
        pairs.add(classes, ty);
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
            End::Type(from) => dims(from),
            End::Variable | End::Unknown => 0,
        };
        let is_start = |pair: &Pair| match (pair.lower, from) {
            (None, _) | (_, End::Unknown) => true,
            (_, End::Variable) => false,
            (Some(lower), End::Type(from)) => {
                (0..=from_dims).any(|it| fits(classes, Some(from), array_of(lower, it)))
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
                .any(|it| it.upper.is_none_or(SourceType::is_array));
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
                    dims(to).saturating_add(1)
                } else {
                    from_dims
                };
                (0..=most).any(|it| fits(classes, array_of(upper, it), Some(to)))
            }
        };
        self.found.iter().any(is_end)
    }

    /// `has_path` for two types inside a comparison.
    pub(super) fn has_path_between(
        &self,
        question: &Question<'_, '_>,
        from: &ResolvedType,
        to: &ResolvedType,
    ) -> bool {
        let classes = question.classes;
        let end = |ty: &ResolvedType| known_erasure(classes, ty).map_or(End::Unknown, End::Type);
        let from = if from.is_of_captured_variable() {
            End::Variable
        } else {
            end(from)
        };
        let to = match &to.element {
            ResolvedElement::Captured(capture, position) => {
                match question.wildcard(capture, *position) {
                    Ok(TypeArgument::Super(lower)) => {
                        let lower = lower.array(to.dims);
                        lower.map_or(End::Unknown, |lower| end(&lower))
                    }
                    Ok(_) => End::Variable,
                    Err(_) => End::Unknown,
                }
            }
            _ => end(to),
        };
        self.has_path(classes, from, to)
    }

    /// Add the pairs of the classes with type arguments that `ty` is or has as array element.
    fn add_type(&mut self, classes: &ClassTable<'_>, ty: SourceType) {
        if let Some(parts) = parts(classes, ty) {
            for part in parts {
                self.add_type(classes, part);
            }
            return;
        }
        if let (TypeArguments::Known(id), Some(class)) = (ty.arguments(), class_of(ty)) {
            let element = ResolvedElement::Class {
                class,
                arguments: Some(classes.arguments(id).to_vec()),
            };
            self.add(classes, ResolvedType { element, dims: 0 });
        }
    }

    /// Add the pairs of the capture of `ty`, of those that it mentions, and of the bounds in the
    /// pairs. The bounds can have ever larger types. If that is too much work, a pair of
    /// unknown types stands for the others.
    pub(super) fn add(&mut self, classes: &ClassTable<'_>, ty: ResolvedType) {
        let mut open = vec![ty];
        let mut seen = FxHashSet::default();
        while let Some(ty) = open.pop() {
            let capture = match ty.element {
                ResolvedElement::Class {
                    class,
                    arguments: Some(arguments),
                } if !arguments.is_empty() => {
                    self.captures += 1;
                    Capture {
                        id: CaptureId::Comparison(self.captures),
                        class,
                        arguments,
                    }
                }
                ResolvedElement::Captured(capture, _) => (*capture).clone(),
                _ => continue,
            };
            if !seen.insert(capture.id) {
                continue;
            }
            let mut arguments = capture.arguments.iter().flat_map(|it| &it.arguments);
            let has_lower_bound = arguments.any(|it| matches!(it, TypeArgument::Super(_)));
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
            let mentioned = captures_in(&capture.arguments).into_iter();
            open.extend(mentioned.map(|it| ResolvedType {
                element: ResolvedElement::Captured(it, 0),
                dims: 0,
            }));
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
    fn add_capture(
        &mut self,
        classes: &ClassTable<'_>,
        capture: &Capture,
        open: &mut Vec<ResolvedType>,
    ) {
        let class = known_class(classes, capture.class);
        let in_scope = class.ok().and_then(|class| {
            let arguments = arguments_in_scope(class, &capture.arguments).ok()?;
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
            let levels = &capture.arguments;
            let bounds = bounds_of_parameter(
                classes.types(),
                class,
                levels,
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
                let upper = known_erasure(classes, &bound);
                // `Object` needs no class file of the lower bound.
                if upper == Some(SourceType::object())
                    || self.is_certain_subtype(classes, lower, &bound)
                {
                    continue;
                }
                self.found.push(Pair {
                    lower: known_erasure(classes, lower),
                    upper,
                });
                open.push(bound);
            }
        }
    }

    /// Whether `ty` is a subtype of `other` without the pairs.
    fn is_certain_subtype(
        &mut self,
        classes: &ClassTable<'_>,
        ty: &ResolvedType,
        other: &ResolvedType,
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

fn can_have_wildcards(ty: SourceType) -> bool {
    ty.intersection().is_some() || matches!(ty.arguments(), TypeArguments::Known(_))
}

/// The erasure of `ty`. Nothing for a type variable of a capture, and if a class file is missing
/// or damaged.
fn known_erasure(classes: &ClassTable<'_>, ty: &ResolvedType) -> Option<SourceType> {
    erased(classes, ty).ok()?.ok()
}

/// Whether the erasure of `from` is a subtype of that of `to`, or this is not known.
fn fits(classes: &ClassTable<'_>, from: Option<SourceType>, to: Option<SourceType>) -> bool {
    let (Some(from), Some(to)) = (from, to) else {
        return true;
    };
    is_reference_subtype(classes, from, to) != Ok(false)
}

fn dims(ty: SourceType) -> u8 {
    ty.as_array().map_or(0, |it| it.dims().get())
}

/// The array of `ty` with `more` dimensions more. Nothing if these are too many.
fn array_of(ty: SourceType, more: u8) -> Option<SourceType> {
    dims(ty).checked_add(more)?;
    Some((0..more).fold(ty, |ty, _| SourceType::array_of(ty)))
}
