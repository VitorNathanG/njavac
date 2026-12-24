//! Descriptors and generic signatures (JVMS 25 §4.3, §4.7.9.1).

use std::sync::Arc;

use super::JAVA_LANG_OBJECT;
use super::class_file::MAX_NESTING;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Primitive {
    Boolean,
    Byte,
    Short,
    Char,
    Int,
    Long,
    Float,
    Double,
}

/// The element type of an erased type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Element {
    Primitive(Primitive),
    /// The binary name with slashes.
    Class(Arc<str>),
}

/// A type as descriptors express it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ErasedType {
    pub(crate) element: Element,
    pub(crate) dims: u8,
}

/// A declared type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TypeUse {
    pub(crate) erased: ErasedType,
    /// The type variable that is the element type, and the array dimensions on it.
    pub(crate) variable: Option<(String, u8)>,
    /// Whether the type mentions a type variable.
    pub(crate) mentions_variable: bool,
    /// Whether the type has a type argument other than `?`.
    pub(crate) has_type_argument: bool,
    /// The type arguments of the element type, after those of the classes that enclose it.
    pub(crate) arguments: Vec<TypeArgument>,
}

/// A type argument (JLS 25 §4.5.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TypeArgument {
    Exact(TypeUse),
    /// `?`
    Unbounded,
    /// `? extends` with this bound.
    Extends(TypeUse),
    /// `? super` with this bound.
    Super(TypeUse),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TypeParameter {
    pub(crate) name: String,
    /// The type variable that is the bound, if it is one.
    pub(crate) bound: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct SupertypeUse {
    pub(crate) arguments: Vec<TypeUse>,
    /// Whether a class that encloses the supertype has type arguments.
    pub(crate) has_outer_arguments: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ClassSignature {
    /// The names of the type parameters.
    pub(crate) parameters: Vec<String>,
    /// The superclass and then each superinterface.
    pub(crate) supertypes: Vec<SupertypeUse>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct MethodSignature {
    pub(crate) type_parameters: Vec<TypeParameter>,
    pub(crate) parameters: Vec<TypeUse>,
    /// `None` for `void`.
    pub(crate) result: Option<TypeUse>,
}

impl MethodSignature {
    /// Whether the result is a type parameter of the method or an array of one.
    pub(crate) fn has_own_result(&self) -> bool {
        let variable = self.result.as_ref().and_then(|it| it.variable.as_ref());
        variable.is_some_and(|(name, _)| self.type_parameters.iter().any(|it| it.name == *name))
    }
}

impl TypeArgument {
    /// The type that the argument names, or that is its bound.
    fn named(&self) -> Option<&TypeUse> {
        match self {
            TypeArgument::Exact(ty) | TypeArgument::Extends(ty) | TypeArgument::Super(ty) => {
                Some(ty)
            }
            TypeArgument::Unbounded => None,
        }
    }
}

type Decoded<T> = Result<T, String>;

fn malformed<T>() -> Decoded<T> {
    Err("the class file has a malformed descriptor or signature".into())
}

/// The greatest size of the parameters of a method with its receiver, where `long`
/// and `double` count twice (JVMS 25 §4.3.3).
const MAX_PARAMETER_UNITS: usize = 255;

/// The grammar of a text.
#[derive(Clone, Copy)]
enum Form {
    Descriptor,
    Signature,
}

/// The part of a descriptor or signature that is still to be read.
struct Parser<'a> {
    text: &'a str,
    form: Form,
}

impl<'a> Parser<'a> {
    /// Whether the text can have generic types.
    fn is_signature(&self) -> bool {
        matches!(self.form, Form::Signature)
    }

    fn eat(&mut self, expected: char) -> bool {
        self.text
            .strip_prefix(expected)
            .map(|rest| self.text = rest)
            .is_some()
    }

    fn expect(&mut self, expected: char) -> Decoded<()> {
        if self.eat(expected) {
            Ok(())
        } else {
            malformed()
        }
    }

    fn end(&self) -> Decoded<()> {
        if self.text.is_empty() {
            Ok(())
        } else {
            malformed()
        }
    }

    /// A name that is not empty, up to a character that no name contains.
    fn name(&mut self) -> Decoded<&'a str> {
        let end = self
            .text
            .find(['.', ';', '[', '<', '>', ':'])
            .unwrap_or(self.text.len());
        let (name, rest) = self.text.split_at(end);
        if name.is_empty() {
            return malformed();
        }
        self.text = rest;
        Ok(name)
    }

    /// A type, in which a type variable has the erasure `Object`.
    fn ty(&mut self, nesting: u32) -> Decoded<TypeUse> {
        if nesting > MAX_NESTING {
            return malformed();
        }
        let mut dims = 0u8;
        while self.eat('[') {
            let Some(more) = dims.checked_add(1) else {
                return malformed();
            };
            dims = more;
        }
        let mut ty = TypeUse {
            erased: ErasedType {
                element: Element::Class(JAVA_LANG_OBJECT.into()),
                dims,
            },
            variable: None,
            mentions_variable: false,
            has_type_argument: false,
            arguments: Vec::new(),
        };
        if self.eat('L') {
            let name = self.class(&mut ty, nesting)?;
            ty.erased.element = Element::Class(name.into());
        } else if self.is_signature() && self.eat('T') {
            ty.variable = Some((self.name()?.to_owned(), dims));
            ty.mentions_variable = true;
            self.expect(';')?;
        } else {
            let primitive = match self.text.as_bytes().first() {
                Some(b'Z') => Primitive::Boolean,
                Some(b'B') => Primitive::Byte,
                Some(b'S') => Primitive::Short,
                Some(b'C') => Primitive::Char,
                Some(b'I') => Primitive::Int,
                Some(b'J') => Primitive::Long,
                Some(b'F') => Primitive::Float,
                Some(b'D') => Primitive::Double,
                _ => return malformed(),
            };
            self.text = &self.text[1..];
            ty.erased.element = Element::Primitive(primitive);
        }
        Ok(ty)
    }

    /// The rest of a class type after its `L`. Returns the binary name.
    fn class(&mut self, ty: &mut TypeUse, nesting: u32) -> Decoded<String> {
        let mut name = self.name()?.to_owned();
        while self.is_signature() {
            if self.eat('<') {
                self.arguments(nesting, |argument| {
                    if let Some(named) = argument.named() {
                        ty.has_type_argument = true;
                        ty.mentions_variable |= named.mentions_variable;
                    }
                    ty.arguments.push(argument);
                })?;
            }
            if !self.eat('.') {
                break;
            }
            name.push('$');
            name.push_str(self.name()?);
        }
        self.expect(';')?;
        Ok(name)
    }

    /// Type arguments after their `<`.
    fn arguments(&mut self, nesting: u32, mut visit: impl FnMut(TypeArgument)) -> Decoded<()> {
        loop {
            if self.eat('*') {
                visit(TypeArgument::Unbounded);
            } else {
                let kind = if self.eat('+') {
                    TypeArgument::Extends
                } else if self.eat('-') {
                    TypeArgument::Super
                } else {
                    TypeArgument::Exact
                };
                let argument = self.ty(nesting + 1)?;
                if argument.erased.dims == 0
                    && matches!(argument.erased.element, Element::Primitive(_))
                {
                    return malformed();
                }
                visit(kind(argument));
            }
            if self.eat('>') {
                return Ok(());
            }
        }
    }

    /// The type parameters, if there are any.
    fn type_parameters(&mut self) -> Decoded<Vec<TypeParameter>> {
        let mut parameters = Vec::new();
        if !self.eat('<') {
            return Ok(parameters);
        }
        loop {
            let name = self.name()?.to_owned();
            self.expect(':')?;
            // An empty class bound is followed by the interface bounds, if any. The first
            // bound gives the erasure (JLS 25 §4.6).
            let mut first = None;
            if self.text.starts_with(['L', 'T']) {
                first = Some(self.ty(0)?);
            }
            while self.eat(':') {
                if !self.text.starts_with(['L', 'T']) {
                    return malformed();
                }
                let bound = self.ty(0)?;
                first.get_or_insert(bound);
            }
            let bound = first.and_then(|it| it.variable).map(|(name, _)| name);
            parameters.push(TypeParameter { name, bound });
            if self.eat('>') {
                return Ok(parameters);
            }
        }
    }
}

pub(super) fn parse_class(signature: &str) -> Decoded<ClassSignature> {
    let mut parser = Parser {
        text: signature,
        form: Form::Signature,
    };
    let parameters = parser.type_parameters()?;
    let parameters = parameters.into_iter().map(|it| it.name).collect();
    let mut supertypes = Vec::new();
    loop {
        parser.expect('L')?;
        parser.name()?;
        let mut supertype = SupertypeUse::default();
        loop {
            // The arguments of a member class follow those of its outer class.
            if parser.eat('<') {
                let mut wildcard = false;
                parser.arguments(0, |argument| match argument {
                    TypeArgument::Exact(ty)
                    | TypeArgument::Extends(ty)
                    | TypeArgument::Super(ty) => supertype.arguments.push(ty),
                    TypeArgument::Unbounded => wildcard = true,
                })?;
                if wildcard {
                    return malformed();
                }
            }
            if !parser.eat('.') {
                break;
            }
            supertype.has_outer_arguments |= !supertype.arguments.is_empty();
            supertype.arguments.clear();
            parser.name()?;
        }
        parser.expect(';')?;
        supertypes.push(supertype);
        if parser.text.is_empty() {
            return Ok(ClassSignature {
                parameters,
                supertypes,
            });
        }
    }
}

/// The type of a field. The erasure is that of the descriptor.
pub(super) fn parse_field(descriptor: &str, signature: Option<&str>) -> Decoded<TypeUse> {
    let erased = whole_type(descriptor, Form::Descriptor)?;
    match signature {
        Some(signature) => with_erasure(whole_type(signature, Form::Signature)?, erased.erased),
        None => Ok(erased),
    }
}

fn whole_type(text: &str, form: Form) -> Decoded<TypeUse> {
    let mut parser = Parser { text, form };
    let ty = parser.ty(0)?;
    parser.end()?;
    Ok(ty)
}

pub(super) fn parse_method(
    descriptor: &str,
    signature: Option<&str>,
    is_static: bool,
) -> Decoded<MethodSignature> {
    let erased = method(descriptor, Form::Descriptor)?;
    let units = erased.parameters.iter().map(|it| match it.erased {
        ErasedType {
            element: Element::Primitive(Primitive::Long | Primitive::Double),
            dims: 0,
        } => 2,
        _ => 1,
    });
    if units.sum::<usize>() + usize::from(!is_static) > MAX_PARAMETER_UNITS {
        return malformed();
    }
    let Some(signature) = signature else {
        return Ok(erased);
    };
    let mut generic = method(signature, Form::Signature)?;
    generic.parameters = if generic.parameters.len() == erased.parameters.len() {
        std::iter::zip(generic.parameters, erased.parameters)
            .map(|(generic, erased)| with_erasure(generic, erased.erased))
            .collect::<Decoded<_>>()?
    } else {
        // A signature omits the parameters that the source does not declare, and does
        // not say where they are. Any parameter can then be a generic one.
        let mentions_variable = generic.parameters.iter().any(|it| it.mentions_variable);
        let has_type_argument = generic.parameters.iter().any(|it| it.has_type_argument);
        let with_marks = |erased| TypeUse {
            mentions_variable,
            has_type_argument,
            ..erased
        };
        erased.parameters.into_iter().map(with_marks).collect()
    };
    generic.result = match (generic.result, erased.result) {
        (Some(generic), Some(erased)) => Some(with_erasure(generic, erased.erased)?),
        (None, None) => None,
        _ => return malformed(),
    };
    Ok(generic)
}

fn with_erasure(generic: TypeUse, erased: ErasedType) -> Decoded<TypeUse> {
    if generic.variable.is_none() && generic.erased != erased {
        return malformed();
    }
    Ok(TypeUse { erased, ..generic })
}

fn method(text: &str, form: Form) -> Decoded<MethodSignature> {
    let mut parser = Parser { text, form };
    let type_parameters = if parser.is_signature() {
        parser.type_parameters()?
    } else {
        Vec::new()
    };
    parser.expect('(')?;
    let mut parameters = Vec::new();
    while !parser.eat(')') {
        parameters.push(parser.ty(0)?);
    }
    let result = if parser.eat('V') {
        None
    } else {
        Some(parser.ty(0)?)
    };
    while parser.is_signature() && parser.eat('^') {
        parser.ty(0)?;
    }
    parser.end()?;
    Ok(MethodSignature {
        type_parameters,
        parameters,
        result,
    })
}

#[cfg(test)]
mod tests {
    use super::{TypeArgument, parse_field};

    #[test]
    fn a_signature_keeps_the_type_arguments_of_each_class() {
        let map = "Lp/Map<Lp/Key<*>;[TT;>.Entry<+[Lp/A;-Lp/B<+TU;>;>;";
        let ty = parse_field("[Lp/Map$Entry;", Some(&format!("[{map}"))).unwrap();
        assert!(ty.mentions_variable && ty.has_type_argument);
        let [
            TypeArgument::Exact(key),
            TypeArgument::Exact(variable),
            TypeArgument::Extends(upper),
            TypeArgument::Super(lower),
        ] = ty.arguments.as_slice()
        else {
            panic!("{:?}", ty.arguments);
        };
        assert_eq!(key.arguments, [TypeArgument::Unbounded]);
        assert!(!key.has_type_argument);
        assert_eq!(variable.variable, Some(("T".to_owned(), 1)));
        assert_eq!(*upper, parse_field("[Lp/A;", None).unwrap());
        assert_eq!(lower.erased, parse_field("Lp/B;", None).unwrap().erased);
        let [TypeArgument::Extends(bound)] = lower.arguments.as_slice() else {
            panic!("{:?}", lower.arguments);
        };
        assert_eq!(bound.variable, Some(("U".to_owned(), 0)));

        let plain = parse_field("Lp/A;", Some("Lp/A;")).unwrap();
        assert!(plain.arguments.is_empty());
    }
}
