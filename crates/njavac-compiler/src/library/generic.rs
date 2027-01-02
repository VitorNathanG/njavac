//! Types with type variables and type arguments as class files write them (JLS 25 §4.4, §4.5), and
//! what they mean in a class.

use std::sync::Arc;

use super::signature::{Element, ErasedType};
use crate::primitive::PrimitiveType;
use crate::source_type::{
    Certain, ClassUse, Hidden, JAVA_LANG_OBJECT, LevelArguments, MAX_PRODUCED, SourceElement,
    SourceType, Substitution, TypeArgument, TypeArguments, TypeTable, Unknown, Variable, all_equal,
    all_hold, any_holds, take_work,
};

/// Gives the length of the binary name of the class whose instance encloses one of the class with a
/// binary name, if that is known.
pub(crate) type OuterLength<'a> = &'a dyn Fn(&str) -> Option<usize>;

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
        /// that have none. The outermost class is the first one.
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

    /// Add the type in the form of a signature, which a type of the source has without type
    /// variables (JVMS 25 §4.7.9.1).
    pub(super) fn write_signature(&self, outer: OuterLength<'_>, signature: &mut String) {
        signature.extend(std::iter::repeat_n('[', self.dims.into()));
        match &self.element {
            GenericElement::Primitive(primitive) => signature.push_str(primitive.descriptor_str()),
            GenericElement::Class { name, arguments } => {
                signature.push('L');
                let first = arguments.first().map_or(name.len(), |it| it.name_length);
                let mut inner = Vec::new();
                let mut end = name.len();
                while end > first {
                    inner.push(end);
                    let mut around = arguments.iter().rev().map(|it| it.name_length);
                    let around = around.find(|&it| it < end).unwrap_or(first);
                    end = outer(&name[..end]).map_or(around, |it| it.max(around));
                }
                signature.push_str(&name[..end]);
                let mut levels = arguments.iter().peekable();
                loop {
                    if let Some(level) = levels.next_if(|it| it.name_length == end) {
                        signature.push('<');
                        for argument in &level.arguments {
                            argument.write_signature(outer, signature);
                        }
                        signature.push('>');
                    }
                    let Some(next) = inner.pop() else { break };
                    signature.push('.');
                    signature.push_str(&name[end + 1..next]);
                    end = next;
                }
                signature.push(';');
            }
            GenericElement::Named(_) | GenericElement::OfMethod(_) => {
                unreachable!("the source declares no type variables")
            }
        }
    }

    /// Whether the type is a type parameter or an array of one.
    pub(crate) fn is_of_parameter(&self) -> bool {
        matches!(
            self.element,
            GenericElement::Named(_) | GenericElement::OfMethod(_)
        )
    }

    /// Add the names of the classes in the type to `names`.
    pub(super) fn add_names<'a>(&'a self, names: &mut Vec<&'a str>) {
        if let GenericElement::Class { name, arguments } = &self.element {
            names.push(name);
            arguments.iter().for_each(|it| it.add_names(names));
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

impl ParsedTypeArgument {
    fn write_signature(&self, outer: OuterLength<'_>, signature: &mut String) {
        let ty = match self {
            Self::Unbounded => return signature.push('*'),
            Self::Exact(ty) => ty,
            Self::Extends(ty) => {
                signature.push('+');
                ty
            }
            Self::Super(ty) => {
                signature.push('-');
                ty
            }
        };
        ty.write_signature(outer, signature);
    }
}

impl ParsedLevelArguments {
    /// Add the names of the classes in the type arguments to `names`.
    pub(super) fn add_names<'a>(&'a self, names: &mut Vec<&'a str>) {
        let bounds = self.arguments.iter().filter_map(ParsedTypeArgument::bound);
        bounds.for_each(|it| it.add_names(names));
    }
}

impl ParsedTypeArgument {
    /// The type of the argument or the bound of the wildcard.
    pub(super) fn bound(&self) -> Option<&GenericType> {
        match self {
            Self::Exact(ty) | Self::Extends(ty) | Self::Super(ty) => Some(ty),
            Self::Unbounded => None,
        }
    }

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
    /// innermost declaration (JLS 25 §6.4.1), wherever it stands in the type. One without a
    /// declaration here gives an unknown type.
    pub(crate) fn resolve(&self, table: &TypeTable, ty: &GenericType) -> SourceType {
        self.resolve_member(table, ty, Hidden::LowerBound)
    }

    /// `resolve` for the type of a member. An unknown type in place of a name can hide `hidden`.
    pub(crate) fn resolve_member(
        &self,
        table: &TypeTable,
        ty: &GenericType,
        hidden: Hidden,
    ) -> SourceType {
        self.translate(table, ty, hidden, &mut { MAX_PRODUCED })
            .unwrap_or_else(|_| match &ty.element {
                // Without the type arguments, which are beyond the limit.
                GenericElement::Class { name, .. } => {
                    let class = ClassUse {
                        class: table.class_named(name),
                        arguments: TypeArguments::Given(Hidden::LowerBound),
                    };
                    SourceType::with_dims(class.into(), ty.dims)
                }
                _ => SourceType::Unknown(Hidden::LowerBound),
            })
    }

    /// Like `resolve`, but without a type if this takes more than `left`.
    pub(super) fn resolve_within(
        &self,
        table: &TypeTable,
        ty: &GenericType,
        left: &mut usize,
    ) -> Result<SourceType, Unknown> {
        self.translate(table, ty, Hidden::LowerBound, left)
    }

    /// An unknown type in place of a name can hide `hidden`.
    fn translate(
        &self,
        table: &TypeTable,
        ty: &GenericType,
        hidden: Hidden,
        left: &mut usize,
    ) -> Result<SourceType, Unknown> {
        if let GenericElement::Named(name) = &ty.element {
            let position = self.parameters().position(|it| it.name == *name);
            return match position {
                Some(position) => table.in_place_of(self.at(position), ty.dims, left),
                None => Ok(SourceType::with_dims(
                    SourceElement::Unknown(hidden),
                    ty.dims,
                )),
            };
        }
        take_work(left)?;
        let element = match &ty.element {
            GenericElement::Primitive(primitive) => (*primitive).into(),
            GenericElement::OfMethod(position) => {
                table
                    .type_variable(Variable::OfMethod(*position))
                    .element()
                    .0
            }
            GenericElement::Class { name, arguments } => {
                let mut levels = Vec::with_capacity(arguments.len());
                for level in arguments {
                    let arguments = level.arguments.iter();
                    levels.push(LevelArguments {
                        name_length: level.name_length,
                        arguments: arguments
                            .map(|it| self.translate_argument(table, it, hidden, left))
                            .collect::<Result<_, _>>()?,
                    });
                }
                let class = ClassUse {
                    class: table.class_named(name),
                    arguments: table.type_arguments(levels),
                };
                class.into()
            }
            GenericElement::Named(_) => unreachable!("a name is looked up above"),
        };
        Ok(SourceType::with_dims(element, ty.dims))
    }

    /// `translate` for a type argument.
    fn translate_argument(
        &self,
        table: &TypeTable,
        argument: &ParsedTypeArgument,
        hidden: Hidden,
        left: &mut usize,
    ) -> Result<TypeArgument, Unknown> {
        let mut translate = |ty: &GenericType| self.translate(table, ty, hidden, left);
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
    pub(super) bounds: Vec<Vec<SourceType>>,
    pub(super) parameters: Vec<SourceType>,
    /// `None` for `void`.
    pub(super) result: Option<SourceType>,
}

impl GenericSignature {
    pub(super) fn substitute(&self, table: &TypeTable, substitution: &Substitution) -> Self {
        let all = |types: &[SourceType]| {
            let types = types.iter();
            types.map(|it| table.replace(substitution, *it)).collect()
        };
        Self {
            bounds: self.bounds.iter().map(|it| all(it)).collect(),
            parameters: all(&self.parameters),
            result: self.result.map(|it| table.replace(substitution, it)),
        }
    }

    /// Whether the signature is a subsignature of `other` (JLS 25 §8.4.2).
    pub(super) fn is_subsignature_of(&self, table: &TypeTable, other: &Self) -> Certain {
        let equals = |a: &SourceType, b: &SourceType| table.are_declared_equal(*a, *b);
        let is_equal = all_hold([
            all_equal(&self.parameters, &other.parameters, equals),
            all_equal(&self.bounds, &other.bounds, |a, b| {
                all_hold([contains_all(table, a, b), contains_all(table, b, a)])
            }),
        ]);
        if is_equal == Ok(true) || !self.bounds.is_empty() {
            return is_equal;
        }
        let is_erasure = all_equal(&self.parameters, &other.parameters, |own, parameter| {
            let erasure = table.erasure(*parameter, &other.bounds);
            let unknown =
                SourceType::with_dims(SourceElement::Unknown(Hidden::LowerBound), parameter.dims());
            table.are_declared_equal(*own, erasure.unwrap_or(unknown))
        });
        any_holds([is_equal, is_erasure])
    }
}

/// Whether `all` contains each of `types`. The order of bounds has no meaning (JLS 25 §4.4).
fn contains_all(table: &TypeTable, all: &[SourceType], types: &[SourceType]) -> Certain {
    let is_contained =
        |ty: &SourceType| any_holds(all.iter().map(|it| table.are_declared_equal(*it, *ty)));
    all_hold(types.iter().map(is_contained))
}
