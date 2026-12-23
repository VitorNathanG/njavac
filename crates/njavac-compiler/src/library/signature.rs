//! Descriptors and generic signatures (JVMS 25 §4.3, §4.7.9.1).

use std::sync::Arc;

use super::JAVA_LANG_OBJECT;
use super::class_file::MAX_NESTING;
use crate::fxhash::FxHashMap;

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
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ClassSignature {
    /// The type parameters.
    pub(crate) parameters: Vec<TypeParameter>,
    /// The type arguments of the superclass and then of each superinterface.
    pub(crate) supertype_arguments: Vec<Vec<TypeUse>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct TypeParameter {
    pub(crate) name: String,
    /// The erasure of the parameter, which is that of its first bound (JLS 25 §4.6).
    pub(crate) erasure: ErasedType,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct MethodSignature {
    pub(crate) type_parameters: Vec<TypeParameter>,
    pub(crate) parameters: Vec<TypeUse>,
    /// `None` for `void`.
    pub(crate) result: Option<TypeUse>,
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

    /// A type, in which a type variable has the erasure `Object` for now.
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
                    if let Some(argument) = argument {
                        ty.has_type_argument = true;
                        ty.mentions_variable |= argument.mentions_variable;
                    }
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

    /// Type arguments after their `<`. The wildcard `?` is passed as `None`.
    fn arguments(&mut self, nesting: u32, mut visit: impl FnMut(Option<TypeUse>)) -> Decoded<()> {
        loop {
            if self.eat('*') {
                visit(None);
            } else {
                let _wildcard = self.eat('+') || self.eat('-');
                let argument = self.ty(nesting + 1)?;
                if argument.erased.dims == 0
                    && matches!(argument.erased.element, Element::Primitive(_))
                {
                    return malformed();
                }
                visit(Some(argument));
            }
            if self.eat('>') {
                return Ok(());
            }
        }
    }

    /// Type parameters, if there are any, each with its first bound.
    fn type_parameters(&mut self) -> Decoded<Vec<(String, TypeUse)>> {
        let mut parameters = Vec::new();
        if !self.eat('<') {
            return Ok(parameters);
        }
        loop {
            let name = self.name()?.to_owned();
            self.expect(':')?;
            // An empty class bound is followed by the interface bounds, if any.
            let mut first = match self.text.as_bytes().first() {
                Some(b'L' | b'T') => Some(self.ty(0)?),
                _ => None,
            };
            while self.eat(':') {
                if !self.text.starts_with(['L', 'T']) {
                    return malformed();
                }
                let bound = self.ty(0)?;
                first.get_or_insert(bound);
            }
            let bound = match first {
                Some(bound) => bound,
                None => Parser {
                    text: "Ljava/lang/Object;",
                    form: Form::Descriptor,
                }
                .ty(0)?,
            };
            parameters.push((name, bound));
            if self.eat('>') {
                return Ok(parameters);
            }
        }
    }
}

/// The erasure of each parameter. A bound can be another parameter.
fn erase_parameters(declared: Vec<(String, TypeUse)>) -> Decoded<Vec<TypeParameter>> {
    let mut positions = FxHashMap::default();
    for (position, (name, _)) in declared.iter().enumerate() {
        positions.entry(name.as_str()).or_insert(position);
    }
    let next = |position: usize| {
        let (variable, _) = declared[position].1.variable.as_ref()?;
        positions.get(variable.as_str()).copied()
    };
    // The parameter at the end of the chain of bounds of each one.
    let mut ends: Vec<Option<usize>> = vec![None; declared.len()];
    for start in 0..declared.len() {
        let mut chain = Vec::new();
        let mut position = start;
        let end = loop {
            if let Some(end) = ends[position] {
                break end;
            }
            if chain.len() == declared.len() {
                return malformed();
            }
            chain.push(position);
            match next(position) {
                Some(bound) => position = bound,
                None => break position,
            }
        };
        chain.into_iter().for_each(|it| ends[it] = Some(end));
    }
    let erasures: Vec<_> = ends
        .into_iter()
        .flatten()
        .map(|end| declared[end].1.erased.clone())
        .collect();
    Ok(std::iter::zip(declared, erasures)
        .map(|((name, _), erasure)| TypeParameter { name, erasure })
        .collect())
}

pub(super) fn parse_class(signature: &str) -> Decoded<ClassSignature> {
    let mut parser = Parser {
        text: signature,
        form: Form::Signature,
    };
    let parameters = erase_parameters(parser.type_parameters()?)?;
    let mut supertype_arguments = Vec::new();
    loop {
        parser.expect('L')?;
        parser.name()?;
        let mut arguments = Vec::new();
        loop {
            // The arguments of a member class follow those of its outer class.
            if parser.eat('<') {
                arguments.clear();
                let mut wildcard = false;
                parser.arguments(0, |argument| match argument {
                    Some(argument) => arguments.push(argument),
                    None => wildcard = true,
                })?;
                if wildcard {
                    return malformed();
                }
            }
            if !parser.eat('.') {
                break;
            }
            arguments.clear();
            parser.name()?;
        }
        parser.expect(';')?;
        for argument in &mut arguments {
            let Some((variable, dims)) = &argument.variable else {
                continue;
            };
            // A variable of an enclosing declaration keeps the erasure `Object`.
            if let Some(parameter) = parameters.iter().find(|it| it.name == *variable) {
                let Some(dims) = parameter.erasure.dims.checked_add(*dims) else {
                    return malformed();
                };
                argument.erased = ErasedType {
                    element: parameter.erasure.element.clone(),
                    dims,
                };
            }
        }
        supertype_arguments.push(arguments);
        if parser.text.is_empty() {
            return Ok(ClassSignature {
                parameters,
                supertype_arguments,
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
        erase_parameters(parser.type_parameters()?)?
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
