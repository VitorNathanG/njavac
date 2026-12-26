//! How reference types convert to types with type arguments (JLS 25 §4.5.1, §4.10.2, §5.1.9).

mod call_types;

use self::call_types::Pairs;
pub(super) use self::call_types::{CallTypes, Phase};
use super::SourceType;
use super::library_member::{VariableParameter, can_be_in_class_file, declared_type};
use super::subtyping::{class_of, is_interface, is_reference_subtype, parts, unboxed_type};
use crate::library::{
    Capture, CaptureId, ErasedType, GenericElement, GenericType, LevelArguments, LibraryError,
    Substitution, Supertype, TypeArgument, View, all_hold, any_holds, arguments_in_scope,
    arguments_of_supertype, bounds_of_parameter, has_variable_of, is_simple_capture,
    position_in_scope, types_of_parameters,
};
use crate::types::{ClassTable, ClassType, ClassUse, TypeArguments};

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
    Either,
    No,
    /// The known parts of the types do not tell, the comparison is too large, or in a call a lower
    /// bound can change the answer.
    Undecided,
}

impl Relation {
    /// Whether the type is a subtype, if this is known.
    pub(super) fn is_subtype(self) -> Option<bool> {
        match self {
            Relation::Subtype => Some(true),
            Relation::Unchecked | Relation::No => Some(false),
            Relation::Either | Relation::Undecided => None,
        }
    }

    /// Whether the type converts, if this is known.
    pub(super) fn converts(self) -> Option<bool> {
        match self {
            Relation::Subtype | Relation::Unchecked | Relation::Either => Some(true),
            Relation::No => Some(false),
            Relation::Undecided => None,
        }
    }

    /// That of an intersection type of which two parts convert like this. One part is enough.
    fn or(self, other: Self) -> Self {
        use Relation::{Either, No, Subtype, Unchecked, Undecided};
        match (self, other) {
            (Subtype, _) | (_, Subtype) => Subtype,
            (Either, _) | (_, Either) | (Unchecked, Undecided) | (Undecided, Unchecked) => Either,
            (Unchecked, _) | (_, Unchecked) => Unchecked,
            (Undecided, _) | (_, Undecided) => Undecided,
            (No, No) => No,
        }
    }

    /// That of two conversions together, both of which are needed: to two parts of an intersection
    /// type, or of two arguments.
    pub(super) fn and(self, other: Self) -> Self {
        use Relation::{Either, No, Subtype, Unchecked, Undecided};
        match (self, other) {
            (No, _) | (_, No) => No,
            (Undecided, _) | (_, Undecided) => Undecided,
            (Unchecked, _) | (_, Unchecked) => Unchecked,
            (Either, _) | (_, Either) => Either,
            (Subtype, Subtype) => Subtype,
        }
    }
}

/// How the reference or `null` type `from` converts to the reference type `to`.
pub(super) fn relation(
    classes: &ClassTable<'_>,
    from: SourceType,
    to: SourceType,
) -> Result<Relation, LibraryError> {
    relation_in(classes, from, to, &|| None)
}

/// `relation` with the pairs that count for a comparison of type arguments, if it has some.
fn relation_in(
    classes: &ClassTable<'_>,
    from: SourceType,
    to: SourceType,
    pairs: &dyn Fn() -> Option<Pairs>,
) -> Result<Relation, LibraryError> {
    if !is_reference_subtype(classes, from, to)? {
        return Ok(Relation::No);
    }
    if from == SourceType::Null {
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
    from: SourceType,
    parts: &[SourceType],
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
    from: SourceType,
    to: SourceType,
    pairs: &dyn Fn() -> Option<Pairs>,
) -> Result<Relation, LibraryError> {
    let known = |arguments| match arguments {
        TypeArguments::Known(id) => Some(classes.arguments(id)),
        TypeArguments::None | TypeArguments::Given | TypeArguments::Perhaps => None,
    };
    let to_list = known(to.arguments());
    let to_use = Use::of(to, to_list.as_ref().map(|it| it.as_slice()));
    let of_part = |part: SourceType| {
        let list = known(part.arguments());
        let mut question = Question {
            pairs: pairs(),
            ..Question::new(classes)
        };
        question.of_classes(Use::of(part, list.as_ref().map(|it| it.as_slice())), to_use)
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

/// The bounds that give a value the type of a captured type variable (JLS 25 §4.4, §4.9): one, or
/// several that an intersection type has. Nothing if they are not known or no intersection type
/// can have them, or if one of several is a wrapper class, whose value would be unboxed.
pub(super) fn bounds_of_value(
    classes: &ClassTable<'_>,
    capture: &Capture,
    position: usize,
) -> Result<Option<Vec<GenericType>>, LibraryError> {
    let mut question = Question::new(classes);
    let Some(bounds) = question.least_bounds(capture, position) else {
        return Ok(None);
    };
    if bounds.len() > 1 {
        let mut classes_among = 0;
        for bound in &bounds {
            let Some(ty) = erased(classes, bound)?.filter(|_| bound.dims == 0) else {
                return Ok(None);
            };
            if unboxed_type(classes, ty).is_some() {
                return Ok(None);
            }
            let class = class_of(ty).expect("a bound is a class or interface");
            classes_among += usize::from(!classes.record(class)?.is_interface());
        }
        if classes_among > 1 {
            return Ok(None);
        }
    }
    for (at, bound) in bounds.iter().enumerate() {
        for other in &bounds[at + 1..] {
            if !question.agree_on_supertypes([bound, other])? {
                return Ok(None);
            }
        }
    }
    Ok(Some(bounds))
}

/// The erasure of a captured type variable, or of an array of it with `dims` dimensions, for a
/// parameter with the type `declared` in the descriptor: that of the leftmost bound (JLS 25 §4.6).
/// If the descriptor has a class of which that is no subtype, the next bound that is one counts,
/// because the virtual machine takes no other array there. Nothing if the bounds are not known.
pub(super) fn erasure_of_variable(
    classes: &ClassTable<'_>,
    declared: SourceType,
    dims: u8,
    capture: &Capture,
    position: usize,
) -> Result<Option<SourceType>, LibraryError> {
    let Some(bounds) = Question::new(classes).written_bounds(capture, position) else {
        return Ok(None);
    };
    // Each reference passes for one of an interface (JVMS 25 §4.10.1.2).
    let takes_all = class_of(declared).is_some_and(|it| {
        is_interface(classes, it) && declared == SourceType::with_dims(it.into(), dims)
    });
    for bound in &bounds {
        let Some(SourceType::Class(class, _)) = erased(classes, bound)? else {
            return Ok(None);
        };
        let erasure = SourceType::with_dims(class.into(), dims);
        if takes_all || is_reference_subtype(classes, erasure, declared)? {
            return Ok(Some(erasure));
        }
    }
    Ok(None)
}

/// The lower bound of a captured type variable, unless it is the null type. The bounds of the
/// variable are known.
pub(super) fn lower_bound(
    classes: &ClassTable<'_>,
    capture: &Capture,
    position: usize,
) -> Option<GenericType> {
    match Question::new(classes).wildcard(capture, position)? {
        TypeArgument::Super(bound) => Some(bound),
        TypeArgument::Unbounded | TypeArgument::Extends(_) | TypeArgument::Exact(_) => None,
    }
}

/// Whether `from` is a subtype of `to` (JLS 25 §4.10.2, §4.10.3), for the types of two parameters
/// that the methods of one receiver have. Nothing if type arguments leave it open.
pub(super) fn is_parameter_subtype(
    classes: &ClassTable<'_>,
    call: &CallTypes<'_, '_>,
    from: &VariableParameter,
    to: &VariableParameter,
) -> Result<Option<bool>, LibraryError> {
    let mut question = Question::new(classes);
    // The bounds of a variable can be other variables of the receiver.
    let mut open = vec![from.ty.clone()];
    while let Some(ty) = open.pop() {
        if ty == to.ty {
            return Ok(Some(true));
        }
        if let GenericElement::Captured(capture, position) = &ty.element {
            let bounds = question.upper_bounds(capture, *position).into_iter();
            open.extend(bounds.flatten().filter_map(|mut bound| {
                bound.dims = bound.dims.checked_add(ty.dims)?;
                Some(bound)
            }));
        }
    }
    call.is_below_variable(from.upper, to.lower)
}

/// A class with the type arguments of a type that names it.
#[derive(Clone, Copy)]
struct Use<'a> {
    class: ClassType,
    arguments: TypeArguments,
    /// The type arguments, if they are known.
    list: Option<&'a [LevelArguments]>,
}

impl<'a> Use<'a> {
    fn of(ty: SourceType, list: Option<&'a [LevelArguments]>) -> Self {
        Self {
            class: class_of(ty).expect("a class or an array of one can have type arguments"),
            arguments: ty.arguments(),
            list,
        }
    }

    fn of_generic(class: ClassType, ty: &'a GenericType) -> Self {
        let list = ty.arguments();
        Self {
            class,
            arguments: if list.is_some_and(<[_]>::is_empty) {
                TypeArguments::None
            } else {
                TypeArguments::Given
            },
            list,
        }
    }

    fn with_arguments(self, arguments: TypeArguments) -> ClassUse {
        ClassUse {
            class: self.class,
            arguments,
        }
    }
}

/// The comparison of two types, with the work that is left for it. An answer is missing if the
/// types do not tell it, or if a limit is reached: that on the work ends the whole comparison, and
/// that on the depth only the part that is too deep.
struct Question<'c, 'l> {
    classes: &'c ClassTable<'l>,
    /// How many types it has captured.
    captures: u32,
    work: usize,
    depth: usize,
    /// The pairs that can change a "no". Nothing outside a call.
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
    fn of_classes(&mut self, from: Use<'_>, to: Use<'_>) -> Result<Relation, LibraryError> {
        let classes = self.classes;
        let position = if from.class == to.class {
            None
        } else {
            let name = to.class.internal_name(classes);
            let mut types = classes.supertypes(from.class)?.iter();
            let position = types.position(|it| it.record.name == name);
            Some(position.expect("the class is a supertype"))
        };
        let seen = from.with_arguments(from.arguments);
        let view = match position {
            None => classes.own_view(seen)?,
            Some(position) => classes.seen(seen, position)?.0,
        };
        let relation = match view {
            View::Raw if to.arguments == TypeArguments::Perhaps => Relation::Either,
            View::Raw => Relation::Unchecked,
            View::NotRaw => match self.has_contained_arguments(from, position, to)? {
                Some(true) => Relation::Subtype,
                Some(false) => Relation::No,
                None => Relation::Undecided,
            },
            View::Undecided => match self.has_contained_arguments(from, position, to)? {
                Some(true) => Relation::Either,
                Some(false) | None => Relation::Undecided,
            },
        };
        Ok(match relation {
            Relation::No if self.can_be_below_variable(from, to) => Relation::Undecided,
            _ => relation,
        })
    }

    /// Whether `from` can be a subtype of the lower bound of a type variable in `to` whose capture
    /// is not simple. It is then one of the upper bounds, too, which the type arguments of `from`
    /// do not tell.
    fn can_be_below_variable(&self, from: Use<'_>, to: Use<'_>) -> bool {
        let is_above = |capture: &Capture| {
            let mut all = capture.arguments.iter().flat_map(|it| &it.arguments);
            !is_simple_capture(self.captured_class(capture), &capture.arguments)
                && all.any(|it| match it {
                    TypeArgument::Super(lower) => self.can_be_subclass(from.class, lower),
                    _ => false,
                })
        };
        has_variable_of(to.list.unwrap_or_default(), &is_above)
    }

    /// Whether `class` is a subclass of the class of `ty`, or this is not known.
    fn can_be_subclass(&self, class: ClassType, ty: &GenericType) -> bool {
        match erased(self.classes, ty) {
            Ok(Some(ty)) => {
                is_reference_subtype(self.classes, SourceType::erased(class), ty) != Ok(false)
            }
            Ok(None) | Err(_) => true,
        }
    }

    /// Whether the type `from`, if it is not raw, has type arguments for the class `to` that those
    /// of `to` contain. The class is at `position` of the supertypes, or is that of `from`.
    fn has_contained_arguments(
        &mut self,
        from: Use<'_>,
        position: Option<usize>,
        to: Use<'_>,
    ) -> Result<Option<bool>, LibraryError> {
        // The type is raw or has `?` for all type arguments.
        if to.arguments == TypeArguments::Perhaps {
            return Ok(Some(true));
        }
        let Some(to_levels) = to.list else {
            return Ok(None);
        };
        let mut all = to_levels.iter().flat_map(|it| &it.arguments);
        if all.all(|it| *it == TypeArgument::Unbounded) {
            return Ok(Some(true));
        }
        let id = self.new_capture();
        let Some(position) = position else {
            let Some(from_levels) = from.list else {
                return Ok(None);
            };
            let Some(pairs) = paired(from_levels, to_levels) else {
                return Ok(None);
            };
            let class = || Some(&self.classes.supertypes(from.class).ok()?[0]);
            // Few types need the class to tell this.
            let is_simple =
                is_simple_capture(None, from_levels) || is_simple_capture(class(), from_levels);
            let classes = self.classes;
            let answers = pairs.enumerate().map(|(nth, (own, other))| {
                let bounds = |left: &mut usize| {
                    let class = &classes.supertypes(from.class).ok()?[0];
                    let position = position_in_scope(class, from_levels, nth)?;
                    bounds_of_parameter(class, from_levels, position, id, left)
                };
                self.contains_captured(other, own, is_simple, &bounds)
            });
            return Ok(all_hold(answers));
        };
        let types = self.classes.supertypes(from.class)?;
        let given = from.with_arguments(TypeArguments::Given);
        let (_, seen) = self.classes.seen(given, position)?;
        let own = arguments_of_supertype(&types[0], from.list, seen, id, &mut self.work);
        let others = arguments_in_scope(&types[position], to_levels);
        let (Some(own), Some(others)) = (own, others) else {
            return Ok(None);
        };
        let from_levels = from.list.unwrap_or_default();
        let is_simple = is_simple_capture(Some(&types[0]), from_levels);
        let pairs = own.iter().zip(others);
        Ok(all_hold(pairs.map(|((own, position), other)| {
            let bounds = |left: &mut usize| {
                bounds_of_parameter(&types[0], from_levels, (*position)?, id, left)
            };
            self.contains_captured(other, own, is_simple, &bounds)
        })))
    }

    /// `contains` for the type argument `other` of a type whose wildcards are captured, and
    /// whether that capture is simple. If it is not, there can be more subtypes than the bounds
    /// tell.
    fn contains_captured(
        &mut self,
        argument: &TypeArgument,
        other: &TypeArgument,
        is_simple: bool,
        bounds: &dyn Fn(&mut usize) -> Option<Vec<GenericType>>,
    ) -> Option<bool> {
        let found = self.contains(argument, other, bounds);
        if is_simple || found != Some(false) {
            return found;
        }
        let is_certain = match (argument, other) {
            (_, TypeArgument::Exact(_)) => argument.is_closed() && other.is_closed(),
            // The type variable is new, and no other type.
            (TypeArgument::Exact(_), _) => true,
            _ => false,
        };
        is_certain.then_some(false)
    }

    /// Whether the type argument `argument` contains `other` (JLS 25 §4.5.1). A wildcard as
    /// `other` stands for the type variable of its capture (§5.1.10), which is in no other type.
    /// `bounds` gives the declared bounds of its type parameter and takes work from the number.
    /// This can read class files, and gives nothing if one is missing or damaged.
    fn contains(
        &mut self,
        argument: &TypeArgument,
        other: &TypeArgument,
        bounds: &dyn Fn(&mut usize) -> Option<Vec<GenericType>>,
    ) -> Option<bool> {
        use TypeArgument::{Exact, Extends, Super, Unbounded};
        match (argument, other) {
            (Unbounded, _) => Some(true),
            (Exact(ty), Exact(other)) => self.are_equal(other, ty),
            (Exact(_), Extends(_) | Unbounded) | (Super(_), Extends(_) | Unbounded) => Some(false),
            // The type variable of `other` is new.
            (Exact(ty), Super(_)) if ty.is_of_captured_variable() => Some(false),
            (Exact(ty), Super(bound)) => self.is_only_type_above(bound, ty),
            (Extends(bound), Exact(other)) => self.is_subtype(other, bound),
            (Extends(bound), Extends(other)) => match self.is_subtype(other, bound) {
                Some(true) => Some(true),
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
    fn has_subtype(&mut self, bounds: Option<Vec<GenericType>>, ty: &GenericType) -> Option<bool> {
        any_holds(bounds?.iter().map(|bound| self.is_subtype(bound, ty)))
    }

    /// Whether `? super` with this bound is `ty`. The reference compiler takes both as one type if
    /// the type parameter has no other type above the bound, which JLS 25 §4.5.1 does not permit.
    fn is_only_type_above(&mut self, bound: &GenericType, ty: &GenericType) -> Option<bool> {
        self.are_equal(bound, ty).filter(|it| !*it)
    }

    /// Whether `ty` is a subtype of `other`. It is not known if a class file is missing or damaged,
    /// or if one of the pairs can change a "no".
    fn is_subtype(&mut self, ty: &GenericType, other: &GenericType) -> Option<bool> {
        // This needs no class file.
        if self.are_equal(ty, other) == Some(true) {
            return Some(true);
        }
        if self.depth == MAX_DEPTH {
            return None;
        }
        self.work = self.work.checked_sub(1)?;
        self.depth += 1;
        let mark = self.pairs.as_mut().map(|pairs| {
            let mark = pairs.mark();
            pairs.add(self.classes, ty.clone());
            mark
        });
        let mut found = if ty.is_of_captured_variable() || other.is_of_captured_variable() {
            self.is_variable_subtype(ty, other)
        } else {
            self.of_types(ty, other).map_or(None, Relation::is_subtype)
        };
        if let (Some(mut pairs), Some(mark)) = (self.pairs.take(), mark) {
            if found == Some(false) && pairs.has_path_between(self, ty, other) {
                found = None;
            }
            pairs.reset(mark);
            self.pairs = Some(pairs);
        }
        self.depth -= 1;
        found
    }

    /// `is_subtype` if one of the types is a captured type variable or an array of one
    /// (JLS 25 §4.10.2, §4.10.3).
    fn is_variable_subtype(&mut self, ty: &GenericType, other: &GenericType) -> Option<bool> {
        let above = if let GenericElement::Captured(capture, position) = &ty.element {
            // This needs no bound.
            let objects = SourceType::with_dims(ClassType::Object.into(), ty.dims);
            let classes = self.classes;
            if let Ok(Some(other)) = erased(classes, other)
                && is_reference_subtype(classes, objects, other) == Ok(true)
            {
                return Some(true);
            }
            let bounds = self.upper_bounds(capture, *position);
            any_holds(bounds.into_iter().map(|bound| {
                let mut bound = bound?;
                bound.dims = bound.dims.checked_add(ty.dims)?;
                self.is_subtype(&bound, other)
            }))
        } else {
            Some(false)
        };
        if above == Some(true) {
            return above;
        }
        let below = if let GenericElement::Captured(capture, position) = &other.element {
            self.is_below_variable(ty, capture, *position, other.dims)
        } else {
            Some(false)
        };
        any_holds([above, below])
    }

    /// Whether `ty` is a subtype of the lower bound of a captured type variable, or an array of
    /// one with `dims` dimensions of an array of it.
    fn is_below_variable(
        &mut self,
        ty: &GenericType,
        capture: &Capture,
        position: usize,
        dims: u8,
    ) -> Option<bool> {
        let is_known = !matches!(ty.element, GenericElement::Unknown);
        let Some(component_dims) = ty.dims.checked_sub(dims) else {
            return is_known.then_some(false);
        };
        let component = GenericType {
            dims: component_dims,
            ..ty.clone()
        };
        match self.wildcard(capture, position)? {
            TypeArgument::Super(bound) => self.is_subtype(&component, &bound),
            _ => is_known.then_some(false),
        }
    }

    /// The wildcard for which a captured type variable stands.
    fn wildcard(&self, capture: &Capture, position: usize) -> Option<TypeArgument> {
        let class = self.captured_class(capture)?;
        let arguments = arguments_in_scope(class, &capture.arguments)?;
        arguments.get(position).copied().cloned()
    }

    fn captured_class(&self, capture: &Capture) -> Option<&'c Supertype> {
        let class = self.classes.class_type(&capture.class).ok()?;
        self.classes.supertypes(class).ok()?.first()
    }

    /// The upper bounds of a captured type variable (JLS 25 §5.1.10), first that of the wildcard.
    /// The last one is missing if the declared ones are not known.
    fn upper_bounds(&mut self, capture: &Capture, position: usize) -> Vec<Option<GenericType>> {
        let mut bounds = Vec::new();
        if let Some(TypeArgument::Extends(bound)) = self.wildcard(capture, position) {
            bounds.push(Some(bound));
        }
        let class = self.captured_class(capture);
        let declared = class.and_then(|class| {
            bounds_of_parameter(
                class,
                &capture.arguments,
                position,
                capture.id,
                &mut self.work,
            )
        });
        match declared {
            Some(declared) => bounds.extend(declared.into_iter().map(Some)),
            None => bounds.push(None),
        }
        bounds
    }

    /// The upper bounds of a captured type variable as they are written, with those of another
    /// type variable in its place. Nothing if they are not known.
    fn written_bounds(&mut self, capture: &Capture, position: usize) -> Option<Vec<GenericType>> {
        let mut written = Vec::new();
        let mut open = self.upper_bounds(capture, position);
        open.reverse();
        while let Some(bound) = open.pop() {
            let bound = bound?;
            self.work = self.work.checked_sub(1)?;
            if bound.dims == 0
                && let GenericElement::Captured(capture, position) = &bound.element
            {
                let bounds = self.upper_bounds(capture, *position);
                open.extend(bounds.into_iter().rev());
            } else {
                written.push(bound);
            }
        }
        Some(written)
    }

    /// The upper bounds of a captured type variable without those of which another one is a
    /// subtype. Nothing if this is not known.
    fn least_bounds(&mut self, capture: &Capture, position: usize) -> Option<Vec<GenericType>> {
        let mut least: Vec<GenericType> = Vec::new();
        for bound in self.written_bounds(capture, position)? {
            let mut is_needed = true;
            for known in &least {
                is_needed &= !self.is_subtype(known, &bound)?;
            }
            if is_needed {
                let mut kept = Vec::with_capacity(least.len() + 1);
                for known in least {
                    if !self.is_subtype(&bound, &known)? {
                        kept.push(known);
                    }
                }
                kept.push(bound);
                least = kept;
            }
        }
        Some(least)
    }

    /// Whether it is certain that no generic class or interface is a supertype of both types with
    /// different type arguments (JLS 25 §4.4).
    fn agree_on_supertypes(&mut self, [a, b]: [&GenericType; 2]) -> Result<bool, LibraryError> {
        let classes = self.classes;
        let (a_type, b_type) = (erased(classes, a)?, erased(classes, b)?);
        let (Some(a_class), Some(b_class)) = (a_type.and_then(class_of), b_type.and_then(class_of))
        else {
            return Ok(false);
        };
        let (a_types, b_types) = (classes.supertypes(a_class)?, classes.supertypes(b_class)?);
        let (a, b) = (Use::of_generic(a_class, a), Use::of_generic(b_class, b));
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
            let (Some(own), Some(others)) = (own, others) else {
                return Ok(false);
            };
            let mut pairs = own.iter().zip(&others);
            if !pairs.all(|((_, a), (_, b))| self.are_equal(a, b) == Some(true)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The types that the capture of `from` gives the type parameters in scope in its supertype at
    /// `position`, if they are known.
    fn types_for_supertype(
        &mut self,
        from: Use<'_>,
        position: usize,
    ) -> Result<Option<Substitution>, LibraryError> {
        let class = &self.classes.supertypes(from.class)?[0];
        let id = self.new_capture();
        let (view, seen) = self
            .classes
            .seen(from.with_arguments(from.arguments), position)?;
        if view != View::NotRaw {
            return Ok(None);
        }
        let own = from.list.and_then(|it| types_of_parameters(class, it, id));
        let (Some(own), Some(seen)) = (own, &seen.substitution) else {
            return Ok(None);
        };
        let types = seen.iter().map(|(name, ty)| {
            let ty = ty.produce(&own, &mut self.work)?;
            Some((name.clone(), ty))
        });
        Ok(types.collect())
    }

    fn of_types(&mut self, from: &GenericType, to: &GenericType) -> Result<Relation, LibraryError> {
        let classes = self.classes;
        let Some(to_erased) = erased(classes, to)? else {
            return Ok(Relation::Undecided);
        };
        let Some(from_erased) = erased(classes, from)? else {
            // An unknown reference type is certainly a subtype only of what `Object` is one of, and
            // an array of it only of what an array of `Object` is one of.
            let objects = SourceType::with_dims(ClassType::Object.into(), from.dims);
            return Ok(if is_reference_subtype(classes, objects, to_erased)? {
                Relation::Subtype
            } else {
                Relation::Undecided
            });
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
            return Ok(Relation::Undecided);
        };
        if !classes.has_raw_type(to_class)? {
            return Ok(Relation::Undecided);
        }
        let from = Use::of_generic(from_class, from);
        self.of_classes(from, Use::of_generic(to_class, to))
    }

    /// Whether both are one type. The answer is missing also for some different types with
    /// wildcards that the reference compiler takes as one, against JLS 25 §4.5.1.
    fn are_equal(&mut self, a: &GenericType, b: &GenericType) -> Option<bool> {
        self.work = self.work.checked_sub(1)?;
        let (
            GenericElement::Class { name, arguments },
            GenericElement::Class {
                name: other_name,
                arguments: other_arguments,
            },
        ) = (&a.element, &b.element)
        else {
            return self.are_equal_elements(a, b);
        };
        if a.dims != b.dims || name != other_name {
            return Some(false);
        }
        let (levels, others) = (arguments.as_ref()?, other_arguments.as_ref()?);
        if levels.is_empty() != others.is_empty() {
            return Some(false);
        }
        all_hold(paired(levels, others)?.map(|(a, b)| self.are_equal_arguments(a, b)))
    }

    /// `are_equal` if one of the types is not of a class.
    fn are_equal_elements(&mut self, a: &GenericType, b: &GenericType) -> Option<bool> {
        let (capture, position, dims, other) = match (&a.element, &b.element) {
            (GenericElement::Captured(capture, position), GenericElement::Class { .. }) => {
                (capture, *position, a.dims, b)
            }
            (GenericElement::Class { .. }, GenericElement::Captured(capture, position)) => {
                (capture, *position, b.dims, a)
            }
            _ => return a.equals(b),
        };
        let Some(dims) = other.dims.checked_sub(dims) else {
            return Some(false);
        };
        match self.wildcard(capture, position)? {
            TypeArgument::Super(bound) => {
                let other = GenericType {
                    dims,
                    ..other.clone()
                };
                self.is_only_type_above(&bound, &other)
            }
            _ => Some(false),
        }
    }

    fn are_equal_arguments(&mut self, a: &TypeArgument, b: &TypeArgument) -> Option<bool> {
        use TypeArgument::{Exact, Extends, Super, Unbounded};
        match (a, b) {
            (Exact(a), Exact(b)) | (Super(a), Super(b)) => self.are_equal(a, b),
            (Unbounded, Unbounded) => Some(true),
            // The type parameter can have the bound.
            (Extends(a), Extends(b)) => self.are_equal(a, b).filter(|it| *it),
            (Unbounded, Extends(_)) | (Extends(_), Unbounded) => None,
            (Super(bound), Exact(ty)) | (Exact(ty), Super(bound)) => {
                self.is_only_type_above(bound, ty)
            }
            (Exact(_) | Super(_), Unbounded | Extends(_))
            | (Unbounded | Extends(_), Exact(_) | Super(_)) => Some(false),
        }
    }
}

/// The type arguments of two types of one class in pairs. Nothing if they do not belong to the same
/// type parameters, as for class files of different versions.
fn paired<'a>(
    own: &'a [LevelArguments],
    others: &'a [LevelArguments],
) -> Option<impl Iterator<Item = (&'a TypeArgument, &'a TypeArgument)>> {
    let has_same_parameters = own.len() == others.len()
        && own
            .iter()
            .zip(others)
            .all(|(a, b)| a.name_length == b.name_length && a.arguments.len() == b.arguments.len());
    let own = own.iter().flat_map(|it| &it.arguments);
    let others = others.iter().flat_map(|it| &it.arguments);
    has_same_parameters.then(|| own.zip(others))
}

/// The type without its type arguments. Nothing if its class is not known.
fn erased(classes: &ClassTable<'_>, ty: &GenericType) -> Result<Option<SourceType>, LibraryError> {
    let Some(erasure) = ty.erasure(&[]) else {
        return Ok(None);
    };
    class_file_type(classes, &erasure)
}

/// Whether it is known that the erased type `ty` is a subtype of `other`. It is not if a class file
/// is missing or damaged.
pub(super) fn is_known_subtype(
    classes: &ClassTable<'_>,
    ty: &ErasedType,
    other: &ErasedType,
) -> bool {
    let is_subtype = || {
        let other = class_file_type(classes, other)?;
        // This needs no class file of `ty`.
        if other == Some(SourceType::object()) {
            return Ok(true);
        }
        let types = class_file_type(classes, ty)?.zip(other);
        types.map_or(Ok(false), |(ty, other)| {
            is_reference_subtype(classes, ty, other)
        })
    };
    ty == other || is_subtype().is_ok_and(|it: bool| it)
}

/// The type that a class file names. Nothing for a source class that it cannot mean.
fn class_file_type(
    classes: &ClassTable<'_>,
    ty: &ErasedType,
) -> Result<Option<SourceType>, LibraryError> {
    let found = declared_type(classes, ty)?;
    Ok(match class_of(found) {
        Some(ClassType::Source(class)) if !can_be_in_class_file(classes, class)? => None,
        _ => Some(found),
    })
}

#[cfg(test)]
mod tests {
    use super::Relation::{self, Either, No, Subtype, Unchecked, Undecided};
    use super::relation;
    use crate::library::Library;
    use crate::sema::SourceType;
    use crate::sema::library_member::{MemberView, ParameterType, parameter_types};
    use crate::test_library::class_files::{class_path, erased};
    use crate::types::{ClassTable, ClassUse, Intersection, TypeArguments};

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
            ("LList<-{S}>;", "LList<{S}>;", Undecided),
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
            ("LPar<*-{I}>;", "LPar<-{I}*>;", Undecided),
            ("LPar<*-{I}>;", "LPar<{S}*>;", No),
            ("LPar<{I}-{I}>;", "LPar<{S}*>;", No),
            ("LPar<*-{I}>;", "LPar<*-{I}>;", Subtype),
            ("LPar<*-{I}>;", "LPar<+Ljava/lang/Number;*>;", Subtype),
            ("LBroken<-{S}>;", "LBroken<-{I}>;", Undecided),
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
                Undecided,
            ),
            // Equal types inside an argument.
            ("LList<LList<{S}>;>;", "LList<LList<{S}>;>;", Subtype),
            ("LList<LList<{S}>;>;", "LList<LList<*>;>;", No),
            ("LList<LList<*>;>;", "LList<LList<{S}>;>;", No),
            ("LList<LList<{S}>;>;", "LList<LColl<{S}>;>;", No),
            ("LList<LList<+{S}>;>;", "LList<LList<+{S}>;>;", Subtype),
            ("LList<LList<+{S}>;>;", "LList<LList<+{C}>;>;", Undecided),
            ("LList<LList<*>;>;", "LList<LList<+{C}>;>;", Undecided),
            ("LList<LList<+{C}>;>;", "LList<LList<*>;>;", Undecided),
            ("LList<LList<*>;>;", "LList<LList<-{S}>;>;", No),
            ("LList<LList<-{S}>;>;", "LList<LList<-{C}>;>;", No),
            ("LList<LList<-{S}>;>;", "LList<LList<{S}>;>;", Undecided),
            ("LList<LList<{S}>;>;", "LList<LList<-{S}>;>;", Undecided),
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
            ("LTwoWays;", "LColl<{S}>;", Undecided),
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
            ("LList<LGone;>;", "LList<+{C}>;", Undecided),
            ("LList<LLost;>;", "LList<+{C}>;", Undecided),
            // The bounds are needed only if that of the wildcard is no subtype.
            ("LBroken<{S}>;", "LBroken<{S}>;", Subtype),
            ("LBroken<+{S}>;", "LBroken<+{C}>;", Subtype),
            ("LBroken<*>;", "LBroken<+{C}>;", Undecided),
            ("LFar<+{S}>;", "LFar<+{C}>;", Subtype),
            ("LFar<*>;", "LFar<+{C}>;", Undecided),
            ("LNum<**>;", "LNum<+Ljava/lang/Number;*>;", Undecided),
            // The class has two larger types as supertypes in each step.
            (
                "LDeep<{S}>;",
                "LN<-LDeep<LDeep<{S}>;>;-LDeep<LDeep<{S}>;>;>;",
                Undecided,
            ),
            // The class has one such supertype. What is beside it still decides.
            ("LChain<{S}>;", "LColl<-LChain<LChain<{S}>;>;>;", Undecided),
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
                let found = relation(classes, from, to).unwrap();
                if found != row.2 {
                    wrong.push((row, found));
                }
            }
            assert!(wrong.is_empty(), "{wrong:#?}");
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
        ];
        with_types(&pairs, |classes, types| {
            for (at, own, other, expected) in [
                (0, Given, None, Undecided),
                (0, Given, Some(Perhaps), Subtype),
                (0, Given, Some(Raw), Subtype),
                (0, Raw, Some(Perhaps), Either),
                (0, Raw, Some(Given), Unchecked),
                (0, Perhaps, None, Undecided),
                (0, Perhaps, Some(Given), Undecided),
                (0, Perhaps, Some(Perhaps), Either),
                (0, Perhaps, Some(Raw), Subtype),
                (1, Given, None, Subtype),
                (1, Perhaps, None, Either),
                // The raw type sees a raw supertype, and each other one `Coll<String>`.
                (2, Given, None, Subtype),
                (2, Perhaps, None, Either),
                (3, Given, None, No),
                (3, Perhaps, None, Undecided),
            ] {
                let (from, to) = types[at];
                let to = other.map_or(to, |it| to.with_arguments(it));
                let found = relation(classes, from.with_arguments(own), to).unwrap();
                assert_eq!(found, expected, "{at}: {own:?} {other:?}");
            }
            assert_eq!(
                relation(classes, SourceType::Null, types[0].1).unwrap(),
                Subtype
            );
        });
    }

    #[test]
    fn one_part_of_an_intersection_is_enough() {
        let raw = "LRawNames;";
        let integers = "LColl<+Ljava/lang/Comparable<{I}>;>;";
        let rows: &[(&str, &str, &str, Relation)] = &[
            (raw, "LNames;", "LColl<{S}>;", Subtype),
            (raw, "LNames;", "LColl<{I}>;", Unchecked),
            (raw, "LFarColl<*>;", integers, Either),
            ("LNames;", "LFarColl<*>;", integers, Undecided),
            ("LNames;", "LList<{I}>;", "LColl<{C}>;", No),
        ];
        let pairs: Vec<_> = rows
            .iter()
            .flat_map(|(a, b, to, _)| [(*a, *to), (*b, *to)])
            .collect();
        with_types(&pairs, |classes, types| {
            for (row, types) in rows.iter().zip(types.chunks(2)) {
                let part = |ty: SourceType| -> ClassUse { ty.as_class().unwrap() };
                for (a, b) in [(0, 1), (1, 0)] {
                    let intersection = Intersection {
                        class: part(types[a].0),
                        interfaces: vec![part(types[b].0)],
                    };
                    let id = classes.add_intersection(intersection).unwrap();
                    let from = SourceType::Intersection(id);
                    let found = relation(classes, from, types[0].1).unwrap();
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
            ("LFarColl<*>;", "LColl<*>;", integers, Undecided),
        ];
        let pairs: Vec<_> = rows
            .iter()
            .flat_map(|(from, a, b, _)| [(*from, *a), (*from, *b)])
            .collect();
        with_types(&pairs, |classes, types| {
            for (row, types) in rows.iter().zip(types.chunks(2)) {
                let part = |ty: SourceType| -> ClassUse { ty.as_class().unwrap() };
                for (a, b) in [(0, 1), (1, 0)] {
                    let intersection = Intersection {
                        class: part(types[a].1),
                        interfaces: vec![part(types[b].1)],
                    };
                    let id = classes.add_intersection(intersection).unwrap();
                    let to = SourceType::Intersection(id);
                    let found = relation(classes, types[0].0, to).unwrap();
                    assert_eq!(found, row.3, "{row:?}");
                    // Each part of the target has its own part of the source.
                    assert_eq!(relation(classes, to, to).unwrap(), Subtype, "{row:?}");
                }
            }
        });
    }

    #[test]
    fn the_answers_for_two_parts_give_one() {
        for (a, b, or, and) in [
            (Subtype, Subtype, Subtype, Subtype),
            (Subtype, Unchecked, Subtype, Unchecked),
            (Subtype, Either, Subtype, Either),
            (Subtype, Undecided, Subtype, Undecided),
            (Subtype, No, Subtype, No),
            (Either, Unchecked, Either, Unchecked),
            (Either, Undecided, Either, Undecided),
            (Either, No, Either, No),
            (Unchecked, Undecided, Either, Undecided),
            (Unchecked, No, Unchecked, No),
            (Undecided, No, Undecided, No),
        ] {
            assert_eq!((a.or(b), a.and(b)), (or, and), "{a:?} {b:?}");
            assert_eq!((b.or(a), b.and(a)), (or, and), "{b:?} {a:?}");
        }
    }
}
