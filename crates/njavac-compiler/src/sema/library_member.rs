//! What the declarations in class files mean for a program.

use std::borrow::Cow;
use std::num::NonZeroU8;

use super::analyzer::{OBJECT_METHODS, ObjectMethodCall};
use super::constants::{CompileConstant, PrimitiveConstant};
use super::subtyping::{is_class_subtype, is_reference_subtype};
use super::{CONSTRUCTOR_NAME, SourceType, TypeArguments};
use crate::ast::{ArrayElement, ClassTable, ClassType, PrimitiveType, Type};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::java_string::JavaString;
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_NATIVE, ACC_PROTECTED, ACC_PUBLIC, ACC_SYNTHETIC, Access,
    ClassFileRecord, ConstantRecord, Element, ErasedType, FieldRecord, InnerClassRecord,
    JAVA_LANG_OBJECT, JAVA_LANG_STRING, JAVA_LANG_THROWABLE, Library, LibraryError, MethodRecord,
    MethodSignature, Origin, Primitive, Supertype, TypeUse, class_for_exception, is_inherited,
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
                && parameter_types(classes, method, false)?.as_deref() == Some(expected.params)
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
                result_type(classes, method, false)? == Some(return_type)
            }
            ObjectMethodCall::Unsupported => true,
        };
        let is_equal = method.signature.result.is_none() == expected.is_void
            && (method.flags & ACC_PROTECTED != 0) == expected.is_protected
            && !method.is_static()
            && has_known_result
            && method
                .exceptions
                .iter()
                .map(|it| it.class.as_str())
                .eq(expected.exceptions.iter().copied());
        if !is_equal {
            return Ok(Some(format!("{} is declared differently", expected.name)));
        }
    }
    let unknown = declared.first();
    Ok(unknown.map(|method| format!("{} is unknown", method.name)))
}

/// The type that `erased` describes, also if code cannot use it.
pub(super) fn to_type(classes: &ClassTable<'_>, erased: &ErasedType) -> Result<Type, LibraryError> {
    let element = element(classes, &erased.element)?;
    Ok(NonZeroU8::new(erased.dims)
        .map_or_else(|| element.into(), |dims| Type::array(element, dims)))
}

/// How library declarations write the type `ty` of a field or parameter.
pub(super) fn erased_type(classes: &ClassTable<'_>, ty: Type) -> ErasedType {
    let primitive = |ty: PrimitiveType| {
        Element::Primitive(match ty {
            PrimitiveType::Boolean => Primitive::Boolean,
            PrimitiveType::Byte => Primitive::Byte,
            PrimitiveType::Short => Primitive::Short,
            PrimitiveType::Char => Primitive::Char,
            PrimitiveType::Int => Primitive::Int,
            PrimitiveType::Long => Primitive::Long,
            PrimitiveType::Float => Primitive::Float,
            PrimitiveType::Double => Primitive::Double,
        })
    };
    let class = |ty: ClassType| Element::Class(ty.internal_name(classes).into());
    let (element, dims) = match ty {
        Type::Primitive(ty) => (primitive(ty), 0),
        Type::Class(ty) => (class(ty), 0),
        Type::Array(array) => {
            let element = match array.element() {
                ArrayElement::Primitive(ty) => primitive(ty),
                ArrayElement::Class(ty) => class(ty),
            };
            (element, array.dims())
        }
        Type::Void | Type::Null => unreachable!("no field or parameter has the type"),
    };
    ErasedType { element, dims }
}

/// The signature of a method with these types.
pub(super) fn erased_signature(
    classes: &ClassTable<'_>,
    params: &[Type],
    result: Type,
) -> MethodSignature {
    let params = params.iter().map(|&it| erased_type(classes, it));
    let result = (result != Type::Void).then(|| erased_type(classes, result));
    MethodSignature::erased(params.collect(), result)
}

/// The erasure of a declared type, as a type of the source language.
fn declared_type(classes: &ClassTable<'_>, ty: &TypeUse) -> Result<SourceType, LibraryError> {
    let element = element(classes, &ty.erased.element)?;
    Ok(SourceType::with_dims(element, ty.erased.dims))
}

fn element(classes: &ClassTable<'_>, element: &Element) -> Result<ArrayElement, LibraryError> {
    Ok(match element {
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
        Element::Class(name) => ArrayElement::Class(classes.class_type(name)?),
    })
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
        // The JDK can have a hidden class with the name of a source class, and a class file does
        // not mean a local class.
        Some(class) => {
            !classes.is_in_local(class) && !library.is_jdk_package(classes.package(class))?
        }
        None => {
            library.require(name)?.origin == Origin::ClassPath
                || library.is_accessible(name, Access::outside(""))?
        }
    })
}

/// The type of a member that is used. If the class that has the member sees the declaring one
/// raw, `is_erased` holds, and the type is the erasure (JLS 25 §4.8). Nothing for an inaccessible
/// type of the JDK, or for one that mentions a type variable and is not erased.
fn used_type(
    classes: &ClassTable<'_>,
    ty: &TypeUse,
    is_erased: bool,
) -> Result<Option<SourceType>, LibraryError> {
    if ty.mentions_variable && !is_erased || !is_supported_element(classes, ty)? {
        return Ok(None);
    }
    let erasure = declared_type(classes, ty)?;
    Ok(Some(if ty.generic.is_some() && !is_erased {
        erasure.with_arguments(TypeArguments::Unknown)
    } else {
        erasure
    }))
}

/// A field that an expression selects. `owner` is the class that the reference in
/// the class file names (JLS 25 §13.1).
#[derive(Clone, Debug)]
pub(crate) struct LibraryField {
    pub(crate) owner: ClassType,
    pub(crate) name: String,
    /// The erasure of the declared type, which the descriptor has.
    pub(crate) ty: Type,
    pub(crate) is_static: bool,
    pub(crate) is_final: bool,
    pub(crate) constant: Option<CompileConstant>,
}

/// The field `field` as a member of `owner`, and the type of an expression that selects it,
/// which is the erased one if `is_erased` holds.
pub(super) fn library_field(
    classes: &ClassTable<'_>,
    owner: ClassType,
    field: &FieldRecord,
    is_erased: bool,
    span: Span,
) -> SemaResult<(LibraryField, SourceType)> {
    let ty = used_type(classes, &field.ty, is_erased)?.filter(|_| !field.preview);
    let Some(ty) = ty else {
        return Err(Diagnostic::unsupported_semantic(
            span,
            format!("the type of field `{}` is unsupported", field.name),
        )
        .into());
    };
    let is_final = field.flags & ACC_FINAL != 0;
    let field = LibraryField {
        owner,
        name: field.name.clone(),
        ty: to_type(classes, &field.ty.erased)?,
        is_static: field.is_static(),
        is_final,
        constant: field
            .constant
            .as_ref()
            .and_then(|value| constant(ty, value)),
    };
    Ok((field, ty))
}

/// The member classes `name` of `class` that code with `access` can use. One that the class
/// declares hides those of its supertypes, also if it is not usable (JLS 25 §8.5), and the
/// supertypes are needed only if there is none.
pub(super) fn member_classes<'t>(
    classes: &'t ClassTable<'_>,
    class: ClassType,
    name: &str,
    access: Access<'_>,
) -> Result<Vec<&'t InnerClassRecord>, LibraryError> {
    if let Some((own, is_usable)) = declared_member(classes, class, name, access)? {
        return Ok(is_usable.then_some(own).into_iter().collect());
    }
    if let ClassType::Source(class) = class
        && !classes.has_supertypes(class)
    {
        return Ok(Vec::new());
    }
    Ok(member_classes_among(
        classes.supertypes(class)?,
        name,
        access,
    ))
}

/// The member class `name` that `class` declares, and whether code with `access` can use it.
/// The supertypes of a source class need not be known.
pub(super) fn declared_member<'t>(
    classes: &'t ClassTable<'_>,
    class: ClassType,
    name: &str,
    access: Access<'_>,
) -> Result<Option<(&'t InnerClassRecord, bool)>, LibraryError> {
    if let ClassType::Source(id) = class {
        let own = classes.declared_member(id, name);
        return Ok(own.map(|own| {
            let outer = classes.internal_name(id);
            let top_level = Some(classes.internal_name(classes.outermost(id)));
            let is_usable = access.permits_class(Origin::Source, top_level, outer, own.flags);
            (own, is_usable)
        }));
    }
    let Some(record) = classes.record(class)? else {
        return Ok(None);
    };
    let own = declared_class(record, name);
    Ok(own.map(|own| (own, permits_member_class(record, own, access))))
}

/// Whether code with `access` can use `member`, which the class of `record` declares.
fn permits_member_class(
    record: &ClassFileRecord,
    member: &InnerClassRecord,
    access: Access<'_>,
) -> bool {
    access.permits_class(
        record.origin,
        record.top_level.as_deref(),
        &record.name,
        member.flags,
    )
}

/// The member classes `name` of the class at the start of `types` that code with `access`
/// can use.
pub(super) fn member_classes_among<'t>(
    types: &'t [Supertype],
    name: &str,
    access: Access<'_>,
) -> Vec<&'t InnerClassRecord> {
    let mut found: Vec<&InnerClassRecord> = Vec::new();
    for position in Supertype::declaring(types, |it| declared_class(it, name).is_some()) {
        let record = &types[position].record;
        let member = declared_class(record, name);
        found.extend(member.filter(|it| {
            is_inherited(types, position, it.flags) && permits_member_class(record, it, access)
        }));
    }
    found
}

/// The member class `name` that a class declares. One that a compiler added does not count.
fn declared_class<'t>(record: &'t ClassFileRecord, name: &str) -> Option<&'t InnerClassRecord> {
    let mut entries = record.inner_classes.iter();
    entries.find(|it| {
        it.outer.as_ref() == Some(&record.name)
            && it.name.as_deref() == Some(name)
            && it.flags & ACC_SYNTHETIC == 0
    })
}

/// The value of a `ConstantValue` as a constant of type `ty`.
fn constant(ty: SourceType, value: &ConstantRecord) -> Option<CompileConstant> {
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

/// Whether the interface method `method` has the parameters of a `public` method of
/// `Object`. A class then has that one instead, or one that a superclass declares
/// (JLS 25 §8.4.8), and each interface has such a method anyway (§9.2).
pub(super) fn redeclares_object_method(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
) -> Result<bool, LibraryError> {
    for known in &OBJECT_METHODS {
        if known.name == method.name
            && !known.is_protected
            && parameter_types(classes, method, false)?.as_deref() == Some(known.params)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

impl MethodRecord {
    /// Whether a call with `argument_count` arguments can select this method or constructor,
    /// whatever the types are (JLS 25 §15.12.2.1).
    pub(super) fn is_potentially_applicable(&self, argument_count: usize) -> bool {
        let arity = self.signature.parameters.len();
        arity == argument_count || (self.is_variable_arity() && argument_count + 1 >= arity)
    }
}

/// The parameter types in the descriptor of `method`, without the enclosing instance of an
/// inner class.
pub(super) fn erased_parameters(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
) -> Result<Vec<Type>, LibraryError> {
    let parameters = method.signature.parameters.iter();
    parameters.map(|it| to_type(classes, &it.erased)).collect()
}

/// The parameter types, unless the method is generic or one of them is generic or an
/// inaccessible class of the JDK. If `is_erased` holds, they are the erased ones, and the
/// method has no type parameters.
pub(super) fn parameter_types(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
    is_erased: bool,
) -> Result<Option<Vec<SourceType>>, LibraryError> {
    if !is_erased && !method.signature.type_parameters.is_empty() {
        return Ok(None);
    }
    let parameters = method.signature.parameters.iter();
    parameters
        .map(|ty| {
            if ty.has_type_argument && !is_erased {
                return Ok(None);
            }
            used_type(classes, ty, is_erased)
        })
        .collect()
}

/// Whether the types of a call of `method`, which `owner` declares, come from the call
/// (JLS 25 §15.12.3).
pub(super) fn is_signature_polymorphic(owner: &ClassFileRecord, method: &MethodRecord) -> bool {
    owner.origin == Origin::Jdk
        && matches!(
            owner.name.as_str(),
            "java/lang/invoke/MethodHandle" | "java/lang/invoke/VarHandle"
        )
        && method.flags & ACC_NATIVE != 0
        && method.is_variable_arity()
        && method.descriptor.starts_with("([Ljava/lang/Object;)")
}

/// The result type of a chosen method, unless a call of it is unsupported. It is the erased
/// one if `is_erased` holds.
pub(super) fn result_type(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
    is_erased: bool,
) -> Result<Option<SourceType>, LibraryError> {
    if method.preview {
        return Ok(None);
    }
    match &method.signature.result {
        None => Ok(Some(SourceType::Void)),
        Some(ty) => used_type(classes, ty, is_erased),
    }
}

/// The binary names of the exceptions that `method`, which the type at `position` declares, throws
/// as a member of the class at the start of `types` (JLS 25 §8.2). One that the class files leave
/// open counts as the erasure of its declaration, as in a raw type.
pub(super) fn thrown_exceptions<'m>(
    classes: &ClassTable<'_>,
    types: &[Supertype],
    position: usize,
    method: &'m MethodRecord,
) -> Result<Vec<Cow<'m, str>>, LibraryError> {
    let mut thrown = Vec::with_capacity(method.exceptions.len());
    for exception in &method.exceptions {
        let class = class_for_exception(types, position, exception);
        let erased = Cow::Borrowed(exception.class.as_str());
        thrown.push(match class {
            Some(class) if is_known_subclass(classes, &class, &erased)? => {
                Cow::Owned(class.to_string())
            }
            _ => erased,
        });
    }
    Ok(thrown)
}

/// Whether the class `name` is `superclass` or a subclass. Class files of different versions can
/// name another class or one that is missing.
fn is_known_subclass(
    classes: &ClassTable<'_>,
    name: &str,
    superclass: &str,
) -> Result<bool, LibraryError> {
    let superclass = classes.class_type(superclass)?;
    let class = classes.class_type(name);
    let is_subclass = class.and_then(|it| is_class_subtype(classes, it, superclass));
    Ok(is_subclass.unwrap_or(false))
}

/// The name of the first checked exception of a method that another one, which declares the
/// exceptions `permitted`, does not permit (JLS 25 §8.4.8.3).
pub(super) fn unpermitted_exception(
    classes: &ClassTable<'_>,
    exceptions: &[impl AsRef<str>],
    permitted: &[impl AsRef<str>],
) -> Result<Option<String>, LibraryError> {
    for name in exceptions.iter().map(AsRef::as_ref) {
        let exception = classes.class_type(name)?;
        if is_checked(classes, exception)? && !is_permitted(classes, exception, permitted)? {
            let record = classes.record(exception)?;
            let name = record.map_or_else(|| name.replace('/', "."), |it| it.source_name());
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// Whether one of the classes `permitted` is `exception` or a superclass.
pub(super) fn is_permitted(
    classes: &ClassTable<'_>,
    exception: ClassType,
    permitted: &[impl AsRef<str>],
) -> Result<bool, LibraryError> {
    let supertypes = classes.supertypes(exception)?;
    let mut permitted = permitted.iter();
    Ok(permitted.any(|name| supertypes.iter().any(|it| it.record.name == name.as_ref())))
}

/// Whether a value of type `ty` can be thrown (JLS 25 §14.18).
pub(super) fn is_throwable(classes: &ClassTable<'_>, ty: SourceType) -> Result<bool, LibraryError> {
    let throwable = classes.class_type(JAVA_LANG_THROWABLE)?;
    Ok(ty.is_reference_or_null()
        && is_reference_subtype(classes, ty, SourceType::class(throwable))?)
}

/// Whether `exception` is a checked exception class (JLS 25 §11.1.1).
pub(super) fn is_checked(
    classes: &ClassTable<'_>,
    exception: ClassType,
) -> Result<bool, LibraryError> {
    let mut supertypes = classes.supertypes(exception)?.iter();
    Ok(!supertypes.any(|it| {
        matches!(
            it.record.name.as_str(),
            "java/lang/RuntimeException" | "java/lang/Error"
        )
    }))
}

pub(super) fn is_abstract(record: &ClassFileRecord) -> bool {
    record.flags & ACC_ABSTRACT != 0
}
