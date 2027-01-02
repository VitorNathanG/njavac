//! What the declarations in class files mean for a program.

use std::num::NonZeroU8;

use super::constants::{CompileConstant, PrimitiveConstant};
use super::relation::{bounds_of_value, erasure_of_variable, hidden_in, lower_bound};
use super::subtyping::{class_of, intersection_of, is_erased_subtype, is_reference_subtype};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::java_string::JavaString;
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_NATIVE, Access, ClassFileRecord, ConstantRecord, Element,
    ErasedType, FieldRecord, GenericElement, GenericType, InnerClassRecord, LibraryError,
    MethodRecord, MethodSignature, Origin, ParsedLevelArguments, ParsedTypeArgument, Supertype,
    TypeUse, View, is_inherited, types_of_parameters, unknown_types,
};
use crate::primitive::PrimitiveType;
use crate::source_type::{
    Capture, CaptureId, ClassType, ClassUse, Hidden, SourceType, Substitution, TypeArgument,
    TypeArguments, Unknown, UpperType,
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
pub(super) fn type_or_reason<T>(
    found: Result<T, TypeError>,
) -> Result<Result<T, NoType>, LibraryError> {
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

/// The signature of a method of the source with the declared types `params` and `result`.
pub(super) fn declared_signature(
    classes: &ClassTable<'_>,
    params: impl Iterator<Item = SourceType>,
    result: SourceType,
) -> MethodSignature {
    let result = (result != SourceType::Void).then(|| type_use(classes, result));
    let params = params.map(|it| type_use(classes, it)).collect();
    MethodSignature::of_types(params, result)
}

/// How a class file has the declared type `ty`, which names no type variable.
pub(super) fn type_use(classes: &ClassTable<'_>, ty: SourceType) -> TypeUse {
    let erased = erased_type(classes, ty.erasure(classes));
    if !ty.has_arguments() {
        return TypeUse::erased(erased);
    }
    let generic = generic_type(classes, ty);
    let has_type_argument = match &generic.element {
        GenericElement::Class { arguments, .. } => {
            let mut arguments = arguments.iter().flat_map(|it| &it.arguments);
            arguments.any(|it| *it != ParsedTypeArgument::Unbounded)
        }
        _ => false,
    };
    TypeUse {
        erased,
        generic: Some(Box::new(generic)),
        has_type_argument,
    }
}

fn generic_type(classes: &ClassTable<'_>, ty: SourceType) -> GenericType {
    let mut generic = GenericType::of_erased(&erased_type(classes, ty.erasure(classes)));
    if let GenericElement::Class { arguments, .. } = &mut generic.element {
        // The type arguments are missing only if there are too many, which ends the compilation.
        let levels = classes
            .types()
            .levels_of(ty.arguments())
            .unwrap_or_default();
        let levels = levels.iter().map(|level| ParsedLevelArguments {
            name_length: level.name_length,
            arguments: level
                .arguments
                .iter()
                .map(|&it| match it {
                    TypeArgument::Exact(ty) => ParsedTypeArgument::Exact(generic_type(classes, ty)),
                    TypeArgument::Unbounded => ParsedTypeArgument::Unbounded,
                    TypeArgument::Extends(ty) => {
                        ParsedTypeArgument::Extends(generic_type(classes, ty))
                    }
                    TypeArgument::Super(ty) => ParsedTypeArgument::Super(generic_type(classes, ty)),
                })
                .collect(),
        });
        arguments.extend(levels);
    }
    generic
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
    pub(super) fn substitute(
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

/// Read the class of `ty` if this compiler lets its values pass.
/// Values of inaccessible classes are valid too, but those of the JDK are unsupported.
fn require_supported(classes: &ClassTable<'_>, ty: UpperType) -> Result<(), TypeError> {
    let Some(class) = class_of(ty) else {
        return Ok(());
    };
    let is_supported = match class {
        ClassType::Object | ClassType::String | ClassType::Source(_) => true,
        ClassType::Library(_) => {
            let library = classes.library().library();
            let name = class.internal_name(classes);
            library.require_beside(classes.types(), name)?.origin == Origin::ClassPath
                || classes.is_accessible(class, Access::outside(""))?
        }
    };
    if !is_supported {
        return Err(NoType::Unsupported.into());
    }
    Ok(classes.read(class)?)
}

/// The erasure of `ty` after its class is read.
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
    let used = supported_type(classes, erasure, arguments)?;
    if let Some(generic) = &ty.generic
        && has_arguments
        && !classes.has_fitting_arguments(generic)?
    {
        return Err(Unknown::Mismatch.into());
    }
    Ok(used)
}

/// The type of a value with the erasure `erasure` and these type arguments, if this compiler lets
/// it pass.
#[inline]
fn supported_type(
    classes: &ClassTable<'_>,
    erasure: SourceType,
    arguments: TypeArguments,
) -> Result<SourceType, TypeError> {
    let upper = classes.upper(erasure);
    require_supported(classes, upper)?;
    Ok(erasure.with_arguments(arguments))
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
        && given.is_of_type_variable()
    {
        let declared = classes.upper(declared_type(classes, &ty.erased)?);
        record_bounds(classes, declared, given)?;
        return Ok(given);
    }
    known_type(classes, ty, given, view)
}

/// Record the type that the upper bounds give `ty`, a captured type variable or an array of one,
/// and return it. `declared` is the erasure of the declaration, of which one bound is a subtype if
/// the class files are of one version.
// Few values have such a type, and each call of a library method needs the functions that call
// this.
#[inline(never)]
pub(super) fn record_bounds(
    classes: &ClassTable<'_>,
    declared: UpperType,
    ty: SourceType,
) -> Result<UpperType, TypeError> {
    let captured = classes.types().captured_variable(ty);
    let (capture, position) = captured.expect("the type is a captured type variable");
    let bounds = bounds_of_variable(classes, declared, ty.dims(), &capture, position)?;
    let upper = type_of_bounds(classes, bounds)?;
    classes.types().set_upper_type(ty, upper);
    Ok(upper)
}

/// The upper bounds of a captured type variable, first that of its wildcard, without those that do
/// not change the type of a value. A member with the declared type `declared` has the variable, or
/// an array of it with `dims` dimensions, as its type. With one bound at least, that is within the
/// declared type if the class files are of one version.
fn bounds_of_variable(
    classes: &ClassTable<'_>,
    declared: UpperType,
    dims: u8,
    capture: &Capture,
    position: usize,
) -> Result<Vec<UpperType>, TypeError> {
    let bounds = bounds_of_value(classes, capture, position)?;
    let mut is_in_bound = false;
    let mut parts = Vec::with_capacity(bounds.len());
    for bound in bounds {
        let part = bound_type(classes, bound)?;
        is_in_bound |= is_reference_subtype(classes, part.array(dims)?, declared)?;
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
    bounds: Vec<UpperType>,
) -> Result<UpperType, LibraryError> {
    if let [bound] = bounds[..] {
        return Ok(bound);
    }
    let class = |it: UpperType| it.as_class().expect("an array is the only bound");
    let bounds = bounds.into_iter().map(class).collect();
    let id = classes.add_intersection(intersection_of(classes, bounds))?;
    Ok(id.into())
}

/// The type of a bound, which is a class, an interface, or an array.
fn bound_type(classes: &ClassTable<'_>, bound: SourceType) -> Result<UpperType, TypeError> {
    let erased = classes
        .types()
        .erasure(bound, &[])
        .and_then(UpperType::of)
        .ok_or(Unknown::TypeArguments)?;
    let arguments = bound.arguments();
    // The elements of an array of a type variable have that as their type, not its erasure.
    if bound.is_of_type_variable() || matches!(arguments, TypeArguments::Given(_)) {
        return Err(Unknown::TypeArguments.into());
    }
    let ty = supported_type(classes, erased.ty(), arguments)?;
    Ok(UpperType::of(ty).expect("a bound has an erasure"))
}

/// A field of a class file that an expression selects.
#[derive(Clone, Debug)]
pub(crate) struct LibraryField {
    pub(crate) name: String,
    /// The erasure of the declared type, which the descriptor has.
    pub(crate) ty: Type,
    pub(crate) is_static: bool,
    pub(crate) is_final: bool,
    pub(crate) constant: Option<CompileConstant>,
}

impl LibraryField {
    pub(super) fn new(classes: &ClassTable<'_>, field: &FieldRecord) -> Result<Self, LibraryError> {
        let ty = to_type(classes, &field.ty.erased)?;
        Ok(Self {
            name: field.name.clone(),
            ty,
            is_static: field.is_static(),
            is_final: field.flags & ACC_FINAL != 0,
            constant: field.constant.as_ref().map(|it| constant(ty, it)),
        })
    }
}

/// The type of an expression that reads the field `field` of a class file.
pub(super) fn field_type(
    classes: &ClassTable<'_>,
    field: &FieldRecord,
    view: MemberView<'_>,
    span: Span,
) -> SemaResult<SourceType> {
    let value = type_or_reason(value_type(classes, &field.ty, view))?;
    let refuse = |message| Err(Diagnostic::unsupported_semantic(span, message).into());
    let name = &field.name;
    if field.preview {
        return refuse(format!("the preview field `{name}` is unsupported"));
    }
    value.or_else(|reason| {
        let cause = reason.cause();
        refuse(format!(
            "{cause} in the type of field `{name}` is unsupported"
        ))
    })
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
    if let Some(own) = classes.declared_member_class(class, name)? {
        let is_usable = access.permits_member_class(own);
        return Ok(is_usable.then_some(own.entry).into_iter().collect());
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

/// The member classes `name` of the class at the start of `types` that code with `access`
/// can use.
pub(super) fn member_classes_among<'t>(
    types: &'t [Supertype],
    name: &str,
    access: Access<'_>,
) -> Vec<&'t InnerClassRecord> {
    let mut found: Vec<&InnerClassRecord> = Vec::new();
    for position in Supertype::declaring(types, |it| it.declared_member_class(name).is_some()) {
        let member = types[position].record.declared_member_class(name);
        let member = member.filter(|it| {
            is_inherited(types, position, it.entry.flags) && access.permits_member_class(*it)
        });
        found.extend(member.map(|it| it.entry));
    }
    found
}

/// The value of a `ConstantValue` as a constant of type `ty`, which is that of the field.
fn constant(ty: Type, value: &ConstantRecord) -> CompileConstant {
    let primitive = match value {
        ConstantRecord::String(units) => {
            return CompileConstant::String(JavaString::from_units(units.clone()));
        }
        ConstantRecord::Integer(value) if ty == PrimitiveType::Boolean.into() => {
            PrimitiveConstant::Boolean(*value != 0)
        }
        ConstantRecord::Integer(value) => PrimitiveConstant::Int(*value),
        ConstantRecord::Long(value) => PrimitiveConstant::Long(*value),
        ConstantRecord::Float(bits) => PrimitiveConstant::Float(*bits),
        ConstantRecord::Double(bits) => PrimitiveConstant::Double(*bits),
    };
    let ty = ty
        .as_primitive()
        .expect("the value of a reference is a string");
    CompileConstant::Primitive(primitive.convert(ty))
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

/// The lower bound of the captured type variable that `ty` is or has as array element. If it is
/// another type variable or an array of one, the lower bound of that one is recorded, too. It need
/// not be within the upper bounds.
fn lower_bound_of_variable(
    classes: &ClassTable<'_>,
    ty: SourceType,
) -> Result<Option<SourceType>, TypeError> {
    let captured = classes.types().captured_variable(ty);
    let (capture, position) = captured.expect("the type is a captured type variable");
    let Some(lower) = lower_bound(classes, &capture, position)? else {
        return Ok(None);
    };
    if classes.types().captured_variable(lower).is_some() {
        // Without a record, for example if a class file is missing, the next one is not known.
        record_lower_bound(classes, lower).ok();
        return Ok(Some(lower));
    }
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

/// Record the lower bound of `ty`, a captured type variable or an array of one, if the bound is
/// known.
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
    let declared = classes.upper(declared_type(classes, &declared.erased)?);
    record_bounds(classes, declared, ty)?;
    let target = erasure_of_variable(classes, declared, ty.dims(), &capture, position)?;
    let lower = lower_bound_of_variable(classes, ty)?;
    classes.types().set_lower_type(ty, lower);
    Ok(Parameter { ty, target })
}

/// The parameter types of `method`, or why the first one without a type has none.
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

pub(super) fn is_abstract(record: &ClassFileRecord) -> bool {
    record.flags & ACC_ABSTRACT != 0
}
