//! The comparisons of types for a call, an assignment, another conversion or the results of two
//! methods, where the lower bound of a captured type variable counts.
//!
//! The type variable of `? super L` is above `L` and below the declared bounds of its type
//! parameter (JLS 25 §4.10.2, §5.1.10). So `L` is a subtype of these bounds, also if its class
//! tells otherwise. The comparison of two classes does not tell this. Here a path of such steps
//! gives the answer, also inside a type argument. If it is not known whether there is one, a "no"
//! becomes a missing answer, so that no other method is selected in its place.

mod chain;

use std::cell::OnceCell;
use std::iter;

use self::chain::{raw_array, raw_type};
use super::{
    MAX_WORK, Paths, Question, Relation, Start, can_be_named, can_have_own_wildcard, captured_form,
    class_use, converts_unchecked, erased, has_lower_bound, has_variable_bound, known_class,
    relation, upper_bounds, wildcard, written_bounds_of,
};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::library::{
    LibraryError, View, arguments_in_scope, bounds_with_types, can_lead_to_raw_type,
    types_of_parameters,
};
use crate::sema::library_member::record_lower_bound;
use crate::sema::subtyping::{class_of, is_interface, is_reference_subtype, parts};
use crate::source_type::{
    ArgumentsId, Capture, CaptureId, Certain, Hidden, Seen, SourceElement, SourceType,
    TypeArgument, TypeArguments, Unknown, UpperType, any_holds, take_work,
};
use crate::types::ClassTable;

/// The types that a call, an assignment, another conversion or a comparison of the results of two
/// methods captures, with the comparisons for it.
pub(in crate::sema) struct CallTypes<'c, 'l> {
    classes: &'c ClassTable<'l>,
    captured: Vec<SourceType>,
    /// The one of these that has the member.
    receiver: Option<SourceType>,
    /// The captures of the receiver whose type variables the types of the methods name.
    of_receiver: Vec<Capture>,
    /// Which captures of the statement count.
    seen: Seen,
    /// The pairs of the captures of these types, of those that they mention, and of those that
    /// mention one of these, and then of the other captures of the statement. For the receiver,
    /// those of its bounds are among them. Those of the declared bounds in the pairs count only
    /// once a path has reached the bound. Beside them, the receiver and each class type among these
    /// types with its captured form.
    pairs: OnceCell<(Pairs, Vec<(SourceType, SourceType)>)>,
}

impl<'c, 'l> CallTypes<'c, 'l> {
    /// For one such use. It captures the type of the `receiver`, the qualifier or the object of a
    /// field, and those of `others`, which are the arguments, the operands, the value and the array
    /// that takes it, or the result that takes the place of another. The types of the members name
    /// type variables of the captures `of_receiver`.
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
            seen: Seen::All,
            pairs: OnceCell::new(),
        }
    }

    pub(in crate::sema) fn seeing(self, seen: Seen) -> Self {
        Self { seen, ..self }
    }

    /// What a type can hide that has parts of `types` as type arguments that are not known.
    pub(in crate::sema) fn hidden_in(&self, types: impl IntoIterator<Item = SourceType>) -> Hidden {
        most_hidden(&Pairs::of_types(self.classes, types, self.seen))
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
        let upper = self.classes.upper(from);
        let is_null = from == SourceType::Null;
        let has_arguments = to_upper.arguments() != TypeArguments::None;
        let mut found =
            if !is_null && has_arguments && is_reference_subtype(self.classes, upper, to_upper)? {
                // The class of `from` can have type arguments that need a path, too.
                let (pairs, start) = self.pairs_for(from);
                let mut question = self.question(pairs);
                match (start.element().0, to.element().0) {
                    // Both erasures are compared already.
                    (SourceElement::Class(from), SourceElement::Class(to)) => {
                        question.of_classes(from, to, to_upper.is_array())?
                    }
                    _ => question.step(start, to),
                }
            } else {
                relation(self.classes, upper, to_upper)?
            };
        if self.can_have_path(from) {
            found = self.with_paths(found, from, to_upper);
        }
        if found.converts() == Ok(true) || !has_arguments {
            return Ok(found);
        }
        if let Some(raw) = raw_array(self.classes, to) {
            let reaches_raw = self.relation(from, raw)?.is_subtype();
            return Ok(found.through_raw_array(reaches_raw));
        }
        if found.converts() == Ok(false) {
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
            // Left open for an array of a class without type parameters of its own, and for type
            // arguments that are not known.
            let can_convert =
                to.is_array() && is_reference_subtype(self.classes, self.classes.upper(from), to)?;
            return Ok(if can_convert {
                Relation::with_open_conversion(Unknown::TypeArguments)
            } else {
                Relation::NO
            });
        }
        let (mut pairs, start) = self.pairs_for(from);
        let is_written = UpperType::of(from).is_none_or(|it| it.intersection().is_some());
        if !is_written && pairs.found.is_empty() && !pairs.has_more_in(self.classes, to.ty()) {
            return Ok(Relation::NO);
        }
        Ok(self
            .search(pairs, start, Ok(false))
            .unchecked_conversion(to.ty()))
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
            let (pairs, start) = self.pairs_for(from);
            if pairs.can_have_path(self.classes, Some(self.classes.upper(from)), false) {
                let mut search = self.search(pairs, start, Ok(false));
                search.own = search.step(start, to);
                found = any_holds([found, search.into_answer(to).0]);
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
        let (known, captured) = self.known_pairs();
        if known.found.is_empty() && captured.iter().any(|it| it.0 == from) {
            return found;
        }
        let (pairs, start) = self.pairs_for(from);
        // The array of a raw type decides how an array converts.
        let can_be_unchecked = to.arguments() != TypeArguments::None && !from.is_array();
        let erasure = Some(self.classes.upper(from));
        if !pairs.can_have_path(self.classes, erasure, can_be_unchecked) {
            return found;
        }
        let of_path = self
            .search(pairs, start, found.is_subtype)
            .relation(to.ty());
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

    /// The search for paths from `from` through the lower bounds of type variables. `pairs` has
    /// those that can be on one, and `own` is the answer without a path.
    fn search(&self, pairs: Pairs, from: SourceType, own: Certain) -> Search<'c, 'l> {
        let mut question = self.question(pairs);
        let from = question.value(from);
        Search::of_question(question, from, own)
    }

    fn question(&self, pairs: Pairs) -> Question<'c, 'l> {
        Question {
            paths: Some(Box::new(Paths::new(pairs))),
            ..Question::new(self.classes)
        }
    }

    /// Whether there can be a pair for a question with `from` on the left. Most calls have none.
    pub(in crate::sema) fn can_have_path(&self, from: SourceType) -> bool {
        !self.captured.is_empty()
            || !self.of_receiver.is_empty()
            || can_have_wildcards(from)
            || !self.classes.types().captures_with_lower_bound().is_empty()
    }

    /// The relation `found` of the results `own` and `other` of two methods, where an unchecked
    /// conversion has to start at `own` itself and lead to a subtype of `other` (JLS 25 §8.4.5,
    /// §5.1.9). If this is not certain, `found` stays, but a "no" becomes open.
    pub(in crate::sema) fn with_own_conversion(
        &self,
        found: Relation,
        own: SourceType,
        other: SourceType,
    ) -> Result<Relation, LibraryError> {
        let classes = self.classes;
        let SourceElement::Class(own_use) = own.element().0 else {
            return Ok(found);
        };
        if !other.has_arguments()
            || !is_reference_subtype(classes, classes.upper(own), classes.upper(other))?
        {
            return Ok(found);
        }
        let is_no_subtype = found.is_subtype() == Ok(false);
        if classes.own_view(own_use)? == View::NotRaw {
            return Ok(if is_no_subtype { Relation::NO } else { found });
        }
        let is_of_one_class = own.erasure(classes) == other.erasure(classes);
        let converts = if is_of_one_class && !own.has_arguments() {
            Ok(true)
        } else {
            converts_unchecked(classes, own, other)?
        };
        // A lower bound of the call could make a type that `own` converts to a subtype.
        let has_pairs = || !self.known_pairs().0.found.is_empty();
        Ok(match converts {
            Ok(true) => Relation {
                converts: Ok(true),
                ..found
            },
            Ok(false) if is_no_subtype && !has_pairs() => Relation::NO,
            Err(reason) if found == Relation::NO => Relation::with_open_conversion(reason),
            _ => found,
        })
    }

    /// The value of `pairs`.
    fn known_pairs(&self) -> &(Pairs, Vec<(SourceType, SourceType)>) {
        self.pairs.get_or_init(|| {
            let mut pairs = Pairs::none();
            pairs.seen = self.seen;
            let captures = self.of_receiver.iter().map(|&it| Open::Capture(it));
            pairs.add_open(self.classes, captures.collect());
            let mut captured = Vec::new();
            for &ty in &self.captured {
                if Some(ty) == self.receiver || matches!(ty, SourceType::Class(..)) {
                    captured.push((ty, pairs.capture(self.classes, ty)));
                } else {
                    pairs.add_mentioned(self.classes, ty);
                }
            }
            pairs.add_unconnected(self.classes);
            (pairs, captured)
        })
    }

    /// The pairs for a question with `from` on the left, and the captured form of `from`.
    fn pairs_for(&self, from: SourceType) -> (Pairs, SourceType) {
        let (pairs, captured) = self.known_pairs();
        let mut pairs = pairs.clone();
        pairs.work = MAX_WORK;
        // The supertypes of this type are asked for. For a class this needs only its capture, but
        // for an array also that of its component (JLS 25 §4.10.3), and for a type variable those
        // of its bounds.
        let known = captured.iter().find(|it| it.0 == from);
        let start = match known {
            Some(&(_, form)) => form,
            None => pairs.capture(self.classes, from),
        };
        (pairs, start)
    }
}

/// The search for a path from one type to another one.
pub(super) struct Search<'c, 'l> {
    classes: &'c ClassTable<'l>,
    /// Compares the steps. Its pairs are those that a path can use, here and inside a type
    /// argument: those of the call, and of the bounds that a path has reached.
    question: Question<'c, 'l>,
    from: Start,
    /// The declared bounds that a path has reached, by the position of their pairs, with their own
    /// captures. A question inside this one has a search of its own, which captures them again.
    reached: FxHashMap<usize, SourceType>,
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
    pub(super) fn of_question(question: Question<'c, 'l>, from: Start, own: Certain) -> Self {
        Self {
            classes: question.classes,
            question,
            from,
            reached: FxHashMap::default(),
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
        let has_more = self
            .question
            .with_pairs(|classes, pairs| pairs.has_more_in(classes, ty));
        has_more.expect("a search has pairs")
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
        let is_unknown = |pair: &Pair| matches!(pair, Pair::Unknown(_));
        self.pairs().found.iter().any(is_unknown)
            // Else this finds what the search for a certain path has found.
            || (self.has_open_step || self.pairs().has_unconnected())
                && self.follow(to, Use::Subtype, is_possible)
            || self.pairs().found.iter().any(is_unknown)
    }

    fn relation(mut self, to: SourceType) -> Relation {
        // No chain of types without arrays leads to an array.
        self.needs_chains = !to.is_array();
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
                if self.needs_chains {
                    self.add_to_chains(self.from, to, true);
                }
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
        // The type at the start, the declared bounds that a path has reached, and the arrays that
        // bound these.
        let mut reached = vec![self.from];
        self.add_array_bounds(&mut reached);
        let largest = |types: &[Start]| types.iter().map(|it| it.ty.dims()).max().unwrap_or(0);
        let dims_at_start = largest(&reached);
        // By how many dimensions the arrays that bound a reached type variable are larger than it.
        let mut dims_of_bounds = 0;
        if raw_type.is_none() && connects(self.own) {
            return true;
        }
        // How many of them do not lead to `to`.
        let mut compared = reached.len();
        let mut has_changed = true;
        while has_changed {
            has_changed = false;
            // No unchecked conversion leads through the components yet.
            let deepest = match used_as {
                Use::Subtype => largest(&reached),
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
                    is_connected,
                } = pair
                else {
                    continue;
                };
                let Some(count) = step.compared else {
                    continue;
                };
                let mut types = reached.iter().skip(count).rev();
                let is_step = types.any(|&start| match raw_type {
                    Some(_) => is_connected && self.has_chain(start, lower, to),
                    None => start
                        .ty
                        .component(depth)
                        .filter(|it| !matches!(it, SourceType::Primitive(_)))
                        .is_some_and(|it| {
                            let found = self.step(it, lower);
                            connects(match found {
                                Ok(true) if !is_connected => Err(Unknown::LowerBound),
                                _ => found,
                            })
                        }),
                });
                if !is_step {
                    step.compared = Some(reached.len());
                    continue;
                }
                step.compared = None;
                let position = step.pair;
                let dims = dims_at_start.saturating_add(dims_of_bounds);
                if !self.is_within_limit(upper, depth, dims, to) {
                    self.pairs_mut().add_unknown();
                    continue;
                }
                let (upper, has_grown) = self.reach(position, upper, is_within);
                let Ok(above) = upper.array(depth) else {
                    self.pairs_mut().add_unknown();
                    continue;
                };
                let before = reached.len();
                reached.push(above);
                self.add_array_bounds(&mut reached);
                dims_of_bounds = dims_of_bounds.max(largest(&reached[before..]) - above.ty.dims());
                has_changed = true;
                if let Some(raw_type) = raw_type {
                    if self.has_chain(above, raw_type, to) {
                        return true;
                    }
                    continue;
                }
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

    /// Add the arrays that bound the last type of `reached` if that is a type variable or an array
    /// of one, as a path can lead between their components (JLS 25 §4.10.3). Its other bounds have
    /// no steps that it does not have.
    fn add_array_bounds(&mut self, reached: &mut Vec<Start>) {
        let mut open: Vec<Start> = reached.last().copied().into_iter().collect();
        while let Some(start) = open.pop() {
            // The step from the type variable leaves the answer open if they are not known.
            let bounds = self.question.bounds_of(start.ty).into_iter().flatten();
            let bounds: Vec<_> = bounds.collect();
            for bound in bounds {
                let types = self.question.least_starts(bound).unwrap_or_default();
                for found in types {
                    if found.ty.dims() > start.ty.dims() {
                        reached.push(found);
                    }
                    // An array of a type variable can have such bounds behind it.
                    if self.question.has_bounds(found.ty) {
                        open.push(found);
                    }
                }
            }
        }
    }

    /// Whether `connects` holds for the step to `to` from one of the types that a path has reached,
    /// after the first `compared` ones.
    fn leads_to(
        &mut self,
        to: SourceType,
        reached: &[Start],
        compared: usize,
        connects: fn(Certain) -> bool,
    ) -> bool {
        for (position, &start) in reached.iter().enumerate().skip(compared) {
            let found = self.step(start.ty, to);
            if position == 0 {
                self.own = found;
            }
            if connects(found) {
                return true;
            }
            if position > 0 && self.needs_chains {
                self.add_to_chains(start, to, false);
            }
        }
        false
    }

    /// The declared bound `upper` of the pair at `position`, which a path has reached, with its
    /// capture, and whether there are more pairs now. Those of the bound are added if its wildcards
    /// count.
    fn reach(&mut self, position: usize, upper: SourceType, is_within: Certain) -> (Start, bool) {
        let start = |ty| Start {
            written: Some(upper),
            ty,
        };
        if let Some(&ty) = self.reached.get(&position) {
            return (start(ty), false);
        }
        let before = self.pairs().found.len();
        let captured = if is_within == Ok(false) {
            self.question.capture_with_pairs(upper)
        } else {
            if is_within.is_err() && self.has_more_in(upper) {
                self.pairs_mut().add_unknown();
            }
            self.question.capture_without_pairs(upper)
        };
        self.reached.insert(position, captured);
        let has_grown = is_within == Ok(false) && self.pairs().found.len() > before;
        // What the path has reached is not new for a question that repeats this one. It can name
        // type variables of this capture, so it need not have an equal one.
        if let Some(paths) = &mut self.question.paths {
            let mark = paths.pairs.mark();
            if let Some(open) = paths.open.last_mut() {
                open.counted = mark;
            }
        }
        (start(captured), has_grown)
    }

    /// Whether a step leads from `from` to its supertype `to`.
    fn step(&mut self, from: SourceType, to: SourceType) -> Certain {
        let found = self.question.step(from, to).is_subtype();
        self.has_open_step |= found.is_err();
        found
    }

    /// Whether the array of `upper` with `depth` dimensions more has not many more dimensions than
    /// the types of the question and of the pairs: a path could lead to ever larger arrays.
    /// `more_dims` are those of the types at the start, and those that the arrays which bound a
    /// type variable add.
    fn is_within_limit(&self, upper: SourceType, depth: u8, more_dims: u8, to: SourceType) -> bool {
        let dims = self.pairs().found.iter().map(|pair| match pair {
            Pair::Known { lower, upper, .. } => lower.dims().max(upper.dims()),
            Pair::Unknown(_) => 0,
        });
        let most = dims.fold(to.dims(), u8::max);
        let most = most.saturating_add(more_dims).saturating_add(1);
        upper.dims().saturating_add(depth) <= most
    }

    /// Whether an array of a raw type can be before an unchecked conversion to `to`. That is not
    /// decided here, but `CallTypes::relation` decides it for most arrays.
    fn has_array_before(&self, to: SourceType) -> bool {
        let is_array = |pair: &Pair| match pair {
            Pair::Known { lower, upper, .. } => lower.is_array() || upper.is_array(),
            Pair::Unknown(_) => false,
        };
        to.has_arguments()
            && (self.from.ty.is_array() || to.is_array() || self.pairs().found.iter().any(is_array))
    }
}

/// Whether an unchecked conversion can lead from the raw type of the bound `ty` to a subtype of it
/// with other type arguments (JLS 25 §5.1.9, §5.3): it is raw or has a wildcard, or its class file
/// or type arguments do not tell.
fn can_convert_unchecked(classes: &ClassTable<'_>, ty: SourceType) -> bool {
    own_view(classes, ty) != View::NotRaw || can_have_own_wildcard(classes, ty)
}

/// Whether an unchecked conversion can follow after `ty` or one of its supertypes, or this is not
/// known. A type variable has those of its bounds, and no step through a lower bound counts here.
/// Without one, no conversion follows after a type with type arguments (JLS 25 §5.2, §5.3). A
/// supertype of an array does not count, because the array of the raw type decides how it converts.
pub(super) fn can_be_before_unchecked(
    classes: &ClassTable<'_>,
    ty: SourceType,
    left: &mut usize,
) -> bool {
    let mut types = vec![ty];
    if add_bounds(classes, &mut types, 0, left).is_err() {
        return true;
    }
    without_bounds(classes, &types).into_iter().any(|ty| {
        let class = UpperType::of(ty).and_then(class_of);
        let leads_to_raw_type = |class| {
            let types = classes.read(class).and_then(|()| classes.supertypes(class));
            types.map_or(true, can_lead_to_raw_type)
        };
        let has_others = ty.arguments() == TypeArguments::None && !ty.is_array();
        can_convert_unchecked(classes, ty) || has_others && class.is_none_or(leads_to_raw_type)
    })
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
/// first is a subtype of the second, or an unchecked conversion can follow after the second or a
/// supertype of it.
#[derive(Clone, Copy)]
enum Pair {
    Known {
        lower: SourceType,
        upper: SourceType,
        /// Whether the lower bound is a subtype of the declared one without this pair, too. The
        /// wildcards of the declared one do not count then, but an unchecked conversion can follow
        /// after it or a supertype of it.
        is_within: Certain,
        /// Whether the types of the question lead to the capture. The specification does not say
        /// whether another one in the expression counts, so a step through it is open.
        is_connected: bool,
    },
    /// Stands for all pairs that the search does not find, because of types that hide this.
    Unknown(Hidden),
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
            Pair::Unknown(_) => None,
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
    /// The captured types whose pairs, if they have some, are among `found`.
    visited: Vec<Capture>,
    /// The captured bounds of the type variables and parts of the intersection types that were
    /// added.
    bounds: Vec<(SourceType, Vec<Result<Start, Unknown>>)>,
    /// The number of `bounds` before those of the question that is asked. Each question captures
    /// the bounds again.
    bounds_before: usize,
    /// The number of the last type that the search has captured.
    captures: u32,
    /// That of the last type that a comparison has captured, here or in the question that has these
    /// pairs. The types can name its type variables.
    pub(super) comparisons: u32,
    extent: Extent,
    /// Whether the captures that are added are connected with the types of the question.
    is_connected: bool,
    seen: Seen,
    /// The work that is left for the search.
    work: usize,
}

/// The state of the lists in the pairs at one time.
#[derive(Clone, Copy)]
pub(super) struct Mark {
    found: usize,
    visited: usize,
    bounds: usize,
    bounds_before: usize,
}

impl Pairs {
    /// No pairs yet, for a comparison that follows the paths of the types which it captures.
    pub(super) fn none() -> Self {
        Self::new(Extent::Reached)
    }

    /// The pairs of the captures of `types`.
    fn of_types(
        classes: &ClassTable<'_>,
        types: impl IntoIterator<Item = SourceType>,
        seen: Seen,
    ) -> Self {
        let mut pairs = Self::new(Extent::All);
        pairs.seen = seen;
        for ty in types {
            pairs.add(classes, ty);
        }
        pairs
    }

    /// The pairs of `capture`, of those that it mentions, and of those that mention it.
    pub(super) fn of_capture(classes: &ClassTable<'_>, capture: Capture) -> Self {
        let mut pairs = Self::new(Extent::All);
        pairs.add_open(classes, vec![Open::Capture(capture)]);
        pairs
    }

    pub(super) fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    fn new(extent: Extent) -> Self {
        Self {
            extent,
            is_connected: true,
            seen: Seen::All,
            found: Vec::new(),
            visited: Vec::new(),
            bounds: Vec::new(),
            bounds_before: 0,
            captures: 0,
            comparisons: 0,
            work: MAX_WORK,
        }
    }

    pub(super) fn mark(&self) -> Mark {
        Mark {
            found: self.found.len(),
            visited: self.visited.len(),
            bounds: self.bounds.len(),
            bounds_before: self.bounds_before,
        }
    }

    /// Begin a question inside the one that is asked. The mark that `reset` needs to end it.
    pub(super) fn start_question(&mut self) -> Mark {
        let mark = self.mark();
        self.bounds_before = mark.bounds;
        mark
    }

    /// Forget what was added since `mark`.
    pub(super) fn reset(&mut self, mark: Mark) {
        self.found.truncate(mark.found);
        self.visited.truncate(mark.visited);
        self.bounds.truncate(mark.bounds);
        self.bounds_before = mark.bounds_before;
    }

    /// Whether a comparison with these pairs follows paths. Else a "no" that one can change stays
    /// open.
    pub(super) fn are_followed(&self) -> bool {
        self.extent == Extent::Reached
    }

    /// Whether each type that was added since `mark` has the class and the type arguments of one
    /// from before. The pairs are then the same up to the names of the new type variables: an added
    /// type that mentioned one of these would have no equal one from before. A question can name
    /// one of these on the right, from a bound whose pairs do not count or are unknown.
    pub(super) fn has_only_copies_since(&self, mark: Mark) -> bool {
        let (before, since) = self.visited.split_at(mark.visited);
        let has_copy = |it: &Capture| before.iter().any(|other| is_same_type(it, other));
        since.iter().all(has_copy)
    }

    /// The captured bounds of the type variable that `ty` is or has as element, or the parts of an
    /// intersection type, if the question that is asked has added its pairs.
    pub(super) fn bounds_of(&self, ty: SourceType) -> Option<&[Result<Start, Unknown>]> {
        let element = without_dims(ty);
        let mut bounds = self.bounds[self.bounds_before..].iter();
        let found = bounds.find(|it| it.0 == element);
        found.map(|it| it.1.as_slice())
    }

    /// Add the pairs of `ty` for a question with it on the left, whose paths are followed. Returns
    /// it with the type variables of its own capture, if one of them `can_be_named`.
    pub(super) fn capture(&mut self, classes: &ClassTable<'_>, ty: SourceType) -> SourceType {
        if !can_have_pairs(classes, ty) {
            return ty;
        }
        let id = CaptureId::Search(self.captures + 1);
        if can_be_named(classes, ty)
            && let Some((capture, form)) = captured_form(classes, ty, id)
        {
            self.captures += 1;
            self.add_open(classes, vec![Open::Capture(capture)]);
            return form;
        }
        let variable = classes.types().captured_variable(ty);
        let is_intersection = UpperType::of(ty).is_some_and(|it| it.intersection().is_some());
        if variable.is_none() && !is_intersection {
            self.add(classes, ty);
            return ty;
        }
        if self.bounds_of(ty).is_some() {
            return ty;
        }
        if let Some((capture, _)) = variable {
            self.add_open(classes, vec![Open::Capture(capture)]);
        }
        let position = self.bounds.len();
        let element = without_dims(ty);
        // The bounds of malformed signatures can form a cycle.
        self.bounds.push((element, vec![Err(Unknown::Limit)]));
        let bounds = written_bounds_of(classes, element, &mut self.work);
        let bounds = bounds.into_iter().map(|bound| match bound {
            Ok(written) => Ok(Start {
                written: Some(written),
                ty: self.capture(classes, written),
            }),
            Err(reason) => {
                self.add_unknown();
                Err(reason)
            }
        });
        let bounds = bounds.collect();
        self.bounds[position].1 = bounds;
        ty
    }

    /// Take over the work and the numbers that `used`, a copy for an inner question, has left.
    pub(super) fn continue_from(&mut self, used: &Self) {
        self.work = used.work;
        self.captures = used.captures;
    }

    /// Add the pairs of the other captures of the statement. Equal ones bring the same steps.
    fn add_unconnected(&mut self, classes: &ClassTable<'_>) {
        self.is_connected = false;
        let recorded = classes.types().captures_with_lower_bound();
        let seen = self.seen;
        for recorded in recorded.iter().filter(|it| it.is_seen(seen)) {
            match recorded.known {
                Ok(capture) if self.visited.iter().any(|it| is_same_type(it, &capture)) => {}
                Ok(capture) => self.add_open(classes, vec![Open::Capture(capture)]),
                Err(hidden) => self.add_hidden(hidden),
            }
        }
        self.is_connected = true;
    }

    fn has_unconnected(&self) -> bool {
        let is_unconnected = |it: &Pair| {
            matches!(
                it,
                Pair::Known {
                    is_connected: false,
                    ..
                }
            )
        };
        self.found.iter().any(is_unconnected)
    }

    /// Whether the capture of `ty` has pairs that are not among these.
    fn has_more_in(&mut self, classes: &ClassTable<'_>, ty: SourceType) -> bool {
        let mark = self.mark();
        self.capture(classes, ty);
        let has_more = self.found.len() > mark.found;
        self.reset(mark);
        has_more
    }

    /// The lower bounds of the pairs that are known.
    fn lower_bounds(&self) -> impl Iterator<Item = SourceType> {
        self.found.iter().filter_map(|pair| match *pair {
            Pair::Known { lower, .. } => Some(lower),
            Pair::Unknown(_) => None,
        })
    }

    /// Whether these pairs can lead from `ty` to a class or array type that its bounds or parts do
    /// not tell.
    fn lead_to_other_class(
        &self,
        classes: &ClassTable<'_>,
        ty: SourceType,
    ) -> Result<bool, Unknown> {
        let mut left = MAX_WORK;
        let mut starts = vec![ty];
        add_bounds(classes, &mut starts, 0, &mut left)?;
        for &start in &starts {
            if self.lead_from(classes, start, &starts, &mut left)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether these pairs can lead from `start` to a class or array type that `starts` do not
    /// tell: none of them is certainly a subtype of it by its class, and the class of `start` is
    /// not a proper subclass, which stays the most specific one (JLS 25 §4.9).
    fn lead_from(
        &self,
        classes: &ClassTable<'_>,
        start: SourceType,
        starts: &[SourceType],
        left: &mut usize,
    ) -> Result<bool, Unknown> {
        let mut reached = vec![start];
        let mut next = 0;
        while let Some(&from) = reached.get(next) {
            next += 1;
            // The class of a lower bound within the declared one tells that bound.
            for pair in self.found.iter().filter(|it| !it.is_within()) {
                let (lower, upper) = match *pair {
                    Pair::Known { lower, upper, .. } => (lower, upper),
                    Pair::Unknown(Hidden::Nothing | Hidden::Enclosing) => continue,
                    Pair::Unknown(Hidden::LowerBound) => return Err(Unknown::LowerBound),
                };
                take_work(left)?;
                // Between arrays the step is that of their components (JLS 25 §4.10.3).
                for dims in 0..=from.dims() {
                    let (lower, upper) = (lower.array(dims)?, upper.array(dims)?);
                    if !can_be_below(classes, from, lower) || reached.contains(&upper) {
                        continue;
                    }
                    let first = reached.len();
                    reached.push(upper);
                    add_bounds(classes, &mut reached, first, left)?;
                    for ty in without_bounds(classes, &reached[first..]) {
                        let erasure = known_erasure(classes, ty).ok_or(Unknown::ClassFile)?;
                        let is_interface = !erasure.is_array()
                            && class_of(erasure).is_some_and(|it| is_interface(classes, it));
                        // The class can be the same with other type arguments.
                        let mut told = without_bounds(classes, starts).into_iter();
                        if !is_interface
                            && !is_proper_subclass(classes, start, erasure)
                            && !told.any(|it| is_certain_subtype(classes, it, ty))
                        {
                            return Ok(true);
                        }
                    }
                }
            }
        }
        Ok(false)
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

    /// Add the pairs of the captures that the type `ty` of an expression mentions. An array and a
    /// type variable are not captured themselves (JLS 25 §5.1.10), and nothing asks for the
    /// supertypes of the component or of the bounds here. Other types add all their pairs.
    fn add_mentioned(&mut self, classes: &ClassTable<'_>, ty: SourceType) {
        let mentioned = match (ty.arguments(), classes.types().captured_variable(ty)) {
            (_, Some((capture, _))) => vec![Open::Capture(capture)],
            (TypeArguments::Known(arguments), _) => self.mentioned_in(classes, arguments),
            _ => return self.add(classes, ty),
        };
        self.add_open(classes, mentioned);
    }

    /// Add the pairs of a type whose supertypes count: of its capture, of those that this mentions
    /// or that mention it, of the bounds of a type variable, and of the bounds in the pairs if
    /// `extent` includes them. The bounds can have ever larger types. If that is too much work, a
    /// pair of unknown types stands for the others.
    pub(super) fn add(&mut self, classes: &ClassTable<'_>, ty: SourceType) {
        self.add_open(classes, vec![Open::Type(ty)]);
    }

    fn add_open(&mut self, classes: &ClassTable<'_>, mut open: Vec<Open>) {
        let table = classes.types();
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
                        self.add_hidden(hidden);
                        continue;
                    }
                    (Some(class), TypeArguments::Known(arguments)) => {
                        self.captures += 1;
                        let capture = Capture {
                            id: CaptureId::Search(self.captures),
                            class,
                            arguments,
                        };
                        // The names of the type variables matter only to a path.
                        let mut visited = self.visited.iter();
                        if visited.any(|it| is_same_type(it, &capture)) {
                            continue;
                        }
                        capture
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
            if self.visited.contains(&capture) {
                continue;
            }
            let Some(work) = self.work.checked_sub(1) else {
                self.add_unknown();
                return;
            };
            self.work = work;
            open.extend(self.mentioned_in(classes, capture.arguments));
            // The comparison of a lower bound with a declared one asks what holds without the
            // variable that has both. Captures that mention this one can lead through it.
            if self.extent != Extent::OfBound {
                let above = table.captures_that_mention(&capture, self.seen).into_iter();
                open.extend(above.map(Open::Capture));
            }
            let levels = table.arguments(capture.arguments);
            if has_lower_bound(&levels) {
                self.add_capture(classes, &capture, &mut open);
            }
            self.visited.push(capture);
        }
    }

    /// The captures that `arguments` mention. If they hide one with a lower bound, a pair of
    /// unknown types is added for it.
    fn mentioned_in(&mut self, classes: &ClassTable<'_>, arguments: ArgumentsId) -> Vec<Open> {
        let table = classes.types();
        self.add_hidden(table.hidden_in_arguments(arguments));
        let captures = table.captures_in(arguments).into_iter();
        captures.map(Open::Capture).collect()
    }

    /// Add a pair of unknown types, which stands for all that the search does not find.
    fn add_unknown(&mut self) {
        self.add_hidden(Hidden::LowerBound);
    }

    /// Add a pair of unknown types for types that hide `hidden`.
    fn add_hidden(&mut self, hidden: Hidden) {
        if hidden != Hidden::Nothing {
            self.found.push(Pair::Unknown(hidden));
        }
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
                // Without the bounds, the pairs of their types are not known either.
                self.add_unknown();
                return;
            };
            for bound in bounds {
                // `Object` needs no class file of the lower bound.
                if known_erasure(classes, bound) == Some(UpperType::object()) {
                    continue;
                }
                // The step to a bound that is certain exists without the type variable, too, so the
                // wildcards in it do not count. An unchecked conversion can follow after the bound
                // or a supertype of it, without the types between the bounds.
                let is_within = self.is_own_subtype(classes, lower, bound);
                let is_same = lower == bound && bound.arguments() == TypeArguments::None;
                if is_within == Ok(true)
                    && (is_same || !can_be_before_unchecked(classes, bound, &mut self.work))
                {
                    continue;
                }
                self.found.push(Pair::Known {
                    lower,
                    upper: bound,
                    is_within,
                    is_connected: self.is_connected,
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
            captures: self.captures,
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
        let mut of_pairs = 0;
        if let Some(paths) = question.paths {
            self.captures = paths.pairs.captures;
            of_pairs = self.work - paths.pairs.work;
        }
        self.work = question.work.saturating_sub(of_pairs);
        found
    }
}

/// Whether the capture of `ty`, or one that `ty` mentions, can have pairs.
fn can_have_pairs(classes: &ClassTable<'_>, ty: SourceType) -> bool {
    match (ty.element().0, ty.arguments()) {
        (SourceElement::Class(_), TypeArguments::None) => false,
        (SourceElement::Class(_), TypeArguments::Known(arguments)) => {
            can_be_named(classes, ty) || classes.types().can_mention_captures(arguments)
        }
        _ => true,
    }
}

/// Whether both are captures of one type.
fn is_same_type(a: &Capture, b: &Capture) -> bool {
    (a.class, a.arguments) == (b.class, b.arguments)
}

/// `ty`, or the type variable that it has as element.
fn without_dims(ty: SourceType) -> SourceType {
    match ty.element() {
        (SourceElement::Variable(variable), _) => SourceType::Variable(variable),
        _ => ty,
    }
}

/// What a type can hide that has parts of `types` as type arguments that are not known.
pub(in crate::sema) fn hidden_in(
    classes: &ClassTable<'_>,
    types: impl IntoIterator<Item = SourceType>,
) -> Hidden {
    most_hidden(&Pairs::of_types(classes, types, Seen::All))
}

fn most_hidden(pairs: &Pairs) -> Hidden {
    let hidden = pairs.found.iter().map(|it| match *it {
        Pair::Known { .. } => Hidden::LowerBound,
        Pair::Unknown(hidden) => hidden,
    });
    hidden.max().unwrap_or(Hidden::Nothing)
}

/// Whether one of `types` can be a subtype of the lower bound of a type variable of their captures
/// or of another one that is `seen`. It then has supertypes that its class does not tell (JLS 25
/// §4.10.2).
pub(in crate::sema) fn can_be_below_lower_bound(
    classes: &ClassTable<'_>,
    types: [SourceType; 2],
    seen: Seen,
) -> bool {
    // Two operands of the same type give it (JLS 25 §15.25.3), but each capture makes a new one.
    let [ty, other] = types;
    if ty == other && !can_have_own_wildcard(classes, ty) {
        return false;
    }
    let mut pairs = Pairs::of_types(classes, types, seen);
    pairs.add_unconnected(classes);
    let is_below = |ty| pairs.can_have_path(classes, Some(classes.upper(ty)), false);
    types.into_iter().any(is_below)
}

/// Whether a lower bound can lead from `ty`, a type variable of a capture or an intersection type,
/// to a class or array type that its bounds or parts do not tell. The value then has the members of
/// that type (JLS 25 §4.9, §4.10.2). The captures of the statement that are `seen` count.
pub(in crate::sema) fn can_reach_other_class(
    classes: &ClassTable<'_>,
    ty: SourceType,
    seen: Seen,
) -> bool {
    if !ty.has_members_of_bounds() {
        return false;
    }
    let mut pairs = Pairs::of_types(classes, [ty], seen);
    pairs.add_unconnected(classes);
    !pairs.is_empty() && pairs.lead_to_other_class(classes, ty).unwrap_or(true)
}

/// Whether an object that is no instance of the erasure of `ty` can have this type, because `ty` is
/// a type variable of a capture or an array of one, and a path leads to it, or to a type variable
/// above it, from a lower bound whose class is outside. An open answer counts as "yes", because the
/// type then does not tell the class. Records the lower bounds of these type variables.
pub(in crate::sema) fn permits_other_classes(classes: &ClassTable<'_>, ty: SourceType) -> bool {
    if classes.types().captured_variable(ty).is_none() {
        return false;
    }
    let types = CallTypes::new(classes, None, Vec::new(), iter::once(ty));
    let (pairs, _) = types.known_pairs();
    // A path begins at the lower bound of a pair. The classes tell the step of one that is within.
    let mut outside = pairs.found.iter().filter(|it| !it.is_within()).peekable();
    if outside.peek().is_none() {
        return false;
    }
    let Ok(variables) = variables_from(classes, ty) else {
        return true;
    };
    for &variable in &variables {
        if record_lower_bound(classes, variable).is_err() {
            return true;
        }
    }
    let upper = classes.upper(ty);
    outside.any(|pair| {
        let (Pair::Known { lower, .. }, Some(erasure)) = (*pair, pair.lower(classes)) else {
            return true;
        };
        // A path can lead from the lower bound or, between the components, from an array of it. The
        // bound of a type variable can be an array, too.
        (0..=upper.dims()).any(|dims| {
            let (Ok(lower), Ok(erasure)) = (lower.array(dims), erasure.array(dims)) else {
                return true;
            };
            is_reference_subtype(classes, erasure, upper) != Ok(true)
                && variables.iter().any(|&variable| {
                    let found = types.relation(lower, variable);
                    found.map_or(true, |it| it.is_subtype() != Ok(false))
                })
        })
    })
}

/// Add to `types` the bounds and parts of those from `first` on, and of these in turn.
fn add_bounds(
    classes: &ClassTable<'_>,
    types: &mut Vec<SourceType>,
    first: usize,
    left: &mut usize,
) -> Result<(), Unknown> {
    let mut next = first;
    while let Some(&ty) = types.get(next) {
        next += 1;
        let element = SourceType::with_dims(ty.element().0, 0);
        for bound in written_bounds_of(classes, element, left) {
            let bound = bound?.array(ty.dims())?;
            if !types.contains(&bound) {
                types.push(bound);
            }
        }
    }
    Ok(())
}

/// Those of `types` that are neither type variables nor intersection types, nor arrays of them.
fn without_bounds(classes: &ClassTable<'_>, types: &[SourceType]) -> Vec<SourceType> {
    let has_bounds = |it: SourceType| {
        classes.types().captured_variable(it).is_some()
            || UpperType::of(it).is_some_and(|it| it.intersection().is_some())
    };
    types
        .iter()
        .copied()
        .filter(|&it| !has_bounds(it))
        .collect()
}

/// Whether `ty`, which is no type variable, has another class than `erasure`, and one that is
/// certainly a subclass of it.
fn is_proper_subclass(classes: &ClassTable<'_>, ty: SourceType, erasure: UpperType) -> bool {
    known_erasure(classes, ty)
        .is_some_and(|it| it != erasure && is_reference_subtype(classes, it, erasure) == Ok(true))
}

fn is_certain_subtype(classes: &ClassTable<'_>, ty: SourceType, other: SourceType) -> bool {
    let (Some(from), Some(to)) = (UpperType::of(ty), UpperType::of(other)) else {
        return false;
    };
    relation(classes, from, to).is_ok_and(|it| it.is_subtype() == Ok(true))
}

/// Whether `ty` can be a subtype of the lower bound `lower` by its class. Only the variable itself
/// is below a type variable that has no lower bound.
fn can_be_below(classes: &ClassTable<'_>, ty: SourceType, lower: SourceType) -> bool {
    let variable = classes.types().captured_variable(lower);
    if let Some((capture, position)) = variable
        && !matches!(
            wildcard(classes, &capture, position),
            Ok(TypeArgument::Super(_)) | Err(_)
        )
    {
        return ty == lower;
    }
    if classes.types().captured_variable(ty).is_some() {
        return false;
    }
    fits(
        classes,
        known_erasure(classes, ty),
        known_erasure(classes, lower),
    )
}

/// `ty`, a type variable of a capture or an array of one, and those that are above it because one
/// has the next one as its upper bound.
fn variables_from(classes: &ClassTable<'_>, ty: SourceType) -> Result<Vec<SourceType>, Unknown> {
    let mut found = vec![ty];
    add_bounds(classes, &mut found, 0, &mut { MAX_WORK })?;
    found.retain(|&it| classes.types().captured_variable(it).is_some());
    Ok(found)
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
