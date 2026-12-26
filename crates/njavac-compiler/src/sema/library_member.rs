//! What the declarations in class files mean for a program.

use std::borrow::Cow;
use std::num::NonZeroU8;

use super::constants::{CompileConstant, PrimitiveConstant};
use super::relation::{bounds_of_value, erasure_of_variable, hidden_in, lower_bound};
use super::subtyping::{
    class_of, intersection_of, is_class_subtype, is_erased_subtype, is_interface,
    is_reference_subtype,
};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::java_string::JavaString;
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_NATIVE, ACC_SYNTHETIC, Access, ClassFileRecord, ConstantRecord,
    Element, ErasedType, FieldRecord, GenericType, InnerClassRecord, JAVA_LANG_THROWABLE,
    LibraryError, MethodRecord, MethodSignature, Origin, Supertype, TypeUse, View, is_inherited,
    types_of_parameters, unknown_types,
};
use crate::source_type::{
    Capture, CaptureId, ClassType, ClassUse, Hidden, SourceType, Substitution, TypeArguments,
    Unknown, UpperType,
};
use crate::span::Span;
use crate::types::{ArrayElement, ClassTable, Type, erased_type};

/// Why a member does not have a type that this compiler can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoType {
    /// The method or constructor has type parameters.
    TypeParameters,
    /// The type is one that this compiler does not support.
    Unsupported,
    Unknown(Unknown),
}

impl NoType {
    /// The words for the reason in a diagnostic.
    pub(super) fn cause(self) -> &'static str {
        match self {
            Self::TypeParameters => "a candidate with type parameters",
            Self::Unsupported => "a type without support",
            Self::Unknown(Unknown::ClassFile) => "a missing or damaged class file",
            Self::Unknown(Unknown::Mismatch) => "a mismatch in the class files",
            Self::Unknown(Unknown::Limit) => "a limit of the compiler on types",
            Self::Unknown(Unknown::LowerBound) => "a lower bound whose effect is not known",
            Self::Unknown(Unknown::TypeArguments) => "a type argument whose effect is not known",
        }
    }
}

/// Why the type of a member is missing. An error of the library ends the compilation, so that it
/// stays apart from the other reasons.
pub(super) enum TypeError {
    Library(LibraryError),
    NoType(NoType),
}

impl From<LibraryError> for TypeError {
    fn from(error: LibraryError) -> Self {
        Self::Library(error)
    }
}

impl From<NoType> for TypeError {
    fn from(reason: NoType) -> Self {
        Self::NoType(reason)
    }
}

impl From<Unknown> for TypeError {
    fn from(reason: Unknown) -> Self {
        Self::NoType(NoType::Unknown(reason))
    }
}

/// The type `found`, or why there is none, unless the library has an error.
fn type_or_reason<T>(found: Result<T, TypeError>) -> Result<Result<T, NoType>, LibraryError> {
    match found {
        Ok(ty) => Ok(Ok(ty)),
        Err(TypeError::NoType(reason)) => Ok(Err(reason)),
        Err(TypeError::Library(error)) => Err(error),
    }
}

/// The type that `erased` describes, also if code cannot use it.
pub(super) fn to_type(classes: &ClassTable<'_>, erased: &ErasedType) -> Result<Type, LibraryError> {
    let element = element(classes, &erased.element)?;
    Ok(NonZeroU8::new(erased.dims)
        .map_or_else(|| element.into(), |dims| Type::array(element, dims)))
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
        Element::Primitive(primitive) => ArrayElement::Primitive(*primitive),
        Element::Class(name) => ArrayElement::Class(classes.class_type(name)?),
    })
}

/// How the type that has a member sees the class that declares it.
#[derive(Clone, Copy)]
pub(super) struct MemberView<'a> {
    pub(super) view: View,
    /// The types that the class of the receiver gives the type parameters of the declaring one.
    /// They can name type parameters of the class of the receiver.
    pub(super) substitution: Result<&'a Substitution, Unknown>,
    /// The type of the receiver and its capture, unless the member does not depend on them.
    pub(super) receiver: Option<(ClassUse, CaptureId)>,
}

const NO_TYPES: &Substitution = &Substitution::new();

impl MemberView<'_> {
    /// That of a member whose types do not depend on the receiver.
    pub(super) const DECLARED: Self = Self {
        view: View::NotRaw,
        substitution: Ok(NO_TYPES),
        receiver: None,
    };

    /// The capture of the receiver whose type variables the types of the member can name.
    pub(super) fn capture(self) -> Option<Capture> {
        let (ClassUse { class, arguments }, id) = self.receiver?;
        let TypeArguments::Known(arguments) = arguments else {
            return None;
        };
        Some(Capture {
            id,
            class,
            arguments,
        })
    }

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
    ) -> Result<SourceType, LibraryError> {
        let table = classes.types();
        let receiver = self.receiver.map(|(class, _)| class.arguments);
        let hidden = receiver.map_or(Hidden::LowerBound, TypeArguments::hidden);
        let types = self.substitution.unwrap_or(NO_TYPES);
        let ty = types.resolve_member(table, ty, hidden);
        if !table.has_type_parameter(ty) {
            return Ok(ty);
        }
        let own_types = if let Some((receiver, capture)) = self.receiver {
            let class = &classes.supertypes(receiver.class)?[0];
            let types = types_of_parameters(table, class, receiver.arguments, capture);
            types.unwrap_or_else(|_| unknown_types(class, receiver.arguments))
        } else {
            Substitution::new()
        };
        Ok(table.replace(&own_types, ty))
    }

    /// Why the type of a type parameter is not known.
    fn missing_type(self) -> Unknown {
        match self.view {
            View::Undecided(reason) => reason,
            View::Raw | View::NotRaw => self.substitution.err().unwrap_or(Unknown::TypeArguments),
        }
    }
}

/// Read the class of `ty`, which a class file names, if this compiler lets its values pass.
/// Values of inaccessible classes are valid too, but those of the JDK are unsupported.
fn require_supported(classes: &ClassTable<'_>, ty: UpperType) -> Result<(), TypeError> {
    let Some(class) = class_of(ty) else {
        return Ok(());
    };
    let is_supported = match class {
        ClassType::Object | ClassType::String => true,
        ClassType::Source(id) if classes.is_in_local(id) => return Err(Unknown::Mismatch.into()),
        ClassType::Source(id) => classes.can_be_in_class_file(id)?,
        ClassType::Library(_) => {
            let library = classes.library().library();
            let name = class.internal_name(classes);
            library.require(name)?.origin == Origin::ClassPath
                || library.is_accessible(name, Access::outside(""))?
        }
    };
    if !is_supported {
        return Err(NoType::Unsupported.into());
    }
    Ok(classes.read(class)?)
}

/// The erasure of `ty`, which a class file names, after its class is read.
pub(super) fn read_erasure(classes: &ClassTable<'_>, ty: SourceType) -> Result<Type, LibraryError> {
    if let Some(class) = UpperType::of(ty).and_then(class_of) {
        classes.read(class)?;
    }
    Ok(ty.erasure(classes))
}

/// The type that `view` gives for the type of a member, if that is a type variable or an array of
/// one and the view is known.
fn type_of_parameter(
    classes: &ClassTable<'_>,
    ty: &TypeUse,
    view: MemberView<'_>,
) -> Result<Option<SourceType>, LibraryError> {
    let generic = ty.generic.as_ref();
    let generic = generic.filter(|it| it.is_of_parameter() && view.view == View::NotRaw);
    generic.map(|it| view.substitute(classes, it)).transpose()
}

/// The type of a member that is used (JLS 25 §4.5.2), without its type arguments. `given` is the
/// one from `type_of_parameter`.
fn used_type(
    classes: &ClassTable<'_>,
    ty: &TypeUse,
    given: Option<SourceType>,
    view: MemberView<'_>,
) -> Result<SourceType, TypeError> {
    let substituted = match &ty.generic {
        Some(generic) if generic.is_of_parameter() && !view.is_raw() => {
            let given = given.ok_or_else(|| view.missing_type())?;
            Some(substituted_type(classes, ty, given, view)?)
        }
        _ => None,
    };
    let (erasure, has_arguments) = substituted.unwrap_or_else(|| {
        let has_arguments = ty.generic.is_some() && !view.is_raw();
        (ty.erased.resolve(classes.types()), has_arguments)
    });
    let arguments = match (&ty.generic, view.view) {
        (Some(generic), View::Undecided(_)) if has_arguments => {
            let ty = view.substitute(classes, generic)?;
            TypeArguments::Perhaps(hidden_in(classes, [ty]))
        }
        _ if has_arguments => TypeArguments::Given(Hidden::LowerBound),
        _ => TypeArguments::None,
    };
    supported_type(classes, erasure, arguments)
}

/// The type of a value with the erasure `erasure`, if this compiler lets it pass. It has `arguments`
/// if its class has type parameters.
#[inline]
fn supported_type(
    classes: &ClassTable<'_>,
    erasure: SourceType,
    arguments: TypeArguments,
) -> Result<SourceType, TypeError> {
    let upper = classes.upper(erasure);
    require_supported(classes, upper)?;
    let class = class_of(upper).filter(|_| arguments != TypeArguments::None);
    let can_have_arguments = class.map(|it| classes.has_raw_type(it)).transpose()?;
    Ok(if can_have_arguments == Some(true) {
        erasure.with_arguments(arguments)
    } else {
        erasure
    })
}

/// The erasure of the type `ty`, which stands for the type variable or array of one that
/// `declared` names, and whether it has type arguments. It must be within its bound, but class
/// files of different versions can have another one.
// Few members have such a type, and each candidate of a call needs the function that calls this.
#[inline(never)]
fn substituted_type(
    classes: &ClassTable<'_>,
    declared: &TypeUse,
    ty: SourceType,
    view: MemberView<'_>,
) -> Result<(SourceType, bool), TypeError> {
    let erased = classes
        .types()
        .erasure(ty, &[])
        .ok_or_else(|| view.missing_type())?;
    let bound = to_type(classes, &declared.erased)?;
    if !is_erased_subtype(classes, read_erasure(classes, erased)?, bound)? {
        return Err(Unknown::Mismatch.into());
    }
    Ok((erased, ty.has_arguments()))
}

/// The type of a member that is used, which `used_type` gives without its type arguments. A type
/// variable gives none.
fn known_type(
    classes: &ClassTable<'_>,
    ty: &TypeUse,
    given: Option<SourceType>,
    view: MemberView<'_>,
) -> Result<SourceType, TypeError> {
    let used = used_type(classes, ty, given, view)?;
    let Some(generic) = ty
        .generic
        .as_ref()
        .filter(|_| matches!(used.arguments(), TypeArguments::Given(_)))
    else {
        return Ok(used);
    };
    let known = match given {
        Some(given) => given,
        None => view.substitute(classes, generic)?,
    };
    Ok(match known.arguments() {
        // An unknown type has none.
        TypeArguments::None => used,
        arguments => used.with_arguments(arguments),
    })
}

/// The type of the value of a member that an expression uses (JLS 25 §15.11.1, §15.12.3).
fn value_type(
    classes: &ClassTable<'_>,
    ty: &TypeUse,
    view: MemberView<'_>,
) -> Result<SourceType, TypeError> {
    let given = type_of_parameter(classes, ty, view)?;
    if let Some(given) = given
        && let Some((capture, position)) = classes.types().captured_variable(given)
    {
        let bounds = bounds_of_variable(classes, ty, given.dims(), &capture, position)?;
        let upper = type_of_bounds(classes, bounds)?;
        classes.types().set_upper_type(given, upper);
        return Ok(given);
    }
    known_type(classes, ty, given, view)
}

/// The upper bounds of a captured type variable, first that of its wildcard, without those of which
/// another one is a subtype. A member with the declared type `declared` has the variable, or an
/// array of it with `dims` dimensions, as its type. With one bound at least, that is within the
/// declared type if the class files are of one version.
// Few values have such a type, and each call of a library method needs the functions that call
// this.
#[inline(never)]
fn bounds_of_variable(
    classes: &ClassTable<'_>,
    declared: &TypeUse,
    dims: u8,
    capture: &Capture,
    position: usize,
) -> Result<Vec<ClassUse>, TypeError> {
    let bounds = bounds_of_value(classes, capture, position)?;
    let declared = classes.upper(declared_type(classes, &declared.erased)?);
    let mut is_in_bound = false;
    let mut parts = Vec::with_capacity(bounds.len());
    for bound in bounds {
        let part = bound_type(classes, bound)?;
        let erased = UpperType::erased(part.class).array(dims)?;
        is_in_bound |= is_reference_subtype(classes, erased, declared)?;
        parts.push(part);
    }
    if is_in_bound {
        Ok(parts)
    } else {
        Err(Unknown::Mismatch.into())
    }
}

/// The type of a value that has all types `bounds`: the only one, or an intersection type.
fn type_of_bounds(
    classes: &ClassTable<'_>,
    bounds: Vec<ClassUse>,
) -> Result<UpperType, LibraryError> {
    if let [bound] = bounds[..] {
        return Ok(bound.into());
    }
    let id = classes.add_intersection(intersection_of(classes, bounds))?;
    Ok(id.into())
}

/// The class type of a bound.
fn bound_type(classes: &ClassTable<'_>, bound: SourceType) -> Result<ClassUse, TypeError> {
    let erased = classes
        .types()
        .erasure(bound, &[])
        .and_then(UpperType::of)
        .ok_or(Unknown::TypeArguments)?;
    if erased.is_array() {
        return Err(NoType::Unsupported.into());
    }
    let arguments = match bound {
        SourceType::Class(_, arguments) if !matches!(arguments, TypeArguments::Given(_)) => {
            arguments
        }
        _ => return Err(Unknown::TypeArguments.into()),
    };
    let ty = supported_type(classes, erased.ty(), arguments)?.own_class();
    Ok(ty.expect("a bound is a class or interface"))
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
) -> SemaResult<(LibraryField, SourceType)> {
    let value = type_or_reason(value_type(classes, &field.ty, view))?;
    let refuse = |message| Err(Diagnostic::unsupported_semantic(span, message).into());
    let name = &field.name;
    if field.preview {
        return refuse(format!("the preview field `{name}` is unsupported"));
    }
    let value = match value {
        Ok(value) => value,
        Err(reason) => {
            let cause = reason.cause();
            return refuse(format!(
                "{cause} in the type of field `{name}` is unsupported"
            ));
        }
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
            .and_then(|constant_value| constant(value, constant_value)),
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
            return (ty == SourceType::string())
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

/// A parameter of a method that a receiver has.
#[derive(Clone, Copy, Debug)]
pub(super) struct Parameter {
    pub(super) ty: SourceType,
    /// The type, or for a type variable its erasure (JLS 25 §4.6) without type arguments. The array
    /// that a call with variable arity creates has it (§15.12.4.2), so it is that of the first bound
    /// that fits an array in the descriptor.
    pub(super) target: SourceType,
}

impl From<SourceType> for Parameter {
    /// A parameter whose type is no type variable of a capture.
    fn from(ty: SourceType) -> Self {
        Self { ty, target: ty }
    }
}

impl PartialEq for Parameter {
    /// Whether both have one type, also if the descriptors differ.
    fn eq(&self, other: &Self) -> bool {
        self.ty == other.ty
    }
}

impl Parameter {
    /// The erasure of the type (JLS 25 §4.6), as a type without type arguments.
    pub(super) fn erasure(self) -> SourceType {
        self.target.with_arguments(TypeArguments::None)
    }

    /// The parameter for each component of this one, which is an array.
    pub(super) fn component(self) -> Self {
        let component = |ty: SourceType| {
            let array = ty.as_array().expect("the type is an array");
            array.component_type()
        };
        Self {
            ty: component(self.ty),
            target: component(self.target),
        }
    }
}

/// The lower bound of the captured type variable that `ty` is or has as array element, whose upper
/// bounds are recorded. The lower bound is not known if it is another type variable or an array of
/// one. It need not be within the upper bounds.
fn lower_bound_of_variable(
    classes: &ClassTable<'_>,
    ty: SourceType,
) -> Result<Option<SourceType>, TypeError> {
    let captured = classes.types().captured_variable(ty);
    let (capture, position) = captured.expect("the type is a captured type variable");
    let Some(lower) = lower_bound(classes, &capture, position)? else {
        return Ok(None);
    };
    let erasure = classes.types().erasure(lower, &[]);
    let erasure = erasure.ok_or(Unknown::LowerBound)?;
    let arguments = match lower.arguments() {
        known @ (TypeArguments::None | TypeArguments::Known(_)) => known,
        TypeArguments::Given(hidden) | TypeArguments::Perhaps(hidden) => {
            TypeArguments::Given(hidden)
        }
    };
    match type_or_reason(supported_type(classes, erasure, arguments))? {
        Ok(lower) => Ok(Some(lower)),
        Err(NoType::Unknown(_)) => Err(Unknown::LowerBound.into()),
        Err(reason) => Err(reason.into()),
    }
}

/// Record the lower bound of the type `ty` of a variable that is assigned, a captured type variable
/// or an array of one, if the bound is known.
#[inline(never)]
pub(super) fn record_lower_bound(
    classes: &ClassTable<'_>,
    ty: SourceType,
) -> Result<(), LibraryError> {
    if let Ok(lower) = type_or_reason(lower_bound_of_variable(classes, ty))? {
        classes.types().set_lower_type(ty, lower);
    }
    Ok(())
}

/// The type of the parameter `declared` that a receiver gives as `ty`, a captured type variable or
/// an array of one.
#[inline(never)]
fn variable_parameter(
    classes: &ClassTable<'_>,
    declared: &TypeUse,
    ty: SourceType,
) -> Result<Parameter, TypeError> {
    let captured = classes.types().captured_variable(ty);
    let (capture, position) = captured.expect("the type is a captured type variable");
    let dims = ty.dims();
    let bounds = bounds_of_variable(classes, declared, dims, &capture, position)?;
    let declared_ty = classes.upper(declared_type(classes, &declared.erased)?);
    let target = erasure_of_variable(classes, declared_ty, dims, &capture, position)?;
    let upper = type_of_bounds(classes, bounds)?;
    classes.types().set_upper_type(ty, upper);
    let lower = lower_bound_of_variable(classes, ty)?;
    classes.types().set_lower_type(ty, lower);
    Ok(Parameter { ty, target })
}

/// The parameter types of `method`, or why the first one without a type has none. A type with `?`
/// for all type arguments is always known.
pub(super) fn parameter_types(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
    view: MemberView<'_>,
) -> Result<Result<Vec<Parameter>, NoType>, LibraryError> {
    if !view.is_raw() && !method.signature.type_parameters.is_empty() {
        return Ok(Err(NoType::TypeParameters));
    }
    let parameters = method.signature.parameters.iter();
    type_or_reason(
        parameters
            .map(|ty| parameter_type(classes, ty, view))
            .collect(),
    )
}

// Each candidate of a call needs this for each parameter.
#[inline]
fn parameter_type(
    classes: &ClassTable<'_>,
    ty: &TypeUse,
    view: MemberView<'_>,
) -> Result<Parameter, TypeError> {
    let Some(generic) = ty.generic.as_ref().filter(|_| !view.is_raw()) else {
        // The signature can leave out parameters, so that type arguments are not known.
        if !view.is_raw() && ty.has_type_argument {
            return Err(Unknown::Mismatch.into());
        }
        return Ok(used_type(classes, ty, None, view)?.into());
    };
    if let View::Undecided(reason) = view.view
        && ty.has_type_argument
    {
        return Err(reason.into());
    }
    let given = match type_of_parameter(classes, ty, view)? {
        Some(given) if classes.types().captured_variable(given).is_some() => {
            return variable_parameter(classes, ty, given);
        }
        given => given,
    };
    let value = known_type(classes, ty, given, view)?;
    if !matches!(value.arguments(), TypeArguments::Given(_)) {
        return Ok(value.into());
    }
    if ty.has_type_argument || generic.is_of_parameter() {
        return Err(Unknown::TypeArguments.into());
    }
    // The list with `?`, which the type has if it is not raw, is too long.
    Ok(value
        .with_arguments(TypeArguments::Perhaps(Hidden::Nothing))
        .into())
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

/// The result type of a chosen method, or why it has none.
pub(super) fn result_type(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
    view: MemberView<'_>,
) -> Result<Result<SourceType, NoType>, LibraryError> {
    match &method.signature.result {
        None => Ok(Ok(SourceType::Void)),
        Some(ty) => type_or_reason(value_type(classes, ty, view)),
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
        substitution: seen.substitution.as_ref().map_err(|it| *it),
        receiver: Some((receiver, classes.new_capture(receiver))),
    };
    let ty = view.substitute(classes, parameter)?;
    if !ty.is_array()
        && let Some((capture, position)) = classes.types().captured_variable(ty)
    {
        let bounds = type_or_reason(bounds_of_value(classes, &capture, position))?;
        for bound in bounds.into_iter().flatten() {
            if let Ok(ClassUse { class, .. }) = type_or_reason(bound_type(classes, bound))?
                && !is_interface(classes, class)
            {
                return Ok(Some(class.internal_name(classes).to_owned()));
            }
        }
        return Ok(None);
    }
    let class = classes
        .types()
        .erasure(ty, &[])
        .and_then(|it| UpperType::of(it)?.as_class());
    Ok(class.map(|it| it.class.internal_name(classes).to_owned()))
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
pub(super) fn is_throwable(classes: &ClassTable<'_>, ty: UpperType) -> Result<bool, LibraryError> {
    let throwable = classes.class_type(JAVA_LANG_THROWABLE)?;
    Ok(ty.ty().is_reference_or_null()
        && is_reference_subtype(classes, ty, UpperType::erased(throwable))?)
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
