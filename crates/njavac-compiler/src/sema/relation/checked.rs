//! Which narrowing reference conversions the virtual machine can validate (JLS 25 §5.1.6.2).

use super::super::subtyping::parts;
use super::{Question, captured_form, has_wildcards, known_class, position_in};
use crate::library::{
    LibraryError, View, arguments_in_scope, bounds_with_types, types_of_parameters,
};
use crate::source_type::{
    Certain, ClassType, ClassUse, SourceType, Substitution, TypeArgument, TypeArguments, TypeTable,
    Unknown, UpperType, any_holds, arguments_of, known_if,
};
use crate::types::ClassTable;

/// Whether the virtual machine can validate the narrowing reference conversion from `source` to
/// `target`, which has type arguments, by the class of the value (JLS 25 §5.1.6.2): each type of
/// this class that an object of the type `source` can have is then a subtype of `target`. The
/// elements decide for an array, and the upper bounds for a type variable.
#[inline(never)]
pub(in crate::sema) fn is_checked(
    classes: &ClassTable<'_>,
    source: SourceType,
    target: SourceType,
) -> Result<Certain, LibraryError> {
    let element = target.component(target.dims());
    let to = element.and_then(SourceType::own_class);
    let to = to.expect("only a class has type arguments");
    let mut element = Some(classes.upper(source));
    for _ in 0..target.dims() {
        element = element.and_then(UpperType::component_type);
    }
    let element = element.map(|it| (it, parts(classes, it)));
    let parts = match element {
        // `Object` is a part where each other one is an interface.
        Some((_, Some(parts))) => parts
            .into_iter()
            .filter(|it| *it != UpperType::object())
            .collect(),
        Some((element, None)) => vec![element],
        None => Vec::new(),
    };
    let mut question = Question::new(classes);
    let mut from = Vec::new();
    let mut answers = Vec::new();
    for part in parts.into_iter().filter_map(UpperType::as_class) {
        match question.shared_types(to, part)? {
            Ok(Some(shared)) => {
                answers.push(question.is_checked_from(to, &shared)?);
                from.extend(shared);
            }
            Ok(None) => {}
            Err(reason) => answers.push(Err(reason)),
        }
    }
    // The text leaves open whether several parts can decide together.
    if answers.len() > 1 && !answers.contains(&Ok(true)) {
        let together = question.is_checked_from(to, &from)?;
        answers.push(match together {
            Ok(true) => Err(Unknown::TypeArguments),
            _ => together,
        });
    }
    Ok(any_holds(answers))
}

/// The type arguments for the type variables of a class with which its type is a subtype of others.
struct Solution {
    variables: Substitution,
    arguments: Vec<(SourceType, Option<TypeArgument>)>,
    /// Whether every condition on the type variables is in `arguments`. If not, they can permit
    /// more types than there are.
    is_complete: bool,
}

impl Solution {
    /// Limit `variable` to `argument`. Returns whether it is a type variable of the class.
    fn limit(&mut self, table: &TypeTable, variable: SourceType, argument: TypeArgument) -> bool {
        let Some((_, found)) = self.arguments.iter_mut().find(|(it, _)| *it == variable) else {
            return false;
        };
        match *found {
            _ if argument == TypeArgument::Unbounded || *found == Some(argument) => {}
            None => *found = Some(argument),
            // The one that says more, in each order.
            Some(given) => {
                self.is_complete = false;
                let rank = |it| match it {
                    TypeArgument::Exact(ty) if names_capture(table, ty) => 1,
                    TypeArgument::Exact(_) => 2,
                    _ => 0,
                };
                if rank(argument) > rank(given) {
                    *found = Some(argument);
                }
            }
        }
        true
    }

    /// The type argument in place of `variable`, which is a type variable.
    fn of(&self, variable: TypeArgument) -> TypeArgument {
        let mut found = self.arguments.iter();
        let found = found.find(|(it, _)| TypeArgument::Exact(*it) == variable);
        found
            .and_then(|&(_, it)| it)
            .unwrap_or(TypeArgument::Unbounded)
    }

    /// The answer "no" to the question whether each type with these type arguments is a subtype of
    /// `to`, if it is certain. The conditions in `from` can permit fewer types, or another path can
    /// lead to `to` (JLS 25 §4.10.2). Both are excluded only for simple types: a wildcard in them,
    /// a lower bound, and a type variable of a capture each have bounds that can add something.
    fn certain_no(
        &self,
        question: &mut Question<'_, '_>,
        to: ClassUse,
        from: &[ClassUse],
    ) -> Certain {
        let table = question.classes.types();
        let class = known_class(question.classes, to.class)?;
        let mut is_exact = self.is_complete;
        for ty in from.iter().chain([&to]) {
            let levels = table.levels_of(ty.arguments)?;
            is_exact &= arguments_of(&levels).all(|it| match it {
                TypeArgument::Unbounded => true,
                TypeArgument::Exact(ty) | TypeArgument::Extends(ty) => self.is_simple(table, ty),
                TypeArgument::Super(_) => false,
            });
        }
        let mut limits = self.arguments.iter().map(|(_, it)| it);
        let has_limit = limits.clone().any(Option::is_some);
        let has_open = limits.any(|it| !matches!(it, Some(TypeArgument::Exact(_))));
        for (position, variable) in self.variables.types().enumerate() {
            let left = &mut question.work;
            let bounds = bounds_with_types(table, class, &self.variables, position, left)?;
            is_exact &= bounds.iter().all(|it| self.is_simple(table, *it));
            // A limit of one type parameter can limit another one through a bound.
            let mut others = self.variables.types().filter(|it| *it != variable);
            let names_other = others.any(|it| bounds.iter().any(|ty| names(table, *ty, it)));
            is_exact &= !(has_limit && has_open && names_other);
        }
        known_if(is_exact, false)
    }

    /// Whether `ty` is known and names neither a wildcard nor a type variable of another capture.
    fn is_simple(&self, table: &TypeTable, ty: SourceType) -> bool {
        let Some(element) = ty.component(ty.dims()) else {
            return false;
        };
        let is_own = self.arguments.iter().any(|(it, _)| *it == element);
        if matches!(element, SourceType::Unknown(_))
            || !is_own && table.captured_variable(element).is_some()
        {
            return false;
        }
        match table.levels_of(ty.arguments()) {
            Ok(levels) => arguments_of(&levels)
                .all(|it| matches!(it, TypeArgument::Exact(ty) if self.is_simple(table, ty))),
            Err(_) => false,
        }
    }

    /// Whether `ty` names a type variable of the class, or can hide one.
    fn is_named_in(&self, table: &TypeTable, ty: SourceType) -> bool {
        self.arguments.iter().any(|&(it, _)| names(table, ty, it))
    }
}

/// Whether `ty` names a type variable of a capture, or can hide one.
fn names_capture(table: &TypeTable, ty: SourceType) -> bool {
    any_type_in(table, ty, &|it| table.captured_variable(it).is_some())
}

/// Whether `ty` names the type variable `variable`, or can hide it.
fn names(table: &TypeTable, ty: SourceType, variable: SourceType) -> bool {
    any_type_in(table, ty, &|it| it == variable)
}

/// Whether `is_wanted` holds for the element type of `ty` or of a type in its type arguments, or
/// one of these is not known.
fn any_type_in(table: &TypeTable, ty: SourceType, is_wanted: &impl Fn(SourceType) -> bool) -> bool {
    let element = ty.component(ty.dims());
    if element.is_none_or(|it| matches!(it, SourceType::Unknown(_)) || is_wanted(it)) {
        return true;
    }
    match table.levels_of(ty.arguments()) {
        Ok(levels) => {
            let mut bounds = arguments_of(&levels).filter_map(TypeArgument::bound);
            bounds.any(|it| any_type_in(table, it, is_wanted))
        }
        Err(_) => true,
    }
}

/// `ty` with changed type arguments.
fn with_arguments(
    table: &TypeTable,
    ty: ClassUse,
    change: impl Fn(TypeArgument) -> TypeArgument,
) -> Result<ClassUse, Unknown> {
    let mut levels = Vec::clone(&*table.levels_of(ty.arguments)?);
    for argument in levels.iter_mut().flat_map(|it| &mut it.arguments) {
        *argument = change(*argument);
    }
    let arguments = table.type_arguments(levels);
    Ok(ClassUse { arguments, ..ty })
}

impl Question<'_, '_> {
    /// Whether each type of the class of `to` that is a subtype of all types `from` is one of `to`.
    fn is_checked_from(
        &mut self,
        to: ClassUse,
        from: &[ClassUse],
    ) -> Result<Certain, LibraryError> {
        let (solution, greatest) = match self.solution(to, from) {
            Ok(found) => found,
            Err(reason) => return Ok(Err(reason)),
        };
        // One question makes all captures, so that no two of them have the same number.
        let is_subtype = self.of_classes(greatest, to, false)?.is_subtype();
        Ok(match is_subtype {
            Ok(false) => solution.certain_no(self, to, from),
            _ => is_subtype,
        })
    }

    /// The types with type arguments that an object of the type `from` and of the class of `to` has
    /// by both. Nothing if the two are not related: they have only `Object` in common, or a common
    /// supertype is raw in `from` only. If one is a supertype of the other, only it counts, and
    /// must not be raw in `to` only either.
    fn shared_types(
        &mut self,
        to: ClassUse,
        from: ClassUse,
    ) -> Result<Result<Option<Vec<ClassUse>>, Unknown>, LibraryError> {
        let classes = self.classes;
        let view = classes.own_view(from)?;
        if let View::Undecided(reason) = view {
            return Ok(Err(reason));
        }
        let types = classes.supertypes(from.class)?;
        let types_in_to = classes.supertypes(to.class)?;
        let from_at = position_in(classes, types, to.class);
        let to_at = position_in(classes, types_in_to, from.class);
        // A raw type and `Object` say nothing on the type arguments.
        if from.class == ClassType::Object
            || view == View::Raw && (from_at.is_some() || to_at.is_some())
        {
            return Ok(Ok(Some(Vec::new())));
        }
        // All supertypes need the same capture of `from`.
        let id = self.new_capture();
        let captured = captured_form(classes, from.into(), id).and_then(|it| it.1.own_class());
        let captured = captured.unwrap_or(from);
        let mut shared = None;
        for (at, ty) in types.iter().enumerate() {
            let class = classes.class_type(&ty.record.name)?;
            let position = position_in(classes, types_in_to, class);
            let Some(in_to) = position.filter(|_| class != ClassType::Object) else {
                continue;
            };
            let is_other =
                from_at.is_some_and(|it| it != at) || to_at.is_some_and(|it| it != in_to);
            if is_other {
                continue;
            }
            let (view, seen) = classes.seen(from, at)?;
            let views = (view, classes.seen(to, in_to)?.0);
            if let (View::Undecided(reason), _) | (_, View::Undecided(reason)) = views {
                return Ok(Err(reason));
            }
            let (is_raw, is_raw_in_to) = (views.0 == View::Raw, views.1 == View::Raw);
            let is_direct = from_at.is_some() || to_at.is_some();
            if is_raw && !is_raw_in_to || is_direct && is_raw != is_raw_in_to {
                return Ok(Ok(None));
            }
            let shared = shared.get_or_insert_with(Vec::new);
            if is_raw_in_to || !classes.has_raw_type(class)? {
                continue;
            }
            if at == 0 {
                shared.push(from);
                continue;
            }
            let types = self.types_through(captured, seen)?;
            let own = &classes.supertypes(class)?[0];
            let arguments = types.and_then(|it| own.arguments_with(classes.types(), &it));
            match arguments {
                Ok(arguments) => shared.push(ClassUse { class, arguments }),
                Err(reason) => return Ok(Err(reason)),
            }
        }
        Ok(Ok(shared))
    }

    /// The type arguments with which a type of the class of `to` is a subtype of all types `from`,
    /// and the type with them, of which each such type is a subtype.
    fn solution(
        &mut self,
        to: ClassUse,
        from: &[ClassUse],
    ) -> Result<(Solution, ClassUse), Unknown> {
        let (mut solution, any) = self.any_type(to)?;
        for &from in from {
            self.solve(any, from, &mut solution);
        }
        let found = with_arguments(self.classes.types(), any, |it| solution.of(it))?;
        Ok((solution, found))
    }

    /// The type of the class of `ty` with a type variable for each type argument, none of which has
    /// a limit.
    fn any_type(&mut self, ty: ClassUse) -> Result<(Solution, ClassUse), Unknown> {
        let table = self.classes.types();
        let class = known_class(self.classes, ty.class)?;
        let any = with_arguments(table, ty, |_| TypeArgument::Unbounded)?;
        let variables = types_of_parameters(table, class, any.arguments, self.new_capture())?;
        let arguments = class.arguments_with(table, &variables)?;
        let solution = Solution {
            arguments: variables.types().map(|it| (it, None)).collect(),
            variables,
            is_complete: true,
        };
        Ok((solution, ClassUse { arguments, ..ty }))
    }

    /// Limit the type variables that `ty` names so that it is a subtype of `from`.
    fn solve(&mut self, ty: ClassUse, from: ClassUse, solution: &mut Solution) {
        let limits = self.limits(ty, from);
        solution.is_complete &= limits.is_ok();
        for (ty, given) in limits.unwrap_or_default() {
            self.solve_argument(ty, given, solution);
        }
    }

    /// The types that `ty` gives the type parameters of its supertype of the class of `from`, each
    /// with the type argument of `from` that has to contain it.
    fn limits(
        &mut self,
        ty: ClassUse,
        from: ClassUse,
    ) -> Result<Vec<(SourceType, TypeArgument)>, Unknown> {
        let classes = self.classes;
        known_class(classes, ty.class)?;
        let supertypes = classes
            .supertypes(ty.class)
            .map_err(|_| Unknown::ClassFile)?;
        let position = position_in(classes, supertypes, from.class);
        // Without a common class the cast does not exist, or this condition is not decided.
        let Some(position) = position else {
            return Err(Unknown::TypeArguments);
        };
        if from.arguments == TypeArguments::None {
            return Ok(Vec::new());
        }
        let types = self.types_for_supertype(ty, position);
        let types = types.map_err(|_| Unknown::ClassFile)??;
        let given = classes.types().levels_of(from.arguments)?;
        let given = arguments_in_scope(&supertypes[position], &given)?;
        Ok(types.types().zip(given).collect())
    }

    /// Limit the type variables that `ty` names so that `given` contains it.
    fn solve_argument(&mut self, ty: SourceType, given: TypeArgument, solution: &mut Solution) {
        let table = self.classes.types();
        if given == TypeArgument::Unbounded || solution.limit(table, ty, given) {
            return;
        }
        if !solution.is_named_in(table, ty) {
            return;
        }
        let (bound, as_argument): (_, fn(SourceType) -> TypeArgument) = match given {
            TypeArgument::Exact(bound) => (bound, TypeArgument::Exact),
            TypeArgument::Extends(bound) => (bound, TypeArgument::extending),
            TypeArgument::Unbounded | TypeArgument::Super(_) => {
                solution.is_complete = false;
                return;
            }
        };
        // An array of references is a subtype of another one if its elements are.
        let dims = ty.dims();
        let bound = bound.component(dims).filter(|it| it.is_reference());
        let (Some(ty), Some(bound)) = (ty.component(dims), bound) else {
            solution.is_complete = false;
            return;
        };
        if dims > 0 && solution.limit(table, ty, as_argument(bound)) {
            return;
        }
        // A bound of a wildcard in `ty` can name a type variable, too.
        let levels = table.levels_of(ty.arguments());
        let has_types = levels.is_ok_and(|it| !has_wildcards(&it));
        match (ty.own_class(), bound.own_class()) {
            (Some(ty), Some(bound)) if has_types => self.solve(ty, bound, solution),
            _ => solution.is_complete = false,
        }
    }
}
