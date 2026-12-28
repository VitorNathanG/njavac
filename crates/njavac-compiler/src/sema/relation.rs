//! How reference types convert to types with type arguments (JLS 25 §4.5.1, §4.10.2, §5.1.9).

mod call_types;

pub(super) use self::call_types::{CallTypes, can_be_below_lower_bound, hidden_in};
use self::call_types::{Mark, Pairs, Search, known_erasure};
use super::library_member::{NoType, TypeError};
use super::subtyping::{class_of, is_interface, is_reference_subtype, parts, unboxed_type};
use crate::library::{
    LibraryError, Supertype, View, arguments_in_scope, arguments_of_supertype, bounds_of_parameter,
    is_simple_capture, position_in_scope, types_in_supertype, types_of_parameters,
};
use crate::source_type::{
    Capture, CaptureId, Certain, ClassType, ClassUse, Hidden, SourceElement, SourceType,
    Substitution, TypeArgument, TypeArguments, Unknown, UpperType, Variable, all_hold, any_holds,
    arguments_of, both, known_if, paired, take_work,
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
    /// Whether it is a subtype, or an unchecked conversion of a raw type leads to one.
    converts: Certain,
}

impl Relation {
    pub(super) const SUBTYPE: Self = Self::of_subtype(Ok(true));
    /// No subtype, but an unchecked conversion of a raw type leads to one.
    pub(super) const UNCHECKED: Self = Self {
        is_subtype: Ok(false),
        converts: Ok(true),
    };
    pub(super) const NO: Self = Self::of_subtype(Ok(false));

    /// The relation if only a subtype converts.
    const fn of_subtype(is_subtype: Certain) -> Self {
        Self {
            is_subtype,
            converts: is_subtype,
        }
    }

    const fn unknown(reason: Unknown) -> Self {
        Self::of_subtype(Err(reason))
    }

    /// That of a type that converts, but it is not known whether it is a subtype.
    const fn converting(reason: Unknown) -> Self {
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
    relation_in(classes, from, to, &|| None)
}

/// `relation` with the paths that count for a comparison of type arguments, if it has some.
fn relation_in(
    classes: &ClassTable<'_>,
    from: UpperType,
    to: UpperType,
    paths: &dyn Fn() -> Option<Box<Paths>>,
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
    relation_to_arguments(classes, from, to, paths)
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
    paths: &dyn Fn() -> Option<Box<Paths>>,
) -> Result<Relation, LibraryError> {
    let of_class = |ty: UpperType| {
        let class = class_of(ty).expect("a class or an array of one can have type arguments");
        class_use(class, ty.ty())
    };
    let of_part = |part: UpperType| {
        let mut question = Question {
            paths: paths(),
            ..Question::new(classes)
        };
        question.of_classes(of_class(part), of_class(to), Left::Other)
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
/// §5.1.9), for the results of two methods. The erasure of `own` is a subtype of that of `other`,
/// which has type arguments. If both are of one class, `own` has some, too.
pub(super) fn converts_unchecked(
    classes: &ClassTable<'_>,
    own: SourceType,
    other: SourceType,
) -> Result<Certain, LibraryError> {
    let mut question = Question {
        paths: Some(Box::new(Paths::new(Pairs::of_type(classes, own)))),
        ..Question::new(classes)
    };
    let found = question.converts_unchecked(own, other)?;
    let has_path = || {
        let paths = question.paths.as_ref();
        paths.is_some_and(|it| {
            it.pairs
                .can_have_path(classes, known_erasure(classes, own), true)
        })
    };
    Ok(if found == Ok(false) && has_path() {
        Err(Unknown::LowerBound)
    } else {
        found
    })
}

/// The bounds that give a value the type of a captured type variable (JLS 25 §4.4, §4.9): one, or
/// several that an intersection type has. No intersection type can have two classes, or bounds that
/// give one supertype different type arguments. If one of several is a wrapper class, the value
/// would be unboxed, which is unsupported.
pub(super) fn bounds_of_value(
    classes: &ClassTable<'_>,
    capture: &Capture,
    position: usize,
) -> Result<Vec<SourceType>, TypeError> {
    let mut question = Question::new(classes);
    let bounds = question.least_bounds(capture, position)?;
    if bounds.len() > 1 {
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
            if !question.agree_on_supertypes([bound, other])?? {
                return Err(NoType::Unsupported.into());
            }
        }
    }
    Ok(bounds)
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
    let bounds = Question::new(classes).written_bounds(capture, position)?;
    // Each reference passes for one of an interface (JVMS 25 §4.10.1.2).
    let takes_all = class_of(declared).is_some_and(|it| {
        is_interface(classes, it) && UpperType::erased(it).array(dims) == Ok(declared)
    });
    for bound in bounds {
        let Some(class) = erased(classes, bound)??.as_class() else {
            return Err(NoType::Unsupported.into());
        };
        let erasure = UpperType::from(class).array(dims)?;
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

/// The paths through lower bounds that count for a comparison.
#[derive(Clone)]
struct Paths {
    /// Those that a path can use: at the start those of the types in the question, then also those
    /// of the bounds that a path has reached.
    pairs: Pairs,
    /// The comparisons that wait for the result of this one, with the number of pairs that each
    /// had. This one has the same pairs, and perhaps more.
    open: Vec<(SourceType, SourceType, usize)>,
}

impl Paths {
    fn new(pairs: Pairs) -> Self {
        Self {
            pairs,
            open: Vec::new(),
        }
    }
}

/// What the type on the left of a comparison is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Left {
    /// The type at the start of a path of the call, or a declared bound that the path has reached.
    /// The pairs come from its capture.
    OnPath,
    /// A type that has a capture of its own, also if it is written like one on a path (JLS 25
    /// §5.1.10), or of which this is not known.
    Other,
}

/// The type variable of `capture`, if there is one, at the position that `position` gives.
fn named_variable(
    classes: &ClassTable<'_>,
    capture: Option<Capture>,
    position: impl FnOnce() -> Result<usize, Unknown>,
) -> Result<Option<SourceType>, Unknown> {
    let Some(capture) = capture else {
        return Ok(None);
    };
    let variable = Variable::Captured(capture, position()?);
    Ok(Some(classes.types().type_variable(variable)))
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
    /// What can change a "no", for a call, an assignment to a type variable or the results of two
    /// methods.
    paths: Option<Box<Paths>>,
    /// Whether the search for the last answer of `is_subtype` has reached bounds with wildcards
    /// that count.
    has_grown: bool,
}

impl<'c, 'l> Question<'c, 'l> {
    fn new(classes: &'c ClassTable<'l>) -> Self {
        Self {
            classes,
            captures: 0,
            work: MAX_WORK,
            depth: 0,
            paths: None,
            has_grown: false,
        }
    }

    fn new_capture(&mut self) -> CaptureId {
        self.captures += 1;
        CaptureId::Comparison(self.captures)
    }

    /// How a type of the class `from` converts to one of `to`, which is the same class or a
    /// supertype of it and can have type arguments. Arrays of them with as many dimensions
    /// convert in the same way.
    fn of_classes(
        &mut self,
        from: ClassUse,
        to: ClassUse,
        left: Left,
    ) -> Result<Relation, LibraryError> {
        let classes = self.classes;
        let position = if from.class == to.class {
            None
        } else {
            let name = to.class.internal_name(classes);
            let mut types = classes.supertypes(from.class)?.iter();
            let position = types.position(|it| it.record.name == name);
            Some(position.expect("the class is a supertype"))
        };
        let view = match position {
            None => classes.own_view(from)?,
            Some(position) => classes.seen(from, position)?.0,
        };
        let named = self.capture_named(from, to);
        let own = named.filter(|_| left == Left::OnPath);
        let relation = match view {
            View::Raw if matches!(to.arguments, TypeArguments::Perhaps(_)) => {
                Relation::converting(Unknown::TypeArguments)
            }
            View::Raw => Relation::UNCHECKED,
            View::NotRaw => {
                Relation::of_subtype(self.has_contained_arguments(from, position, to, own)?)
            }
            View::Undecided(reason) => {
                match self.has_contained_arguments(from, position, to, own)? {
                    Ok(true) => Relation::converting(reason),
                    Ok(false) => Relation::unknown(reason),
                    Err(other) => Relation::unknown(reason.min(other)),
                }
            }
        };
        Ok(match relation {
            Relation::NO if named != own || self.can_be_below_variable(from, to) => {
                Relation::unknown(Unknown::LowerBound)
            }
            _ => relation,
        })
    }

    /// Whether `from` can be a subtype of the lower bound of a type variable in `to` whose capture
    /// is not simple. It is then one of the upper bounds, too, which the type arguments of `from`
    /// do not tell.
    fn can_be_below_variable(&self, from: ClassUse, to: ClassUse) -> bool {
        let TypeArguments::Known(arguments) = to.arguments else {
            return false;
        };
        let table = self.classes.types();
        let is_above = |capture: &Capture| {
            let levels = table.arguments(capture.arguments);
            is_simple_capture(table, || self.captured_class(capture), &levels) != Ok(true)
                && arguments_of(&levels).any(|it| match it {
                    TypeArgument::Super(lower) => self.can_be_subclass(from.class, lower),
                    _ => false,
                })
        };
        table.find_capture(arguments, &is_above).is_some()
    }

    /// A capture that the search for lower bounds has made of a type written like `from`, and of
    /// which `to` names a type variable, directly or through the captures of those that it names.
    /// The supertypes of a type are those of its capture (JLS 25 §4.10.2), so `from` can be a
    /// subtype of `to` if that is its own capture.
    fn capture_named(&self, from: ClassUse, to: ClassUse) -> Option<Capture> {
        let TypeArguments::Known(arguments) = to.arguments else {
            return None;
        };
        self.classes.types().find_capture(arguments, &|it| {
            matches!(it.id, CaptureId::Search(_))
                && it.class == from.class
                && TypeArguments::Known(it.arguments) == from.arguments
        })
    }

    /// Whether `class` is a subclass of the class of `ty`, or this is not known.
    fn can_be_subclass(&self, class: ClassType, ty: SourceType) -> bool {
        match erased(self.classes, ty) {
            Ok(Ok(ty)) => {
                is_reference_subtype(self.classes, UpperType::erased(class), ty) != Ok(false)
            }
            Ok(Err(_)) | Err(_) => true,
        }
    }

    /// Whether the type `from`, if it is not raw, has type arguments for the class `to` that those
    /// of `to` contain. The class is at `position` of the supertypes, or is that of `from`. `own` is
    /// the capture of `from` if `to` names one of its type variables.
    fn has_contained_arguments(
        &mut self,
        from: ClassUse,
        position: Option<usize>,
        to: ClassUse,
        own: Option<Capture>,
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
        let id = own.map_or_else(|| self.new_capture(), |it| it.id);
        let classes = self.classes;
        let Some(position) = position else {
            // Few types need the class.
            let class = || known_class(classes, from.class);
            return Ok(self.has_contained_arguments_of_one(
                class,
                from.arguments,
                to.arguments,
                id,
                own,
            ));
        };
        let capture = own;
        let types = classes.supertypes(from.class)?;
        let given = ClassUse {
            arguments: TypeArguments::Given(Hidden::Nothing),
            ..from
        };
        let (_, seen) = classes.seen(given, position)?;
        let own =
            arguments_of_supertype(table, &types[0], from.arguments, seen, id, &mut self.work);
        let others = arguments_in_scope(&types[position], &to_levels);
        let (own, others) = match both(own, others) {
            Ok(both) => both,
            Err(reason) => return Ok(Err(reason)),
        };
        let from_levels = table.levels_of(from.arguments).unwrap_or_default();
        let is_simple = is_simple_capture(table, || Ok(&types[0]), &from_levels);
        let pairs = own.into_iter().zip(others);
        Ok(all_hold(pairs.map(|((own, position), other)| {
            let bounds = |left: &mut usize| {
                let position = position.ok_or(Unknown::TypeArguments)?;
                bounds_of_parameter(table, &types[0], from.arguments, position, id, left)
            };
            let variable =
                named_variable(classes, capture, || position.ok_or(Unknown::TypeArguments));
            self.contains_captured(other, own, is_simple, variable, &bounds)
        })))
    }

    /// `has_contained_arguments` for the type arguments of two types of the class `class`.
    fn has_contained_arguments_of_one(
        &mut self,
        class: impl Fn() -> Result<&'c Supertype, Unknown> + Copy,
        from: TypeArguments,
        to: TypeArguments,
        id: CaptureId,
        capture: Option<Capture>,
    ) -> Certain {
        let classes = self.classes;
        let table = classes.types();
        let (from_levels, to_levels) = (table.levels_of(from)?, table.levels_of(to)?);
        let pairs = paired(&from_levels, &to_levels)?;
        let is_simple = is_simple_capture(table, class, &from_levels);
        all_hold(pairs.enumerate().map(|(nth, (own, other))| {
            let bounds = |left: &mut usize| {
                let class = class()?;
                let position = position_in_scope(class, &from_levels, nth)?;
                bounds_of_parameter(table, class, from, position, id, left)
            };
            let position = || position_in_scope(class()?, &from_levels, nth);
            let variable = named_variable(classes, capture, position);
            self.contains_captured(other, own, is_simple, variable, &bounds)
        }))
    }

    /// The function `converts_unchecked` without the paths through lower bounds.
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
        let id = self.new_capture();
        if class == other_class {
            // Few types need the class, whose file can be missing.
            let class = || known_class(classes, class);
            let (own, other) = (own_use.arguments, other_use.arguments);
            return Ok(self.has_contained_arguments_of_one(class, own, other, id, None));
        }
        classes.read(class)?;
        let types = classes.supertypes(class)?;
        let other_name = other_class.internal_name(classes);
        let position = types.iter().position(|it| it.record.name == other_name);
        // `Object` is not among them, but a class file can give it type arguments.
        let Some(position) = position else {
            return Ok(Err(Unknown::Mismatch));
        };
        let is_raw = own_levels.is_empty() && classes.has_raw_type(class)?;
        let seen = types_in_supertype(table, types, own_use.arguments, position, id);
        let arguments = arguments_in_scope(&types[position], &other_levels);
        let (seen, arguments) = match both(seen, arguments) {
            Ok(both) => both,
            Err(reason) => return Ok(Err(reason)),
        };
        let Some(seen) = seen else {
            // The text leaves open what holds if only an enclosing class has type parameters.
            let is_generic = other_levels
                .iter()
                .any(|it| it.name_length == other_name.len());
            return Ok(known_if(is_generic, false));
        };
        let seen: Vec<_> = seen.types().zip(arguments).collect();
        if is_raw {
            return Ok(self.can_be_contained(&types[0], &seen));
        }
        let is_simple = is_simple_capture(table, || Ok(&types[0]), &own_levels);
        Ok(all_hold(seen.into_iter().map(|(ty, argument)| {
            let ty = TypeArgument::Exact(ty);
            let bounds = |_: &mut usize| Err(Unknown::TypeArguments);
            self.contains_captured(argument, ty, is_simple, Ok(None), &bounds)
        })))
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
            let ty = Exact(table.replace_within(&Substitution::new(), ty, &mut self.work)?);
            self.contains(argument, ty, &|_| Err(Unknown::TypeArguments))
        }))
    }

    /// `contains` for the type argument `other` of a type whose wildcards are captured, and
    /// whether that capture is simple. If it is not, there can be more subtypes than the bounds
    /// tell. `variable` is the type variable of a wildcard if a type argument can name it.
    fn contains_captured(
        &mut self,
        argument: TypeArgument,
        other: TypeArgument,
        is_simple: Certain,
        variable: Result<Option<SourceType>, Unknown>,
        bounds: &dyn Fn(&mut usize) -> Result<Vec<SourceType>, Unknown>,
    ) -> Certain {
        let mut found = self.contains(argument, other, bounds);
        if found != Ok(true) && !matches!(other, TypeArgument::Exact(_)) {
            let of_variable = match variable {
                Ok(Some(ty)) => self.contains(argument, TypeArgument::Exact(ty), bounds),
                Ok(None) => Ok(false),
                Err(reason) => Err(reason),
            };
            found = any_holds([found, of_variable]);
        }
        if is_simple == Ok(true) || found != Ok(false) {
            return found;
        }
        let is_certain = match (argument, other) {
            (_, TypeArgument::Exact(_)) => self.is_closed(argument) && self.is_closed(other),
            // The type argument is another type than the type variable.
            (TypeArgument::Exact(_), _) => true,
            _ => false,
        };
        if is_certain {
            Ok(false)
        } else {
            Err(is_simple.err().unwrap_or(Unknown::LowerBound))
        }
    }

    fn is_closed(&self, argument: TypeArgument) -> bool {
        self.classes.types().is_closed(argument)
    }

    /// The capture and the position of the type variable that `ty` is or has as array element.
    fn variable(&self, ty: SourceType) -> Option<(Capture, usize)> {
        self.classes.types().captured_variable(ty)
    }

    /// Whether the type argument `argument` contains `other` (JLS 25 §4.5.1). A wildcard as
    /// `other` stands for a type variable of a new capture (§5.1.10), which is in no other type.
    /// `bounds` gives the declared bounds of its type parameter and takes work from the number.
    /// This can read class files, and there is no answer if one is missing or damaged.
    fn contains(
        &mut self,
        argument: TypeArgument,
        other: TypeArgument,
        bounds: &dyn Fn(&mut usize) -> Result<Vec<SourceType>, Unknown>,
    ) -> Certain {
        use TypeArgument::{Exact, Extends, Super, Unbounded};
        match (argument, other) {
            (Unbounded, _) => Ok(true),
            (Exact(ty), Exact(other)) => self.are_equal(other, ty),
            // The type variable of `other` is new.
            (Exact(_), Extends(_) | Unbounded | Super(_)) => Ok(false),
            (Super(_), Extends(_) | Unbounded) => Ok(false),
            (Extends(bound), Exact(other)) => self.is_subtype(other, bound),
            (Extends(bound), Extends(other)) => {
                if self.are_equal(other, bound) == Ok(true) {
                    return Ok(true);
                }
                let mut all = vec![Ok(other)];
                all.extend(each_bound(bounds(&mut self.work)));
                self.has_subtype(&all, bound)
            }
            (Extends(bound), Unbounded | Super(_)) => {
                let declared: Vec<_> = each_bound(bounds(&mut self.work)).collect();
                self.has_subtype(&declared, bound)
            }
            (Super(bound), Exact(other) | Super(other)) => self.is_subtype(bound, other),
        }
    }

    /// Whether one of `bounds` is a subtype of `ty`, so that a type variable with these bounds is
    /// one (JLS 25 §4.10.2). A path from one of them can lead through a wildcard in another one, so
    /// the pairs of all count for each.
    fn has_subtype(&mut self, bounds: &[Result<SourceType, Unknown>], ty: SourceType) -> Certain {
        let mark = self.add_pairs(bounds.iter().copied().flatten());
        let mut has_grown = false;
        // Each path from `Object` begins at the other bounds, too.
        let is_object = |it: &&Result<SourceType, Unknown>| **it == Ok(UpperType::object().ty());
        let has_others = bounds.iter().filter(|it| !is_object(it)).count() > 1;
        let found = any_holds(bounds.iter().map(|&bound| {
            let found = self.is_subtype(bound?, ty);
            has_grown |= self.has_grown;
            found
        }));
        self.reset_pairs(mark);
        // The wildcards that a path from one bound reaches count for the others, too. That is not
        // followed.
        if found == Ok(false) && has_grown && has_others {
            return Err(Unknown::LowerBound);
        }
        found
    }

    /// Add the pairs of `types` if pairs count here. `reset_pairs` removes them.
    fn add_pairs(&mut self, types: impl IntoIterator<Item = SourceType>) -> Option<Mark> {
        let pairs = &mut self.paths.as_mut()?.pairs;
        let mark = pairs.mark();
        pairs.comparisons = self.captures;
        for ty in types {
            pairs.add(self.classes, ty);
        }
        self.captures = pairs.comparisons;
        Some(mark)
    }

    fn reset_pairs(&mut self, mark: Option<Mark>) {
        if let (Some(paths), Some(mark)) = (&mut self.paths, mark) {
            paths.pairs.reset(mark);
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
        self.depth += 1;
        let mark = self.add_pairs([ty]);
        let mut found = if self.variable(ty).is_some() || self.variable(other).is_some() {
            self.is_variable_subtype(ty, other)
        } else {
            self.of_types(ty, other, Left::Other)
                .map_or(Err(Unknown::ClassFile), Relation::is_subtype)
        };
        self.has_grown = false;
        if found != Ok(true)
            && let Some(paths) = &self.paths
            && paths
                .pairs
                .can_have_path(self.classes, known_erasure(self.classes, ty), false)
        {
            let of_path = self.path_between(ty, other, found);
            // The reason that is known without a path stays.
            if found == Ok(false) || of_path.is_ok() {
                found = of_path;
            }
        }
        self.reset_pairs(mark);
        self.depth -= 1;
        found
    }

    /// Whether `ty` is a subtype of `other`, where a path is possible. `found` is the answer
    /// without one, which is no certain "yes".
    fn path_between(&mut self, ty: SourceType, other: SourceType, found: Certain) -> Certain {
        let paths = self.paths.as_ref().filter(|it| it.pairs.are_followed());
        let Some(paths) = paths else {
            return found.and(Err(Unknown::LowerBound));
        };
        // A path that needs itself is none, but new pairs can give another one.
        let this = (ty, other, paths.pairs.len());
        if paths.open.contains(&this) {
            return found;
        }
        let mut paths = paths.clone();
        paths.open.push(this);
        let question = Question {
            paths: Some(paths),
            ..*self
        };
        let (found, question) =
            Search::of_question(question, ty, found, Left::Other).into_answer(other);
        self.captures = question.captures;
        self.work = question.work;
        // The bounds that the path has reached count only for it.
        if let (Some(paths), Some(used)) = (&mut self.paths, &question.paths) {
            self.has_grown = used.pairs.len() > paths.pairs.len();
            paths.pairs.continue_from(&used.pairs);
        }
        found
    }

    /// `is_subtype` if one of the types is a captured type variable or an array of one
    /// (JLS 25 §4.10.2, §4.10.3).
    fn is_variable_subtype(&mut self, ty: SourceType, other: SourceType) -> Certain {
        let above = if let Some((capture, position)) = self.variable(ty) {
            // This needs no bound.
            let objects = array_of_objects(ty.dims());
            let classes = self.classes;
            if let Ok(Ok(other)) = erased(classes, other)
                && is_reference_subtype(classes, objects, other) == Ok(true)
            {
                return Ok(true);
            }
            let mut bounds = self.upper_bounds(&capture, position);
            for bound in &mut bounds {
                *bound = bound.and_then(|it| it.array(ty.dims()));
            }
            self.has_subtype(&bounds, other)
        } else {
            Ok(false)
        };
        if above == Ok(true) {
            return above;
        }
        let below = if let Some((capture, position)) = self.variable(other) {
            self.is_below_variable(ty, &capture, position, other.dims())
        } else {
            Ok(false)
        };
        any_holds([above, below])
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

    fn captured_class(&self, capture: &Capture) -> Result<&'c Supertype, Unknown> {
        known_class(self.classes, capture.class)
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

    /// The upper bounds of a captured type variable without those of which another one is a
    /// subtype.
    fn least_bounds(
        &mut self,
        capture: &Capture,
        position: usize,
    ) -> Result<Vec<SourceType>, Unknown> {
        let mut least: Vec<SourceType> = Vec::new();
        for bound in self.written_bounds(capture, position)? {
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

    /// Whether no generic class or interface is a supertype of both types with different type
    /// arguments (JLS 25 §4.4).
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
        let (a_types, b_types) = (classes.supertypes(a_class)?, classes.supertypes(b_class)?);
        let (a, b) = (class_use(a_class, a), class_use(b_class, b));
        for (at, ty) in a_types.iter().enumerate() {
            let name = &ty.record.name;
            let Some(other_at) = b_types.iter().position(|it| it.record.name == *name) else {
                continue;
            };
            if !classes.has_raw_type(classes.class_type(name)?)? {
                continue;
            }
            let own = self.types_for_supertype(a, at)?;
            let others = self.types_for_supertype(b, other_at)?;
            let (own, others) = match both(own, others) {
                Ok(both) => both,
                Err(reason) => return Ok(Err(reason)),
            };
            for (a, b) in own.types().zip(others.types()) {
                let is_equal = self.are_equal(a, b);
                if is_equal != Ok(true) {
                    return Ok(is_equal);
                }
            }
        }
        Ok(Ok(true))
    }

    /// The types that the capture of `from` gives the type parameters in scope in its supertype at
    /// `position`.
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
        let mut types = || {
            let table = self.classes.types();
            let own = types_of_parameters(table, class, from.arguments, id)?;
            let seen = seen.substitution.as_ref().map_err(|it| *it)?;
            seen.try_map(|ty| table.replace_within(&own, ty, &mut self.work))
        };
        Ok(types())
    }

    /// How `from` converts to `to`, or a part of `from` if it is an intersection type. A path between
    /// both does not count, but one that a type argument or a bound of `from` needs does.
    fn step(&mut self, from: SourceType, to: SourceType, left: Left) -> Relation {
        if self.work == 0 {
            return Relation::unknown(Unknown::Limit);
        }
        if let Some(parts) = UpperType::of(from).and_then(|it| parts(self.classes, it)) {
            let mut found = Relation::NO;
            for part in parts {
                found = found.or(self.step(part.ty(), to, left));
            }
            return found;
        }
        if self.are_equal(from, to) == Ok(true) {
            return Relation::SUBTYPE;
        }
        if self.variable(from).is_some() || self.variable(to).is_some() {
            return Relation::of_subtype(self.is_variable_subtype(from, to));
        }
        let found = self.of_types(from, to, left);
        found.unwrap_or(Relation::unknown(Unknown::ClassFile))
    }

    fn of_types(
        &mut self,
        from: SourceType,
        to: SourceType,
        left: Left,
    ) -> Result<Relation, LibraryError> {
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
        self.of_classes(class_use(from_class, from), class_use(to_class, to), left)
    }

    /// Whether both are one type (JLS 25 §4.3.4).
    fn are_equal(&mut self, a: SourceType, b: SourceType) -> Certain {
        take_work(&mut self.work)?;
        self.classes.types().equals(a, b)
    }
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
    bounds.extend(each_bound(declared));
    bounds
}

/// The bounds, or the reason in their place if they are not known.
fn each_bound(
    bounds: Result<Vec<SourceType>, Unknown>,
) -> impl Iterator<Item = Result<SourceType, Unknown>> {
    let (bounds, reason) = match bounds {
        Ok(bounds) => (bounds, None),
        Err(reason) => (Vec::new(), Some(Err(reason))),
    };
    bounds.into_iter().map(Ok).chain(reason)
}

fn known_class<'c>(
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
    type_in_file(classes, erasure)
}

/// Whether it is known that the erased type `ty` is a subtype of `other`. It is not if a class file
/// is missing or damaged.
pub(super) fn is_known_subtype(
    classes: &ClassTable<'_>,
    ty: SourceType,
    other: SourceType,
) -> bool {
    let is_subtype = || {
        let Ok(other) = type_in_file(classes, other)? else {
            return Ok(false);
        };
        // This needs no class file of `ty`.
        if other == UpperType::object() {
            return Ok(true);
        }
        match type_in_file(classes, ty)? {
            Ok(ty) => is_reference_subtype(classes, ty, other),
            Err(_) => Ok(false),
        }
    };
    ty == other || is_subtype().is_ok_and(|it: bool| it)
}

/// The erased type `ty`, whose class a class file names, after the class is read. There is none for
/// a source class that it cannot mean.
fn type_in_file(
    classes: &ClassTable<'_>,
    ty: SourceType,
) -> Result<Result<UpperType, Unknown>, LibraryError> {
    let Some(ty) = UpperType::of(ty) else {
        return Ok(Err(Unknown::TypeArguments));
    };
    let Some(class) = class_of(ty) else {
        return Ok(Ok(ty));
    };
    classes.read(class)?;
    Ok(match class {
        ClassType::Source(id) if !classes.can_be_in_class_file(id)? => Err(Unknown::Mismatch),
        _ => Ok(ty),
    })
}

#[cfg(test)]
mod tests {
    use super::Question;
    use super::{Relation, Unknown};
    use crate::library::Library;
    use crate::sema::library_member::{MemberView, parameter_types};
    use crate::source_type::Unknown::{
        ClassFile, Limit, LowerBound, Mismatch, TypeArguments as Arguments,
    };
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

    fn relation(classes: &ClassTable<'_>, from: SourceType, to: SourceType) -> Relation {
        super::relation(classes, classes.upper(from), classes.upper(to)).unwrap()
    }

    const CLASSES: &str = "
        interface Coll = <E:{O}>{O}
        interface List : - Coll = <E:{O}>{O}LColl<TE;>;
        class Names : - List = {O}LList<{S}>;
        class RawNames : - List
        class Mid : - List = <T:{O}>{O}LList;
        class Fixed : - Coll = <T:{O}>{O}LColl<{S}>;
        class Rows : - Coll = <E:{O}>{O}LColl<LList<TE;>;>;
        class Grid : - Coll = <E:{O}>{O}LColl<[TE;>;
        class Outer = <T:{O}>{O}
        class Outer$In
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
        let methods = &classes.record(class).unwrap().methods;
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
            // A capture that says more than its type variables.
            ("LPar<*-{I}>;", "LPar<-{I}*>;", unknown(LowerBound)),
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
            // The type arguments do not fit the class, and it needs none of them for this.
            ("LFixed<{S}{S}>;", "LColl<{S}>;", SUBTYPE),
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
            ("LMid<{I}>;", "LColl<{S}>;", UNCHECKED),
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
            ("LList<LLost;>;", "LList<+{C}>;", unknown(ClassFile)),
            // The bounds are needed only if that of the wildcard is no subtype.
            ("LBroken<{S}>;", "LBroken<{S}>;", SUBTYPE),
            ("LBroken<+{S}>;", "LBroken<+{C}>;", SUBTYPE),
            ("LBroken<*>;", "LBroken<+{C}>;", unknown(ClassFile)),
            ("LFar<+{S}>;", "LFar<+{C}>;", SUBTYPE),
            ("LFar<*>;", "LFar<+{C}>;", unknown(ClassFile)),
            (
                "LNum<**>;",
                "LNum<+Ljava/lang/Number;*>;",
                unknown(Mismatch),
            ),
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
                unknown(ClassFile),
                unknown(ClassFile),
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
