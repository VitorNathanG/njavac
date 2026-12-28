//! Type variables, type arguments and substitutions (JLS 25 §4.4, §4.5).

use std::sync::Arc;

use super::{
    ArgumentsId, Certain, ClassType, ClassUse, Hidden, SourceElement, SourceType, TypeArguments,
    TypeTable, Unknown, all_equal, all_hold, known_if, take_work,
};

/// How many types and wildcards a substitution can produce for one type.
pub(crate) const MAX_PRODUCED: usize = 1024;

/// The number of types in a list is not counted further than this. It is above each limit on them.
const MAX_COUNT: u16 = 4097;

/// What a type variable stands for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Variable {
    /// A type parameter of a class.
    OfClass {
        parameter: TypeParameterId,
        /// Without type arguments. It is the same wherever the type parameter is used.
        erased: SourceType,
    },
    /// The type parameter at this position of the method.
    OfMethod(usize),
    /// The type variable that the capture gives the type parameter at this position of all in
    /// scope in the class (JLS 25 §5.1.10).
    Captured(Capture, usize),
}

/// A type parameter of a class (JLS 25 §8.1.2, §9.1.2). An inner class can have another one with
/// the same name (JLS 25 §6.4.1).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TypeParameterId {
    pub(crate) class: ClassType,
    /// The position among the type parameters that the class declares itself.
    pub(crate) position: usize,
    pub(crate) name: Arc<str>,
}

/// Tells the type variables of different capture conversions apart (JLS 25 §5.1.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CaptureId {
    /// That of the type in which an expression selects a member, by its number among those of the
    /// statement.
    Selection(u32),
    /// That of a type in a comparison, by its number there.
    Comparison(u32),
    /// That of a type from which the search for lower bounds goes on, by its number there.
    Search(u32),
}

/// A type whose wildcards are captured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Capture {
    pub(crate) id: CaptureId,
    pub(crate) class: ClassType,
    pub(crate) arguments: ArgumentsId,
}

/// The type arguments of a class or of one that encloses it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LevelArguments {
    /// The length of the binary name of the class, with which that of the whole type begins.
    pub(crate) name_length: usize,
    pub(crate) arguments: Vec<TypeArgument>,
}

/// A type argument (JLS 25 §4.5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TypeArgument {
    Exact(SourceType),
    /// `?`, also with the bound `Object`.
    Unbounded,
    /// `? extends` with this bound.
    Extends(SourceType),
    /// `? super` with this bound.
    Super(SourceType),
}

impl TypeArgument {
    /// The type of the argument or the bound of the wildcard.
    pub(super) fn bound(self) -> Option<SourceType> {
        match self {
            Self::Exact(ty) | Self::Extends(ty) | Self::Super(ty) => Some(ty),
            Self::Unbounded => None,
        }
    }

    pub(crate) fn extending(bound: SourceType) -> Self {
        // `Object` can have type arguments in a malformed class file.
        if matches!(bound, SourceType::Class(ClassType::Object, _)) {
            Self::Unbounded
        } else {
            Self::Extends(bound)
        }
    }
}

/// What is known about the parts of a type.
#[derive(Clone, Copy, Debug)]
pub(super) struct Facts {
    /// Whether a part or the type arguments of one are not known.
    pub(super) has_unknown: bool,
    /// Whether one of these parts can hide a type variable with a lower bound.
    pub(super) has_hidden_bound: bool,
    pub(super) has_type_parameter: bool,
    pub(super) has_captured_variable: bool,
    /// The number of types and wildcards, with those in the type arguments of captures. It ends at
    /// `MAX_COUNT`.
    pub(super) count: u16,
}

impl Facts {
    pub(super) const NONE: Self = Self {
        has_unknown: false,
        has_hidden_bound: false,
        has_type_parameter: false,
        has_captured_variable: false,
        count: 0,
    };

    const ONE: Self = Self {
        count: 1,
        ..Self::NONE
    };

    fn and(self, other: Self) -> Self {
        Self {
            has_unknown: self.has_unknown || other.has_unknown,
            has_hidden_bound: self.has_hidden_bound || other.has_hidden_bound,
            has_type_parameter: self.has_type_parameter || other.has_type_parameter,
            has_captured_variable: self.has_captured_variable || other.has_captured_variable,
            count: self.count.saturating_add(other.count).min(MAX_COUNT),
        }
    }

    /// Take the number of types and wildcards from `left`. If that is too few, none is left.
    fn take(self, left: &mut usize) -> Result<(), Unknown> {
        let rest = left.checked_sub(usize::from(self.count));
        *left = rest.unwrap_or(0);
        rest.map(|_| ()).ok_or(Unknown::Limit)
    }
}

/// The type for each type parameter in scope in a class, the innermost first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Substitution(Vec<(TypeParameterId, SourceType)>);

impl FromIterator<(TypeParameterId, SourceType)> for Substitution {
    fn from_iter<I: IntoIterator<Item = (TypeParameterId, SourceType)>>(types: I) -> Self {
        Self(types.into_iter().collect())
    }
}

impl Substitution {
    pub(crate) const fn new() -> Self {
        Self(Vec::new())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn parameters(&self) -> impl Iterator<Item = &TypeParameterId> {
        self.0.iter().map(|(parameter, _)| parameter)
    }

    pub(crate) fn types(&self) -> impl Iterator<Item = SourceType> {
        self.0.iter().map(|&(_, ty)| ty)
    }

    pub(crate) fn at(&self, position: usize) -> SourceType {
        self.0[position].1
    }

    pub(crate) fn types_mut(&mut self) -> impl Iterator<Item = &mut SourceType> {
        self.0.iter_mut().map(|(_, ty)| ty)
    }

    fn of(&self, parameter: &TypeParameterId) -> Option<SourceType> {
        let found = self.0.iter().find(|(it, _)| it == parameter);
        found.map(|&(_, ty)| ty)
    }

    /// The same type parameters with other types.
    pub(crate) fn try_map(
        &self,
        mut change: impl FnMut(SourceType) -> Result<SourceType, Unknown>,
    ) -> Result<Self, Unknown> {
        let types = self.0.iter();
        types
            .map(|(parameter, ty)| Ok((parameter.clone(), change(*ty)?)))
            .collect()
    }

    /// The same type parameters, where those of `types` are replaced in their types.
    pub(crate) fn replaced_by(&self, table: &TypeTable, types: &Self) -> Self {
        let own = self.0.iter();
        own.map(|(parameter, ty)| (parameter.clone(), table.replace(types, *ty)))
            .collect()
    }

    /// Whether both have the same types, if the known parts decide this.
    pub(crate) fn equals(&self, table: &TypeTable, other: &Self) -> Certain {
        all_equal(&self.0, &other.0, |(_, a), (_, b)| {
            table.are_declared_equal(*a, *b)
        })
    }

    /// Without the types of the first `count` type parameters.
    pub(crate) fn without_first(mut self, count: usize) -> Self {
        self.0.drain(..count);
        self
    }
}

impl TypeTable {
    /// The variable that `ty` is or has as array element.
    fn variable_of(&self, ty: SourceType) -> Option<Arc<Variable>> {
        match ty.element().0 {
            SourceElement::Variable(id) => Some(self.variable(id)),
            _ => None,
        }
    }

    /// The type parameter of a class that `ty` is.
    pub(crate) fn type_parameter(&self, ty: SourceType) -> Option<TypeParameterId> {
        match &*self.variable_of(ty).filter(|_| !ty.is_array())? {
            Variable::OfClass { parameter, .. } => Some(parameter.clone()),
            Variable::OfMethod(_) | Variable::Captured(..) => None,
        }
    }

    /// Whether the type is a type parameter of the method or an array of one.
    pub(crate) fn is_of_method(&self, ty: SourceType) -> bool {
        matches!(self.variable_of(ty).as_deref(), Some(Variable::OfMethod(_)))
    }

    /// The capture and the position of the captured type variable that `ty` is or has as array
    /// element.
    pub(crate) fn captured_variable(&self, ty: SourceType) -> Option<(Capture, usize)> {
        match *self.variable_of(ty)? {
            Variable::Captured(capture, position) => Some((capture, position)),
            Variable::OfClass { .. } | Variable::OfMethod(_) => None,
        }
    }

    /// Whether a type parameter is anywhere in the type.
    pub(crate) fn has_type_parameter(&self, ty: SourceType) -> bool {
        self.facts(ty).has_type_parameter
    }

    /// Whether a part of the type arguments that is not known can hide a type variable with a lower
    /// bound.
    pub(crate) fn has_hidden_bound(&self, arguments: ArgumentsId) -> bool {
        self.facts_of_arguments(arguments).has_hidden_bound
    }

    /// The captures whose type variables are in the type arguments, but not those that they mention
    /// in turn.
    pub(crate) fn captures_in(&self, arguments: ArgumentsId) -> Vec<Capture> {
        let mut found = Vec::new();
        self.add_captures(arguments, &mut found);
        found
    }

    fn add_captures(&self, arguments: ArgumentsId, found: &mut Vec<Capture>) {
        if !self.facts_of_arguments(arguments).has_captured_variable {
            return;
        }
        for bound in arguments_of(&self.arguments(arguments)).filter_map(TypeArgument::bound) {
            found.extend(self.captured_variable(bound).map(|(capture, _)| capture));
            if let TypeArguments::Known(id) = bound.arguments() {
                self.add_captures(id, found);
            }
        }
    }

    /// The first capture for which `holds` and whose type variable is in the type arguments, or in
    /// those of a type whose capture gives one in them.
    pub(crate) fn find_capture(
        &self,
        arguments: ArgumentsId,
        holds: &dyn Fn(&Capture) -> bool,
    ) -> Option<Capture> {
        let mut found = self.captures_in(arguments);
        let mut next = 0;
        while let Some(&capture) = found.get(next) {
            if holds(&capture) {
                return Some(capture);
            }
            for inner in self.captures_in(capture.arguments) {
                if !found.contains(&inner) {
                    found.push(inner);
                }
            }
            next += 1;
        }
        None
    }

    /// The erasure of `ty` (JLS 25 §4.6) in a method whose type parameters have `bounds`, if it is
    /// known. That of a captured type variable needs its bounds.
    pub(crate) fn erasure(
        &self,
        mut ty: SourceType,
        bounds: &[Vec<SourceType>],
    ) -> Option<SourceType> {
        // The bounds of malformed signatures can form a cycle.
        let mut dims = 0u8;
        for _ in 0..=bounds.len() {
            let (element, own_dims) = ty.element();
            dims = dims.checked_add(own_dims)?;
            let element = match element {
                SourceElement::Primitive(_) | SourceElement::Intersection(_) => element,
                SourceElement::Class(class) => class.class.into(),
                SourceElement::Unknown(_) => return None,
                SourceElement::Variable(id) => match &*self.variable(id) {
                    Variable::OfClass { erased, .. } => {
                        let (element, own_dims) = erased.element();
                        dims = dims.checked_add(own_dims)?;
                        element
                    }
                    Variable::OfMethod(position) => {
                        ty = *bounds.get(*position)?.first()?;
                        continue;
                    }
                    Variable::Captured(..) => return None,
                },
            };
            return Some(SourceType::with_dims(element, dims));
        }
        None
    }

    pub(super) fn facts(&self, ty: SourceType) -> Facts {
        let element = match ty {
            SourceType::Void | SourceType::Null => return Facts::ONE,
            _ => ty.element().0,
        };
        match element {
            SourceElement::Primitive(_) | SourceElement::Intersection(_) => Facts::ONE,
            SourceElement::Unknown(hidden) => Facts {
                has_unknown: true,
                has_hidden_bound: hidden == Hidden::LowerBound,
                ..Facts::ONE
            },
            SourceElement::Class(ClassUse { arguments, .. }) => match arguments {
                TypeArguments::None => Facts::ONE,
                TypeArguments::Given(hidden) | TypeArguments::Perhaps(hidden) => Facts {
                    has_unknown: true,
                    has_hidden_bound: hidden == Hidden::LowerBound,
                    ..Facts::ONE
                },
                TypeArguments::Known(id) => Facts::ONE.and(self.facts_of_arguments(id)),
            },
            SourceElement::Variable(id) => match &*self.variable(id) {
                Variable::OfClass { .. } | Variable::OfMethod(_) => Facts {
                    has_type_parameter: true,
                    ..Facts::ONE
                },
                Variable::Captured(capture, _) => {
                    let inside = self.facts_of_arguments(capture.arguments);
                    Facts {
                        has_captured_variable: true,
                        ..Facts::ONE.and(Facts {
                            count: inside.count,
                            ..Facts::NONE
                        })
                    }
                }
            },
        }
    }

    pub(super) fn facts_of_levels(&self, levels: &[LevelArguments]) -> Facts {
        let facts = arguments_of(levels).map(|it| self.facts_of_argument(it));
        facts.fold(Facts::NONE, Facts::and)
    }

    fn facts_of_argument(&self, argument: TypeArgument) -> Facts {
        argument.bound().map_or(Facts::ONE, |it| self.facts(it))
    }

    /// Whether each part of the argument is known and none is a type parameter or a type variable.
    pub(crate) fn is_closed(&self, argument: TypeArgument) -> bool {
        let facts = self.facts_of_argument(argument);
        !(facts.has_unknown || facts.has_type_parameter || facts.has_captured_variable)
    }

    /// The type for a use of a type parameter with `dims` dimensions, which has the type `ty`. It
    /// takes its number of types from `left`.
    pub(crate) fn in_place_of(
        &self,
        ty: SourceType,
        dims: u8,
        left: &mut usize,
    ) -> Result<SourceType, Unknown> {
        self.facts(ty).take(left)?;
        Ok(ty
            .array(dims)
            .unwrap_or(SourceType::Unknown(Hidden::LowerBound)))
    }

    /// The type `ty` with the types of `types` in place of the type parameters, all at the same
    /// time. A type parameter without a type there gives an unknown type.
    pub(crate) fn replace(&self, types: &Substitution, ty: SourceType) -> SourceType {
        self.replace_within(types, ty, &mut { MAX_PRODUCED })
            .unwrap_or_else(|_| ty.without_known_arguments())
    }

    /// Like `replace`, but without a type if this takes more than `left`.
    pub(crate) fn replace_within(
        &self,
        types: &Substitution,
        ty: SourceType,
        left: &mut usize,
    ) -> Result<SourceType, Unknown> {
        let facts = self.facts(ty);
        if !facts.has_type_parameter {
            facts.take(left)?;
            return Ok(ty);
        }
        let (element, dims) = ty.element();
        match element {
            SourceElement::Variable(id) => match &*self.variable(id) {
                Variable::OfClass { parameter, .. } => match types.of(parameter) {
                    Some(found) => self.in_place_of(found, dims, left),
                    None => Ok(SourceType::with_dims(
                        SourceElement::Unknown(Hidden::LowerBound),
                        dims,
                    )),
                },
                Variable::OfMethod(_) | Variable::Captured(..) => {
                    facts.take(left)?;
                    Ok(ty)
                }
            },
            SourceElement::Class(ClassUse {
                class,
                arguments: TypeArguments::Known(id),
            }) => {
                take_work(left)?;
                let list = self.arguments(id);
                let mut replaced = Vec::with_capacity(list.len());
                for level in &*list {
                    let arguments = level.arguments.iter();
                    replaced.push(LevelArguments {
                        name_length: level.name_length,
                        arguments: arguments
                            .map(|it| self.replace_argument_within(types, *it, left))
                            .collect::<Result<_, _>>()?,
                    });
                }
                let arguments = self.type_arguments(replaced);
                Ok(SourceType::with_dims(
                    ClassUse { class, arguments }.into(),
                    dims,
                ))
            }
            SourceElement::Class(_)
            | SourceElement::Primitive(_)
            | SourceElement::Intersection(_)
            | SourceElement::Unknown(_) => unreachable!("the type has a type parameter"),
        }
    }

    /// `replace_within` for a type argument.
    pub(crate) fn replace_argument_within(
        &self,
        types: &Substitution,
        argument: TypeArgument,
        left: &mut usize,
    ) -> Result<TypeArgument, Unknown> {
        let mut replace = |ty| self.replace_within(types, ty, left);
        Ok(match argument {
            TypeArgument::Exact(ty) => TypeArgument::Exact(replace(ty)?),
            TypeArgument::Extends(ty) => TypeArgument::extending(replace(ty)?),
            TypeArgument::Super(ty) => TypeArgument::Super(replace(ty)?),
            TypeArgument::Unbounded => {
                take_work(left)?;
                TypeArgument::Unbounded
            }
        })
    }

    /// Whether both are one type, if the known parts decide this.
    pub(crate) fn equals(&self, a: SourceType, b: SourceType) -> Certain {
        let ((element, dims), (other, other_dims)) = (a.element(), b.element());
        match (element, other) {
            (SourceElement::Unknown(_), SourceElement::Unknown(_)) => Err(Unknown::TypeArguments),
            (SourceElement::Unknown(_), _) => equals_unknown(b, dims),
            (_, SourceElement::Unknown(_)) => equals_unknown(a, other_dims),
            _ if dims != other_dims => Ok(false),
            (SourceElement::Class(a), SourceElement::Class(b)) => {
                if a.class != b.class {
                    return Ok(false);
                }
                self.equal_arguments(a.arguments, b.arguments)
            }
            (a, b) => Ok(a == b),
        }
    }

    /// `equals` for two types in declarations. If one class has different numbers of type arguments
    /// in them, they are different.
    pub(crate) fn are_declared_equal(&self, a: SourceType, b: SourceType) -> Certain {
        match self.equals(a, b) {
            Err(Unknown::Mismatch) => Ok(false),
            found => found,
        }
    }

    /// `equals` for the type arguments of two types of one class.
    fn equal_arguments(&self, a: TypeArguments, b: TypeArguments) -> Certain {
        let (a, b) = match (a, b) {
            (TypeArguments::Given(_) | TypeArguments::Perhaps(_), _)
            | (_, TypeArguments::Given(_) | TypeArguments::Perhaps(_)) => {
                return Err(Unknown::TypeArguments);
            }
            (TypeArguments::None, TypeArguments::None) => return Ok(true),
            (TypeArguments::None, TypeArguments::Known(_))
            | (TypeArguments::Known(_), TypeArguments::None) => return Ok(false),
            (TypeArguments::Known(a), TypeArguments::Known(b)) => (a, b),
        };
        if a == b && !self.facts_of_arguments(a).has_unknown {
            return Ok(true);
        }
        let (own, others) = (self.arguments(a), self.arguments(b));
        let pairs = paired(&own, &others)?;
        all_hold(pairs.map(|(a, b)| self.equal_type_arguments(a, b)))
    }

    fn equal_type_arguments(&self, a: TypeArgument, b: TypeArgument) -> Certain {
        use TypeArgument::{Exact, Extends, Super, Unbounded};
        match (a, b) {
            (Exact(a), Exact(b)) | (Extends(a), Extends(b)) | (Super(a), Super(b)) => {
                self.equals(a, b)
            }
            // The unknown bound can be `Object`.
            (Unbounded, Extends(SourceType::Unknown(_)))
            | (Extends(SourceType::Unknown(_)), Unbounded) => Err(Unknown::TypeArguments),
            (Unbounded, Unbounded) => Ok(true),
            (Exact(_) | Unbounded | Extends(_) | Super(_), _) => Ok(false),
        }
    }
}

/// The type arguments of all levels.
pub(crate) fn arguments_of(levels: &[LevelArguments]) -> impl Iterator<Item = TypeArgument> {
    levels.iter().flat_map(|it| &it.arguments).copied()
}

/// The type arguments of two types of one class in pairs. They do not belong to the same type
/// parameters if the class files are of different versions.
pub(crate) fn paired(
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

/// Whether the known type `ty` is an array with `dims` dimensions of an unknown reference type.
fn equals_unknown(ty: SourceType, dims: u8) -> Certain {
    let (element, own_dims) = ty.element();
    let is_primitive = matches!(element, SourceElement::Primitive(_));
    known_if(own_dims < dims || is_primitive && own_dims == dims, false)
}

#[cfg(test)]
mod tests {
    use super::super::Unknown::{Limit, TypeArguments as Arguments};
    use super::*;
    use crate::primitive::PrimitiveType;

    /// A type of the class `Object` with the only type argument `argument`.
    fn with_argument(table: &TypeTable, argument: TypeArgument) -> SourceType {
        let level = LevelArguments {
            name_length: 1,
            arguments: vec![argument],
        };
        SourceType::Class(ClassType::Object, table.type_arguments(vec![level]))
    }

    fn array(element: impl Into<SourceElement>, dims: u8) -> SourceType {
        SourceType::with_dims(element.into(), dims)
    }

    #[test]
    fn an_unknown_part_leaves_equality_open() {
        use TypeArgument::{Exact, Extends, Super, Unbounded};
        let table = TypeTable::default();
        let given = SourceType::Class(ClassType::String, TypeArguments::Given(Hidden::Nothing));
        let string = SourceType::string();
        let unknown = |dims| array(SourceElement::Unknown(Hidden::Nothing), dims);
        let of = |argument| with_argument(&table, argument);
        for (a, b, expected) in [
            // Both have one identifier.
            (of(Exact(string)), of(Exact(string)), Ok(true)),
            (of(Exact(unknown(0))), of(Exact(unknown(0))), Err(Arguments)),
            (of(Exact(given)), of(Exact(given)), Err(Arguments)),
            (
                of(of_exact(&table, given)),
                of(of_exact(&table, given)),
                Err(Arguments),
            ),
            (of(Exact(string)), string, Ok(false)),
            (of(Exact(string)), of(Super(string)), Ok(false)),
            (of(Unbounded), of(Extends(unknown(0))), Err(Arguments)),
            (of(Unbounded), of(Extends(unknown(1))), Ok(false)),
            (of(Unbounded), of(Extends(string)), Ok(false)),
            // An unknown type can be `int[]`, but not `int`.
            (unknown(0), array(PrimitiveType::Int, 0), Ok(false)),
            (unknown(0), array(PrimitiveType::Int, 1), Err(Arguments)),
            (unknown(1), array(PrimitiveType::Int, 1), Ok(false)),
            (unknown(1), string, Ok(false)),
            (unknown(1), array(ClassType::String, 1), Err(Arguments)),
        ] {
            assert_eq!(table.equals(a, b), expected, "{a:?} {b:?}");
            assert_eq!(table.equals(b, a), expected, "{b:?} {a:?}");
        }
    }

    #[test]
    fn another_number_of_type_arguments_counts_before_an_unknown_one() {
        let table = TypeTable::default();
        let of = |arguments: &[SourceType]| {
            let level = LevelArguments {
                name_length: 1,
                arguments: arguments.iter().copied().map(TypeArgument::Exact).collect(),
            };
            SourceType::Class(ClassType::Object, table.type_arguments(vec![level]))
        };
        let (string, unknown) = (SourceType::string(), SourceType::Unknown(Hidden::Nothing));
        let with_one = of(&[unknown, of(&[string])]);
        let with_two = of(&[string, of(&[string, string])]);
        assert_eq!(table.equals(with_one, with_two), Err(Unknown::Mismatch));
        assert_eq!(table.are_declared_equal(with_one, with_two), Ok(false));
        let known = of(&[string, of(&[string])]);
        assert_eq!(table.are_declared_equal(with_one, known), Err(Arguments));
    }

    fn of_exact(table: &TypeTable, ty: SourceType) -> TypeArgument {
        TypeArgument::Exact(with_argument(table, TypeArgument::Exact(ty)))
    }

    #[test]
    fn a_type_beyond_the_limit_leaves_nothing() {
        let table = TypeTable::default();
        let nested = with_argument(&table, of_exact(&table, SourceType::string()));
        for (mut left, expected, rest) in
            [(2, Err(Limit), 0), (3, Ok(nested), 0), (4, Ok(nested), 1)]
        {
            let found = table.replace_within(&Substitution::new(), nested, &mut left);
            assert_eq!((found, left), (expected, rest));
        }
    }

    #[test]
    fn a_captured_variable_counts_with_the_types_in_its_capture() {
        let table = TypeTable::default();
        let SourceType::Class(class, TypeArguments::Known(arguments)) =
            with_argument(&table, TypeArgument::Super(SourceType::string()))
        else {
            panic!("the type has a type argument");
        };
        let capture = Capture {
            id: CaptureId::Selection(0),
            class,
            arguments,
        };
        let variable = table.type_variable(Variable::Captured(capture, 0));
        let mut left = 2;
        let types = Substitution::new();
        assert_eq!(
            table.replace_within(&types, variable, &mut left),
            Ok(variable)
        );
        assert_eq!(left, 0);
    }
}
