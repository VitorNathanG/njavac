//! Names, fields, and methods of the library.

use std::num::NonZeroU8;

use super::analyzer::{OBJECT_METHODS, ObjectMethodCall};
use super::constants::{CompileConstant, PrimitiveConstant};
use super::{CONSTRUCTOR_NAME, FieldAccess};
use crate::ast::{ArrayElement, ClassTable, ClassType, Name, PrimitiveType, Type};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::java_string::JavaString;
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_NATIVE, ACC_PROTECTED, ACC_PUBLIC, ClassFileRecord,
    ConstantRecord, Element, ErasedType, FieldRecord, InnerClassRecord, JAVA_LANG_OBJECT,
    JAVA_LANG_STRING, Library, LibraryClassId, LibraryError, Member, MethodRecord, Primitive,
    Supertype, TypeUse, methods,
};
use crate::span::Span;

/// The first difference between the methods of `Object` that this compiler knows and
/// those that the library declares.
pub fn object_difference(library: &Library) -> Result<Option<String>, LibraryError> {
    let classes = &ClassTable::new(library);
    let record = library.require(JAVA_LANG_OBJECT)?;
    let mut declared: Vec<_> = record
        .methods
        .iter()
        .filter(|method| {
            method.flags & (ACC_PUBLIC | ACC_PROTECTED) != 0 && method.name != CONSTRUCTOR_NAME
        })
        .collect();
    for expected in &OBJECT_METHODS {
        let mut position = None;
        for (index, method) in declared.iter().enumerate() {
            if method.name == expected.name
                && parameter_types(classes, method)?.as_deref() == Some(expected.params)
            {
                position = Some(index);
            }
        }
        let Some(position) = position else {
            return Ok(Some(format!("{} is not declared", expected.name)));
        };
        let method = declared.swap_remove(position);
        let has_known_result = match expected.call {
            ObjectMethodCall::Supported { return_type } => {
                result_type(classes, method)? == Some(return_type)
            }
            ObjectMethodCall::Unsupported | ObjectMethodCall::Throws => true,
        };
        let throws = matches!(expected.call, ObjectMethodCall::Throws);
        let is_equal = method.signature.result.is_none() == expected.is_void
            && (method.flags & ACC_PROTECTED != 0) == expected.is_protected
            && !method.is_static()
            && has_known_result
            && throws_checked(classes, method)? == throws;
        if !is_equal {
            return Ok(Some(format!("{} is declared differently", expected.name)));
        }
    }
    let unknown = declared.first();
    Ok(unknown.map(|method| format!("{} is unknown", method.name)))
}

fn class_type(classes: &ClassTable<'_>, name: &str) -> Result<ClassType, LibraryError> {
    Ok(match name {
        JAVA_LANG_OBJECT => ClassType::Object,
        JAVA_LANG_STRING => ClassType::String,
        _ => ClassType::Library(classes.library().require(name)?),
    })
}

fn to_type(classes: &ClassTable<'_>, erased: &ErasedType) -> Result<Type, LibraryError> {
    let element = match &erased.element {
        Element::Primitive(primitive) => ArrayElement::Primitive(match primitive {
            Primitive::Boolean => PrimitiveType::Boolean,
            Primitive::Byte => PrimitiveType::Byte,
            Primitive::Short => PrimitiveType::Short,
            Primitive::Char => PrimitiveType::Char,
            Primitive::Int => PrimitiveType::Int,
            Primitive::Long => PrimitiveType::Long,
            Primitive::Float => PrimitiveType::Float,
            Primitive::Double => PrimitiveType::Double,
        }),
        Element::Class(name) => ArrayElement::Class(class_type(classes, name)?),
    };
    Ok(NonZeroU8::new(erased.dims)
        .map_or_else(|| element.into(), |dims| Type::array(element, dims)))
}

fn is_accessible(classes: &ClassTable<'_>, ty: &TypeUse) -> Result<bool, LibraryError> {
    match &ty.erased.element {
        Element::Primitive(_) => Ok(true),
        Element::Class(name) if matches!(&**name, JAVA_LANG_OBJECT | JAVA_LANG_STRING) => Ok(true),
        Element::Class(name) => classes.library().library().is_accessible(name),
    }
}

/// The type of a member that is used, unless it is generic or inaccessible.
fn used_type(classes: &ClassTable<'_>, ty: &TypeUse) -> Result<Option<Type>, LibraryError> {
    if ty.mentions_variable || !is_accessible(classes, ty)? {
        return Ok(None);
    }
    to_type(classes, &ty.erased).map(Some)
}

/// A field that an expression selects. `owner` is the class that the reference in
/// the class file names (JLS 25 §13.1).
#[derive(Clone, Debug)]
pub(crate) struct LibraryField {
    pub(crate) owner: ClassType,
    pub(crate) name: String,
    pub(crate) ty: Type,
    pub(crate) is_static: bool,
    pub(crate) is_final: bool,
    pub(crate) constant: Option<CompileConstant>,
}

/// The `public` fields named `name` of the class whose supertypes are `types`. A field of
/// a class hides those of its supertypes, also if it is not `public` (JLS 25 §8.3).
pub(super) fn visible_fields<'t>(
    types: &'t [Supertype],
    name: &str,
) -> impl Iterator<Item = &'t FieldRecord> {
    Supertype::declaring(types, |it| it.fields.iter().any(|it| it.name == name))
        .into_iter()
        .flat_map(|position| &types[position].record.fields)
        .filter(move |it| it.name == name && it.flags & ACC_PUBLIC != 0)
}

/// Find the field `name` of `owner`, whose class file is `class`.
pub(super) fn find_field(
    classes: &ClassTable<'_>,
    owner: ClassType,
    class: LibraryClassId,
    name: &str,
    access: FieldAccess,
    span: Span,
) -> SemaResult<LibraryField> {
    let types = classes.library().supertypes(class)?;
    let found: Vec<&FieldRecord> = visible_fields(types, name).collect();
    match found[..] {
        [field] => library_field(classes, owner, field, span),
        [] if access == FieldAccess::Direct && member_class(types, name).is_some() => Err(
            Diagnostic::unsupported_semantic(span, format!("member class `{name}` is unsupported"))
                .into(),
        ),
        [] => Err(Diagnostic::semantic(span, format!("cannot find symbol `{name}`")).into()),
        _ => Err(Diagnostic::semantic(span, format!("reference to `{name}` is ambiguous")).into()),
    }
}

/// The field `field` as a member of `owner`.
pub(super) fn library_field(
    classes: &ClassTable<'_>,
    owner: ClassType,
    field: &FieldRecord,
    span: Span,
) -> SemaResult<LibraryField> {
    let ty = used_type(classes, &field.ty)?.filter(|_| !field.preview);
    let Some(ty) = ty else {
        return Err(Diagnostic::unsupported_semantic(
            span,
            format!("the type of field `{}` is unsupported", field.name),
        )
        .into());
    };
    let is_final = field.flags & ACC_FINAL != 0;
    Ok(LibraryField {
        owner,
        name: field.name.clone(),
        ty,
        is_static: field.is_static(),
        is_final,
        constant: field
            .constant
            .as_ref()
            .filter(|_| is_final)
            .and_then(|value| constant(ty, value)),
    })
}

/// The `public` member class `name` of the class whose supertypes are `types`.
pub(super) fn member_class<'t>(types: &'t [Supertype], name: &str) -> Option<&'t InnerClassRecord> {
    // One that is not `public` also hides those of the supertypes (JLS 25 §8.5).
    Supertype::declaring(types, |record| declared_class(record, name).is_some())
        .into_iter()
        .find_map(|position| {
            declared_class(&types[position].record, name).filter(|it| it.flags & ACC_PUBLIC != 0)
        })
}

fn declared_class<'t>(record: &'t ClassFileRecord, name: &str) -> Option<&'t InnerClassRecord> {
    let mut entries = record.inner_classes.iter();
    entries.find(|it| it.outer.as_ref() == Some(&record.name) && it.name.as_deref() == Some(name))
}

/// The value of a `ConstantValue` as a constant of type `ty`.
fn constant(ty: Type, value: &ConstantRecord) -> Option<CompileConstant> {
    let primitive = match value {
        ConstantRecord::String(units) => {
            return ty
                .is_string()
                .then(|| CompileConstant::String(JavaString::from_units(units.clone())));
        }
        ConstantRecord::Integer(value) if ty.is_boolean() => {
            PrimitiveConstant::Boolean(*value != 0)
        }
        ConstantRecord::Integer(value) => PrimitiveConstant::Int(*value),
        ConstantRecord::Long(value) => PrimitiveConstant::Long(*value),
        ConstantRecord::Float(bits) => PrimitiveConstant::Float(*bits),
        ConstantRecord::Double(bits) => PrimitiveConstant::Double(*bits),
    };
    Some(CompileConstant::Primitive(
        primitive.convert(ty.as_primitive()?),
    ))
}

/// The `public` methods named `name` of the class whose supertypes are `types`.
pub(super) fn public_methods<'t>(
    types: &'t [Supertype],
    name: &str,
) -> impl Iterator<Item = &'t MethodRecord> {
    let members = methods(types, name).into_iter();
    members
        .map(|it| it.method)
        .filter(|method| method.flags & ACC_PUBLIC != 0)
}

/// The `public` methods named `name` of the class, for `argument_count` arguments
/// (JLS 25 §15.12.2.1).
pub(super) fn find_methods<'t>(
    classes: &'t ClassTable<'_>,
    class: LibraryClassId,
    name: &str,
    argument_count: usize,
) -> Result<Vec<&'t MethodRecord>, LibraryError> {
    let types = classes.library().supertypes(class)?;
    let mut found = Vec::new();
    for Member { owner, method } in methods(types, name) {
        if is_potentially_applicable(method, argument_count)
            && !(types[owner].record.is_interface() && redeclares_object_method(classes, method)?)
        {
            found.push(method);
        }
    }
    Ok(found)
}

/// Whether the interface method `method` has the parameters of a `public` method of
/// `Object`. A class then has that one instead, or one that a superclass declares
/// (JLS 25 §8.4.8).
fn redeclares_object_method(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
) -> Result<bool, LibraryError> {
    for known in &OBJECT_METHODS {
        if known.name == method.name
            && !known.is_protected
            && parameter_types(classes, method)?.as_deref() == Some(known.params)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The `public` constructors of the class for `argument_count` arguments.
pub(super) fn find_constructors<'t>(
    classes: &'t ClassTable<'_>,
    class: LibraryClassId,
    argument_count: usize,
) -> Vec<&'t MethodRecord> {
    let methods = classes.library().record(class).methods.iter();
    methods
        .filter(|it| it.name == CONSTRUCTOR_NAME && is_potentially_applicable(it, argument_count))
        .collect()
}

fn is_potentially_applicable(method: &MethodRecord, argument_count: usize) -> bool {
    let arity = method.signature.parameters.len();
    method.flags & ACC_PUBLIC != 0
        && (arity == argument_count || (method.is_variable_arity() && argument_count + 1 >= arity))
}

/// The parameter types, unless the method is generic or one of them is generic or
/// inaccessible.
pub(super) fn parameter_types(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
) -> Result<Option<Vec<Type>>, LibraryError> {
    if !method.signature.type_parameters.is_empty() {
        return Ok(None);
    }
    let parameters = method.signature.parameters.iter();
    parameters
        .map(|ty| {
            if ty.has_type_argument {
                return Ok(None);
            }
            used_type(classes, ty)
        })
        .collect()
}

/// The result type of a chosen method, unless a call of it is unsupported.
pub(super) fn result_type(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
) -> Result<Option<Type>, LibraryError> {
    // The descriptor of a signature polymorphic method comes from the call
    // (JLS 25 §15.12.3).
    let is_polymorphic = method.flags & ACC_NATIVE != 0 && method.is_variable_arity();
    if method.preview || is_polymorphic {
        return Ok(None);
    }
    match &method.signature.result {
        None => Ok(Some(Type::Void)),
        Some(ty) => used_type(classes, ty),
    }
}

/// Whether the method declares a checked exception (JLS 25 §11.1.1).
pub(super) fn throws_checked(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
) -> Result<bool, LibraryError> {
    for exception in &method.exceptions {
        let class = classes.library().require(exception)?;
        let supertypes = classes.library().supertypes(class)?;
        let is_unchecked = supertypes.iter().any(|it| {
            matches!(
                it.record.name.as_str(),
                "java/lang/RuntimeException" | "java/lang/Error"
            )
        });
        if !is_unchecked {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn is_abstract(record: &ClassFileRecord) -> bool {
    record.flags & ACC_ABSTRACT != 0
}

/// Selecting a member of an interface is unsupported.
pub(super) fn refuse_interface(
    classes: &ClassTable<'_>,
    class: LibraryClassId,
    name: &Name,
) -> SemaResult<()> {
    if classes.library().record(class).is_interface() {
        return Err(Diagnostic::unsupported_semantic(
            name.span,
            format!("selecting `{}` from an interface is unsupported", name.text),
        )
        .into());
    }
    Ok(())
}
