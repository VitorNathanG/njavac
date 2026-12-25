//! What the declarations in class files mean for a program.

use std::borrow::Cow;
use std::num::NonZeroU8;

use super::SourceType;
use super::constants::{CompileConstant, PrimitiveConstant};
use super::relation::{bounds_of_value, erasure_of_variable, lower_bound, relation};
use super::subtyping::{
    class_of, intersection_of, is_class_subtype, is_erased_subtype, is_interface,
    is_reference_subtype,
};
use crate::ast::{
    ArrayElement, ClassId, ClassTable, ClassType, ClassUse, PrimitiveType, Type, TypeArguments,
};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::java_string::JavaString;
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_NATIVE, ACC_SYNTHETIC, Access, Capture, ClassFileRecord,
    ConstantRecord, Element, ErasedType, FieldRecord, GenericElement, GenericType,
    InnerClassRecord, JAVA_LANG_OBJECT, JAVA_LANG_STRING, JAVA_LANG_THROWABLE, LibraryError,
    MethodRecord, MethodSignature, Origin, Primitive, Substitution, Supertype, TypeUse, View,
    is_inherited, types_of_parameters,
};
use crate::span::Span;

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

/// The erased type `ty`, as a type of the source language.
pub(super) fn declared_type(
    classes: &ClassTable<'_>,
    ty: &ErasedType,
) -> Result<SourceType, LibraryError> {
    let element = element(classes, &ty.element)?;
    Ok(SourceType::with_dims(element.into(), ty.dims))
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

/// How the type that has a member sees the class that declares it.
#[derive(Clone, Copy)]
pub(super) struct MemberView<'a> {
    pub(super) view: View,
    /// The types that the class of the receiver gives the type parameters of the declaring one,
    /// if they are known. They can name type parameters of the class of the receiver.
    pub(super) substitution: Option<&'a Substitution>,
    pub(super) receiver: ClassUse,
}

impl MemberView<'_> {
    /// That of a member whose types do not depend on the receiver.
    pub(super) const DECLARED: Self = Self {
        view: View::NotRaw,
        substitution: None,
        receiver: ClassUse {
            class: ClassType::Object,
            arguments: TypeArguments::None,
        },
    };

    /// Whether the member has erased types and no type parameters (JLS 25 §4.8).
    fn is_raw(self) -> bool {
        self.view == View::Raw
    }

    /// The declared type `ty` in the type of the receiver, which is not raw (JLS 25 §4.5.2). A
    /// type parameter without a known type becomes an unknown type.
    fn substitute(
        self,
        classes: &ClassTable<'_>,
        ty: &GenericType,
    ) -> Result<GenericType, LibraryError> {
        let nothing = Substitution::new();
        let mut ty = ty.clone();
        ty.forget_outer_parameters();
        let ty = ty.substitute(self.substitution.unwrap_or(&nothing));
        if !ty.has_type_parameter() {
            return Ok(ty);
        }
        let own_types = match self.receiver.arguments {
            TypeArguments::Known(id) => {
                let class = &classes.supertypes(self.receiver.class)?[0];
                types_of_parameters(class, &classes.arguments(id))
            }
            TypeArguments::None | TypeArguments::Given | TypeArguments::Perhaps => None,
        };
        Ok(ty.substitute(&own_types.unwrap_or(nothing)))
    }
}

/// Whether a class file can name the source class. The JDK can have a hidden class with the name of
/// a source class, and a class file does not mean a local class.
pub(super) fn can_be_in_class_file(
    classes: &ClassTable<'_>,
    class: ClassId,
) -> Result<bool, LibraryError> {
    let library = classes.library().library();
    Ok(!classes.is_in_local(class) && !library.is_jdk_package(classes.package(class))?)
}

/// Whether the element `ty` is a class whose values this compiler lets pass. Values of
/// inaccessible classes are valid too, but those of the JDK are unsupported.
fn is_supported_element(classes: &ClassTable<'_>, ty: &Element) -> Result<bool, LibraryError> {
    let Element::Class(name) = ty else {
        return Ok(true);
    };
    if matches!(&**name, JAVA_LANG_OBJECT | JAVA_LANG_STRING) {
        return Ok(true);
    }
    let library = classes.library().library();
    Ok(match classes.find(name) {
        Some(class) => can_be_in_class_file(classes, class)?,
        None => {
            library.require(name)?.origin == Origin::ClassPath
                || library.is_accessible(name, Access::outside(""))?
        }
    })
}

/// The type that `view` gives for the type of a member, if that is a type variable or an array of
/// one and the view is known.
fn type_of_parameter(
    classes: &ClassTable<'_>,
    ty: &TypeUse,
    view: MemberView<'_>,
) -> Result<Option<GenericType>, LibraryError> {
    let generic = ty.generic.as_ref();
    let generic = generic.filter(|it| it.is_of_parameter() && view.view == View::NotRaw);
    generic.map(|it| view.substitute(classes, it)).transpose()
}

/// The type of a member that is used (JLS 25 §4.5.2), without its type arguments. `given` is the
/// one from `type_of_parameter`. Nothing for an inaccessible type of the JDK, or for a type
/// variable whose type is not known.
fn used_type(
    classes: &ClassTable<'_>,
    ty: &TypeUse,
    given: Option<&GenericType>,
    view: MemberView<'_>,
) -> Result<Option<SourceType>, LibraryError> {
    let substituted = match &ty.generic {
        Some(generic) if generic.is_of_parameter() && !view.is_raw() => {
            let given = given
                .map(|it| substituted_type(classes, ty, it))
                .transpose()?;
            let Some(found) = given.flatten() else {
                return Ok(None);
            };
            Some(found)
        }
        _ => None,
    };
    let (erased, has_arguments) = match &substituted {
        Some((erased, has_arguments)) => (erased, *has_arguments),
        None => (&ty.erased, ty.generic.is_some() && !view.is_raw()),
    };
    if !is_supported_element(classes, &erased.element)? {
        return Ok(None);
    }
    let erasure = declared_type(classes, erased)?;
    let class = class_of(erasure).filter(|_| has_arguments);
    let can_have_arguments = class.map(|it| classes.has_raw_type(it)).transpose()?;
    Ok(Some(if can_have_arguments == Some(true) {
        erasure.with_arguments(match view.view {
            View::Undecided => TypeArguments::Perhaps,
            View::Raw | View::NotRaw => TypeArguments::Given,
        })
    } else {
        erasure
    }))
}

/// The erasure of the type `ty`, which stands for the type variable or array of one that
/// `declared` names, and whether it has type arguments. Nothing if it is not known or not within
/// its bound, as class files of different versions can have it.
// Few members have such a type, and each candidate of a call needs the function that calls this.
#[inline(never)]
fn substituted_type(
    classes: &ClassTable<'_>,
    declared: &TypeUse,
    ty: &GenericType,
) -> Result<Option<(ErasedType, bool)>, LibraryError> {
    let Some(erased) = ty.erasure(&[]) else {
        return Ok(None);
    };
    let bound = to_type(classes, &declared.erased)?;
    let is_in_bound = is_erased_subtype(classes, to_type(classes, &erased)?, bound)?;
    Ok(is_in_bound.then(|| (erased, ty.has_arguments())))
}

/// The type of a member that is used, which `used_type` gives without its type arguments. Nothing
/// for a type variable.
fn known_type(
    classes: &ClassTable<'_>,
    ty: &TypeUse,
    given: Option<&GenericType>,
    view: MemberView<'_>,
) -> Result<Option<SourceType>, LibraryError> {
    let used = used_type(classes, ty, given, view)?;
    let (Some(used), Some(generic)) = (used, &ty.generic) else {
        return Ok(used);
    };
    if used.arguments() != TypeArguments::Given {
        return Ok(Some(used));
    }
    let substituted;
    let known = if let Some(given) = given {
        given
    } else {
        substituted = view.substitute(classes, generic)?;
        &substituted
    };
    let arguments = known.arguments().map(<[_]>::to_vec);
    Ok(Some(arguments.map_or(used, |it| {
        used.with_arguments(classes.add_arguments(it))
    })))
}

/// The type of the value of a member.
#[derive(Clone, Copy)]
pub(super) struct ValueType {
    pub(super) ty: SourceType,
    /// Whether the value has a captured type variable as its type, of which `ty` has the bounds.
    pub(super) is_variable: bool,
}

impl From<SourceType> for ValueType {
    fn from(ty: SourceType) -> Self {
        Self {
            ty,
            is_variable: false,
        }
    }
}

/// The type of the value of a member that an expression uses (JLS 25 §15.11.1, §15.12.3), unless
/// it is unsupported.
fn value_type(
    classes: &ClassTable<'_>,
    ty: &TypeUse,
    view: MemberView<'_>,
) -> Result<Option<ValueType>, LibraryError> {
    let given = type_of_parameter(classes, ty, view)?;
    if let Some(given) = &given
        && let GenericElement::Captured(capture, position) = &given.element
    {
        if given.dims != 0 {
            return Ok(None);
        }
        let bounds = bounds_of_variable(classes, ty, given.dims, capture, *position)?;
        let ty = bounds.map(|it| type_of_bounds(classes, it)).transpose()?;
        return Ok(ty.map(|ty| ValueType {
            ty,
            is_variable: true,
        }));
    }
    Ok(known_type(classes, ty, given.as_ref(), view)?.map(ValueType::from))
}

/// The upper bounds of a captured type variable, first that of its wildcard, without those of which
/// another one is a subtype. A member with the declared type `declared` has the variable, or an
/// array of it with `dims` dimensions, as its type. With one bound at least, that is within the
/// declared type if the class files are of one version. Nothing if the bounds are unsupported.
// Few values have such a type, and each call of a library method needs the functions that call
// this.
#[inline(never)]
fn bounds_of_variable(
    classes: &ClassTable<'_>,
    declared: &TypeUse,
    dims: u8,
    capture: &Capture,
    position: usize,
) -> Result<Option<Vec<ClassUse>>, LibraryError> {
    let Some(bounds) = bounds_of_value(classes, capture, position)? else {
        return Ok(None);
    };
    let declared = declared_type(classes, &declared.erased)?;
    let mut is_in_bound = false;
    let mut parts = Vec::with_capacity(bounds.len());
    for bound in &bounds {
        let Some(part) = bound_type(classes, bound)? else {
            return Ok(None);
        };
        let erased = SourceType::with_dims(part.class.into(), dims);
        is_in_bound |= is_reference_subtype(classes, erased, declared)?;
        parts.push(part);
    }
    Ok(is_in_bound.then_some(parts))
}

/// The type of a value that has all types `bounds`: the only one, or an intersection type.
fn type_of_bounds(
    classes: &ClassTable<'_>,
    bounds: Vec<ClassUse>,
) -> Result<SourceType, LibraryError> {
    Ok(if let [bound] = bounds[..] {
        SourceType::Class(bound.class, bound.arguments)
    } else {
        SourceType::Intersection(classes.add_intersection(intersection_of(classes, bounds))?)
    })
}

/// The class type of a bound, or nothing for one that is unsupported.
fn bound_type(
    classes: &ClassTable<'_>,
    bound: &GenericType,
) -> Result<Option<ClassUse>, LibraryError> {
    let erased = bound.erasure(&[]).filter(|it| it.dims == 0);
    let (Some(erased), Some(arguments)) = (erased, bound.arguments()) else {
        return Ok(None);
    };
    if !is_supported_element(classes, &erased.element)? {
        return Ok(None);
    }
    let ty = declared_type(classes, &erased)?.as_class();
    let ty = ty.expect("a bound is a class or interface");
    let has_arguments = !arguments.is_empty() && classes.has_raw_type(ty.class)?;
    Ok(Some(ClassUse {
        class: ty.class,
        arguments: if has_arguments {
            classes.add_arguments(arguments.to_vec())
        } else {
            TypeArguments::None
        },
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

/// The field `field` as a member of `owner`, and the type of an expression that reads it.
pub(super) fn library_field(
    classes: &ClassTable<'_>,
    owner: ClassType,
    field: &FieldRecord,
    view: MemberView<'_>,
    span: Span,
) -> SemaResult<(LibraryField, ValueType)> {
    let value = value_type(classes, &field.ty, view)?;
    let Some(value) = value.filter(|_| !field.preview) else {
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
            .and_then(|constant_value| constant(value.ty, constant_value)),
    };
    Ok((field, value))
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
    let record = classes.record(class)?;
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

/// The type of a parameter of a method that a receiver has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ParameterType {
    Type(SourceType),
    Variable(Box<VariableParameter>),
}

impl ParameterType {
    /// The type to which an argument converts, and which the array of a call with variable arity
    /// has. For a type variable that is its erasure (JLS 25 §5.3, §15.12.4.2), without type
    /// arguments: the argument is a subtype of the lower bound, so no conversion is unchecked.
    pub(super) fn target(&self) -> SourceType {
        match self {
            ParameterType::Type(ty) => *ty,
            ParameterType::Variable(variable) => variable.erasure,
        }
    }

    /// The type of the components of the parameter, which is an array.
    pub(super) fn component(&self) -> Self {
        match self {
            ParameterType::Type(ty) => ParameterType::Type(component_type(*ty)),
            ParameterType::Variable(variable) => {
                let mut ty = variable.ty.clone();
                ty.dims -= 1;
                ParameterType::Variable(Box::new(VariableParameter {
                    ty,
                    upper: component_type(variable.upper),
                    lower: match variable.lower {
                        LowerBound::Type(lower) => LowerBound::Type(component_type(lower)),
                        LowerBound::Null => LowerBound::Null,
                    },
                    erasure: component_type(variable.erasure),
                }))
            }
        }
    }

    /// The type, if it is no type variable of a capture and no array of one.
    pub(super) fn as_type(&self) -> Option<SourceType> {
        match self {
            ParameterType::Type(ty) => Some(*ty),
            ParameterType::Variable(_) => None,
        }
    }
}

fn component_type(ty: SourceType) -> SourceType {
    let array = ty.as_array().expect("the type is an array");
    array.component_type()
}

/// The lower bound of a type variable of a capture, or of an array of one (JLS 25 §5.1.10).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum LowerBound {
    Null,
    Type(SourceType),
}

impl LowerBound {
    /// Whether the reference type `ty`, which is not the null type, is a subtype of the type
    /// variable. Nothing if it is not known.
    pub(super) fn has_subtype(
        self,
        classes: &ClassTable<'_>,
        ty: SourceType,
    ) -> Result<Option<bool>, LibraryError> {
        match self {
            LowerBound::Null => Ok(Some(false)),
            LowerBound::Type(lower) => Ok(relation(classes, ty, lower)?.is_subtype()),
        }
    }
}

/// A parameter whose type is a type variable of the capture of the receiver, or an array of one.
#[derive(Clone, Debug)]
pub(super) struct VariableParameter {
    /// The variable, or the array of it. In the parameters that the methods of one receiver have,
    /// equal descriptions stand for one variable: a type that is captured and mentions a variable
    /// of an earlier capture has a longer description than that. This is not so for the parts of
    /// an intersection type, of which each is captured, but they give no such parameters.
    pub(super) ty: GenericType,
    /// The upper bounds as one type, with the dimensions of the array.
    pub(super) upper: SourceType,
    /// The lower bound, with the dimensions of the array.
    pub(super) lower: LowerBound,
    /// The erasure of the variable, with the dimensions of the array.
    erasure: SourceType,
}

impl PartialEq for VariableParameter {
    /// Whether both have one type, also if the descriptors differ.
    fn eq(&self, other: &Self) -> bool {
        self.ty == other.ty
    }
}

impl Eq for VariableParameter {}

/// The lower bound of `ty`, a captured type variable or an array of one, with the upper bounds
/// `upper`. A member with the declared type `declared` has the type `ty`. Nothing if the
/// bound is another type variable or an array of one, or if values within it do not have the type
/// `upper`, as class files of different versions can have it.
fn lower_bound_of_variable(
    classes: &ClassTable<'_>,
    declared: &TypeUse,
    ty: &GenericType,
    upper: SourceType,
    view: MemberView<'_>,
) -> Result<Option<LowerBound>, LibraryError> {
    let GenericElement::Captured(capture, position) = &ty.element else {
        unreachable!("the type is a captured type variable")
    };
    let Some(mut lower) = lower_bound(classes, capture, *position) else {
        return Ok(Some(LowerBound::Null));
    };
    let Some(dims) = lower.dims.checked_add(ty.dims) else {
        return Ok(None);
    };
    lower.dims = dims;
    Ok(match known_type(classes, declared, Some(&lower), view)? {
        Some(lower) if is_reference_subtype(classes, lower, upper)? => {
            Some(LowerBound::Type(lower))
        }
        _ => None,
    })
}

/// The lower bound of the type of `field`, a captured type variable with the upper bounds
/// `upper`, or nothing if the bound is not known.
#[inline(never)]
pub(super) fn lower_bound_of_field(
    classes: &ClassTable<'_>,
    field: &FieldRecord,
    upper: SourceType,
    view: MemberView<'_>,
) -> Result<Option<LowerBound>, LibraryError> {
    let ty = type_of_parameter(classes, &field.ty, view)?;
    let ty = ty.expect("the type of the field is a type variable");
    lower_bound_of_variable(classes, &field.ty, &ty, upper, view)
}

/// The type of the parameter `declared` that a receiver gives as `ty`, a captured type variable or
/// an array of one. Nothing if the bounds do not give the types of the values, or if the lower
/// bound is not known.
#[inline(never)]
fn variable_parameter(
    classes: &ClassTable<'_>,
    declared: &TypeUse,
    ty: GenericType,
    view: MemberView<'_>,
) -> Result<Option<ParameterType>, LibraryError> {
    let GenericElement::Captured(capture, position) = &ty.element else {
        unreachable!("the type is a captured type variable")
    };
    let dims = ty.dims;
    let Some(bounds) = bounds_of_variable(classes, declared, dims, capture, *position)? else {
        return Ok(None);
    };
    let declared_ty = declared_type(classes, &declared.erased)?;
    let Some(erasure) = erasure_of_variable(classes, declared_ty, dims, capture, *position)? else {
        return Ok(None);
    };
    let mut upper = type_of_bounds(classes, bounds)?;
    for _ in 0..dims {
        upper = SourceType::array_of(upper);
    }
    let Some(lower) = lower_bound_of_variable(classes, declared, &ty, upper, view)? else {
        return Ok(None);
    };
    Ok(Some(ParameterType::Variable(Box::new(VariableParameter {
        ty,
        upper,
        lower,
        erasure,
    }))))
}

/// The parameter types, unless the method is generic, or one of them is an inaccessible class of
/// the JDK or is not known. A type with `?` for all type arguments is always known.
pub(super) fn parameter_types(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
    view: MemberView<'_>,
) -> Result<Option<Vec<ParameterType>>, LibraryError> {
    if !view.is_raw() && !method.signature.type_parameters.is_empty() {
        return Ok(None);
    }
    let parameters = method.signature.parameters.iter();
    parameters
        .map(|ty| {
            let generic = ty.generic.as_ref().filter(|_| !view.is_raw());
            let Some(generic) = generic else {
                // The signature can leave out parameters, so that type arguments are not known.
                let is_known = view.is_raw() || !ty.has_type_argument;
                if !is_known {
                    return Ok(None);
                }
                return Ok(used_type(classes, ty, None, view)?.map(ParameterType::Type));
            };
            if ty.has_type_argument && view.view == View::Undecided {
                return Ok(None);
            }
            let is_of_parameter = generic.is_of_parameter();
            let given = type_of_parameter(classes, ty, view)?;
            let given = match given {
                Some(given) if given.is_of_captured_variable() => {
                    return variable_parameter(classes, ty, given, view);
                }
                _ => given,
            };
            let value = known_type(classes, ty, given.as_ref(), view)?;
            let value = match value.map(SourceType::arguments) {
                Some(TypeArguments::Given) if ty.has_type_argument || is_of_parameter => None,
                // There is no room for the list with `?`, which the type has if it is not raw.
                Some(TypeArguments::Given) => {
                    value.map(|it| it.with_arguments(TypeArguments::Perhaps))
                }
                _ => value,
            };
            Ok(value.map(ParameterType::Type))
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

/// The result type of a chosen method, unless a call of it is unsupported.
pub(super) fn result_type(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
    view: MemberView<'_>,
) -> Result<Option<ValueType>, LibraryError> {
    if method.preview {
        return Ok(None);
    }
    match &method.signature.result {
        None => Ok(Some(SourceType::Void.into())),
        Some(ty) => value_type(classes, ty, view),
    }
}

/// The binary names of the exceptions that `method` throws as a member of the type `receiver`
/// (JLS 25 §8.2). One that the type or the class files leave open counts as the erasure of its
/// declaration, as in a raw type.
pub(super) fn thrown_exceptions<'m>(
    classes: &ClassTable<'_>,
    receiver: ClassUse,
    method: &'m MethodRecord,
) -> Result<Vec<Cow<'m, str>>, LibraryError> {
    let mut thrown = Vec::with_capacity(method.exceptions.len());
    for exception in &method.exceptions {
        let class = match exception.type_parameter() {
            Some(parameter) => thrown_class(classes, receiver, method, &parameter)?,
            None => None,
        };
        let erased = Cow::Borrowed(exception.class.as_str());
        thrown.push(match class {
            Some(class) if is_known_subclass(classes, &class, &erased)? => Cow::Owned(class),
            _ => erased,
        });
    }
    Ok(thrown)
}

/// The class that `parameter`, which the declaration of `method` throws, has in a method of the
/// type `receiver`, if it is known. It need not be an exception if the class files come from
/// different versions of the source.
fn thrown_class(
    classes: &ClassTable<'_>,
    receiver: ClassUse,
    method: &MethodRecord,
    parameter: &GenericType,
) -> Result<Option<String>, LibraryError> {
    let position = declaring_position(classes.supertypes(receiver.class)?, method);
    let (view, seen) = classes.seen(receiver, position)?;
    if view != View::NotRaw {
        return Ok(None);
    }
    let view = MemberView {
        view,
        substitution: seen.substitution.as_ref(),
        receiver,
    };
    let ty = view.substitute(classes, parameter)?;
    if ty.dims == 0
        && let GenericElement::Captured(capture, position) = &ty.element
    {
        let bounds = bounds_of_value(classes, capture, *position)?;
        for bound in bounds.into_iter().flatten() {
            if let Some(ClassUse { class, .. }) = bound_type(classes, &bound)?
                && !is_interface(classes, class)
            {
                return Ok(Some(class.internal_name(classes).to_owned()));
            }
        }
        return Ok(None);
    }
    let class = ty.erasure(&[]);
    Ok(class.and_then(|it| match it.element {
        Element::Class(name) if it.dims == 0 => Some(name.to_string()),
        Element::Class(_) | Element::Primitive(_) => None,
    }))
}

/// The position of the class in `types` that declares `method`, a method of the first one.
pub(super) fn declaring_position(types: &[Supertype], method: &MethodRecord) -> usize {
    let is_declaring = |ty: &Supertype| {
        let mut methods = ty.record.methods.iter();
        methods.any(|it| std::ptr::eq(it, method))
    };
    let position = types.iter().position(is_declaring);
    position.expect("the owner has the method")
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

/// Whether a method with `exceptions` has a checked one that another method, which declares the
/// exceptions `permitted`, does not permit (JLS 25 §8.4.8.3).
pub(super) fn has_unpermitted_exception(
    classes: &ClassTable<'_>,
    exceptions: &[impl AsRef<str>],
    permitted: &[impl AsRef<str>],
) -> Result<bool, LibraryError> {
    for name in exceptions.iter().map(AsRef::as_ref) {
        let exception = classes.class_type(name)?;
        if is_checked(classes, exception)? && !is_permitted(classes, exception, permitted)? {
            return Ok(true);
        }
    }
    Ok(false)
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
