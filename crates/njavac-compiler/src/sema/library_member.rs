//! Names, fields, and methods of the library.

use std::num::NonZeroU8;

use super::CONSTRUCTOR_NAME;
use super::analyzer::{OBJECT_METHODS, ObjectMethodCall};
use super::constants::{CompileConstant, PrimitiveConstant};
use crate::ast::{ArrayElement, ClassTable, ClassType, Name, PrimitiveType, Type};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::java_string::JavaString;
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_NATIVE, ACC_PROTECTED, ACC_PUBLIC, ACC_SYNTHETIC, ClassFileRecord,
    ConstantRecord, Element, ErasedType, FieldRecord, InnerClassRecord, JAVA_LANG_OBJECT,
    JAVA_LANG_STRING, Library, LibraryClassId, LibraryError, Member, MethodRecord, Origin,
    Primitive, Supertype, TypeUse, is_inherited, methods,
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
        _ => match classes.find(name) {
            Some(class) => ClassType::Source(class),
            None => ClassType::Library(classes.library().require(name)?),
        },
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

/// Whether the element of `ty` is a class whose values this compiler lets pass. Values of
/// inaccessible classes are valid too, but those of the JDK are unsupported.
fn is_supported_element(classes: &ClassTable<'_>, ty: &TypeUse) -> Result<bool, LibraryError> {
    let Element::Class(name) = &ty.erased.element else {
        return Ok(true);
    };
    if matches!(&**name, JAVA_LANG_OBJECT | JAVA_LANG_STRING) {
        return Ok(true);
    }
    let library = classes.library().library();
    Ok(match classes.find(name) {
        // The JDK can have a hidden class with the name of a source class.
        Some(class) => !library.is_jdk_package(classes.package(class))?,
        None => {
            library.require(name)?.origin == Origin::ClassPath || library.is_accessible(name, "")?
        }
    })
}

/// The type of a member that is used, unless it is generic or an inaccessible one of the
/// JDK.
fn used_type(classes: &ClassTable<'_>, ty: &TypeUse) -> Result<Option<Type>, LibraryError> {
    if ty.mentions_variable || !is_supported_element(classes, ty)? {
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

/// Whether the class at the start of `types` has the member with `flags` that the class at
/// `owner` declares, and code in the package `from` can use it (JLS 25 §6.6.1, §8.2).
fn is_usable(types: &[Supertype], owner: usize, flags: u16, from: &str) -> bool {
    types[owner].record.permits(flags, from) && is_inherited(types, owner, flags)
}

/// The fields `name` of the class `class` that code in the package `from` can use. A
/// field of a class hides those of its supertypes, also if it is not usable (JLS 25
/// §8.3). The supertypes are needed only if the class does not declare one itself.
pub(super) fn usable_fields<'t>(
    classes: &'t ClassTable<'_>,
    class: LibraryClassId,
    name: &str,
    from: &str,
) -> Result<Vec<&'t FieldRecord>, LibraryError> {
    let record = classes.library().record(class);
    let mut own = record.fields.iter().filter(|it| it.name == name).peekable();
    if own.peek().is_some() {
        return Ok(own.filter(|it| record.permits(it.flags, from)).collect());
    }
    let types = classes.supertypes(class)?;
    let positions = Supertype::declaring(types, |it| it.fields.iter().any(|it| it.name == name));
    let fields = positions.into_iter().flat_map(|position| {
        let fields = types[position].record.fields.iter();
        fields.filter(move |it| it.name == name && is_usable(types, position, it.flags, from))
    });
    Ok(fields.collect())
}

/// Find the field `name` of `owner`, whose class file is `class`, for code in the package
/// `from`.
pub(super) fn find_field(
    classes: &ClassTable<'_>,
    owner: ClassType,
    class: LibraryClassId,
    name: &str,
    from: &str,
    span: Span,
) -> SemaResult<LibraryField> {
    let found = usable_fields(classes, class, name, from)?;
    match found[..] {
        [field] => library_field(classes, owner, field, span),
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

/// The member classes `name` of the class `class` that code in the package `from`
/// can use. One that the class declares hides those of its supertypes, also if it is not
/// usable (JLS 25 §8.5), and the supertypes are needed only if there is none.
pub(super) fn member_classes<'t>(
    classes: &'t ClassTable<'_>,
    class: LibraryClassId,
    name: &str,
    from: &str,
) -> Result<Vec<&'t InnerClassRecord>, LibraryError> {
    let record = classes.library().record(class);
    if let Some(own) = declared_class(record, name) {
        let is_usable = record.permits(own.flags, from);
        return Ok(is_usable.then_some(own).into_iter().collect());
    }
    let types = classes.supertypes(class)?;
    let mut found: Vec<&InnerClassRecord> = Vec::new();
    for position in Supertype::declaring(types, |it| declared_class(it, name).is_some()) {
        let member = declared_class(&types[position].record, name);
        found.extend(member.filter(|it| is_usable(types, position, it.flags, from)));
    }
    Ok(found)
}

/// The member class `name` that a class declares. One that a compiler added does not count.
pub(super) fn declared_class<'t>(
    record: &'t ClassFileRecord,
    name: &str,
) -> Option<&'t InnerClassRecord> {
    let mut entries = record.inner_classes.iter();
    entries.find(|it| {
        it.outer.as_ref() == Some(&record.name)
            && it.name.as_deref() == Some(name)
            && it.flags & ACC_SYNTHETIC == 0
    })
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

/// The methods named `name` of the class whose supertypes are `types` that code in the
/// package `from` can use.
pub(super) fn usable_methods<'t>(
    types: &'t [Supertype],
    name: &str,
    from: &str,
) -> impl Iterator<Item = Member<'t>> {
    let members = methods(types, name).into_iter();
    members.filter(move |it| is_usable(types, it.owner, it.method.flags, from))
}

/// The methods named `name` of the class for `argument_count` arguments that code in the
/// package `from` can use (JLS 25 §15.12.2.1).
pub(super) fn find_methods<'t>(
    classes: &'t ClassTable<'_>,
    class: LibraryClassId,
    name: &str,
    argument_count: usize,
    from: &str,
) -> Result<Vec<&'t MethodRecord>, LibraryError> {
    let types = classes.supertypes(class)?;
    let mut found = Vec::new();
    for Member { owner, method } in usable_methods(types, name, from) {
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

/// The constructors of the class for `argument_count` arguments that code in the package
/// `from` can use.
pub(super) fn find_constructors<'t>(
    classes: &'t ClassTable<'_>,
    class: LibraryClassId,
    argument_count: usize,
    from: &str,
) -> Vec<&'t MethodRecord> {
    let record = classes.library().record(class);
    let constructors = record.methods.iter().filter(|it| {
        it.name == CONSTRUCTOR_NAME
            && record.permits(it.flags, from)
            && is_potentially_applicable(it, argument_count)
    });
    constructors.collect()
}

fn is_potentially_applicable(method: &MethodRecord, argument_count: usize) -> bool {
    let arity = method.signature.parameters.len();
    arity == argument_count || (method.is_variable_arity() && argument_count + 1 >= arity)
}

/// The parameter types, unless the method is generic or one of them is generic or an
/// inaccessible class of the JDK.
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
        let ClassType::Library(class) = class_type(classes, exception)? else {
            // A source class extends `Object` only, so it is no exception.
            return Ok(true);
        };
        let supertypes = classes.supertypes(class)?;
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
