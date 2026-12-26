//! How reference types convert to types with type arguments (JLS 25 §4.5.1, §4.10.2, §5.1.9).

mod call_types;

use self::call_types::Pairs;
pub(super) use self::call_types::{CallTypes, Phase};
use super::library_member::{NoType, TypeError, VariableParameter};
use super::subtyping::{class_of, is_interface, is_reference_subtype, parts, unboxed_type};
use crate::library::{
    LibraryError, Supertype, View, arguments_in_scope, arguments_of_supertype, bounds_of_parameter,
    is_simple_capture, position_in_scope, types_in_supertype, types_of_parameters,
};
use crate::source_type::{
    Capture, CaptureId, Certain, ClassType, ClassUse, LevelArguments, SourceElement, SourceType,
    Substitution, TypeArgument, TypeArguments, Unknown, UpperType, all_hold, any_holds,
    arguments_of, both, known_if, take_work,
};
use crate::types::ClassTable;

/// How many types one question can compare and produce. The supertypes of a class can have ever
/// larger type arguments, so that a comparison need not end.
const MAX_WORK: usize = 4096;

/// How many questions about supertypes can be open inside each other. One more has no answer, and
/// those beside it still have theirs.
const MAX_DEPTH: usize = 50;

/// How a reference type converts to another one without a cast (JLS 25 §5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Relation {
    /// It is a subtype.
    Subtype,
    /// It is no subtype, and an unchecked conversion of a raw type is needed.
    Unchecked,
    /// It is a subtype or needs an unchecked conversion.
    Either(Unknown),
    No,
    Undecided(Unknown),
}

impl Relation {
    /// Whether the type is a subtype.
    pub(super) fn is_subtype(self) -> Certain {
        match self {
            Relation::Subtype => Ok(true),
            Relation::Unchecked | Relation::No => Ok(false),
            Relation::Either(reason) | Relation::Undecided(reason) => Err(reason),
        }
    }

    /// Whether the type converts.
    pub(super) fn converts(self) -> Certain {
        match self {
            Relation::Subtype | Relation::Unchecked | Relation::Either(_) => Ok(true),
            Relation::No => Ok(false),
            Relation::Undecided(reason) => Err(reason),
        }
    }

    /// That of an intersection type of which two parts convert like this. One part is enough.
    fn or(self, other: Self) -> Self {
        use Relation::{Either, No, Subtype, Unchecked, Undecided};
        match (self, other) {
            (Subtype, _) | (_, Subtype) => Subtype,
            (Either(a), Either(b) | Undecided(b)) | (Undecided(a), Either(b)) => Either(a.min(b)),
            (Either(reason), _)
            | (_, Either(reason))
            | (Unchecked, Undecided(reason))
            | (Undecided(reason), Unchecked) => Either(reason),
            (Unchecked, _) | (_, Unchecked) => Unchecked,
            (Undecided(a), Undecided(b)) => Undecided(a.min(b)),
            (Undecided(reason), No) | (No, Undecided(reason)) => Undecided(reason),
            (No, No) => No,
        }
    }

    /// That of two conversions together, both of which are needed: to two parts of an intersection
    /// type, or of two arguments.
    pub(super) fn and(self, other: Self) -> Self {
        use Relation::{Either, No, Subtype, Unchecked, Undecided};
        match (self, other) {
            (No, _) | (_, No) => No,
            (Undecided(a), Undecided(b)) => Undecided(a.min(b)),
            (Undecided(reason), _) | (_, Undecided(reason)) => Undecided(reason),
            (Unchecked, _) | (_, Unchecked) => Unchecked,
            (Either(a), Either(b)) => Either(a.min(b)),
            (Either(reason), Subtype) | (Subtype, Either(reason)) => Either(reason),
            (Subtype, Subtype) => Subtype,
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

/// `relation` with the pairs that count for a comparison of type arguments, if it has some.
fn relation_in(
    classes: &ClassTable<'_>,
    from: UpperType,
    to: UpperType,
    pairs: &dyn Fn() -> Option<Pairs>,
) -> Result<Relation, LibraryError> {
    if !is_reference_subtype(classes, from, to)? {
        return Ok(Relation::No);
    }
    if from == UpperType::NULL {
        return Ok(Relation::Subtype);
    }
    if to.arguments() == TypeArguments::None {
        return match parts(classes, to) {
            Some(parts) => relation_to_parts(classes, from, &parts),
            // The type is raw or not generic.
            None => Ok(Relation::Subtype),
        };
    }
    relation_to_arguments(classes, from, to, pairs)
}

#[inline(never)]
fn relation_to_parts(
    classes: &ClassTable<'_>,
    from: UpperType,
    parts: &[UpperType],
) -> Result<Relation, LibraryError> {
    let mut found = Relation::Subtype;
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
    pairs: &dyn Fn() -> Option<Pairs>,
) -> Result<Relation, LibraryError> {
    let of_class = |ty: UpperType| {
        let class = class_of(ty).expect("a class or an array of one can have type arguments");
        class_use(class, ty.ty())
    };
    let of_part = |part: UpperType| {
        let mut question = Question {
            pairs: pairs(),
            ..Question::new(classes)
        };
        question.of_classes(of_class(part), of_class(to))
    };
    let Some(parts) = parts(classes, from) else {
        return of_part(from);
    };
    let mut found = Relation::No;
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
        pairs: Some(Pairs::of_type(classes, own)),
        ..Question::new(classes)
    };
    let found = question.converts_unchecked(own, other)?;
    let pairs = question.pairs.take();
    let has_path = || pairs.is_some_and(|it| it.has_path_between(&question, own, other));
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
    let wildcard = Question::new(classes).wildcard(capture, position)?;
    Ok(match wildcard {
        TypeArgument::Super(bound) => Some(bound),
        TypeArgument::Unbounded | TypeArgument::Extends(_) | TypeArgument::Exact(_) => None,
    })
}

/// Whether `from` is a subtype of `to` (JLS 25 §4.10.2, §4.10.3), for the types of two parameters
/// that the methods of one receiver have.
pub(super) fn is_parameter_subtype(
    classes: &ClassTable<'_>,
    call: &CallTypes<'_, '_>,
    from: &VariableParameter,
    to: &VariableParameter,
) -> Result<Certain, LibraryError> {
    let mut question = Question::new(classes);
    // The bounds of a variable can be other variables of the receiver.
    let mut open = vec![from.ty];
    let mut found = Ok(false);
    while let Some(ty) = open.pop() {
        if ty == to.ty {
            return Ok(Ok(true));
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
    let is_below = call.is_below_variable(from.upper, to.lower)?;
    Ok(any_holds([found, is_below]))
}

/// The type `ty`, or that of its elements, as one of the class `class`, which is its class or that
/// of its bound. The type arguments of a bound are not known.
fn class_use(class: ClassType, ty: SourceType) -> ClassUse {
    ClassUse {
        class,
        arguments: match ty.element().0 {
            SourceElement::Class(it) => it.arguments,
            _ => TypeArguments::Given,
        },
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
    /// The pairs that can change a "no", for a call or the results of two methods.
    pairs: Option<Pairs>,
}

impl<'c, 'l> Question<'c, 'l> {
    fn new(classes: &'c ClassTable<'l>) -> Self {
        Self {
            classes,
            captures: 0,
            work: MAX_WORK,
            depth: 0,
            pairs: None,
        }
    }

    fn new_capture(&mut self) -> CaptureId {
        self.captures += 1;
        CaptureId::Comparison(self.captures)
    }

    /// How a type of the class `from` converts to one of `to`, which is the same class or a
    /// supertype of it and can have type arguments. Arrays of them with as many dimensions
    /// convert in the same way.
    fn of_classes(&mut self, from: ClassUse, to: ClassUse) -> Result<Relation, LibraryError> {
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
        let relation = match view {
            View::Raw if to.arguments == TypeArguments::Perhaps => {
                Relation::Either(Unknown::TypeArguments)
            }
            View::Raw => Relation::Unchecked,
            View::NotRaw => match self.has_contained_arguments(from, position, to)? {
                Ok(true) => Relation::Subtype,
                Ok(false) => Relation::No,
                Err(reason) => Relation::Undecided(reason),
            },
            View::Undecided(reason) => match self.has_contained_arguments(from, position, to)? {
                Ok(true) => Relation::Either(reason),
                Ok(false) => Relation::Undecided(reason),
                Err(other) => Relation::Undecided(reason.min(other)),
            },
        };
        Ok(match relation {
            Relation::No if self.can_be_below_variable(from, to) => {
                Relation::Undecided(Unknown::LowerBound)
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
        table.has_variable_of(arguments, &is_above)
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
    /// of `to` contain. The class is at `position` of the supertypes, or is that of `from`.
    fn has_contained_arguments(
        &mut self,
        from: ClassUse,
        position: Option<usize>,
        to: ClassUse,
    ) -> Result<Certain, LibraryError> {
        // The type is raw or has `?` for all type arguments.
        if to.arguments == TypeArguments::Perhaps {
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
        let id = self.new_capture();
        let classes = self.classes;
        let Some(position) = position else {
            // Few types need the class.
            let class = || known_class(classes, from.class);
            return Ok(self.has_contained_arguments_of_one(
                class,
                from.arguments,
                to.arguments,
                id,
            ));
        };
        let types = classes.supertypes(from.class)?;
        let given = ClassUse {
            arguments: TypeArguments::Given,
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
            self.contains_captured(other, own, is_simple, &bounds)
        })))
    }

    /// `has_contained_arguments` for the type arguments of two types of the class `class`.
    fn has_contained_arguments_of_one(
        &mut self,
        class: impl Fn() -> Result<&'c Supertype, Unknown> + Copy,
        from: TypeArguments,
        to: TypeArguments,
        id: CaptureId,
    ) -> Certain {
        let table = self.classes.types();
        let (from_levels, to_levels) = (table.levels_of(from)?, table.levels_of(to)?);
        let pairs = paired(&from_levels, &to_levels)?;
        let is_simple = is_simple_capture(table, class, &from_levels);
        all_hold(pairs.enumerate().map(|(nth, (own, other))| {
            let bounds = |left: &mut usize| {
                let class = class()?;
                let position = position_in_scope(class, &from_levels, nth)?;
                bounds_of_parameter(table, class, from, position, id, left)
            };
            self.contains_captured(other, own, is_simple, &bounds)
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
            return Ok(self.has_contained_arguments_of_one(class, own, other, id));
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
            self.contains_captured(argument, ty, is_simple, &|_| Err(Unknown::TypeArguments))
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
    /// tell.
    fn contains_captured(
        &mut self,
        argument: TypeArgument,
        other: TypeArgument,
        is_simple: Certain,
        bounds: &dyn Fn(&mut usize) -> Result<Vec<SourceType>, Unknown>,
    ) -> Certain {
        let found = self.contains(argument, other, bounds);
        if is_simple == Ok(true) || found != Ok(false) {
            return found;
        }
        let is_certain = match (argument, other) {
            (_, TypeArgument::Exact(_)) => self.is_closed(argument) && self.is_closed(other),
            // The type variable is new, and no other type.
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
    /// `other` stands for the type variable of its capture (§5.1.10), which is in no other type.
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
            (Exact(_), Extends(_) | Unbounded) | (Super(_), Extends(_) | Unbounded) => Ok(false),
            // The type variable of `other` is new.
            (Exact(ty), Super(_)) if self.variable(ty).is_some() => Ok(false),
            (Exact(ty), Super(bound)) => self.is_only_type_above(bound, ty),
            (Extends(bound), Exact(other)) => self.is_subtype(other, bound),
            (Extends(bound), Extends(other)) => match self.is_subtype(other, bound) {
                Ok(true) => Ok(true),
                found => {
                    let declared = bounds(&mut self.work);
                    any_holds([found, self.has_subtype(declared, bound)])
                }
            },
            (Extends(bound), Unbounded | Super(_)) => {
                let declared = bounds(&mut self.work);
                self.has_subtype(declared, bound)
            }
            (Super(bound), Exact(other) | Super(other)) => self.is_subtype(bound, other),
        }
    }

    /// Whether one of `bounds` is a subtype of `ty`, so that a type variable with these bounds is
    /// one (JLS 25 §4.10.2).
    fn has_subtype(&mut self, bounds: Result<Vec<SourceType>, Unknown>, ty: SourceType) -> Certain {
        any_holds(bounds?.into_iter().map(|bound| self.is_subtype(bound, ty)))
    }

    /// Whether `? super` with this bound is `ty`. The reference compiler takes both as one type if
    /// the type parameter has no other type above the bound, which JLS 25 §4.5.1 does not permit.
    fn is_only_type_above(&mut self, bound: SourceType, ty: SourceType) -> Certain {
        match self.are_equal(bound, ty) {
            Ok(true) => Err(Unknown::LowerBound),
            found => found,
        }
    }

    /// Whether `ty` is a subtype of `other`. It is not known if a class file is missing or damaged,
    /// or if one of the pairs can change a "no".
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
        let mark = self.pairs.as_mut().map(|pairs| {
            let mark = pairs.mark();
            pairs.add(self.classes, ty);
            mark
        });
        let mut found = if self.variable(ty).is_some() || self.variable(other).is_some() {
            self.is_variable_subtype(ty, other)
        } else {
            self.of_types(ty, other)
                .map_or(Err(Unknown::ClassFile), Relation::is_subtype)
        };
        if let (Some(mut pairs), Some(mark)) = (self.pairs.take(), mark) {
            if found == Ok(false) && pairs.has_path_between(self, ty, other) {
                found = Err(Unknown::LowerBound);
            }
            pairs.reset(mark);
            self.pairs = Some(pairs);
        }
        self.depth -= 1;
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
            let bounds = self.upper_bounds(&capture, position);
            any_holds(
                bounds
                    .into_iter()
                    .map(|bound| self.is_subtype(bound?.array(ty.dims())?, other)),
            )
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
            SourceElement::Unknown => Err(Unknown::TypeArguments),
            _ => Ok(false),
        };
        let Some(component) = ty.component(dims) else {
            return is_no_subtype;
        };
        match self.wildcard(capture, position)? {
            TypeArgument::Super(bound) => self.is_subtype(component, bound),
            _ => is_no_subtype,
        }
    }

    /// The wildcard for which a captured type variable stands.
    fn wildcard(&self, capture: &Capture, position: usize) -> Result<TypeArgument, Unknown> {
        let class = self.captured_class(capture)?;
        let levels = self.classes.types().arguments(capture.arguments);
        let arguments = arguments_in_scope(class, &levels)?;
        arguments.get(position).copied().ok_or(Unknown::Mismatch)
    }

    fn captured_class(&self, capture: &Capture) -> Result<&'c Supertype, Unknown> {
        known_class(self.classes, capture.class)
    }

    /// The upper bounds of a captured type variable (JLS 25 §5.1.10), first that of the wildcard.
    /// The last one is the reason if the declared ones are not known.
    fn upper_bounds(
        &mut self,
        capture: &Capture,
        position: usize,
    ) -> Vec<Result<SourceType, Unknown>> {
        let mut bounds = Vec::new();
        if let Ok(TypeArgument::Extends(bound)) = self.wildcard(capture, position) {
            bounds.push(Ok(bound));
        }
        let class = self.captured_class(capture);
        let declared = class.and_then(|class| {
            bounds_of_parameter(
                self.classes.types(),
                class,
                TypeArguments::Known(capture.arguments),
                position,
                capture.id,
                &mut self.work,
            )
        });
        match declared {
            Ok(declared) => bounds.extend(declared.into_iter().map(Ok)),
            Err(reason) => bounds.push(Err(reason)),
        }
        bounds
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

    fn of_types(&mut self, from: SourceType, to: SourceType) -> Result<Relation, LibraryError> {
        let classes = self.classes;
        let to_erased = match erased(classes, to)? {
            Ok(ty) => ty,
            Err(reason) => return Ok(Relation::Undecided(reason)),
        };
        let from_erased = match erased(classes, from)? {
            Ok(ty) => ty,
            Err(reason) => {
                // An unknown reference type is certainly a subtype only of what `Object` is one of,
                // and an array of it only of what an array of `Object` is one of.
                let objects = array_of_objects(from.dims());
                return Ok(if is_reference_subtype(classes, objects, to_erased)? {
                    Relation::Subtype
                } else {
                    Relation::Undecided(reason)
                });
            }
        };
        if !is_reference_subtype(classes, from_erased, to_erased)? {
            return Ok(Relation::No);
        }
        if !to.has_arguments() {
            return Ok(Relation::Subtype);
        }
        // A class file can give a class type arguments that has no type parameters.
        let (Some(from_class), Some(to_class)) = (class_of(from_erased), class_of(to_erased))
        else {
            return Ok(Relation::Undecided(Unknown::Mismatch));
        };
        if !classes.has_raw_type(to_class)? {
            return Ok(Relation::Undecided(Unknown::Mismatch));
        }
        self.of_classes(class_use(from_class, from), class_use(to_class, to))
    }

    /// Whether both are one type. The answer is missing also for some different types with
    /// wildcards that the reference compiler takes as one, against JLS 25 §4.5.1.
    fn are_equal(&mut self, a: SourceType, b: SourceType) -> Certain {
        take_work(&mut self.work)?;
        let (SourceElement::Class(own), SourceElement::Class(other)) =
            (a.element().0, b.element().0)
        else {
            return self.are_equal_elements(a, b);
        };
        if a.dims() != b.dims() || own.class != other.class {
            return Ok(false);
        }
        let table = self.classes.types();
        let levels = table.levels_of(own.arguments)?;
        let others = table.levels_of(other.arguments)?;
        if levels.is_empty() != others.is_empty() {
            return Ok(false);
        }
        all_hold(paired(&levels, &others)?.map(|(a, b)| self.are_equal_arguments(a, b)))
    }

    /// `are_equal` if one of the types is not of a class.
    fn are_equal_elements(&mut self, a: SourceType, b: SourceType) -> Certain {
        let is_of_class = |ty: SourceType| matches!(ty.element().0, SourceElement::Class(_));
        let ((capture, position), variable, other) = match (self.variable(a), self.variable(b)) {
            (Some(captured), None) if is_of_class(b) => (captured, a, b),
            (None, Some(captured)) if is_of_class(a) => (captured, b, a),
            _ => return self.classes.types().equals(a, b),
        };
        let Some(other) = other.component(variable.dims()) else {
            return Ok(false);
        };
        match self.wildcard(&capture, position)? {
            TypeArgument::Super(bound) => self.is_only_type_above(bound, other),
            _ => Ok(false),
        }
    }

    fn are_equal_arguments(&mut self, a: TypeArgument, b: TypeArgument) -> Certain {
        use TypeArgument::{Exact, Extends, Super, Unbounded};
        match (a, b) {
            (Exact(a), Exact(b)) | (Super(a), Super(b)) => self.are_equal(a, b),
            (Unbounded, Unbounded) => Ok(true),
            // The type parameter can have the bound.
            (Extends(a), Extends(b)) => match self.are_equal(a, b) {
                Ok(false) => Err(Unknown::TypeArguments),
                found => found,
            },
            (Unbounded, Extends(_)) | (Extends(_), Unbounded) => Err(Unknown::TypeArguments),
            (Super(bound), Exact(ty)) | (Exact(ty), Super(bound)) => {
                self.is_only_type_above(bound, ty)
            }
            (Exact(_) | Super(_), Unbounded | Extends(_))
            | (Unbounded | Extends(_), Exact(_) | Super(_)) => Ok(false),
        }
    }
}

/// The type arguments of two types of one class in pairs. They do not belong to the same type
/// parameters if the class files are of different versions.
fn paired(
    own: &[LevelArguments],
    others: &[LevelArguments],
) -> Result<impl Iterator<Item = (TypeArgument, TypeArgument)>, Unknown> {
    let has_same_parameters = own.len() == others.len()
        && own
            .iter()
            .zip(others)
            .all(|(a, b)| a.name_length == b.name_length && a.arguments.len() == b.arguments.len());
    if has_same_parameters {
        Ok(arguments_of(own).zip(arguments_of(others)))
    } else {
        Err(Unknown::Mismatch)
    }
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
    use super::Relation::{self, Either, No, Subtype, Unchecked, Undecided};
    use crate::library::Library;
    use crate::sema::library_member::{MemberView, ParameterType, parameter_types};
    use crate::source_type::Unknown::{
        ClassFile, Limit, LowerBound, Mismatch, TypeArguments as Arguments,
    };
    use crate::source_type::{ClassUse, Intersection, SourceType, TypeArguments};
    use crate::test_library::class_files::{class_path, erased};
    use crate::types::ClassTable;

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
            let [ParameterType::Type(from), ParameterType::Type(to)] = types[..] else {
                panic!("{}: two parameters", method.name);
            };
            (from, to)
        });
        check(&classes, &types.collect::<Vec<_>>());
    }

    #[test]
    fn type_arguments_decide_how_a_type_converts() {
        let rows = [
            // Each cell of containment.
            ("LList<{S}>;", "LList<*>;", Subtype),
            ("LList<+{S}>;", "LList<*>;", Subtype),
            ("LList<-{S}>;", "LList<*>;", Subtype),
            ("LList<{S}>;", "LList<{S}>;", Subtype),
            ("LList<{S}>;", "LList<{I}>;", No),
            ("LList<{S}>;", "LList<{C}>;", No),
            ("LList<+{S}>;", "LList<{S}>;", No),
            ("LList<*>;", "LList<{S}>;", No),
            ("LList<-{S}>;", "LList<{S}>;", Undecided(LowerBound)),
            ("LList<-{S}>;", "LList<{C}>;", No),
            ("LList<{S}>;", "LList<+{C}>;", Subtype),
            ("LList<{I}>;", "LList<+{C}>;", No),
            ("LList<+{S}>;", "LList<+{C}>;", Subtype),
            ("LList<+{I}>;", "LList<+{C}>;", No),
            ("LList<*>;", "LList<+{C}>;", No),
            ("LList<-{S}>;", "LList<+{C}>;", No),
            ("LList<{C}>;", "LList<-{S}>;", Subtype),
            ("LList<{I}>;", "LList<-{S}>;", No),
            ("LList<+{C}>;", "LList<-{S}>;", No),
            ("LList<*>;", "LList<-{S}>;", No),
            ("LList<-{S}>;", "LList<-{S}>;", Subtype),
            ("LList<-{C}>;", "LList<-{S}>;", Subtype),
            ("LList<-{S}>;", "LList<-{C}>;", No),
            // A wildcard also has the bounds of the type parameter.
            ("LNum<*>;", "LNum<+Ljava/lang/Number;>;", Subtype),
            ("LNum<-{I}>;", "LNum<+Ljava/lang/Number;>;", Subtype),
            ("LNum<+{C}>;", "LNum<+Ljava/lang/Number;>;", Subtype),
            ("LNum<*>;", "LNum<+Ljava/io/Serializable;>;", Subtype),
            ("LNum<*>;", "LNum<+{I}>;", No),
            ("LTwo<*>;", "LTwo<+Ljava/lang/Number;>;", Subtype),
            ("LTwo<*>;", "LTwo<+{C}>;", Subtype),
            ("LTwo<*>;", "LTwo<+{S}>;", No),
            ("LLists<*>;", "LLists<+LColl<+{C}>;>;", Subtype),
            ("LLists<+LList<*>;>;", "LLists<+LList<{S}>;>;", Subtype),
            ("LLists<*>;", "LLists<+LList<{I}>;>;", No),
            // The type parameters in a bound have the types of the capture.
            ("LRecs<*>;", "LRecs<+Ljava/lang/Comparable<*>;>;", Subtype),
            ("LRecs<*>;", "LRecs<+Ljava/lang/Comparable<{I}>;>;", No),
            ("LRecs<*>;", "LRecs<+{I}>;", No),
            ("LPar<**>;", "LPar<*+Ljava/lang/Number;>;", Subtype),
            ("LPar<**>;", "LPar<*+{I}>;", No),
            // A capture that says more than its type variables.
            ("LPar<*-{I}>;", "LPar<-{I}*>;", Undecided(LowerBound)),
            ("LPar<*-{I}>;", "LPar<{S}*>;", No),
            ("LPar<{I}-{I}>;", "LPar<{S}*>;", No),
            ("LPar<*-{I}>;", "LPar<*-{I}>;", Subtype),
            ("LPar<*-{I}>;", "LPar<+Ljava/lang/Number;*>;", Subtype),
            ("LBroken<-{S}>;", "LBroken<-{I}>;", Undecided(ClassFile)),
            ("LSink<{O}*>;", "LSink<{O}+LList<-LColl<*>;>;>;", Subtype),
            // The bounds are those of the class that names the wildcard.
            ("LFlip<**>;", "LN<+{C}+Ljava/lang/Number;>;", Subtype),
            ("LFlip<**>;", "LN<+Ljava/lang/Number;*>;", No),
            ("LWide<*>;", "LNum<+Ljava/lang/Number;>;", No),
            (
                "LOut<**>.In<*>;",
                "LOut<+Ljava/lang/Number;+{C}>.In<+LList<*>;>;",
                Subtype,
            ),
            ("LOut<**>.In<*>;", "LOut<+{C}*>.In<*>;", No),
            // The bound names the type parameter that the inner class hides.
            (
                "LHide<{S}*>.In<{I}>;",
                "LHide<{S}+LList<{S}>;>.In<{I}>;",
                Subtype,
            ),
            (
                "LHide<{S}*>.In<{I}>;",
                "LHide<{S}+LList<{I}>;>.In<{I}>;",
                No,
            ),
            // Each nested type and each element of an array is captured.
            (
                "LList<LNum<*>;>;",
                "LList<+LNum<+Ljava/lang/Number;>;>;",
                Subtype,
            ),
            (
                "LList<LNum<+Ljava/lang/Number;>;>;",
                "LList<-LNum<*>;>;",
                Subtype,
            ),
            ("[LNum<*>;", "[LNum<+Ljava/lang/Number;>;", Subtype),
            // The bound repeats the question.
            (
                "LLoop<*>;",
                "LLoop<+Ljava/lang/Comparable<-LLoop<*>;>;>;",
                Undecided(Limit),
            ),
            // Equal types inside an argument.
            ("LList<LList<{S}>;>;", "LList<LList<{S}>;>;", Subtype),
            ("LList<LList<{S}>;>;", "LList<LList<*>;>;", No),
            ("LList<LList<*>;>;", "LList<LList<{S}>;>;", No),
            ("LList<LList<{S}>;>;", "LList<LColl<{S}>;>;", No),
            ("LList<LList<+{S}>;>;", "LList<LList<+{S}>;>;", Subtype),
            (
                "LList<LList<+{S}>;>;",
                "LList<LList<+{C}>;>;",
                Undecided(Arguments),
            ),
            (
                "LList<LList<*>;>;",
                "LList<LList<+{C}>;>;",
                Undecided(Arguments),
            ),
            (
                "LList<LList<+{C}>;>;",
                "LList<LList<*>;>;",
                Undecided(Arguments),
            ),
            ("LList<LList<*>;>;", "LList<LList<-{S}>;>;", No),
            ("LList<LList<-{S}>;>;", "LList<LList<-{C}>;>;", No),
            (
                "LList<LList<-{S}>;>;",
                "LList<LList<{S}>;>;",
                Undecided(LowerBound),
            ),
            (
                "LList<LList<{S}>;>;",
                "LList<LList<-{S}>;>;",
                Undecided(LowerBound),
            ),
            ("LList<LList<{I}>;>;", "LList<LList<-{S}>;>;", No),
            ("LList<LList;>;", "LList<LList<{S}>;>;", No),
            ("LList<LList<{S}>;>;", "LList<LList;>;", No),
            // Subtypes inside an argument. An unchecked conversion does not count.
            ("LList<LNames;>;", "LList<+LColl<{S}>;>;", Subtype),
            ("LList<LNames;>;", "LList<+LColl<{I}>;>;", No),
            ("LList<LList;>;", "LList<+LList<{S}>;>;", No),
            ("LList<LList<{S}>;>;", "LList<+LList;>;", Subtype),
            ("LList<LColl<{S}>;>;", "LList<-LNames;>;", Subtype),
            ("LList<[I>;", "LList<+[I>;", Subtype),
            ("LList<[{S}>;", "LList<+[{C}>;", Subtype),
            ("LList<[{S}>;", "LList<+[I>;", No),
            // Supertypes name, pass on, and wrap type arguments.
            ("LNames;", "LColl<{S}>;", Subtype),
            ("LNames;", "LColl<{I}>;", No),
            ("LList<{S}>;", "LColl<{S}>;", Subtype),
            ("LList<+{S}>;", "LColl<+{C}>;", Subtype),
            ("LList<-{C}>;", "LColl<-{S}>;", Subtype),
            ("LList<*>;", "LColl<{S}>;", No),
            ("LFixed<{I}>;", "LColl<{S}>;", Subtype),
            // The type arguments do not fit the class, and it needs none of them for this.
            ("LFixed<{S}{S}>;", "LColl<{S}>;", Subtype),
            ("LRows<{S}>;", "LColl<LList<{S}>;>;", Subtype),
            ("LRows<{S}>;", "LColl<LList<{I}>;>;", No),
            ("LRows<+{S}>;", "LColl<LList<{S}>;>;", No),
            ("LRows<+{S}>;", "LColl<LColl<{S}>;>;", No),
            ("LRows<+{S}>;", "LColl<+LColl<*>;>;", Subtype),
            ("LGrid<{S}>;", "LColl<[{S}>;", Subtype),
            ("LGrid<+{S}>;", "LColl<+[{C}>;", Subtype),
            ("LGrid<+{S}>;", "LColl<+[{O}>;", Subtype),
            ("LGrid<+{S}>;", "LColl<+Ljava/io/Serializable;>;", Subtype),
            ("LSwap<{S}{I}>;", "LN<{I}{S}>;", Subtype),
            ("LSwap<{S}{I}>;", "LN<{S}{I}>;", No),
            // Every type argument counts.
            ("LN<{I}{S}>;", "LN<*{S}>;", Subtype),
            ("LN<{S}{S}>;", "LN<{S}{I}>;", No),
            ("LN<+{I}{S}>;", "LN<+{C}{I}>;", No),
            // Two ways give one supertype different type arguments.
            ("LTwoWays;", "LColl<{S}>;", Undecided(Mismatch)),
            ("LTwoWays;", "LColl<*>;", Subtype),
            // Raw types.
            ("LList;", "LList<{S}>;", Unchecked),
            ("LList;", "LList<*>;", Unchecked),
            ("LList;", "LColl<{S}>;", Unchecked),
            ("LRawNames;", "LColl<{S}>;", Unchecked),
            ("LMid<{I}>;", "LColl<{S}>;", Unchecked),
            ("LFixed;", "LColl<{S}>;", Unchecked),
            ("LList<{S}>;", "LList;", Subtype),
            ("LColl;", "LList<{S}>;", No),
            // Arrays.
            ("[LNames;", "[LColl<{S}>;", Subtype),
            ("[LList<{I}>;", "[LList<{S}>;", No),
            ("[LList;", "[LList<{S}>;", Unchecked),
            ("[[LList<{S}>;", "[LList<{S}>;", No),
            // Inner classes.
            ("LOuter<{S}>.In;", "LOuter<{S}>.In;", Subtype),
            ("LOuter<{I}>.In;", "LOuter<{S}>.In;", No),
            ("LOuter$In;", "LOuter<{S}>.In;", Unchecked),
            ("LOfIn;", "LOuter<{S}>.In;", Subtype),
            ("LOfIn;", "LOuter<{I}>.In;", No),
            ("LRawIn;", "LOuter<{S}>.In;", Unchecked),
            ("LOuter<{S}>.Gen<{I}>;", "LOuter<{S}>.Gen<{I}>;", Subtype),
            ("LOuter<{S}>.Gen<{I}>;", "LOuter<{S}>.Gen<{S}>;", No),
            ("LOfGen;", "LOuter<{S}>.Gen<{I}>;", Subtype),
            ("LOfGen;", "LOuter<{I}>.Gen<{S}>;", No),
            // A class file is needed only if the types are not equal.
            ("LList<LGone;>;", "LList<LGone;>;", Subtype),
            ("LList<LGone;>;", "LList<+LGone;>;", Subtype),
            ("LList<LGone;>;", "LList<{S}>;", No),
            ("LList<LGone;>;", "LList<+{C}>;", Undecided(ClassFile)),
            ("LList<LLost;>;", "LList<+{C}>;", Undecided(ClassFile)),
            // The bounds are needed only if that of the wildcard is no subtype.
            ("LBroken<{S}>;", "LBroken<{S}>;", Subtype),
            ("LBroken<+{S}>;", "LBroken<+{C}>;", Subtype),
            ("LBroken<*>;", "LBroken<+{C}>;", Undecided(ClassFile)),
            ("LFar<+{S}>;", "LFar<+{C}>;", Subtype),
            ("LFar<*>;", "LFar<+{C}>;", Undecided(ClassFile)),
            (
                "LNum<**>;",
                "LNum<+Ljava/lang/Number;*>;",
                Undecided(Mismatch),
            ),
            // The class has two larger types as supertypes in each step.
            (
                "LDeep<{S}>;",
                "LN<-LDeep<LDeep<{S}>;>;-LDeep<LDeep<{S}>;>;>;",
                Undecided(Limit),
            ),
            // The class has one such supertype. What is beside it still decides.
            (
                "LChain<{S}>;",
                "LColl<-LChain<LChain<{S}>;>;>;",
                Undecided(Limit),
            ),
            (
                "LN<LChain<{S}>;{I}>;",
                "LN<+LColl<-LChain<LChain<{S}>;>;>;{S}>;",
                No,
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
                arguments: TypeArguments::Given,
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
        use TypeArguments::{Given, None as Raw, Perhaps};
        let pairs = [
            ("LList<{S}>;", "LList<{S}>;"),
            ("LList<{S}>;", "LList<*>;"),
            ("LFixed<{S}>;", "LColl<{S}>;"),
            ("LFixed<{S}>;", "LColl<{I}>;"),
            ("LList<{S}>;", "LColl<{S}>;"),
        ];
        with_types(&pairs, |classes, types| {
            for (at, own, other, expected) in [
                (0, Given, None, Undecided(Arguments)),
                (0, Given, Some(Perhaps), Subtype),
                (0, Given, Some(Raw), Subtype),
                (0, Raw, Some(Perhaps), Either(Arguments)),
                (0, Raw, Some(Given), Unchecked),
                (0, Perhaps, None, Undecided(Arguments)),
                (0, Perhaps, Some(Given), Undecided(Arguments)),
                (0, Perhaps, Some(Perhaps), Either(Arguments)),
                (0, Perhaps, Some(Raw), Subtype),
                (1, Given, None, Subtype),
                (1, Perhaps, None, Either(Arguments)),
                // The raw type sees a raw supertype, and each other one `Coll<String>`.
                (2, Given, None, Subtype),
                (2, Perhaps, None, Either(Arguments)),
                (3, Given, None, No),
                (3, Perhaps, None, Undecided(Arguments)),
                // The class passes on an argument that is not known.
                (4, Given, None, Undecided(Arguments)),
            ] {
                let (from, to) = types[at];
                let to = other.map_or(to, |it| to.with_arguments(it));
                let found = relation(classes, from.with_arguments(own), to);
                assert_eq!(found, expected, "{at}: {own:?} {other:?}");
            }
            assert_eq!(relation(classes, SourceType::Null, types[0].1), Subtype);
        });
    }

    #[test]
    fn one_part_of_an_intersection_is_enough() {
        let raw = "LRawNames;";
        let integers = "LColl<+Ljava/lang/Comparable<{I}>;>;";
        let rows: &[(&str, &str, &str, Relation)] = &[
            (raw, "LNames;", "LColl<{S}>;", Subtype),
            (raw, "LNames;", "LColl<{I}>;", Unchecked),
            (raw, "LFarColl<*>;", integers, Either(ClassFile)),
            ("LNames;", "LFarColl<*>;", integers, Undecided(ClassFile)),
            ("LNames;", "LList<{I}>;", "LColl<{C}>;", No),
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
            ("LNames;", "LColl<{S}>;", "LColl<*>;", Subtype),
            (raw, "LColl<{S}>;", "LColl<{I}>;", Unchecked),
            ("LNames;", "LColl<{S}>;", "LColl<{I}>;", No),
            ("LFarColl<*>;", "LColl<*>;", integers, Undecided(ClassFile)),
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
                    assert_eq!(relation(classes, to, to), Subtype, "{row:?}");
                }
            }
        });
    }

    #[test]
    fn the_answers_for_two_parts_give_one() {
        for (a, b, or, and) in [
            (Subtype, Subtype, Subtype, Subtype),
            (Subtype, Unchecked, Subtype, Unchecked),
            (Subtype, Either(Limit), Subtype, Either(Limit)),
            (Subtype, Undecided(Limit), Subtype, Undecided(Limit)),
            (Subtype, No, Subtype, No),
            (Either(Limit), Unchecked, Either(Limit), Unchecked),
            (Either(Limit), No, Either(Limit), No),
            (Unchecked, Undecided(Limit), Either(Limit), Undecided(Limit)),
            (Unchecked, No, Unchecked, No),
            (Undecided(Limit), No, Undecided(Limit), No),
            // Of two reasons, the first one counts that leaves the answer open.
            (
                Either(Limit),
                Either(Arguments),
                Either(Limit),
                Either(Limit),
            ),
            (
                Undecided(Mismatch),
                Undecided(ClassFile),
                Undecided(ClassFile),
                Undecided(ClassFile),
            ),
            (
                Either(Arguments),
                Undecided(Limit),
                Either(Limit),
                Undecided(Limit),
            ),
            (
                Either(ClassFile),
                Undecided(Limit),
                Either(ClassFile),
                Undecided(Limit),
            ),
        ] {
            assert_eq!((a.or(b), a.and(b)), (or, and), "{a:?} {b:?}");
            assert_eq!((b.or(a), b.and(a)), (or, and), "{b:?} {a:?}");
        }
    }
}
