//! Types with type variables and type arguments (JLS 25 §4.4, §4.5).

use std::sync::Arc;

use super::JAVA_LANG_OBJECT;
use super::signature::{Element, ErasedType};
use crate::primitive::PrimitiveType;

/// How many types and wildcards a substitution can produce for one type.
const MAX_PRODUCED: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct GenericType {
    pub(crate) element: GenericElement,
    pub(crate) dims: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum GenericElement {
    Primitive(PrimitiveType),
    Class {
        /// The binary name with slashes.
        name: Arc<str>,
        /// The type arguments of the class and of those that enclose it, without the classes
        /// that have none. Nothing if they are not known.
        arguments: Option<Vec<LevelArguments>>,
    },
    /// The name of a type parameter whose declaration was not looked up.
    Named(Arc<str>),
    /// A type parameter of a class.
    Variable {
        parameter: Arc<TypeParameterId>,
        erased: ErasedType,
    },
    /// The type parameter at this position of the method.
    OfMethod(usize),
    /// The type variable that the capture gives the type parameter at this position of all in
    /// scope in the class (JLS 25 §5.1.10).
    Captured(Arc<Capture>, usize),
    Unknown,
}

/// A type parameter of a class (JLS 25 §8.1.2, §9.1.2). An inner class can have another one with
/// the same name (JLS 25 §6.4.1).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TypeParameterId {
    /// The binary name of the class with slashes.
    pub(super) class: Arc<str>,
    /// The position among the type parameters that the class declares itself.
    pub(super) position: usize,
    pub(super) name: Arc<str>,
}

/// Tells the type variables of different capture conversions apart (JLS 25 §5.1.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CaptureId {
    /// That of the type in which an expression selects a member, by its number among those of the
    /// statement.
    Selection(u32),
    /// That of a type in a comparison, by its number there.
    Comparison(u32),
}

/// A type whose wildcards are captured.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Capture {
    pub(crate) id: CaptureId,
    /// The binary name of the class with slashes.
    pub(crate) class: Arc<str>,
    pub(crate) arguments: Vec<LevelArguments>,
}

/// The type arguments of a class or of one that encloses it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LevelArguments {
    /// The length of the binary name of the class, with which that of the whole type begins.
    pub(crate) name_length: usize,
    pub(crate) arguments: Vec<TypeArgument>,
}

/// A type argument (JLS 25 §4.5.1).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TypeArgument {
    Exact(GenericType),
    /// `?`, also with the bound `Object`.
    Unbounded,
    /// `? extends` with this bound.
    Extends(GenericType),
    /// `? super` with this bound.
    Super(GenericType),
}

/// The type for each type parameter in scope in a class, the innermost first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Substitution(Vec<(Arc<TypeParameterId>, GenericType)>);

/// The form of the types that a substitution takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    /// As a class file has them, with the names of type parameters.
    Declared,
    /// With the type parameters that the names mean.
    Resolved,
}

impl FromIterator<(Arc<TypeParameterId>, GenericType)> for Substitution {
    fn from_iter<I: IntoIterator<Item = (Arc<TypeParameterId>, GenericType)>>(types: I) -> Self {
        Self(types.into_iter().collect())
    }
}

impl Substitution {
    pub(crate) const fn new() -> Self {
        Self(Vec::new())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn parameters(&self) -> impl Iterator<Item = &Arc<TypeParameterId>> {
        self.0.iter().map(|(parameter, _)| parameter)
    }

    pub(crate) fn types(&self) -> impl Iterator<Item = &GenericType> {
        self.0.iter().map(|(_, ty)| ty)
    }

    pub(crate) fn at(&self, position: usize) -> &GenericType {
        &self.0[position].1
    }

    pub(super) fn types_mut(&mut self) -> impl Iterator<Item = &mut GenericType> {
        self.0.iter_mut().map(|(_, ty)| ty)
    }

    pub(crate) fn into_types(self) -> impl Iterator<Item = GenericType> {
        self.0.into_iter().map(|(_, ty)| ty)
    }

    /// The same type parameters with other types.
    pub(crate) fn try_map(
        &self,
        mut change: impl FnMut(&GenericType) -> Result<GenericType, Unknown>,
    ) -> Result<Self, Unknown> {
        let types = self.0.iter();
        types
            .map(|(parameter, ty)| Ok((Arc::clone(parameter), change(ty)?)))
            .collect()
    }

    /// The same type parameters, where those of `types` are replaced in their types.
    pub(super) fn replaced_by(&self, types: &Self) -> Self {
        let own = self.0.iter();
        own.map(|(parameter, ty)| (Arc::clone(parameter), types.replace(ty)))
            .collect()
    }

    /// Whether both have the same types, if the known parts decide this.
    pub(super) fn equals(&self, other: &Self) -> Certain {
        all_equal(&self.0, &other.0, |(_, a), (_, b)| a.equals(b))
    }

    /// Without the types of the first `count` type parameters.
    pub(super) fn without_first(mut self, count: usize) -> Self {
        self.0.drain(..count);
        self
    }

    /// The type `ty` of a class file with the types in place of the names. A name means the
    /// innermost declaration (JLS 25 §6.4.1). One without a declaration here gives an unknown type.
    ///
    /// A type argument of an enclosing class is unknown if it has a type variable. A class file has
    /// these arguments also where the source does not write them, and then the `T` in
    /// `Outer<T>.Base` can belong to any class. Nothing tells it from a `T` in scope.
    pub(crate) fn resolve(&self, ty: &GenericType) -> GenericType {
        self.resolve_argument(ty, false)
    }

    /// Like `resolve`, but without a type if this takes more than `left`.
    pub(super) fn resolve_within(
        &self,
        ty: &GenericType,
        left: &mut usize,
    ) -> Result<GenericType, Unknown> {
        self.produce(ty, Form::Declared, false, left)
    }

    /// `resolve` for a type argument, which is one of an enclosing class if `is_outer`.
    pub(super) fn resolve_argument(&self, ty: &GenericType, is_outer: bool) -> GenericType {
        self.apply(ty, Form::Declared, is_outer)
    }

    /// The type with the types in place of the type parameters, all at the same time. A type
    /// parameter without a type here gives an unknown type.
    pub(crate) fn replace(&self, ty: &GenericType) -> GenericType {
        self.apply(ty, Form::Resolved, false)
    }

    /// Like `replace`, but without a type if this takes more than `left`.
    pub(crate) fn replace_within(
        &self,
        ty: &GenericType,
        left: &mut usize,
    ) -> Result<GenericType, Unknown> {
        self.produce(ty, Form::Resolved, false, left)
    }

    /// `replace_within` for a type argument.
    pub(super) fn replace_argument_within(
        &self,
        argument: &TypeArgument,
        left: &mut usize,
    ) -> Result<TypeArgument, Unknown> {
        self.produce_argument(argument, Form::Resolved, false, left)
    }

    fn apply(&self, ty: &GenericType, form: Form, is_outer: bool) -> GenericType {
        let mut left = MAX_PRODUCED;
        self.produce(ty, form, is_outer, &mut left)
            .unwrap_or_else(|_| match &ty.element {
                GenericElement::Class { name, .. } => GenericType {
                    element: GenericElement::Class {
                        name: Arc::clone(name),
                        arguments: None,
                    },
                    dims: ty.dims,
                },
                _ => GenericType::UNKNOWN,
            })
    }

    /// The type is a type argument of an enclosing class if `is_outer`.
    fn produce(
        &self,
        ty: &GenericType,
        form: Form,
        is_outer: bool,
        left: &mut usize,
    ) -> Result<GenericType, Unknown> {
        if form == Form::Declared && is_outer && ty.has_type_parameter() {
            take_work(left)?;
            return Ok(GenericType::UNKNOWN);
        }
        let mut types = self.0.iter();
        let element = match &ty.element {
            element @ (GenericElement::Named(_) | GenericElement::Variable { .. }) => {
                let found = match (form, element) {
                    (Form::Declared, GenericElement::Named(name)) => {
                        types.find(|(it, _)| it.name == *name)
                    }
                    (Form::Resolved, GenericElement::Variable { parameter, .. }) => {
                        types.find(|(it, _)| it == parameter)
                    }
                    _ => None,
                };
                let Some((_, found)) = found else {
                    return Ok(GenericType::unknown(ty.dims));
                };
                found.count(left)?;
                let dims = found.dims.checked_add(ty.dims);
                return Ok(dims.map_or(GenericType::UNKNOWN, |dims| GenericType {
                    dims,
                    ..found.clone()
                }));
            }
            GenericElement::Class {
                name,
                arguments: Some(levels),
            } => {
                take_work(left)?;
                let mut produced = Vec::with_capacity(levels.len());
                for level in levels {
                    let is_outer = level.name_length != name.len();
                    let arguments = level.arguments.iter();
                    produced.push(LevelArguments {
                        name_length: level.name_length,
                        arguments: arguments
                            .map(|it| self.produce_argument(it, form, is_outer, left))
                            .collect::<Result<_, _>>()?,
                    });
                }
                GenericElement::Class {
                    name: Arc::clone(name),
                    arguments: Some(produced),
                }
            }
            element @ (GenericElement::Class {
                arguments: None, ..
            }
            | GenericElement::Primitive(_)
            | GenericElement::OfMethod(_)
            | GenericElement::Captured(..)
            | GenericElement::Unknown) => {
                ty.count(left)?;
                element.clone()
            }
        };
        Ok(GenericType {
            element,
            dims: ty.dims,
        })
    }

    /// `produce` for a type argument, which is one of an enclosing class if `is_outer`.
    fn produce_argument(
        &self,
        argument: &TypeArgument,
        form: Form,
        is_outer: bool,
        left: &mut usize,
    ) -> Result<TypeArgument, Unknown> {
        let mut produce = |ty: &GenericType| self.produce(ty, form, is_outer, left);
        Ok(match argument {
            TypeArgument::Exact(ty) => TypeArgument::Exact(produce(ty)?),
            TypeArgument::Extends(ty) => TypeArgument::extending(produce(ty)?),
            TypeArgument::Super(ty) => TypeArgument::Super(produce(ty)?),
            TypeArgument::Unbounded => {
                take_work(left)?;
                TypeArgument::Unbounded
            }
        })
    }
}

/// Why there is no answer. If there are several reasons, the first one in this order counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Unknown {
    /// A class file is missing or damaged.
    ClassFile,
    /// The class files do not fit each other, because they come from different versions.
    Mismatch,
    /// The question is beyond a limit of the compiler.
    Limit,
    /// The lower bound of a type variable can change the answer.
    LowerBound,
    /// Type arguments leave the answer open. This also stands for each reason without a name.
    TypeArguments,
}

/// Whether something holds, or why this is not known.
pub(crate) type Certain = Result<bool, Unknown>;

/// `answer` if it `is_known`, where nothing else has the reason.
pub(crate) fn known_if(is_known: bool, answer: bool) -> Certain {
    is_known.then_some(answer).ok_or(Unknown::TypeArguments)
}

/// Take one from the work that is `left`.
pub(crate) fn take_work(left: &mut usize) -> Result<(), Unknown> {
    *left = left.checked_sub(1).ok_or(Unknown::Limit)?;
    Ok(())
}

/// Whether all parts hold, where a part without an answer matters only if no part fails.
pub(crate) fn all_hold(answers: impl IntoIterator<Item = Certain>) -> Certain {
    let mut known = Ok(true);
    for answer in answers {
        match (answer, known) {
            (Ok(true), _) => {}
            (Ok(false), _) => return answer,
            (Err(reason), Err(other)) => known = Err(reason.min(other)),
            (Err(_), Ok(_)) => known = answer,
        }
    }
    known
}

/// Whether one of the parts holds, where a part without an answer matters only if none does.
pub(crate) fn any_holds(answers: impl IntoIterator<Item = Certain>) -> Certain {
    all_hold(answers.into_iter().map(|it| it.map(|it| !it))).map(|it| !it)
}

/// Both values, unless one is not known.
pub(crate) fn both<A, B>(a: Result<A, Unknown>, b: Result<B, Unknown>) -> Result<(A, B), Unknown> {
    match (a, b) {
        (Ok(a), Ok(b)) => Ok((a, b)),
        (Err(a), Err(b)) => Err(a.min(b)),
        (Err(reason), Ok(_)) | (Ok(_), Err(reason)) => Err(reason),
    }
}

/// Whether the elements of two lists are equal in pairs.
pub(super) fn all_equal<T>(a: &[T], b: &[T], is_equal: impl Fn(&T, &T) -> Certain) -> Certain {
    if a.len() != b.len() {
        return Ok(false);
    }
    all_hold(a.iter().zip(b).map(|(a, b)| is_equal(a, b)))
}

impl GenericElement {
    fn is_parameter(&self) -> bool {
        matches!(
            self,
            Self::Named(_) | Self::Variable { .. } | Self::OfMethod(_)
        )
    }
}

impl GenericType {
    pub(super) const UNKNOWN: Self = Self::unknown(0);

    /// An array with `dims` dimensions of an unknown type.
    const fn unknown(dims: u8) -> Self {
        Self {
            element: GenericElement::Unknown,
            dims,
        }
    }

    pub(super) fn of_erased(erased: &ErasedType) -> Self {
        let element = match &erased.element {
            Element::Primitive(primitive) => GenericElement::Primitive(*primitive),
            Element::Class(name) => GenericElement::Class {
                name: Arc::clone(name),
                arguments: Some(Vec::new()),
            },
        };
        Self {
            element,
            dims: erased.dims,
        }
    }

    /// The type arguments of a class type or of the element of an array, if they are known.
    pub(crate) fn arguments(&self) -> Option<&[LevelArguments]> {
        match &self.element {
            GenericElement::Class { arguments, .. } => arguments.as_deref(),
            _ => None,
        }
    }

    pub(super) fn is_object(&self) -> bool {
        matches!(&self.element, GenericElement::Class { name, .. } if **name == *JAVA_LANG_OBJECT)
            && self.dims == 0
    }

    /// Whether the type has type arguments or could have some.
    pub(crate) fn has_arguments(&self) -> bool {
        match &self.element {
            GenericElement::Class { arguments, .. } => {
                arguments.as_ref().is_none_or(|it| !it.is_empty())
            }
            GenericElement::Unknown => true,
            GenericElement::Primitive(_)
            | GenericElement::Named(_)
            | GenericElement::Variable { .. }
            | GenericElement::OfMethod(_)
            | GenericElement::Captured(..) => false,
        }
    }

    /// The erasure (JLS 25 §4.6) in a method whose type parameters have `bounds`, if it is
    /// known. That of a captured type variable needs its bounds.
    pub(crate) fn erasure(&self, bounds: &[Vec<GenericType>]) -> Option<ErasedType> {
        let mut ty = self;
        // The bounds of malformed signatures can form a cycle.
        let mut dims = 0u8;
        for _ in 0..=bounds.len() {
            dims = dims.checked_add(ty.dims)?;
            let element = match &ty.element {
                GenericElement::Primitive(primitive) => Element::Primitive(*primitive),
                GenericElement::Class { name, .. } => Element::Class(Arc::clone(name)),
                GenericElement::Variable { erased, .. } => {
                    dims = dims.checked_add(erased.dims)?;
                    erased.element.clone()
                }
                GenericElement::OfMethod(position) => {
                    ty = bounds.get(*position)?.first()?;
                    continue;
                }
                GenericElement::Named(_)
                | GenericElement::Captured(..)
                | GenericElement::Unknown => return None,
            };
            return Some(ErasedType { element, dims });
        }
        None
    }

    /// The array of the type with `more` dimensions more.
    pub(crate) fn array(mut self, more: u8) -> Result<Self, Unknown> {
        self.dims = self.dims.checked_add(more).ok_or(Unknown::Limit)?;
        Ok(self)
    }

    /// Whether the type is a type parameter or an array of one.
    pub(crate) fn is_of_parameter(&self) -> bool {
        self.element.is_parameter()
    }

    /// Whether a type parameter is anywhere in the type.
    pub(crate) fn has_type_parameter(&self) -> bool {
        self.has_element(&GenericElement::is_parameter)
    }

    /// Whether the type is a captured type variable or an array of one.
    pub(crate) fn is_of_captured_variable(&self) -> bool {
        matches!(self.element, GenericElement::Captured(..))
    }

    /// Whether a captured type variable is anywhere in the type.
    pub(super) fn has_captured_variable(&self) -> bool {
        self.has_element(&|it| matches!(it, GenericElement::Captured(..)))
    }

    /// Whether the type variable of a capture for which `holds` is in the type, or in a type whose
    /// capture gives one in it.
    pub(crate) fn has_variable_of(&self, holds: &dyn Fn(&Capture) -> bool) -> bool {
        self.has_element(&|it| match it {
            GenericElement::Captured(capture, _) => {
                holds(capture) || has_variable_of(&capture.arguments, holds)
            }
            _ => false,
        })
    }

    /// Add the captures whose type variables the type has, but not those that they mention in turn.
    fn add_captures(&self, found: &mut Vec<Arc<Capture>>) {
        if let GenericElement::Captured(capture, _) = &self.element {
            found.push(Arc::clone(capture));
        }
        found.extend(self.arguments().into_iter().flat_map(captures_in));
    }

    /// Whether each part of the type is known and none is a type parameter or a type variable.
    pub(super) fn is_closed(&self) -> bool {
        self.is_closed_except_for(None)
    }

    /// `is_closed`, but a type parameter that is not looked up can be in the type as `name`.
    pub(super) fn is_closed_except_for(&self, name: Option<&str>) -> bool {
        !self.has_element(&|it| match it {
            GenericElement::Primitive(_) => false,
            GenericElement::Class { arguments, .. } => arguments.is_none(),
            GenericElement::Named(it) => Some(&**it) != name,
            GenericElement::Variable { .. }
            | GenericElement::OfMethod(_)
            | GenericElement::Captured(..)
            | GenericElement::Unknown => true,
        })
    }

    /// Whether `test` holds for the element of the type or of one in its type arguments.
    fn has_element(&self, test: &impl Fn(&GenericElement) -> bool) -> bool {
        test(&self.element)
            || self.arguments().is_some_and(|levels| {
                let mut arguments = levels.iter().flat_map(|it| &it.arguments);
                arguments.any(|it| it.bound().is_some_and(|it| it.has_element(test)))
            })
    }

    /// Put a position in place of each name that is in `parameters`, those of a method.
    pub(super) fn bind(&mut self, parameters: &[Arc<str>]) {
        match &mut self.element {
            GenericElement::Named(name) => {
                if let Some(position) = parameters.iter().position(|it| it == name) {
                    self.element = GenericElement::OfMethod(position);
                }
            }
            GenericElement::Class {
                arguments: Some(levels),
                ..
            } => {
                for argument in levels.iter_mut().flat_map(|it| &mut it.arguments) {
                    match argument {
                        TypeArgument::Exact(ty)
                        | TypeArgument::Extends(ty)
                        | TypeArgument::Super(ty) => ty.bind(parameters),
                        TypeArgument::Unbounded => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// Take the number of types and wildcards from `left`.
    fn count(&self, left: &mut usize) -> Result<(), Unknown> {
        take_work(left)?;
        let levels = match &self.element {
            GenericElement::Class {
                arguments: Some(levels),
                ..
            } => levels,
            GenericElement::Captured(capture, _) => &capture.arguments,
            GenericElement::Class {
                arguments: None, ..
            }
            | GenericElement::Primitive(_)
            | GenericElement::Named(_)
            | GenericElement::Variable { .. }
            | GenericElement::OfMethod(_)
            | GenericElement::Unknown => return Ok(()),
        };
        levels
            .iter()
            .flat_map(|it| &it.arguments)
            .try_for_each(|argument| match argument {
                TypeArgument::Exact(ty) | TypeArgument::Extends(ty) | TypeArgument::Super(ty) => {
                    ty.count(left)
                }
                TypeArgument::Unbounded => take_work(left),
            })
    }

    /// Whether the type is a type parameter of the method or an array of one.
    pub(crate) fn is_of_method(&self) -> bool {
        matches!(self.element, GenericElement::OfMethod(_))
    }

    /// Whether the type is an array with `dims` dimensions of an unknown reference type.
    fn equals_unknown(&self, dims: u8) -> Certain {
        let is_primitive = matches!(self.element, GenericElement::Primitive(_));
        known_if(self.dims < dims || is_primitive && self.dims == dims, false)
    }

    /// Whether both are one type, if the known parts decide this.
    pub(crate) fn equals(&self, other: &Self) -> Certain {
        match (&self.element, &other.element) {
            (GenericElement::Unknown, GenericElement::Unknown) => Err(Unknown::TypeArguments),
            (GenericElement::Unknown, _) => other.equals_unknown(self.dims),
            (_, GenericElement::Unknown) => self.equals_unknown(other.dims),
            _ if self.dims != other.dims => Ok(false),
            (
                GenericElement::Class { name, arguments },
                GenericElement::Class {
                    name: other,
                    arguments: others,
                },
            ) => {
                if name != other {
                    return Ok(false);
                }
                let (Some(arguments), Some(others)) = (arguments, others) else {
                    return Err(Unknown::TypeArguments);
                };
                all_equal(arguments, others, |a, b| {
                    if a.name_length != b.name_length {
                        return Ok(false);
                    }
                    all_equal(&a.arguments, &b.arguments, TypeArgument::equals)
                })
            }
            (
                GenericElement::Variable { parameter, .. },
                GenericElement::Variable {
                    parameter: other, ..
                },
            ) => Ok(parameter == other),
            (a, b) => Ok(a == b),
        }
    }
}

/// The captures whose type variables are in the type arguments, but not those that they mention in
/// turn.
pub(crate) fn captures_in(levels: &[LevelArguments]) -> Vec<Arc<Capture>> {
    let mut found = Vec::new();
    let arguments = levels.iter().flat_map(|it| &it.arguments);
    for bound in arguments.filter_map(TypeArgument::bound) {
        bound.add_captures(&mut found);
    }
    found
}

/// `GenericType::has_variable_of` for a type in the type arguments.
pub(crate) fn has_variable_of(levels: &[LevelArguments], holds: &dyn Fn(&Capture) -> bool) -> bool {
    let mut all = levels.iter().flat_map(|it| &it.arguments);
    all.any(|it| it.bound().is_some_and(|it| it.has_variable_of(holds)))
}

impl TypeArgument {
    /// The type of the argument or the bound of the wildcard.
    fn bound(&self) -> Option<&GenericType> {
        match self {
            Self::Exact(ty) | Self::Extends(ty) | Self::Super(ty) => Some(ty),
            Self::Unbounded => None,
        }
    }

    /// Whether each part is known and none is a type parameter or a type variable.
    pub(crate) fn is_closed(&self) -> bool {
        self.bound().is_none_or(GenericType::is_closed)
    }

    pub(super) fn extending(bound: GenericType) -> Self {
        if bound.is_object() {
            Self::Unbounded
        } else {
            Self::Extends(bound)
        }
    }

    fn equals(&self, other: &Self) -> Certain {
        match (self, other) {
            (Self::Exact(a), Self::Exact(b))
            | (Self::Extends(a), Self::Extends(b))
            | (Self::Super(a), Self::Super(b)) => a.equals(b),
            // The unknown bound can be `Object`.
            (Self::Unbounded, Self::Extends(bound)) | (Self::Extends(bound), Self::Unbounded) => {
                match bound.element {
                    GenericElement::Unknown if bound.dims == 0 => Err(Unknown::TypeArguments),
                    _ => Ok(false),
                }
            }
            (a, b) => Ok(a == b),
        }
    }
}

/// The types of a method as a member of a class.
#[derive(Clone, Debug)]
pub(super) enum MemberTypes {
    /// Those of the descriptor, and no type parameters.
    Erased,
    Generic(Arc<GenericSignature>),
    /// They are not known, for this reason.
    Unreadable(Unknown),
}

impl PartialEq for MemberTypes {
    /// Types that are not known count as equal, whatever the reasons are.
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Erased, Self::Erased) | (Self::Unreadable(_), Self::Unreadable(_)) => true,
            (Self::Generic(a), Self::Generic(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for MemberTypes {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct GenericSignature {
    /// The bounds of each type parameter.
    pub(super) bounds: Vec<Vec<GenericType>>,
    pub(super) parameters: Vec<GenericType>,
    /// `None` for `void`.
    pub(super) result: Option<GenericType>,
}

impl GenericSignature {
    pub(super) fn substitute(&self, substitution: &Substitution) -> Self {
        let all = |types: &[GenericType]| {
            let types = types.iter();
            types.map(|it| substitution.replace(it)).collect()
        };
        Self {
            bounds: self.bounds.iter().map(|it| all(it)).collect(),
            parameters: all(&self.parameters),
            result: self.result.as_ref().map(|it| substitution.replace(it)),
        }
    }

    /// Whether the signature is a subsignature of `other` (JLS 25 §8.4.2).
    pub(super) fn is_subsignature_of(&self, other: &Self) -> Certain {
        let is_equal = all_hold([
            all_equal(&self.parameters, &other.parameters, GenericType::equals),
            all_equal(&self.bounds, &other.bounds, |a, b| {
                all_hold([contains_all(a, b), contains_all(b, a)])
            }),
        ]);
        if is_equal == Ok(true) || !self.bounds.is_empty() {
            return is_equal;
        }
        let is_erasure = all_equal(&self.parameters, &other.parameters, |own, parameter| {
            let erasure = parameter.erasure(&other.bounds);
            let unknown = GenericType::unknown(parameter.dims);
            own.equals(&erasure.map_or(unknown, |it| GenericType::of_erased(&it)))
        });
        any_holds([is_equal, is_erasure])
    }
}

/// Whether `all` contains each of `types`. The order of bounds has no meaning (JLS 25 §4.4).
fn contains_all(all: &[GenericType], types: &[GenericType]) -> Certain {
    let is_contained = |ty: &GenericType| any_holds(all.iter().map(|it| it.equals(ty)));
    all_hold(types.iter().map(is_contained))
}

#[cfg(test)]
mod tests {
    use super::Unknown::{ClassFile, Limit, LowerBound, Mismatch, TypeArguments};
    use super::{all_hold, any_holds, both};

    #[test]
    fn an_answer_that_decides_wins_and_then_the_first_reason() {
        for (a, b, all, any) in [
            (Ok(true), Ok(false), Ok(false), Ok(true)),
            (Ok(true), Err(Limit), Err(Limit), Ok(true)),
            (Ok(false), Err(Limit), Ok(false), Err(Limit)),
            (
                Err(ClassFile),
                Err(Mismatch),
                Err(ClassFile),
                Err(ClassFile),
            ),
            (Err(Mismatch), Err(Limit), Err(Mismatch), Err(Mismatch)),
            (Err(Limit), Err(LowerBound), Err(Limit), Err(Limit)),
            (
                Err(LowerBound),
                Err(TypeArguments),
                Err(LowerBound),
                Err(LowerBound),
            ),
        ] {
            for answers in [[a, b], [b, a]] {
                assert_eq!(
                    (all_hold(answers), any_holds(answers)),
                    (all, any),
                    "{answers:?}"
                );
            }
        }
        assert_eq!((all_hold([]), any_holds([])), (Ok(true), Ok(false)));
        for (a, b, expected) in [
            (Ok(1), Ok(2), Ok((1, 2))),
            (Ok(1), Err(Limit), Err(Limit)),
            (Err(Limit), Ok(2), Err(Limit)),
            (Err(Mismatch), Err(ClassFile), Err(ClassFile)),
            (Err(ClassFile), Err(Mismatch), Err(ClassFile)),
        ] {
            assert_eq!(both(a, b), expected);
        }
    }
}
