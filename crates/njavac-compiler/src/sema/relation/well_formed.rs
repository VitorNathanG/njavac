//! Whether a parameterized type of the source is well-formed (JLS 25 §4.5).

use super::{
    Certain, Distinctness, Pairs, Paths, Question, captured_form, conflict_in_bounds, erased,
    has_lower_bound, known_class,
};
use crate::library::{
    Supertype, arguments_in_scope, bounds_with_types, own_bounds_with_types, types_of_parameters,
};
use crate::source_type::{
    Capture, ClassUse, SourceType, Substitution, TypeArgument, TypeArguments, Unknown, UpperType,
    any_holds,
};
use crate::types::ClassTable;

/// Why a type argument is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::sema) enum IllFormed {
    /// It is no subtype of a bound of its type parameter.
    OutsideBound,
    /// Two bounds of the type variable that the capture gives a wildcard have no greatest lower
    /// bound (JLS 25 §5.1.10).
    Unrelated([UpperType; 2]),
    /// Two bounds of this type variable give one generic class or interface different type
    /// arguments. The specification does not tell whether that is an error (§4.4, §4.9, §5.1.10).
    TwoParameterizations,
    /// The class files or a limit leave the answer open.
    NotKnown,
}

/// Check the type arguments of the class of `ty` itself, which fit the number of its type
/// parameters. An error comes with the position of the type argument.
pub(in crate::sema) fn check_type_arguments(
    classes: &ClassTable<'_>,
    ty: ClassUse,
) -> Result<(), (usize, IllFormed)> {
    let TypeArguments::Known(arguments) = ty.arguments else {
        return Ok(());
    };
    let Ok(class) = known_class(classes, ty.class) else {
        return Err((0, IllFormed::NotKnown));
    };
    if !class.has_bounded_parameter() {
        return Ok(());
    }
    let levels = classes.types().arguments(arguments);
    let has_lower_bound = has_lower_bound(&levels);
    let Ok(arguments) = arguments_in_scope(class, &levels) else {
        return Err((0, IllFormed::NotKnown));
    };
    let mut question = Question::new(classes);
    question.paths = Some(Box::new(Paths::new(Pairs::none())));
    let Ok(types) = question.types_of_capture(class, ty.into()) else {
        return Err((0, IllFormed::NotKnown));
    };
    let mut check = Check {
        question,
        class,
        types,
        has_lower_bound,
    };
    let own = class.own_parameters().count();
    let arguments = &arguments[..own];
    for (position, &argument) in arguments.iter().enumerate() {
        if let TypeArgument::Exact(ty) = argument {
            check
                .check_type(position, ty)
                .map_err(|it| (position, it))?;
        }
    }
    for (position, &argument) in arguments.iter().enumerate() {
        if let TypeArgument::Extends(bound) = argument {
            let result = check.check_upper_bound(position, bound);
            result.map_err(|it| (position, it))?;
        }
    }
    Ok(())
}

struct Check<'q, 'c, 'l> {
    question: Question<'c, 'l>,
    class: &'q Supertype,
    /// The type arguments of the capture, for the type parameters in scope in the class.
    types: Substitution,
    /// Whether a type argument has a lower bound, through which a path can lead.
    has_lower_bound: bool,
}

impl Check<'_, '_, '_> {
    /// The bounds of the type parameter at `position`, with `types` in place of the type parameters.
    fn bounds_with(
        &mut self,
        types: &Substitution,
        position: usize,
    ) -> Result<Vec<SourceType>, IllFormed> {
        let question = &mut self.question;
        let table = question.classes.types();
        bounds_with_types(table, self.class, types, position, &mut question.work)
            .map_err(|_| IllFormed::NotKnown)
    }

    /// Check a type argument that is the type `ty`.
    fn check_type(&mut self, position: usize, ty: SourceType) -> Result<(), IllFormed> {
        let question = &mut self.question;
        let table = question.classes.types();
        // The specification does not say what the type parameters of the classes around mean in a
        // bound. Here they have the type arguments of these classes.
        let bounds =
            own_bounds_with_types(table, self.class, &self.types, position, &mut question.work);
        for bound in bounds.map_err(|_| IllFormed::NotKnown)? {
            match self.question.is_subtype(ty, bound) {
                Ok(true) => {}
                Ok(false) => return Err(IllFormed::OutsideBound),
                Err(_) => return Err(IllFormed::NotKnown),
            }
        }
        Ok(())
    }

    /// Check the type argument `? extends bound`.
    fn check_upper_bound(&mut self, position: usize, bound: SourceType) -> Result<(), IllFormed> {
        let classes = self.question.classes;
        let variable = self.types.at(position);
        // A full table of types has no variable for the capture.
        let Some((capture, _)) = self.question.variable(variable) else {
            return Err(IllFormed::NotKnown);
        };
        match conflict_in_bounds(classes, &capture, position) {
            Ok(None) => {}
            Ok(Some(conflict)) if self.is_certain(conflict, &capture, position) => {
                return Err(IllFormed::Unrelated(conflict));
            }
            Ok(Some(_)) | Err(_) => return Err(IllFormed::NotKnown),
        }
        let types = self.types.clone();
        let declared = self.bounds_with(&types, position)?;
        let mut types = types;
        let own = types.types_mut().nth(position);
        *own.expect("the position is in scope") = bound;
        let declared_with_bound = self.bounds_with(&types, position)?;
        for (declared, with_bound) in declared.into_iter().zip(declared_with_bound) {
            // The bound is itself a permitted type argument, or the wildcard says no more than `?`.
            let is_permitted = match self.question.is_subtype(bound, with_bound) {
                Ok(true) => Ok(true),
                answer => any_holds([answer, self.question.is_subtype(declared, bound)]),
            };
            match is_permitted {
                Ok(true) => {}
                Ok(false) => self.check_parameterizations(declared, bound)?,
                Err(_) => return Err(IllFormed::NotKnown),
            }
        }
        Ok(())
    }

    /// Whether two bounds without a greatest lower bound stay without one whatever the lower bounds
    /// of the type are. A path through these can connect arrays, and another type variable with a
    /// class (JLS 25 §4.10.2).
    fn is_certain(&mut self, conflict: [UpperType; 2], capture: &Capture, position: usize) -> bool {
        if !self.has_lower_bound {
            return true;
        }
        let bounds = self.question.upper_bounds(capture, position);
        let is_variable =
            |it: Result<SourceType, Unknown>| it.is_ok_and(SourceType::is_type_variable);
        !conflict.iter().any(|it| it.is_array()) && !bounds.into_iter().any(is_variable)
    }

    /// Check that `declared`, for which its bounds stand if it is a type variable, and `bound` give no
    /// class or interface different type arguments. A raw type gives none.
    fn check_parameterizations(
        &mut self,
        declared: SourceType,
        bound: SourceType,
    ) -> Result<(), IllFormed> {
        let question = &mut self.question;
        let declared = match question.variable(declared) {
            Some((capture, position)) => question.written_bounds(&capture, position),
            None => Ok(vec![declared]),
        };
        for declared in declared.map_err(|_| IllFormed::NotKnown)? {
            match question.compare_shared_arguments(declared, bound) {
                Distinctness::Compatible => {}
                Distinctness::NotKnown | Distinctness::Open => return Err(IllFormed::NotKnown),
                Distinctness::Distinct => return Err(IllFormed::TwoParameterizations),
            }
        }
        Ok(())
    }
}

impl Question<'_, '_> {
    /// The types that the capture of `ty` gives the type parameters in scope in its class. The paths
    /// through its lower bounds count from now on.
    fn types_of_capture(
        &mut self,
        class: &Supertype,
        ty: SourceType,
    ) -> Result<Substitution, Unknown> {
        let mut captured = self.capture_with_pairs(ty);
        let id = self.new_capture();
        if captured == ty {
            captured = captured_form(self.classes, ty, id).map_or(ty, |it| it.1);
        }
        types_of_parameters(self.classes.types(), class, captured.arguments(), id)
    }

    /// Whether `a` and `b`, which are no type variables, give each generic class or interface that is
    /// a supertype of both the same type arguments.
    fn compare_shared_arguments(&mut self, a: SourceType, b: SourceType) -> Distinctness {
        let is_read = |ty| matches!(erased(self.classes, ty), Ok(Ok(_)));
        let (true, true, Some(a), Some(b)) =
            (is_read(a), is_read(b), UpperType::of(a), UpperType::of(b))
        else {
            return Distinctness::NotKnown;
        };
        let compare = |question: &mut Self, a, b| answer_of(question.are_equal(a, b));
        let found = self.compare_parameterizations(a, b, &compare);
        found.unwrap_or(Distinctness::NotKnown)
    }
}

/// What it means for two type arguments whether they are equal.
fn answer_of(are_equal: Certain) -> Distinctness {
    match are_equal {
        Ok(true) => Distinctness::Compatible,
        Ok(false) => Distinctness::Distinct,
        Err(_) => Distinctness::NotKnown,
    }
}
