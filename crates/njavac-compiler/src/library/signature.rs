//! Descriptors and generic signatures (JVMS 25 §4.3, §4.7.9.1).

use std::sync::Arc;

use super::class_file::MAX_NESTING;
use super::generic::{
    GenericElement, GenericType, OuterLength, ParsedLevelArguments, ParsedTypeArgument,
};
use crate::primitive::PrimitiveType;
use crate::source_type::{JAVA_LANG_OBJECT, SourceType, TypeTable};

/// The element type of an erased type.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Element {
    Primitive(PrimitiveType),
    /// The binary name with slashes.
    Class(Arc<str>),
}

/// A type as descriptors express it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ErasedType {
    pub(crate) element: Element,
    pub(crate) dims: u8,
}

/// A declared type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TypeUse {
    pub(crate) erased: ErasedType,
    /// The type, if it mentions a type variable or has type arguments.
    pub(crate) generic: Option<Box<GenericType>>,
    /// Whether the type has a type argument other than `?`. If the parameters of the signature are
    /// unmatched, whether the type of any of them has one or is a type variable.
    pub(crate) has_type_argument: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TypeParameter {
    pub(crate) name: Arc<str>,
    /// The bounds. There is at least one, which is `Object` if none is declared.
    pub(crate) bounds: Vec<GenericType>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ClassSignature {
    pub(crate) parameters: Vec<TypeParameter>,
    /// The type arguments of the superclass and then of each superinterface, for each class
    /// that the type names with some.
    pub(crate) supertypes: Vec<Vec<ParsedLevelArguments>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MethodSignature {
    pub(crate) type_parameters: Vec<TypeParameter>,
    pub(crate) parameters: Vec<TypeUse>,
    /// `None` for `void`.
    pub(crate) result: Option<TypeUse>,
    /// The parameters of the signature, if they are not matched with those of the descriptor.
    /// `parameters` then has the erased types of the descriptor.
    pub(crate) unmatched: Option<Vec<TypeUse>>,
}

/// The types of a method in a class file.
pub(super) struct ParsedMethod {
    pub(super) signature: MethodSignature,
    /// For each thrown type of the signature its name, if it is a type parameter of a class.
    pub(super) thrown: Vec<Option<Arc<str>>>,
}

impl MethodSignature {
    /// The signature of a method whose types have no type arguments and type variables.
    pub(crate) fn erased(parameters: Vec<ErasedType>, result: Option<ErasedType>) -> Self {
        let parameters = parameters.into_iter().map(TypeUse::erased).collect();
        Self::of_types(parameters, result.map(TypeUse::erased))
    }

    /// The signature of a method without type parameters.
    pub(crate) fn of_types(parameters: Vec<TypeUse>, result: Option<TypeUse>) -> Self {
        Self {
            type_parameters: Vec::new(),
            parameters,
            result,
            unmatched: None,
        }
    }

    /// Tell the type parameters of the method, which hide those of classes, from the others.
    fn bind(&mut self) {
        let parameters = self.type_parameters.iter();
        let names: Vec<Arc<str>> = parameters.map(|it| it.name.clone()).collect();
        if names.is_empty() {
            return;
        }
        let bind = |ty: &mut GenericType| ty.bind(&names);
        let parameters = self.type_parameters.iter_mut();
        parameters.flat_map(|it| &mut it.bounds).for_each(bind);
        let types = self.parameters.iter_mut().chain(&mut self.result);
        types
            .filter_map(|it| it.generic.as_deref_mut())
            .for_each(bind);
    }

    /// Match the parameters that are still unmatched with `parameters`, from which one that the
    /// source does not declare is removed. If they do not agree, the types stay unknown.
    pub(super) fn match_parameters(&mut self) {
        let Some(declared) = &self.unmatched else {
            return;
        };
        if declared.len() != self.parameters.len() {
            return;
        }
        let pairs = std::iter::zip(declared, &self.parameters);
        let matched = pairs.map(|(it, own)| with_erasure(it.clone(), own.erased.clone()));
        if let Ok(parameters) = matched.collect() {
            self.parameters = parameters;
            self.unmatched = None;
        }
    }

    /// The erasure of each parameter that is known, whatever the type arguments are: that of a type
    /// parameter of a class is not, nor is one in which the signature and the descriptor differ.
    /// Nothing if the parameters are unmatched.
    pub(crate) fn known_erasures(&self) -> Option<Vec<Option<&ErasedType>>> {
        if self.unmatched.is_some() {
            return None;
        }
        let bounds = self.type_parameters.iter().map(|it| it.bounds.clone());
        let bounds: Vec<_> = bounds.collect();
        let is_known = |it: &&TypeUse| match &it.generic {
            Some(generic) => generic.erasure(&bounds).as_ref() == Some(&it.erased),
            None => true,
        };
        let parameters = self.parameters.iter();
        let erasures = parameters.map(|it| Some(it).filter(is_known).map(|it| &it.erased));
        Some(erasures.collect())
    }

    /// Whether the types are those of the descriptor.
    pub(crate) fn is_erased(&self) -> bool {
        let mut types = self.parameters.iter().chain(&self.result);
        self.type_parameters.is_empty()
            && self.unmatched.is_none()
            && types.all(|it| it.generic.is_none())
    }

    /// The text of the `Signature` attribute of a method in the source, if it has one. It does not
    /// need the exceptions, among which is no type variable (JVMS 25 §4.7.9.1).
    pub(crate) fn attribute(&self, outer: OuterLength<'_>) -> Option<String> {
        if self.is_erased() {
            return None;
        }
        let mut signature = String::from("(");
        for ty in &self.parameters {
            ty.write_signature(outer, &mut signature);
        }
        signature.push(')');
        match &self.result {
            Some(ty) => ty.write_signature(outer, &mut signature),
            None => signature.push('V'),
        }
        Some(signature)
    }
}

impl TypeUse {
    pub(crate) fn erased(erased: ErasedType) -> Self {
        Self {
            erased,
            generic: None,
            has_type_argument: false,
        }
    }

    /// The text of the `Signature` attribute of a field in the source, if it has one.
    pub(crate) fn attribute(&self, outer: OuterLength<'_>) -> Option<String> {
        self.generic.as_ref()?;
        let mut signature = String::new();
        self.write_signature(outer, &mut signature);
        Some(signature)
    }

    fn write_signature(&self, outer: OuterLength<'_>, signature: &mut String) {
        match &self.generic {
            Some(generic) => generic.write_signature(outer, signature),
            None => GenericType::of_erased(&self.erased).write_signature(outer, signature),
        }
    }

    pub(super) fn to_generic(&self) -> GenericType {
        match &self.generic {
            Some(generic) => (**generic).clone(),
            None => GenericType::of_erased(&self.erased),
        }
    }
}

impl ErasedType {
    pub(super) fn object() -> Self {
        Self {
            element: Element::Class(JAVA_LANG_OBJECT.into()),
            dims: 0,
        }
    }

    /// The type with the classes that the names mean.
    pub(crate) fn resolve(&self, table: &TypeTable) -> SourceType {
        let element = match &self.element {
            Element::Primitive(primitive) => (*primitive).into(),
            Element::Class(name) => table.class_named(name).into(),
        };
        SourceType::with_dims(element, self.dims)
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
        let mut ty = TypeUse::erased(ErasedType {
            dims,
            ..ErasedType::object()
        });
        let mut element = None;
        if self.eat('L') {
            let name = self.name()?.to_owned();
            let (name, levels) = self.levels(name, nesting, &mut ty)?;
            ty.erased.element = Element::Class(Arc::clone(&name));
            element = (!levels.is_empty()).then_some(GenericElement::Class {
                name,
                arguments: levels,
            });
        } else if self.is_signature() && self.eat('T') {
            element = Some(GenericElement::Named(self.name()?.into()));
            self.expect(';')?;
        } else {
            let primitive = match self.text.as_bytes().first() {
                Some(b'Z') => PrimitiveType::Boolean,
                Some(b'B') => PrimitiveType::Byte,
                Some(b'S') => PrimitiveType::Short,
                Some(b'C') => PrimitiveType::Char,
                Some(b'I') => PrimitiveType::Int,
                Some(b'J') => PrimitiveType::Long,
                Some(b'F') => PrimitiveType::Float,
                Some(b'D') => PrimitiveType::Double,
                _ => return malformed(),
            };
            self.text = &self.text[1..];
            ty.erased.element = Element::Primitive(primitive);
        }
        ty.generic = element.map(|element| Box::new(GenericType { element, dims }));
        Ok(ty)
    }

    /// The rest of a class type after the name of its first class. Returns the binary name and
    /// the type arguments, and sets the marks of `ty`.
    fn levels(
        &mut self,
        mut name: String,
        nesting: u32,
        ty: &mut TypeUse,
    ) -> Decoded<(Arc<str>, Vec<ParsedLevelArguments>)> {
        let mut levels = Vec::new();
        while self.is_signature() {
            if self.eat('<') {
                let arguments = self.arguments(nesting, ty)?;
                levels.push(ParsedLevelArguments {
                    name_length: name.len(),
                    arguments,
                });
            }
            if !self.eat('.') {
                break;
            }
            name.push('$');
            name.push_str(self.name()?);
        }
        self.expect(';')?;
        Ok((name.into(), levels))
    }

    /// Type arguments after their `<`. Sets the marks of `ty`, which has them.
    fn arguments(&mut self, nesting: u32, ty: &mut TypeUse) -> Decoded<Vec<ParsedTypeArgument>> {
        let mut arguments = Vec::new();
        loop {
            if self.eat('*') {
                arguments.push(ParsedTypeArgument::Unbounded);
            } else {
                let kind = if self.eat('+') {
                    ParsedTypeArgument::extending
                } else if self.eat('-') {
                    ParsedTypeArgument::Super
                } else {
                    ParsedTypeArgument::Exact
                };
                let argument = self.ty(nesting + 1)?;
                if argument.erased.dims == 0
                    && matches!(argument.erased.element, Element::Primitive(_))
                {
                    return malformed();
                }
                ty.has_type_argument = true;
                arguments.push(kind(argument.to_generic()));
            }
            if self.eat('>') {
                return Ok(arguments);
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
            let name = self.name()?.into();
            self.expect(':')?;
            // An empty class bound is followed by the interface bounds, if any.
            let mut bounds = Vec::new();
            if self.text.starts_with(['L', 'T']) {
                bounds.push(self.ty(0)?.to_generic());
            }
            while self.eat(':') {
                if !self.text.starts_with(['L', 'T']) {
                    return malformed();
                }
                bounds.push(self.ty(0)?.to_generic());
            }
            if bounds.is_empty() {
                bounds.push(GenericType::of_erased(&ErasedType::object()));
            }
            parameters.push(TypeParameter { name, bounds });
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
    let mut supertypes = Vec::new();
    loop {
        parser.expect('L')?;
        let name = parser.name()?.to_owned();
        let mut supertype = TypeUse::erased(ErasedType::object());
        let (_, levels) = parser.levels(name, 0, &mut supertype)?;
        supertypes.push(levels);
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
) -> Decoded<ParsedMethod> {
    let parsed = method(descriptor, Form::Descriptor)?;
    let erased = &parsed.signature;
    let units = erased.parameters.iter().map(|it| match it.erased {
        ErasedType {
            element: Element::Primitive(primitive),
            dims: 0,
        } => usize::from(primitive.width()),
        _ => 1,
    });
    if units.sum::<usize>() + usize::from(!is_static) > MAX_PARAMETER_UNITS {
        return malformed();
    }
    let Some(signature) = signature else {
        return Ok(parsed);
    };
    let erased = parsed.signature;
    let ParsedMethod {
        signature: mut generic,
        thrown,
    } = method(signature, Form::Signature)?;
    generic.parameters = if generic.parameters.len() == erased.parameters.len() {
        std::iter::zip(generic.parameters, erased.parameters)
            .map(|(generic, erased)| with_erasure(generic, erased.erased))
            .collect::<Decoded<_>>()?
    } else {
        // A signature omits the parameters that the source does not declare, and does
        // not say where they are. Any parameter can then be a generic one.
        let has_type_argument = generic.parameters.iter().any(|it| {
            it.has_type_argument || it.generic.as_ref().is_some_and(|it| it.is_of_parameter())
        });
        let with_marks = |erased| TypeUse {
            has_type_argument,
            ..erased
        };
        generic.unmatched = Some(generic.parameters);
        erased.parameters.into_iter().map(with_marks).collect()
    };
    generic.result = match (generic.result, erased.result) {
        (Some(generic), Some(erased)) => Some(with_erasure(generic, erased.erased)?),
        (None, None) => None,
        _ => return malformed(),
    };
    Ok(ParsedMethod {
        signature: generic,
        thrown,
    })
}

fn with_erasure(generic: TypeUse, erased: ErasedType) -> Decoded<TypeUse> {
    let is_variable = generic.generic.as_ref().is_some_and(|it| {
        matches!(
            it.element,
            GenericElement::Named(_) | GenericElement::OfMethod(_)
        )
    });
    if !is_variable && generic.erased != erased {
        return malformed();
    }
    Ok(TypeUse { erased, ..generic })
}

fn method(text: &str, form: Form) -> Decoded<ParsedMethod> {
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
    let mut thrown = Vec::new();
    while parser.is_signature() && parser.eat('^') {
        let ty = parser.ty(0)?;
        let element = ty.generic.filter(|it| it.dims == 0).map(|it| it.element);
        thrown.push(match element {
            // A type parameter of the method hides one of a class.
            Some(GenericElement::Named(name))
                if type_parameters
                    .iter()
                    .all(|it: &TypeParameter| it.name != name) =>
            {
                Some(name)
            }
            _ => None,
        });
    }
    parser.end()?;
    let mut signature = MethodSignature {
        type_parameters,
        parameters,
        result,
        unmatched: None,
    };
    signature.bind();
    Ok(ParsedMethod { signature, thrown })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::generic::{GenericElement, GenericType, ParsedTypeArgument};
    use super::parse_field;

    fn levels(ty: &GenericType) -> Vec<(&str, &[ParsedTypeArgument])> {
        let GenericElement::Class {
            name,
            arguments: levels,
        } = &ty.element
        else {
            panic!("{ty:?}");
        };
        let levels = levels.iter();
        levels
            .map(|it| (&name[..it.name_length], &*it.arguments))
            .collect()
    }

    fn variable(name: &str, dims: u8) -> GenericType {
        GenericType {
            element: GenericElement::Named(Arc::from(name)),
            dims,
        }
    }

    #[test]
    fn a_signature_keeps_the_type_arguments_of_each_class() {
        let map = "Lp/Map<Lp/Key<*>;[TT;>.Entry<+[Lp/A;-Lp/B<+TU;>;>;";
        let ty = parse_field("[Lp/Map$Entry;", Some(&format!("[{map}"))).unwrap();
        assert!(ty.has_type_argument);
        let generic = ty.generic.as_ref().unwrap();
        assert_eq!(generic.dims, 1);
        let [("p/Map", outer), ("p/Map$Entry", own)] = levels(generic)[..] else {
            panic!("{generic:?}");
        };
        let [
            ParsedTypeArgument::Exact(key),
            ParsedTypeArgument::Exact(array),
        ] = outer
        else {
            panic!("{outer:?}");
        };
        assert_eq!(
            levels(key),
            [("p/Key", &[ParsedTypeArgument::Unbounded][..])]
        );
        assert_eq!(*array, variable("T", 1));
        let [
            ParsedTypeArgument::Extends(upper),
            ParsedTypeArgument::Super(lower),
        ] = own
        else {
            panic!("{own:?}");
        };
        let plain = |descriptor| parse_field(descriptor, None).unwrap();
        assert_eq!(*upper, plain("[Lp/A;").to_generic());
        let bound = ParsedTypeArgument::Extends(variable("U", 0));
        assert_eq!(levels(lower), [("p/B", &[bound][..])]);

        let key = parse_field("Lp/Key;", Some("Lp/Key<*>;")).unwrap();
        assert!(!key.has_type_argument);
        assert_eq!(parse_field("Lp/A;", Some("Lp/A;")).unwrap(), plain("Lp/A;"));
    }
}
