//! Types with type variables and type arguments (JLS 25 §4.4, §4.5).

use std::sync::Arc;

use super::{
    Certain, ClassType, SourceElement, SourceType, Unknown, all_equal, known_if, take_work,
};
use crate::primitive::PrimitiveType;

/// How many types and wildcards a substitution can produce for one type.
pub(crate) const MAX_PRODUCED: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ResolvedType {
    pub(crate) element: ResolvedElement,
    pub(crate) dims: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ResolvedElement {
    Primitive(PrimitiveType),
    Class {
        class: ClassType,
        /// The type arguments of the class and of those that enclose it, without the classes
        /// that have none. Nothing if they are not known.
        arguments: Option<Vec<LevelArguments>>,
    },
    /// A type parameter of a class.
    Variable {
        parameter: Arc<TypeParameterId>,
        /// Without type arguments.
        erased: SourceType,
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
}

/// A type whose wildcards are captured.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Capture {
    pub(crate) id: CaptureId,
    pub(crate) class: ClassType,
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
    Exact(ResolvedType),
    /// `?`, also with the bound `Object`.
    Unbounded,
    /// `? extends` with this bound.
    Extends(ResolvedType),
    /// `? super` with this bound.
    Super(ResolvedType),
}

/// The type for each type parameter in scope in a class, the innermost first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Substitution(Vec<(Arc<TypeParameterId>, ResolvedType)>);

impl FromIterator<(Arc<TypeParameterId>, ResolvedType)> for Substitution {
    fn from_iter<I: IntoIterator<Item = (Arc<TypeParameterId>, ResolvedType)>>(types: I) -> Self {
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

    pub(crate) fn parameters(&self) -> impl Iterator<Item = &Arc<TypeParameterId>> {
        self.0.iter().map(|(parameter, _)| parameter)
    }

    pub(crate) fn types(&self) -> impl Iterator<Item = &ResolvedType> {
        self.0.iter().map(|(_, ty)| ty)
    }

    pub(crate) fn at(&self, position: usize) -> &ResolvedType {
        &self.0[position].1
    }

    pub(crate) fn types_mut(&mut self) -> impl Iterator<Item = &mut ResolvedType> {
        self.0.iter_mut().map(|(_, ty)| ty)
    }

    pub(crate) fn into_types(self) -> impl Iterator<Item = ResolvedType> {
        self.0.into_iter().map(|(_, ty)| ty)
    }

    /// The same type parameters with other types.
    pub(crate) fn try_map(
        &self,
        mut change: impl FnMut(&ResolvedType) -> Result<ResolvedType, Unknown>,
    ) -> Result<Self, Unknown> {
        let types = self.0.iter();
        types
            .map(|(parameter, ty)| Ok((Arc::clone(parameter), change(ty)?)))
            .collect()
    }

    /// The same type parameters, where those of `types` are replaced in their types.
    pub(crate) fn replaced_by(&self, types: &Self) -> Self {
        let own = self.0.iter();
        own.map(|(parameter, ty)| (Arc::clone(parameter), types.replace(ty)))
            .collect()
    }

    /// Whether both have the same types, if the known parts decide this.
    pub(crate) fn equals(&self, other: &Self) -> Certain {
        all_equal(&self.0, &other.0, |(_, a), (_, b)| a.equals(b))
    }

    /// Without the types of the first `count` type parameters.
    pub(crate) fn without_first(mut self, count: usize) -> Self {
        self.0.drain(..count);
        self
    }

    /// The type with the types in place of the type parameters, all at the same time. A type
    /// parameter without a type here gives an unknown type.
    pub(crate) fn replace(&self, ty: &ResolvedType) -> ResolvedType {
        self.replace_within(ty, &mut { MAX_PRODUCED })
            .unwrap_or_else(|_| ty.without_arguments())
    }

    /// Like `replace`, but without a type if this takes more than `left`.
    pub(crate) fn replace_within(
        &self,
        ty: &ResolvedType,
        left: &mut usize,
    ) -> Result<ResolvedType, Unknown> {
        let element = match &ty.element {
            ResolvedElement::Variable { parameter, .. } => {
                let found = self.0.iter().find(|(it, _)| it == parameter);
                let Some((_, found)) = found else {
                    return Ok(ResolvedType::unknown(ty.dims));
                };
                return found.in_place_of(ty.dims, left);
            }
            ResolvedElement::Class {
                class,
                arguments: Some(levels),
            } => {
                take_work(left)?;
                let mut replaced = Vec::with_capacity(levels.len());
                for level in levels {
                    let arguments = level.arguments.iter();
                    replaced.push(LevelArguments {
                        name_length: level.name_length,
                        arguments: arguments
                            .map(|it| self.replace_argument_within(it, left))
                            .collect::<Result<_, _>>()?,
                    });
                }
                ResolvedElement::Class {
                    class: *class,
                    arguments: Some(replaced),
                }
            }
            element @ (ResolvedElement::Class {
                arguments: None, ..
            }
            | ResolvedElement::Primitive(_)
            | ResolvedElement::OfMethod(_)
            | ResolvedElement::Captured(..)
            | ResolvedElement::Unknown) => {
                ty.count(left)?;
                element.clone()
            }
        };
        Ok(ResolvedType {
            element,
            dims: ty.dims,
        })
    }

    /// `replace_within` for a type argument.
    pub(crate) fn replace_argument_within(
        &self,
        argument: &TypeArgument,
        left: &mut usize,
    ) -> Result<TypeArgument, Unknown> {
        let mut replace = |ty: &ResolvedType| self.replace_within(ty, left);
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
}

impl ResolvedElement {
    fn is_parameter(&self) -> bool {
        matches!(self, Self::Variable { .. } | Self::OfMethod(_))
    }
}

impl ResolvedType {
    pub(crate) const UNKNOWN: Self = Self::unknown(0);

    /// An array with `dims` dimensions of an unknown type.
    pub(crate) const fn unknown(dims: u8) -> Self {
        Self {
            element: ResolvedElement::Unknown,
            dims,
        }
    }

    /// The erased type `erased`.
    pub(crate) fn of_erased(erased: SourceType) -> Self {
        let (element, dims) = erased.element();
        let element = match element {
            SourceElement::Primitive(primitive) => ResolvedElement::Primitive(primitive),
            SourceElement::Class(class) => ResolvedElement::Class {
                class: class.class,
                arguments: Some(Vec::new()),
            },
            SourceElement::Intersection(_) => unreachable!("an erased type is no intersection"),
        };
        Self { element, dims }
    }

    /// The type as it is known if its type arguments are beyond a limit.
    fn without_arguments(&self) -> Self {
        match self.element {
            ResolvedElement::Class { class, .. } => Self {
                element: ResolvedElement::Class {
                    class,
                    arguments: None,
                },
                dims: self.dims,
            },
            _ => Self::UNKNOWN,
        }
    }

    /// The type for a use of a type parameter with `dims` dimensions, which takes its number of
    /// types from `left`.
    pub(crate) fn in_place_of(&self, dims: u8, left: &mut usize) -> Result<Self, Unknown> {
        self.count(left)?;
        let dims = self.dims.checked_add(dims);
        Ok(dims.map_or(Self::UNKNOWN, |dims| Self {
            dims,
            ..self.clone()
        }))
    }

    /// The type arguments of a class type or of the element of an array, if they are known.
    pub(crate) fn arguments(&self) -> Option<&[LevelArguments]> {
        match &self.element {
            ResolvedElement::Class { arguments, .. } => arguments.as_deref(),
            _ => None,
        }
    }

    fn is_object(&self) -> bool {
        matches!(
            self.element,
            ResolvedElement::Class {
                class: ClassType::Object,
                ..
            }
        ) && self.dims == 0
    }

    /// Whether the type has type arguments or could have some.
    pub(crate) fn has_arguments(&self) -> bool {
        match &self.element {
            ResolvedElement::Class { arguments, .. } => {
                arguments.as_ref().is_none_or(|it| !it.is_empty())
            }
            ResolvedElement::Unknown => true,
            ResolvedElement::Primitive(_)
            | ResolvedElement::Variable { .. }
            | ResolvedElement::OfMethod(_)
            | ResolvedElement::Captured(..) => false,
        }
    }

    /// The erasure (JLS 25 §4.6) in a method whose type parameters have `bounds`, if it is
    /// known. That of a captured type variable needs its bounds.
    pub(crate) fn erasure(&self, bounds: &[Vec<ResolvedType>]) -> Option<SourceType> {
        let mut ty = self;
        // The bounds of malformed signatures can form a cycle.
        let mut dims = 0u8;
        for _ in 0..=bounds.len() {
            dims = dims.checked_add(ty.dims)?;
            let element = match &ty.element {
                ResolvedElement::Primitive(primitive) => (*primitive).into(),
                ResolvedElement::Class { class, .. } => (*class).into(),
                ResolvedElement::Variable { erased, .. } => {
                    let (element, own_dims) = erased.element();
                    dims = dims.checked_add(own_dims)?;
                    element
                }
                ResolvedElement::OfMethod(position) => {
                    ty = bounds.get(*position)?.first()?;
                    continue;
                }
                ResolvedElement::Captured(..) | ResolvedElement::Unknown => return None,
            };
            return Some(SourceType::with_dims(element, dims));
        }
        None
    }

    /// The array of the type with `more` dimensions more.
    pub(crate) fn array(mut self, more: u8) -> Result<Self, Unknown> {
        self.dims = self.dims.checked_add(more).ok_or(Unknown::Limit)?;
        Ok(self)
    }

    /// Whether a type parameter is anywhere in the type.
    pub(crate) fn has_type_parameter(&self) -> bool {
        self.has_element(&ResolvedElement::is_parameter)
    }

    /// Whether the type is a captured type variable or an array of one.
    pub(crate) fn is_of_captured_variable(&self) -> bool {
        matches!(self.element, ResolvedElement::Captured(..))
    }

    /// Whether a captured type variable is anywhere in the type.
    pub(crate) fn has_captured_variable(&self) -> bool {
        self.has_element(&|it| matches!(it, ResolvedElement::Captured(..)))
    }

    /// Whether the type variable of a capture for which `holds` is in the type, or in a type whose
    /// capture gives one in it.
    fn has_variable_of(&self, holds: &dyn Fn(&Capture) -> bool) -> bool {
        self.has_element(&|it| match it {
            ResolvedElement::Captured(capture, _) => {
                holds(capture) || has_variable_of(&capture.arguments, holds)
            }
            _ => false,
        })
    }

    /// Add the captures whose type variables the type has, but not those that they mention in turn.
    fn add_captures(&self, found: &mut Vec<Arc<Capture>>) {
        if let ResolvedElement::Captured(capture, _) = &self.element {
            found.push(Arc::clone(capture));
        }
        found.extend(self.arguments().into_iter().flat_map(captures_in));
    }

    /// Whether each part of the type is known and none is a type parameter or a type variable.
    fn is_closed(&self) -> bool {
        !self.has_element(&|it| match it {
            ResolvedElement::Primitive(_) => false,
            ResolvedElement::Class { arguments, .. } => arguments.is_none(),
            ResolvedElement::Variable { .. }
            | ResolvedElement::OfMethod(_)
            | ResolvedElement::Captured(..)
            | ResolvedElement::Unknown => true,
        })
    }

    /// Whether `test` holds for the element of the type or of one in its type arguments.
    fn has_element(&self, test: &impl Fn(&ResolvedElement) -> bool) -> bool {
        test(&self.element)
            || self.arguments().is_some_and(|levels| {
                let mut arguments = levels.iter().flat_map(|it| &it.arguments);
                arguments.any(|it| it.bound().is_some_and(|it| it.has_element(test)))
            })
    }

    /// Take the number of types and wildcards from `left`.
    fn count(&self, left: &mut usize) -> Result<(), Unknown> {
        take_work(left)?;
        let levels = match &self.element {
            ResolvedElement::Class {
                arguments: Some(levels),
                ..
            } => levels,
            ResolvedElement::Captured(capture, _) => &capture.arguments,
            ResolvedElement::Class {
                arguments: None, ..
            }
            | ResolvedElement::Primitive(_)
            | ResolvedElement::Variable { .. }
            | ResolvedElement::OfMethod(_)
            | ResolvedElement::Unknown => return Ok(()),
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
        matches!(self.element, ResolvedElement::OfMethod(_))
    }

    /// Whether the type is an array with `dims` dimensions of an unknown reference type.
    fn equals_unknown(&self, dims: u8) -> Certain {
        let is_primitive = matches!(self.element, ResolvedElement::Primitive(_));
        known_if(self.dims < dims || is_primitive && self.dims == dims, false)
    }

    /// Whether both are one type, if the known parts decide this.
    pub(crate) fn equals(&self, other: &Self) -> Certain {
        match (&self.element, &other.element) {
            (ResolvedElement::Unknown, ResolvedElement::Unknown) => Err(Unknown::TypeArguments),
            (ResolvedElement::Unknown, _) => other.equals_unknown(self.dims),
            (_, ResolvedElement::Unknown) => self.equals_unknown(other.dims),
            _ if self.dims != other.dims => Ok(false),
            (
                ResolvedElement::Class { class, arguments },
                ResolvedElement::Class {
                    class: other,
                    arguments: others,
                },
            ) => {
                if class != other {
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
                ResolvedElement::Variable { parameter, .. },
                ResolvedElement::Variable {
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

/// `ResolvedType::has_variable_of` for a type in the type arguments.
pub(crate) fn has_variable_of(levels: &[LevelArguments], holds: &dyn Fn(&Capture) -> bool) -> bool {
    let mut all = levels.iter().flat_map(|it| &it.arguments);
    all.any(|it| it.bound().is_some_and(|it| it.has_variable_of(holds)))
}

impl TypeArgument {
    /// The type of the argument or the bound of the wildcard.
    fn bound(&self) -> Option<&ResolvedType> {
        match self {
            Self::Exact(ty) | Self::Extends(ty) | Self::Super(ty) => Some(ty),
            Self::Unbounded => None,
        }
    }

    /// Whether each part is known and none is a type parameter or a type variable.
    pub(crate) fn is_closed(&self) -> bool {
        self.bound().is_none_or(ResolvedType::is_closed)
    }

    pub(crate) fn extending(bound: ResolvedType) -> Self {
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
                    ResolvedElement::Unknown if bound.dims == 0 => Err(Unknown::TypeArguments),
                    _ => Ok(false),
                }
            }
            (a, b) => Ok(a == b),
        }
    }
}
