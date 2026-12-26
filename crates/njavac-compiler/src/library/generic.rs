//! Types with type variables and type arguments as class files write them (JLS 25 §4.4, §4.5), and
//! what they mean in a class.

use std::sync::Arc;

use super::signature::{Element, ErasedType};
use crate::primitive::PrimitiveType;
use crate::source_type::{
    Certain, JAVA_LANG_OBJECT, LevelArguments, MAX_PRODUCED, ResolvedElement, ResolvedType,
    Substitution, TypeArgument, TypeTable, Unknown, all_equal, all_hold, any_holds, take_work,
};

/// A type as a signature has it, with names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GenericType {
    pub(crate) element: GenericElement,
    pub(crate) dims: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GenericElement {
    Primitive(PrimitiveType),
    Class {
        /// The binary name with slashes.
        name: Arc<str>,
        /// The type arguments of the class and of those that enclose it, without the classes
        /// that have none.
        arguments: Vec<ParsedLevelArguments>,
    },
    /// A type parameter of a class, whose declaration was not looked up.
    Named(Arc<str>),
    /// The type parameter at this position of the method.
    OfMethod(usize),
}

/// The type arguments of a class or of one that encloses it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedLevelArguments {
    /// The length of the binary name of the class, with which that of the whole type begins.
    pub(crate) name_length: usize,
    pub(crate) arguments: Vec<ParsedTypeArgument>,
}

/// A type argument (JLS 25 §4.5.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ParsedTypeArgument {
    Exact(GenericType),
    /// `?`, also with the bound `Object`.
    Unbounded,
    /// `? extends` with this bound.
    Extends(GenericType),
    /// `? super` with this bound.
    Super(GenericType),
}

impl GenericType {
    pub(crate) fn of_erased(erased: &ErasedType) -> Self {
        let element = match &erased.element {
            Element::Primitive(primitive) => GenericElement::Primitive(*primitive),
            Element::Class(name) => GenericElement::Class {
                name: Arc::clone(name),
                arguments: Vec::new(),
            },
        };
        Self {
            element,
            dims: erased.dims,
        }
    }

    pub(super) fn is_object(&self) -> bool {
        matches!(&self.element, GenericElement::Class { name, .. } if **name == *JAVA_LANG_OBJECT)
            && self.dims == 0
    }

    /// The erasure (JLS 25 §4.6) in a method whose type parameters have `bounds`, if it does not
    /// depend on a type parameter of a class.
    pub(super) fn erasure(&self, bounds: &[Vec<GenericType>]) -> Option<ErasedType> {
        let mut ty = self;
        // The bounds of malformed signatures can form a cycle.
        let mut dims = 0u8;
        for _ in 0..=bounds.len() {
            dims = dims.checked_add(ty.dims)?;
            let element = match &ty.element {
                GenericElement::Primitive(primitive) => Element::Primitive(*primitive),
                GenericElement::Class { name, .. } => Element::Class(Arc::clone(name)),
                GenericElement::OfMethod(position) => {
                    ty = bounds.get(*position)?.first()?;
                    continue;
                }
                GenericElement::Named(_) => return None,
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
    fn has_type_parameter(&self) -> bool {
        self.has_element(&GenericElement::is_parameter)
    }

    /// Whether no type parameter is in the type, except that of a class with the name `name`.
    pub(super) fn is_closed_except_for(&self, name: Option<&str>) -> bool {
        !self.has_element(&|it| match it {
            GenericElement::Primitive(_) | GenericElement::Class { .. } => false,
            GenericElement::Named(it) => Some(&**it) != name,
            GenericElement::OfMethod(_) => true,
        })
    }

    /// Whether `test` holds for the element of the type or of one in its type arguments.
    fn has_element(&self, test: &impl Fn(&GenericElement) -> bool) -> bool {
        if test(&self.element) {
            return true;
        }
        let GenericElement::Class { arguments, .. } = &self.element else {
            return false;
        };
        let mut arguments = arguments.iter().flat_map(|it| &it.arguments);
        arguments.any(|it| match it {
            ParsedTypeArgument::Exact(ty)
            | ParsedTypeArgument::Extends(ty)
            | ParsedTypeArgument::Super(ty) => ty.has_element(test),
            ParsedTypeArgument::Unbounded => false,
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
            GenericElement::Class { arguments, .. } => {
                for argument in arguments.iter_mut().flat_map(|it| &mut it.arguments) {
                    match argument {
                        ParsedTypeArgument::Exact(ty)
                        | ParsedTypeArgument::Extends(ty)
                        | ParsedTypeArgument::Super(ty) => ty.bind(parameters),
                        ParsedTypeArgument::Unbounded => {}
                    }
                }
            }
            GenericElement::Primitive(_) | GenericElement::OfMethod(_) => {}
        }
    }
}

impl GenericElement {
    fn is_parameter(&self) -> bool {
        matches!(self, Self::Named(_) | Self::OfMethod(_))
    }
}

impl ParsedTypeArgument {
    pub(super) fn extending(bound: GenericType) -> Self {
        if bound.is_object() {
            Self::Unbounded
        } else {
            Self::Extends(bound)
        }
    }
}

impl Substitution {
    /// The type `ty` of a class file with the types in place of the names. A name means the
    /// innermost declaration (JLS 25 §6.4.1). One without a declaration here gives an unknown type.
    ///
    /// A type argument of an enclosing class is unknown if it has a type variable. A class file has
    /// these arguments also where the source does not write them, and then the `T` in
    /// `Outer<T>.Base` can belong to any class. Nothing tells it from a `T` in scope.
    pub(crate) fn resolve(&self, table: &TypeTable, ty: &GenericType) -> ResolvedType {
        self.resolve_argument(table, ty, false)
    }

    /// Like `resolve`, but without a type if this takes more than `left`.
    pub(super) fn resolve_within(
        &self,
        table: &TypeTable,
        ty: &GenericType,
        left: &mut usize,
    ) -> Result<ResolvedType, Unknown> {
        self.translate(table, ty, false, left)
    }

    /// `resolve` for a type argument, which is one of an enclosing class if `is_outer`.
    pub(super) fn resolve_argument(
        &self,
        table: &TypeTable,
        ty: &GenericType,
        is_outer: bool,
    ) -> ResolvedType {
        self.translate(table, ty, is_outer, &mut { MAX_PRODUCED })
            .unwrap_or_else(|_| match &ty.element {
                GenericElement::Class { name, .. } => ResolvedType {
                    element: ResolvedElement::Class {
                        class: table.class_named(name),
                        arguments: None,
                    },
                    dims: ty.dims,
                },
                _ => ResolvedType::UNKNOWN,
            })
    }

    /// The type is a type argument of an enclosing class if `is_outer`.
    fn translate(
        &self,
        table: &TypeTable,
        ty: &GenericType,
        is_outer: bool,
        left: &mut usize,
    ) -> Result<ResolvedType, Unknown> {
        if is_outer && ty.has_type_parameter() {
            take_work(left)?;
            return Ok(ResolvedType::UNKNOWN);
        }
        if let GenericElement::Named(name) = &ty.element {
            let position = self.parameters().position(|it| it.name == *name);
            return match position {
                Some(position) => self.at(position).in_place_of(ty.dims, left),
                None => Ok(ResolvedType::unknown(ty.dims)),
            };
        }
        take_work(left)?;
        let element = match &ty.element {
            GenericElement::Primitive(primitive) => ResolvedElement::Primitive(*primitive),
            GenericElement::OfMethod(position) => ResolvedElement::OfMethod(*position),
            GenericElement::Class { name, arguments } => {
                let mut levels = Vec::with_capacity(arguments.len());
                for level in arguments {
                    let is_outer = level.name_length != name.len();
                    let arguments = level.arguments.iter();
                    levels.push(LevelArguments {
                        name_length: level.name_length,
                        arguments: arguments
                            .map(|it| self.translate_argument(table, it, is_outer, left))
                            .collect::<Result<_, _>>()?,
                    });
                }
                ResolvedElement::Class {
                    class: table.class_named(name),
                    arguments: Some(levels),
                }
            }
            GenericElement::Named(_) => unreachable!("a name is looked up above"),
        };
        Ok(ResolvedType {
            element,
            dims: ty.dims,
        })
    }

    /// `translate` for a type argument, which is one of an enclosing class if `is_outer`.
    fn translate_argument(
        &self,
        table: &TypeTable,
        argument: &ParsedTypeArgument,
        is_outer: bool,
        left: &mut usize,
    ) -> Result<TypeArgument, Unknown> {
        let mut translate = |ty: &GenericType| self.translate(table, ty, is_outer, left);
        Ok(match argument {
            ParsedTypeArgument::Exact(ty) => TypeArgument::Exact(translate(ty)?),
            ParsedTypeArgument::Extends(ty) => TypeArgument::extending(translate(ty)?),
            ParsedTypeArgument::Super(ty) => TypeArgument::Super(translate(ty)?),
            ParsedTypeArgument::Unbounded => {
                take_work(left)?;
                TypeArgument::Unbounded
            }
        })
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
    pub(super) bounds: Vec<Vec<ResolvedType>>,
    pub(super) parameters: Vec<ResolvedType>,
    /// `None` for `void`.
    pub(super) result: Option<ResolvedType>,
}

impl GenericSignature {
    pub(super) fn substitute(&self, substitution: &Substitution) -> Self {
        let all = |types: &[ResolvedType]| {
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
            all_equal(&self.parameters, &other.parameters, ResolvedType::equals),
            all_equal(&self.bounds, &other.bounds, |a, b| {
                all_hold([contains_all(a, b), contains_all(b, a)])
            }),
        ]);
        if is_equal == Ok(true) || !self.bounds.is_empty() {
            return is_equal;
        }
        let is_erasure = all_equal(&self.parameters, &other.parameters, |own, parameter| {
            let erasure = parameter.erasure(&other.bounds);
            let unknown = ResolvedType::unknown(parameter.dims);
            own.equals(&erasure.map_or(unknown, ResolvedType::of_erased))
        });
        any_holds([is_equal, is_erasure])
    }
}

/// Whether `all` contains each of `types`. The order of bounds has no meaning (JLS 25 §4.4).
fn contains_all(all: &[ResolvedType], types: &[ResolvedType]) -> Certain {
    let is_contained = |ty: &ResolvedType| any_holds(all.iter().map(|it| it.equals(ty)));
    all_hold(types.iter().map(is_contained))
}
