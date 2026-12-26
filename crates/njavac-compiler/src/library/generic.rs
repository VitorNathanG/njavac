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
        name: Arc<str>,
        erased: ErasedType,
    },
    /// The type parameter at this position of the method.
    OfMethod(usize),
    /// The type variable that the capture gives the type parameter at this position of all in
    /// scope in the class (JLS 25 §5.1.10).
    Captured(Arc<Capture>, usize),
    Unknown,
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

/// The type for each type parameter in scope, the innermost first.
pub(crate) type Substitution = Vec<(Arc<str>, GenericType)>;

/// Whether all parts hold, where a part without an answer matters only if no part fails.
pub(crate) fn all_hold(answers: impl IntoIterator<Item = Option<bool>>) -> Option<bool> {
    let mut known = Some(true);
    for answer in answers {
        match answer {
            Some(true) => {}
            Some(false) => return Some(false),
            None => known = None,
        }
    }
    known
}

/// Whether one of the parts holds, where a part without an answer matters only if none does.
pub(crate) fn any_holds(answers: impl IntoIterator<Item = Option<bool>>) -> Option<bool> {
    all_hold(answers.into_iter().map(|it| it.map(|it| !it))).map(|it| !it)
}

/// Whether the elements of two lists are equal in pairs.
pub(super) fn all_equal<T>(
    a: &[T],
    b: &[T],
    is_equal: impl Fn(&T, &T) -> Option<bool>,
) -> Option<bool> {
    if a.len() != b.len() {
        return Some(false);
    }
    all_hold(a.iter().zip(b).map(|(a, b)| is_equal(a, b)))
}

/// Whether it is certain that each type argument `own` is contained in that of `other`, which
/// belongs to the same class (JLS 25 §4.5.1).
fn are_contained(own: &[LevelArguments], other: &[LevelArguments]) -> bool {
    let is_contained = |(a, b): (&LevelArguments, &LevelArguments)| {
        let mut pairs = a.arguments.iter().zip(&b.arguments);
        a.name_length == b.name_length
            && a.arguments.len() == b.arguments.len()
            && pairs.all(|(a, b)| b.certainly_contains(a))
    };
    own.len() == other.len() && own.iter().zip(other).all(is_contained)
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

    /// Whether it is certain that each type argument is contained in that of `other`, which has
    /// the same erasure (JLS 25 §4.5.1).
    pub(crate) fn has_contained_arguments(&self, other: &Self) -> bool {
        let (Some(own), Some(other)) = (self.arguments(), other.arguments()) else {
            return false;
        };
        are_contained(own, other)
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
                    ty = bounds[*position].first()?;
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

    /// `is_closed`, but the type parameter `name` can be in the type.
    pub(super) fn is_closed_except_for(&self, name: Option<&str>) -> bool {
        !self.has_element(&|it| match it {
            GenericElement::Primitive(_) => false,
            GenericElement::Class { arguments, .. } => arguments.is_none(),
            GenericElement::Named(it) | GenericElement::Variable { name: it, .. } => {
                Some(&**it) != name
            }
            GenericElement::OfMethod(_)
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

    /// Make each type argument of an enclosing class unknown that has a type parameter. The
    /// class file also has the arguments that the source leaves out, as in `Outer<T>.Base` for
    /// `Base`. Such a `T` can belong to another class than the one that names the type, and
    /// nothing tells it from a `T` in scope.
    pub(crate) fn forget_outer_parameters(&mut self) {
        let GenericElement::Class {
            name,
            arguments: Some(levels),
        } = &mut self.element
        else {
            return;
        };
        for level in levels {
            let is_outer = level.name_length != name.len();
            for argument in &mut level.arguments {
                let (TypeArgument::Exact(ty) | TypeArgument::Extends(ty) | TypeArgument::Super(ty)) =
                    argument
                else {
                    continue;
                };
                if is_outer && ty.has_type_parameter() {
                    *ty = Self::UNKNOWN;
                } else {
                    ty.forget_outer_parameters();
                }
            }
        }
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

    /// The type after the types of `substitution` are put in place of the type parameters, all
    /// at the same time.
    pub(crate) fn substitute(&self, substitution: &Substitution) -> Self {
        let mut left = MAX_PRODUCED;
        self.produce(substitution, &mut left)
            .unwrap_or_else(|| match &self.element {
                GenericElement::Class { name, .. } => Self {
                    element: GenericElement::Class {
                        name: Arc::clone(name),
                        arguments: None,
                    },
                    dims: self.dims,
                },
                _ => Self::UNKNOWN,
            })
    }

    /// Like `substitute`, or nothing if this takes more than `left`.
    pub(crate) fn produce(&self, substitution: &Substitution, left: &mut usize) -> Option<Self> {
        let element = match &self.element {
            GenericElement::Named(name) | GenericElement::Variable { name, .. } => {
                let found = substitution.iter().find(|(it, _)| it == name);
                let Some((_, ty)) = found else {
                    return Some(Self::unknown(self.dims));
                };
                ty.count(left)?;
                let dims = ty.dims.checked_add(self.dims);
                return Some(dims.map_or(Self::UNKNOWN, |dims| Self { dims, ..ty.clone() }));
            }
            GenericElement::Class {
                name,
                arguments: Some(levels),
            } => {
                *left = left.checked_sub(1)?;
                let mut produced = Vec::with_capacity(levels.len());
                for level in levels {
                    let arguments = level.arguments.iter();
                    produced.push(LevelArguments {
                        name_length: level.name_length,
                        arguments: arguments
                            .map(|it| it.produce(substitution, left))
                            .collect::<Option<_>>()?,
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
                self.count(left)?;
                element.clone()
            }
        };
        Some(Self {
            element,
            dims: self.dims,
        })
    }

    /// Take the number of types and wildcards from `left`.
    fn count(&self, left: &mut usize) -> Option<()> {
        *left = left.checked_sub(1)?;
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
            | GenericElement::Unknown => return Some(()),
        };
        levels
            .iter()
            .flat_map(|it| &it.arguments)
            .try_for_each(|argument| match argument {
                TypeArgument::Exact(ty) | TypeArgument::Extends(ty) | TypeArgument::Super(ty) => {
                    ty.count(left)
                }
                TypeArgument::Unbounded => {
                    *left = left.checked_sub(1)?;
                    Some(())
                }
            })
    }

    /// Whether the type is a type parameter of the method or an array of one.
    pub(crate) fn is_of_method(&self) -> bool {
        matches!(self.element, GenericElement::OfMethod(_))
    }

    /// Whether the type is an array with `dims` dimensions of an unknown reference type.
    fn equals_unknown(&self, dims: u8) -> Option<bool> {
        let is_primitive = matches!(self.element, GenericElement::Primitive(_));
        (self.dims < dims || is_primitive && self.dims == dims).then_some(false)
    }

    /// Whether both are one type, if the known parts decide this.
    pub(crate) fn equals(&self, other: &Self) -> Option<bool> {
        match (&self.element, &other.element) {
            (GenericElement::Unknown, GenericElement::Unknown) => None,
            (GenericElement::Unknown, _) => other.equals_unknown(self.dims),
            (_, GenericElement::Unknown) => self.equals_unknown(other.dims),
            _ if self.dims != other.dims => Some(false),
            (
                GenericElement::Class { name, arguments },
                GenericElement::Class {
                    name: other,
                    arguments: others,
                },
            ) => {
                if name != other {
                    return Some(false);
                }
                all_equal(arguments.as_ref()?, others.as_ref()?, |a, b| {
                    if a.name_length != b.name_length {
                        return Some(false);
                    }
                    all_equal(&a.arguments, &b.arguments, TypeArgument::equals)
                })
            }
            (
                GenericElement::Variable { name, .. },
                GenericElement::Variable { name: other, .. },
            ) => Some(name == other),
            (a, b) => Some(a == b),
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

    /// Whether it is certain that this argument contains `other` (JLS 25 §4.5.1).
    pub(super) fn certainly_contains(&self, other: &Self) -> bool {
        matches!(self, Self::Unbounded) || self.equals(other) == Some(true)
    }

    pub(super) fn extending(bound: GenericType) -> Self {
        if bound.is_object() {
            Self::Unbounded
        } else {
            Self::Extends(bound)
        }
    }

    pub(super) fn produce(&self, substitution: &Substitution, left: &mut usize) -> Option<Self> {
        Some(match self {
            Self::Exact(ty) => Self::Exact(ty.produce(substitution, left)?),
            Self::Extends(ty) => Self::extending(ty.produce(substitution, left)?),
            Self::Super(ty) => Self::Super(ty.produce(substitution, left)?),
            Self::Unbounded => {
                *left = left.checked_sub(1)?;
                Self::Unbounded
            }
        })
    }

    fn equals(&self, other: &Self) -> Option<bool> {
        match (self, other) {
            (Self::Exact(a), Self::Exact(b))
            | (Self::Extends(a), Self::Extends(b))
            | (Self::Super(a), Self::Super(b)) => a.equals(b),
            // The unknown bound can be `Object`.
            (Self::Unbounded, Self::Extends(bound)) | (Self::Extends(bound), Self::Unbounded) => {
                match bound.element {
                    GenericElement::Unknown if bound.dims == 0 => None,
                    _ => Some(false),
                }
            }
            (a, b) => Some(a == b),
        }
    }
}

/// The types of a method as a member of a class.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum MemberTypes {
    /// Those of the descriptor, and no type parameters.
    Erased,
    Generic(Arc<GenericSignature>),
    /// The signature does not agree with the descriptor or leaves parameters out.
    Unreadable,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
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
            types.map(|it| it.substitute(substitution)).collect()
        };
        Self {
            bounds: self.bounds.iter().map(|it| all(it)).collect(),
            parameters: all(&self.parameters),
            result: self.result.as_ref().map(|it| it.substitute(substitution)),
        }
    }

    /// Whether the signature is a subsignature of `other` (JLS 25 §8.4.2).
    pub(super) fn is_subsignature_of(&self, other: &Self) -> Option<bool> {
        let is_equal = all_hold([
            all_equal(&self.parameters, &other.parameters, GenericType::equals),
            all_equal(&self.bounds, &other.bounds, |a, b| {
                all_hold([contains_all(a, b), contains_all(b, a)])
            }),
        ]);
        if is_equal == Some(true) || !self.bounds.is_empty() {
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
fn contains_all(all: &[GenericType], types: &[GenericType]) -> Option<bool> {
    let is_contained = |ty: &GenericType| any_holds(all.iter().map(|it| it.equals(ty)));
    all_hold(types.iter().map(is_contained))
}
