//! The comparisons of types for a call or an assignment to a type variable, where the lower bound
//! of a captured type variable counts.
//!
//! The type variable of `? super L` is above `L` and below the declared bounds of its type
//! parameter (JLS 25 §4.10.2, §5.1.10). So `L` is a subtype of these bounds, also if its class
//! tells otherwise. The comparison of two classes does not tell this. For a call or an assignment
//! to a type variable, a path of such steps gives the answer, also inside a type argument. If it
//! is not known whether there is one, a "no" becomes a missing answer, so that no other method is
//! selected in its place. The results of two methods are compared without the paths, and one that
//! can be there leaves the answer open.

mod chain;

use std::cell::OnceCell;

use self::chain::{has_wildcard, raw_type};
use super::{
    Left, MAX_WORK, Paths, Question, Relation, class_use, erased, has_variable_bound, known_class,
    relation_in, upper_bounds,
};
use crate::fxhash::FxHashSet;
use crate::library::{
    LibraryError, View, arguments_in_scope, bounds_with_types, types_of_parameters,
};
use crate::sema::subtyping::{class_of, is_reference_subtype, parts};
use crate::source_type::{
    ArgumentsId, Capture, CaptureId, Certain, Hidden, SourceElement, SourceType, TypeArgument,
    TypeArguments, Unknown, UpperType, any_holds, arguments_of,
};
use crate::types::ClassTable;

/// The types that a call or an assignment captures, with the comparisons for it.
pub(in crate::sema) struct CallTypes<'c, 'l> {
    classes: &'c ClassTable<'l>,
    captured: Vec<SourceType>,
    /// The one of these that has the member.
    receiver: Option<SourceType>,
    /// The captures of the receiver whose type variables the types of the methods name.
    of_receiver: Vec<Capture>,
    /// The pairs of the captures of these types, and of those that they mention. For the receiver,
    /// those of its bounds are among them. Those of the declared bounds in the pairs count only
    /// once a path has reached the bound.
    pairs: OnceCell<Pairs>,
}

impl<'c, 'l> CallTypes<'c, 'l> {
    /// For a call or an assignment. It captures the type of the `receiver`, the qualifier or the
    /// object of a field, and those of `others`, which are the arguments, or the value and the
    /// target. The types of the members name type variables of the captures `of_receiver`.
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
            receiver,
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
            let mut found = Relation::SUBTYPE;
            for part in parts {
                found = found.and(self.relation(from, part.ty())?);
            }
            return Ok(found);
        }
        let paths = || Some(Box::new(Paths::new(self.pairs_for(from))));
        let mut found = relation_in(self.classes, self.classes.upper(from), to_upper, &paths)?;
        if found != Relation::SUBTYPE && to_upper.arguments() != TypeArguments::None {
            found = found.or(self.relation_of_raw_bounds(from, to_upper)?);
        }
        if self.can_have_path(from) {
            found = self.with_paths(found, from, to_upper);
        }
        if found.converts() == Ok(false) && to_upper.arguments() != TypeArguments::None {
            found = found.or(self.unchecked_conversion(from, to_upper)?);
        }
        Ok(found)
    }

    /// The unchecked conversion of `from` to `to` that needs no path from `from`. Its chain leads
    /// through the raw type of a bound of `from` with a wildcard, or the lower bounds make `to` a
    /// subtype of a type in it.
    fn unchecked_conversion(
        &self,
        from: SourceType,
        to: UpperType,
    ) -> Result<Relation, LibraryError> {
        if from.is_array() || to.is_array() {
            // An array of a type with type arguments has none itself (JLS 25 §4.5), so a chain
            // through the array of the raw type can be permitted.
            let is_below = is_reference_subtype(self.classes, self.classes.upper(from), to)?;
            return Ok(if is_below && to.is_array() {
                Relation::with_open_conversion(Unknown::TypeArguments)
            } else {
                Relation::NO
            });
        }
        let mut pairs = self.pairs_for(from);
        let is_written = UpperType::of(from).is_none_or(|it| it.intersection().is_some());
        if !is_written && pairs.found.is_empty() && !pairs.has_more_in(self.classes, to.ty()) {
            return Ok(Relation::NO);
        }
        Ok(self
            .search(pairs, from, Ok(false))
            .unchecked_conversion(to.ty()))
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
            return Ok(Relation::NO);
        };
        let bounds = Question::new(self.classes).written_bounds(&capture, position);
        let bounds = match bounds {
            Ok(bounds) => bounds,
            Err(reason) => return Ok(Relation::unknown(reason)),
        };
        let mut found = Relation::NO;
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
                Err(reason) => Relation::unknown(reason),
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
            return Ok(Relation::SUBTYPE);
        }
        let is_below_lower_bound = match self.classes.types().lower_type(to) {
            Ok(Some(lower)) => self.relation(from, lower)?.is_subtype(),
            Ok(None) => Ok(false),
            Err(reason) => Err(reason),
        };
        let mut found = any_holds([
            has_variable_bound(self.classes, from, to),
            is_below_lower_bound,
        ]);
        // A path can lead to `to` through another type variable that has it as its bound.
        if found != Ok(true) {
            let pairs = self.pairs_for(from);
            if pairs.can_have_path(self.classes, Some(self.classes.upper(from)), false) {
                let mut search = self.search(pairs, from, Ok(false));
                search.own = search.step(from, to);
                found = any_holds([found, search.relation(to).is_subtype()]);
            }
        }
        Ok(Relation::of_subtype(found))
    }

    /// The answer `found` for `from` and `to`, or that of a path between them if it tells more. If
    /// it is not known whether there is a path, the answer is open. Asked only if there can be one.
    pub(in crate::sema) fn with_paths(
        &self,
        found: Relation,
        from: SourceType,
        to: UpperType,
    ) -> Relation {
        if from == SourceType::Null || found == Relation::SUBTYPE {
            return found;
        }
        let pairs = self.pairs_for(from);
        let can_be_unchecked = to.arguments() != TypeArguments::None;
        let start = Some(self.classes.upper(from));
        if !pairs.can_have_path(self.classes, start, can_be_unchecked) {
            return found;
        }
        let of_path = self.search(pairs, from, found.is_subtype).relation(to.ty());
        // The reason that is known without a path stays.
        let or = |found: Certain, of_path: Certain| match (found, of_path) {
            (Err(_), Err(_)) => found,
            _ => any_holds([found, of_path]),
        };
        Relation {
            is_subtype: or(found.is_subtype, of_path.is_subtype),
            converts: or(found.converts, of_path.converts),
        }
    }

    /// The search for paths from `from` through the lower bounds of type variables. `pairs` has those
    /// that can be on one, and `own` is the answer without a path.
    fn search(&self, pairs: Pairs, from: SourceType, own: Certain) -> Search<'c, 'l> {
        let question = Question {
            paths: Some(Box::new(Paths::new(pairs))),
            ..Question::new(self.classes)
        };
        Search::of_question(question, from, own, Left::OnPath)
    }

    /// Whether there can be a pair for a question with `from` on the left. Most calls have none.
    pub(in crate::sema) fn can_have_path(&self, from: SourceType) -> bool {
        !self.captured.is_empty() || !self.of_receiver.is_empty() || can_have_wildcards(from)
    }

    /// The pairs for a question with `from` on the left.
    fn pairs_for(&self, from: SourceType) -> Pairs {
        let of_all = || {
            let mut pairs = Pairs::new(Extent::Reached);
            let captures = self.of_receiver.iter().map(|&it| Open::Capture(it));
            pairs.add_open(self.classes, captures.collect());
            for &ty in &self.captured {
                if Some(ty) == self.receiver {
                    pairs.add(self.classes, ty);
                } else {
                    pairs.add_capture_of(self.classes, ty);
                }
            }
            pairs
        };
        let mut pairs = self.pairs.get_or_init(of_all).clone();
        pairs.work = MAX_WORK;
        // The supertypes of this type are asked for. For a class this needs only its capture, but
        // for an array also that of its component (JLS 25 §4.10.3), and for a type variable those
        // of its bounds.
        if !matches!(from, SourceType::Class(..)) || !self.captured.contains(&from) {
            pairs.add(self.classes, from);
        }
        pairs
    }
}

/// The search for a path from one type to another one.
pub(super) struct Search<'c, 'l> {
    classes: &'c ClassTable<'l>,
    /// Compares the steps. Its pairs are those that a path can use, here and inside a type
    /// argument: those of the call, and of the bounds that a path has reached.
    question: Question<'c, 'l>,
    from: SourceType,
    /// Whether the paths are those of the call, or of a question about a type argument.
    left: Left,
    /// Whether a step leads from the start to the end, with the pairs so far.
    own: Certain,
    /// Whether the answer for a step to a subtype was open.
    has_open_step: bool,
    /// Whether the question asks for an unchecked conversion, too.
    needs_chains: bool,
    /// Whether an unchecked conversion can follow after a bound that a path has reached.
    can_convert: bool,
    /// Whether the class of one of these, or of the start, can be a subclass of that at the end.
    is_below_target: bool,
}

fn is_certain(step: Certain) -> bool {
    step == Ok(true)
}

fn is_possible(step: Certain) -> bool {
    step != Ok(false)
}

/// A pair that a path can use between the components of arrays (JLS 25 §4.10.3), or between two
/// types themselves.
struct Step {
    /// The position among the pairs.
    pair: usize,
    /// The dimensions around the components.
    depth: u8,
    /// How many of the types that a path has reached do not lead to it. Nothing once a path has
    /// used it.
    compared: Option<usize>,
}

/// What a path makes of the type at its start.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Subtype,
    /// A type that an unchecked conversion at the end converts.
    Conversion,
}

impl<'c, 'l> Search<'c, 'l> {
    /// The search with the pairs of `question`, which compares the steps. `own` is the answer for
    /// the step from the start to the end.
    pub(super) fn of_question(
        question: Question<'c, 'l>,
        from: SourceType,
        own: Certain,
        left: Left,
    ) -> Self {
        Self {
            classes: question.classes,
            question,
            from,
            left,
            own,
            has_open_step: own.is_err(),
            needs_chains: false,
            can_convert: false,
            is_below_target: false,
        }
    }

    fn pairs(&self) -> &Pairs {
        let paths = self.question.paths.as_ref();
        &paths.expect("a search has pairs").pairs
    }

    fn pairs_mut(&mut self) -> &mut Pairs {
        let paths = self.question.paths.as_mut();
        &mut paths.expect("a search has pairs").pairs
    }

    /// Whether the capture of `ty` has pairs that are not among those of the search.
    fn has_more_in(&mut self, ty: SourceType) -> bool {
        let classes = self.classes;
        self.pairs_mut().comparisons = self.question.captures;
        let has_more = self.pairs_mut().has_more_in(classes, ty);
        self.question.captures = self.pairs().comparisons;
        has_more
    }

    /// Whether a path leads to `to`, with the question for the work that is left.
    pub(super) fn into_answer(mut self, to: SourceType) -> (Certain, Question<'c, 'l>) {
        let is_subtype = if self.follow(to, Use::Subtype, is_certain) {
            Ok(true)
        } else if self.can_be_subtype(to) {
            Err(Unknown::LowerBound)
        } else {
            Ok(false)
        };
        (is_subtype, self.question)
    }

    /// Whether a path can lead to `to`, after no certain one was found.
    fn can_be_subtype(&mut self, to: SourceType) -> bool {
        let is_unknown = |pair: &Pair| matches!(pair, Pair::Unknown);
        self.pairs().found.iter().any(is_unknown)
            // Else this finds what the search for a certain path has found.
            || self.has_open_step && self.follow(to, Use::Subtype, is_possible)
            || self.pairs().found.iter().any(is_unknown)
    }

    fn relation(mut self, to: SourceType) -> Relation {
        self.needs_chains = true;
        if self.follow(to, Use::Subtype, is_certain) {
            return Relation::SUBTYPE;
        }
        // The pairs are here those of the bounds that a path certainly reaches.
        let converts = self.is_unchecked(to) || self.follow(to, Use::Conversion, is_certain);
        let can_be_subtype = self.can_be_subtype(to);
        let open_if = |is_open| {
            if is_open {
                Err(Unknown::LowerBound)
            } else {
                Ok(false)
            }
        };
        Relation {
            is_subtype: open_if(can_be_subtype),
            converts: if converts {
                Ok(true)
            } else {
                self.add_to_chains(self.from, to, true);
                open_if(can_be_subtype || self.has_array_before(to) || self.can_have_chain(to))
            },
        }
    }

    /// Follow the pairs to whose lower bound a step leads for which `connects` holds. Returns
    /// whether it holds for the step to `to` from the start or a declared bound that this reaches.
    /// Before an unchecked conversion, only a certain chain is a step.
    fn follow(&mut self, to: SourceType, used_as: Use, connects: fn(Certain) -> bool) -> bool {
        let raw_type = match used_as {
            Use::Subtype => None,
            Use::Conversion => match raw_type(self.classes, to) {
                Some(ty) if self.can_convert => Some(ty),
                _ => return false,
            },
        };
        let mut steps: Vec<Step> = Vec::new();
        // The type at the start, and the declared bounds that a path has reached.
        let mut reached = vec![self.from];
        if raw_type.is_none() && connects(self.own) {
            return true;
        }
        // How many of them do not lead to `to`.
        let mut compared = 1;
        let mut has_changed = true;
        while has_changed {
            has_changed = false;
            // No unchecked conversion leads through the components yet.
            let deepest = match used_as {
                Use::Subtype => reached.iter().map(|it| it.dims()).max().unwrap_or(0),
                Use::Conversion => 0,
            };
            for depth in 0..=deepest {
                let known = steps.iter().filter(|it| it.depth == depth).count();
                let new = known..self.pairs().found.len();
                steps.extend(new.map(|pair| Step {
                    pair,
                    depth,
                    compared: Some(0),
                }));
            }
            for nth in 0..steps.len() {
                let step = &mut steps[nth];
                let depth = step.depth;
                let pair = self.pairs().found[step.pair];
                let Pair::Known {
                    lower,
                    upper,
                    is_within,
                } = pair
                else {
                    continue;
                };
                let Some(count) = step.compared else {
                    continue;
                };
                let mut types = reached.iter().enumerate().skip(count).rev();
                let is_step = types.any(|(nth, &ty)| match raw_type {
                    Some(_) => self.has_chain(ty, lower, to, nth == 0),
                    None => ty
                        .component(depth)
                        .filter(|it| !matches!(it, SourceType::Primitive(_)))
                        .is_some_and(|it| connects(self.step(it, lower))),
                });
                if !is_step {
                    step.compared = Some(reached.len());
                    continue;
                }
                step.compared = None;
                let Some(above) = self.within_limit(upper, depth, to) else {
                    self.pairs_mut().add_unknown();
                    continue;
                };
                reached.push(above);
                has_changed = true;
                if let Some(raw_type) = raw_type {
                    if self.has_chain(above, raw_type, to, false) {
                        return true;
                    }
                    continue;
                }
                let has_grown = self.add_reached(upper, is_within);
                // New pairs can change each "no" so far, as type arguments can need them.
                if has_grown {
                    compared = 0;
                    for step in &mut steps {
                        step.compared = step.compared.map(|_| 0);
                    }
                }
                if self.leads_to(to, &reached, compared, connects) {
                    return true;
                }
                compared = reached.len();
            }
        }
        false
    }

    /// Whether `connects` holds for the step to `to` from one of the types that a path has reached,
    /// after the first `compared` ones.
    fn leads_to(
        &mut self,
        to: SourceType,
        reached: &[SourceType],
        compared: usize,
        connects: fn(Certain) -> bool,
    ) -> bool {
        for (position, &ty) in reached.iter().enumerate().skip(compared) {
            let found = self.step(ty, to);
            if position == 0 {
                self.own = found;
            }
            if connects(found) {
                return true;
            }
            if position > 0 && self.needs_chains {
                self.add_to_chains(ty, to, false);
            }
        }
        false
    }

    /// Add the pairs of the declared bound `upper` that a path has reached, if its wildcards count.
    /// Returns whether there are more now.
    fn add_reached(&mut self, upper: SourceType, is_within: Certain) -> bool {
        match is_within {
            Ok(true) => false,
            Ok(false) => {
                let before = self.pairs().len();
                self.question.add_pairs([upper]);
                self.pairs().len() > before
            }
            Err(_) => {
                if self.has_more_in(upper) {
                    self.pairs_mut().add_unknown();
                }
                false
            }
        }
    }

    /// Whether a step leads from `from` to its supertype `to`.
    fn step(&mut self, from: SourceType, to: SourceType) -> Certain {
        let found = self.question.step(from, to, self.left).is_subtype();
        self.has_open_step |= found.is_err();
        found
    }

    /// The array of `upper` with `depth` dimensions more. Nothing if it has many more dimensions
    /// than the types of the question and of the pairs: a path could lead to ever larger arrays.
    fn within_limit(&self, upper: SourceType, depth: u8, to: SourceType) -> Option<SourceType> {
        let dims = self.pairs().found.iter().map(|pair| match pair {
            Pair::Known { lower, upper, .. } => lower.dims().max(upper.dims()),
            Pair::Unknown => 0,
        });
        let most = dims.fold(to.dims(), u8::max);
        let most = most.saturating_add(self.from.dims()).saturating_add(1);
        upper.array(depth).ok().filter(|it| it.dims() <= most)
    }

    /// Whether an array of a raw type can be before an unchecked conversion to `to`, which is not
    /// decided.
    fn has_array_before(&self, to: SourceType) -> bool {
        let is_array = |pair: &Pair| match pair {
            Pair::Known { lower, upper, .. } => lower.is_array() || upper.is_array(),
            Pair::Unknown => false,
        };
        to.has_arguments()
            && (self.from.is_array() || to.is_array() || self.pairs().found.iter().any(is_array))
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
/// first is a subtype of the second, or an unchecked conversion can follow after the second.
#[derive(Clone, Copy)]
enum Pair {
    Known {
        lower: SourceType,
        upper: SourceType,
        /// Whether the lower bound is a subtype of the declared one without this pair, too. The
        /// wildcards of the declared one do not count then, but an unchecked conversion can follow
        /// after it.
        is_within: Certain,
    },
    /// Stands for all pairs that the search does not find.
    Unknown,
}

impl Pair {
    /// Whether the classes tell the step from the lower bound to the declared one, too. Only an
    /// unchecked conversion can then need this pair.
    fn is_within(&self) -> bool {
        matches!(
            self,
            Self::Known {
                is_within: Ok(true),
                ..
            }
        )
    }

    /// The erasure of the lower bound. It is missing if it is a type variable or an array of one,
    /// or if it is not known: it can then be each type.
    fn lower(self, classes: &ClassTable<'_>) -> Option<UpperType> {
        match self {
            Pair::Known { lower, .. } => known_erasure(classes, lower),
            Pair::Unknown => None,
        }
    }
}

/// What the search for pairs has not looked at yet.
enum Open {
    /// A type whose supertypes count, too. For a type variable these are its bounds.
    Type(SourceType),
    Capture(Capture),
}

/// Which pairs a list holds beside those of the types that are added to it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Extent {
    /// Those of the declared bounds that a path has reached.
    Reached,
    /// Those of all declared bounds in the pairs.
    All,
    /// Those of all declared bounds, for a comparison of a lower bound with a declared one. That
    /// makes no further such comparison, as a bound can name its own type variable.
    OfBound,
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
    extent: Extent,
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
        let mut pairs = Self::new(Extent::All);
        pairs.add(classes, ty);
        pairs
    }

    /// The pairs of the captures of `types`.
    fn of_types(classes: &ClassTable<'_>, types: impl IntoIterator<Item = SourceType>) -> Self {
        let mut pairs = Self::new(Extent::All);
        for ty in types {
            pairs.add(classes, ty);
        }
        pairs
    }

    fn new(extent: Extent) -> Self {
        Self {
            extent,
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

    /// Whether a comparison with these pairs follows paths. Else a "no" that one can change stays
    /// open.
    pub(super) fn are_followed(&self) -> bool {
        self.extent == Extent::Reached
    }

    pub(super) fn len(&self) -> usize {
        self.found.len()
    }

    /// Take over the work and the numbers that `used`, a copy for an inner question, has left.
    pub(super) fn continue_from(&mut self, used: &Self) {
        self.work = used.work;
        self.captures = used.captures;
    }

    /// Whether the capture of `ty` has pairs that are not among these.
    fn has_more_in(&mut self, classes: &ClassTable<'_>, ty: SourceType) -> bool {
        if !has_wildcard(classes, ty) {
            return false;
        }
        let mark = self.mark();
        self.add(classes, ty);
        let has_more = self.found.len() > mark.found;
        self.reset(mark);
        has_more
    }

    /// The lower bounds of the pairs that are known.
    fn lower_bounds(&self) -> impl Iterator<Item = SourceType> {
        self.found.iter().filter_map(|pair| match *pair {
            Pair::Known { lower, .. } => Some(lower),
            Pair::Unknown => None,
        })
    }

    /// Whether a path can lead away from a type with the erasure `from`. If none does, the pairs
    /// change nothing: a path begins with a step to a lower bound, and only that can reach a bound
    /// whose wildcards count then. An erasure that is not known can have each step. A bound that
    /// the class of the lower bound has, too, matters only if an unchecked conversion can follow.
    pub(super) fn can_have_path(
        &self,
        classes: &ClassTable<'_>,
        from: Option<UpperType>,
        can_be_unchecked: bool,
    ) -> bool {
        let dims = from.map_or(0, |it| it.dims());
        let mut found = self.found.iter();
        found.any(|pair| {
            let lower = pair.lower(classes);
            // An array has the steps of its components, too (JLS 25 §4.10.3).
            let array = |dims| lower.and_then(|it| it.array(dims).ok());
            (can_be_unchecked || !pair.is_within())
                && (0..=dims).any(|it| fits(classes, from, array(it)))
        })
    }

    /// Add the pairs of the capture of the type `ty` of an expression and of those that it
    /// mentions. An array is not captured (JLS 25 §5.1.10), and neither are the bounds of a type
    /// variable.
    fn add_capture_of(&mut self, classes: &ClassTable<'_>, ty: SourceType) {
        if ty.is_array()
            && let TypeArguments::Known(arguments) = ty.arguments()
        {
            let mentioned = self.mentioned_in(classes, arguments);
            self.add_open(classes, mentioned);
        } else if let Some((capture, _)) = classes.types().captured_variable(ty) {
            self.add_open(classes, vec![Open::Capture(capture)]);
        } else {
            self.add(classes, ty);
        }
    }

    /// Add the pairs of a type whose supertypes count: of its capture, of those that this mentions,
    /// of the bounds of a type variable, and of the bounds in the pairs if `extent` includes them.
    /// The bounds can have ever larger types. If that is too much work, a pair of unknown types stands for the others.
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

    /// Add the pairs of `capture`, which has a lower bound, and to `open` the bounds in them if
    /// `extent` includes them.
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
                // wildcards in it do not count. An unchecked conversion can follow after a raw
                // bound and after one with a wildcard, without the types between the bounds.
                let is_within = self.is_own_subtype(classes, lower, bound);
                let is_same = lower == bound && bound.arguments() == TypeArguments::None;
                let is_before_raw =
                    own_view(classes, bound) != View::NotRaw || has_wildcard(classes, bound);
                if is_within == Ok(true) && (is_same || !is_before_raw) {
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
                if self.extent != Extent::Reached && is_within != Ok(true) {
                    open.push(Open::Type(bound));
                }
            }
        }
    }

    /// Whether `ty` is a subtype of `other` without these pairs. Those of the captures that this
    /// comparison makes itself count (JLS 25 §4.10.2), but if they can change a "no", the answer is
    /// open.
    fn is_own_subtype(
        &mut self,
        classes: &ClassTable<'_>,
        ty: SourceType,
        other: SourceType,
    ) -> Certain {
        if self.extent == Extent::OfBound {
            return Ok(false);
        }
        let own = Self {
            work: self.work,
            ..Self::new(Extent::OfBound)
        };
        let mut question = Question {
            captures: self.comparisons,
            work: self.work,
            paths: Some(Box::new(Paths::new(own))),
            ..Question::new(classes)
        };
        let found = question.is_subtype(ty, other);
        self.comparisons = question.captures;
        // The comparison and the search for its pairs each count their work.
        let of_pairs = question.paths.map_or(0, |it| self.work - it.pairs.work);
        self.work = question.work.saturating_sub(of_pairs);
        found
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
    let is_below = |ty| pairs.can_have_path(classes, Some(classes.upper(ty)), false);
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
pub(super) fn known_erasure(classes: &ClassTable<'_>, ty: SourceType) -> Option<UpperType> {
    erased(classes, ty).ok()?.ok()
}

/// Whether the erasure of `from` is a subtype of that of `to`, or this is not known.
fn fits(classes: &ClassTable<'_>, from: Option<UpperType>, to: Option<UpperType>) -> bool {
    let (Some(from), Some(to)) = (from, to) else {
        return true;
    };
    is_reference_subtype(classes, from, to) != Ok(false)
}
