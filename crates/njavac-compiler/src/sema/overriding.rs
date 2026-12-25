//! The rules on methods that override, hide, or implement others (JLS 25 §8.4.8), and the
//! bridge methods that a class needs.

use super::inheritance::{
    check_inherited_methods, check_run_methods, check_type_arguments, names_of_interfaces,
    overrides, repeated_names,
};
use super::library_member::{
    erased_parameters, erased_signature, is_abstract, redeclares_object_method, to_type,
    unpermitted_exception,
};
use super::member::{Members, undecided_methods};
use super::subtyping::is_erased_subtype;
use super::{CONSTRUCTOR_NAME, CallReceiver, MethodHeader, ResolvedInvocation};
use crate::ast::{Class, ClassId, ClassKind, ClassMember, ClassTable, ClassType, Type, Visibility};
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, BridgeCall,
    ClassFileRecord, LibraryError, Member, MethodRecord, NamedMethods, Origin, SearchStart,
    SeenType, Supertype, is_overridable, is_supertype, methods,
};
use crate::span::Span;

/// A synthetic method that calls another one, whose parameters or result have other types,
/// or that a class with less access declares.
pub(crate) struct Bridge {
    /// The access flags of the method that it calls.
    pub(crate) access: u16,
    /// The method that it overrides, as a method of the class with the bridge.
    pub(crate) method: ResolvedInvocation,
    pub(crate) target: ResolvedInvocation,
    /// Whether the result of the target needs a cast to that of the method.
    pub(crate) casts_result: bool,
    /// `This`, or `Super` for a method of the superclass.
    pub(crate) receiver: CallReceiver,
    /// The binary names of the exceptions that the overridden method declares.
    pub(crate) exceptions: Vec<String>,
}

impl Bridge {
    /// The method as the JVM finds it in `class`.
    fn record(&self, classes: &ClassTable<'_>, class: &str) -> MethodRecord {
        let start = match self.receiver {
            CallReceiver::Super => SearchStart::Superclass,
            _ => SearchStart::Object(class.to_owned()),
        };
        let descriptor = self.target.descriptor().to_owned();
        let call = BridgeCall { start, descriptor };
        let (name, descriptor) = (self.method.member(), self.method.descriptor());
        let signature = erased_signature(
            classes,
            self.method.parameter_types(),
            self.method.return_type(),
        );
        MethodRecord::bridge(
            self.access,
            name.to_owned(),
            descriptor.to_owned(),
            signature,
            call,
        )
    }
}

const ACCESS: u16 = ACC_PUBLIC | ACC_PROTECTED | ACC_PRIVATE;

/// Check the methods of `class` against those of its supertypes. Return its bridges in an
/// order that depends only on the declarations.
pub(super) fn check_methods(
    class: &Class,
    id: ClassId,
    members: Members<'_>,
) -> SemaResult<Vec<Bridge>> {
    let classes = members.classes;
    let types = classes.supertypes(ClassType::Source(id))?;
    let spans = class.members.iter().filter_map(|member| match member {
        ClassMember::Method(method) => Some(method.name.span),
        _ => None,
    });
    let headers = &members.of(id).method_headers;
    let mut bridges: Vec<Bridge> = Vec::new();
    let mut names: FxHashMap<&str, NamedMethods<'_>> = FxHashMap::default();
    let methods = headers.iter().zip(&types[0].record.methods).zip(spans);
    for (own_position, ((header, own), span)) in methods.enumerate() {
        let own_member = Member {
            owner: 0,
            position: own_position,
            method: own,
        };
        let first_bridge = bridges.len();
        let mut descriptors = vec![own.descriptor.as_str()];
        let mut overloaded: Vec<&MethodRecord> = Vec::new();
        for (owner, ty) in types.iter().enumerate().skip(1) {
            let methods = ty.record.methods.iter().enumerate();
            for (position, other) in methods.filter(|(_, it)| it.name == own.name) {
                let named = names.entry(&own.name);
                let named = &*named.or_insert_with(|| NamedMethods::new(types, &own.name));
                if !named.is_decided() {
                    check_type_arguments(class, id, classes, types)?;
                    return Err(undecided_methods(&own.name, span));
                }
                let is_direct = is_overridable(types, owner, other.flags, 0);
                let member = Member {
                    owner,
                    position,
                    method: other,
                };
                // The static methods of an interface are not members of the class.
                if ty.record.is_interface() && other.is_static()
                    || !is_direct && !is_overridden_by_member(types, named, &member)
                {
                    continue;
                }
                if !has_signature_of(named, &own_member, &ty.record, &member, span)? {
                    overloaded.push(other);
                    continue;
                }
                if !is_direct {
                    continue;
                }
                check_override(classes, header, own, ty, named, &member, span)?;
                if !own.is_static() && !descriptors.contains(&other.descriptor.as_str()) {
                    descriptors.push(&other.descriptor);
                    let class = ClassType::Source(id);
                    bridges.push(Bridge {
                        access: own.flags & ACCESS,
                        method: invocation(classes, class, other)?,
                        target: invocation(classes, class, own)?,
                        casts_result: false,
                        receiver: CallReceiver::This,
                        exceptions: used_exceptions(classes, other)?,
                    });
                }
            }
        }
        // A bridge also replaces an unrelated method with its descriptor (JLS 25 §8.4.8.3).
        let is_replaced = |other: &&MethodRecord| {
            let mut new = bridges[first_bridge..].iter();
            new.any(|it| parameters_of(it.method.descriptor()) == parameters_of(&other.descriptor))
        };
        if overloaded.iter().any(is_replaced) {
            let message = format!(
                "`{}` overrides a method with the erased parameters of another one",
                own.name
            );
            return Err(Diagnostic::semantic(span, message).into());
        }
    }
    // A superclass that is not abstract leaves nothing open.
    let superclass = classes.record(classes.superclass(id))?;
    let inherits_open_methods =
        !classes.parents(id).interfaces.is_empty() || superclass.is_some_and(is_abstract);
    if inherits_open_methods {
        check_inherited_methods(class, id, classes, types, &mut names, &mut bridges)?;
        check_abstract_methods(class, classes, id, types)?;
    }
    let first_access_bridge = bridges.len();
    if class.visibility == Visibility::Public {
        add_access_bridges(classes, id, class.name_span, types, &mut bridges)?;
    }
    let known = bridges
        .iter()
        .map(|it| it.record(classes, &types[0].record.name));
    let known = types[0].record.source_bridges.set(known.collect());
    known.expect("a class is checked once");
    check_final_methods(class, types)?;
    let is_below_class_file = types
        .iter()
        .any(|it| !it.record.is_interface() && it.record.origin == Origin::ClassPath);
    let mut checked = if is_below_class_file {
        repeated_names(types)
    } else if inherits_open_methods {
        names_of_interfaces(types)
    } else {
        Vec::new()
    };
    for bridge in &bridges[first_access_bridge..] {
        let mut declared = types.iter().flat_map(|it| &it.record.methods);
        let method = declared.find(|it| it.name == bridge.method.member());
        let name = method.map(|it| it.name.as_str());
        checked.extend(name.filter(|it| !checked.contains(it)));
    }
    check_run_methods(class, id, classes, types, &checked, &mut names)?;
    Ok(bridges)
}

/// Check that no method or bridge of the class overrides a `final` one of a superclass, for which
/// the JVM refuses to load the class (JVMS 25 §5.3.5). The language does not see synthetic
/// methods.
fn check_final_methods(class: &Class, types: &[Supertype]) -> SemaResult<()> {
    let is_instance = |it: &&MethodRecord| it.flags & (ACC_STATIC | ACC_PRIVATE) == 0;
    let superclasses = types.iter().enumerate().skip(1);
    for (owner, ty) in superclasses.filter(|(_, ty)| !ty.record.is_interface()) {
        let methods = ty.record.jvm_methods().filter(is_instance);
        let fixed = methods
            .filter(|it| it.flags & ACC_FINAL != 0 && is_overridable(types, owner, it.flags, 0));
        for method in fixed {
            let mut own = types[0].record.jvm_methods().filter(is_instance);
            if own.any(|it| it.name == method.name && it.descriptor == method.descriptor) {
                let message = format!(
                    "overriding the final method `{}` of `{}` only in the JVM is unsupported",
                    method.name,
                    ty.record.source_name()
                );
                return Err(Diagnostic::unsupported_semantic(class.name_span, message).into());
            }
        }
    }
    Ok(())
}

/// Whether a method of a superclass that the class at the start of `types` can override
/// overrides `other`, which has package access in another package.
fn is_overridden_by_member(
    types: &[Supertype],
    named: &NamedMethods<'_>,
    other: &Member<'_>,
) -> bool {
    let mut supertypes = types[..other.owner].iter().enumerate().skip(1);
    supertypes.any(|(owner, ty)| {
        let methods = ty.record.methods.iter().enumerate();
        let mut methods = methods.filter(|(_, it)| it.name == other.method.name);
        methods.any(|(position, method)| {
            let member = Member {
                owner,
                position,
                method,
            };
            is_overridable(types, owner, method.flags, 0)
                && overrides(types, named, &member, other) != Some(false)
        })
    })
}

/// The part of a method descriptor before the result.
pub(super) fn parameters_of(descriptor: &str) -> &str {
    descriptor.split(')').next().unwrap_or(descriptor)
}

fn unsupported_override(own: &MethodRecord, span: Span) -> SemaError {
    let message = format!(
        "overriding the generic method `{}` is unsupported",
        own.name
    );
    Diagnostic::unsupported_semantic(span, message).into()
}

/// Whether the signature of `own`, a method of the source, is a subsignature of that of
/// `other`, which `owner` declares.
fn has_signature_of(
    named: &NamedMethods<'_>,
    own: &Member<'_>,
    owner: &ClassFileRecord,
    other: &Member<'_>,
    span: Span,
) -> SemaResult<bool> {
    match named.is_subsignature(0, own, other) {
        Some(true) => Ok(true),
        Some(false) => {
            let parameters = own.method.signature.parameters.iter();
            let others = other.method.signature.parameters.iter();
            if !parameters
                .map(|it| &it.erased)
                .eq(others.map(|it| &it.erased))
            {
                return Ok(false);
            }
            // JLS 25 §8.4.8.3
            let message = format!(
                "`{}` has the erased parameters of a method of `{}` that it does not override",
                other.method.name,
                owner.source_name()
            );
            Err(Diagnostic::semantic(span, message).into())
        }
        None => Err(unsupported_override(own.method, span)),
    }
}

/// Check that `own` can override or hide `other`, whose signature it has (JLS 25 §8.4.3.3,
/// §8.4.8).
fn check_override(
    classes: &ClassTable<'_>,
    header: &MethodHeader,
    own: &MethodRecord,
    ty: &Supertype,
    named: &NamedMethods<'_>,
    member: &Member<'_>,
    span: Span,
) -> SemaResult<()> {
    let other = member.method;
    let refuse = |problem: &str| {
        let class = ty.record.source_name();
        let message = format!("method `{}` {problem} of `{class}`", own.name);
        Err(Diagnostic::semantic(span, message).into())
    };
    match (own.is_static(), other.is_static()) {
        (true, false) => return refuse("is static and cannot hide the instance method"),
        (false, true) => return refuse("is not static and cannot override the static method"),
        _ => {}
    }
    if other.flags & ACC_FINAL != 0 {
        return refuse("cannot override the final method");
    }
    if access_rank(own.flags) < access_rank(other.flags) {
        return refuse("has weaker access than the method");
    }
    let permitted = erased_exceptions(other);
    if unpermitted_exception(classes, &header.exceptions, &permitted)?.is_some() {
        return refuse("throws a checked exception that is not permitted by the method");
    }
    let result = match (&own.signature.result, &other.signature.result) {
        (None, None) => return Ok(()),
        (Some(result), Some(_)) => result,
        _ => return refuse("has another result than the method"),
    };
    match named.result(member) {
        Some(known) if known.erased == result.erased => Ok(()),
        // Only the erasure can take the place of a type parameter of the method itself.
        Some(known) if known.ty.is_of_method() => Err(unsupported_override(own, span)),
        Some(known) => match overridden_result(classes, header.return_type, &known)? {
            Some(true) => Ok(()),
            Some(false) => refuse("has another result than the method"),
            None => Err(unsupported_override(own, span)),
        },
        None => Err(unsupported_override(own, span)),
    }
}

/// Whether a method with the result `result` can override one with another erased result, if
/// that is certain. A class can be a subtype of another parameterization.
pub(super) fn overridden_result(
    classes: &ClassTable<'_>,
    result: Type,
    other: &SeenType,
) -> Result<Option<bool>, LibraryError> {
    let erased = to_type(classes, &other.erased)?;
    if !(erased.is_reference() && is_erased_subtype(classes, result, erased)?) {
        return Ok(Some(false));
    }
    Ok((!other.ty.has_arguments()).then_some(true))
}

fn access_rank(flags: u16) -> u8 {
    match flags & ACCESS {
        ACC_PUBLIC => 3,
        ACC_PROTECTED => 2,
        ACC_PRIVATE => 0,
        _ => 1,
    }
}

/// Check that the class at the start of `types` has no abstract method, unless it is
/// abstract itself (JLS 25 §8.1.1.1).
fn check_abstract_methods(
    class: &Class,
    classes: &ClassTable<'_>,
    id: ClassId,
    types: &[Supertype],
) -> SemaResult<()> {
    if matches!(class.kind, ClassKind::Abstract | ClassKind::Interface) {
        return Ok(());
    }
    // A superclass that is not abstract implements all methods of its supertypes.
    let superclass = classes.record(classes.superclass(id))?;
    let closed = superclass
        .filter(|it| !is_abstract(it))
        .and_then(|superclass| {
            let mut positions = types.iter();
            positions.position(|it| it.record.name == superclass.name)
        });
    let mut names: FxHashSet<&str> = FxHashSet::default();
    for method in types.iter().flat_map(|ty| &ty.record.methods) {
        if !method.is_abstract() || !names.insert(&method.name) {
            continue;
        }
        let Some(members) = NamedMethods::new(types, &method.name).not_replaced() else {
            return Err(undecided_methods(&method.name, class.name_span));
        };
        for member in members {
            let owner = &types[member.owner].record;
            if !member.method.is_abstract()
                || closed
                    .is_some_and(|it| it == member.owner || is_supertype(types, member.owner, it))
                || has_implementation(types, member.owner, member.method)
                || owner.is_interface() && redeclares_object_method(classes, member.method)?
            {
                continue;
            }
            let method = &member.method.name;
            let owner_name = owner.source_name();
            let message = format!(
                "class `{}` does not implement the abstract method `{method}` of `{owner_name}`",
                class.name
            );
            return Err(Diagnostic::semantic(class.name_span, message).into());
        }
    }
    Ok(())
}

/// Whether the first class with a method like `method`, with an equal descriptor,
/// implements it, or a default method of a subinterface overrides it. The type at `owner`
/// declares `method`.
fn has_implementation(types: &[Supertype], owner: usize, method: &MethodRecord) -> bool {
    let is_like = |it: &&MethodRecord| {
        it.name == method.name && it.descriptor == method.descriptor && !it.is_static()
    };
    let has_default = types[..owner].iter().enumerate().any(|(position, ty)| {
        let mut methods = ty.record.methods.iter().filter(is_like);
        ty.record.is_interface()
            && methods.any(|it| !it.is_abstract() && it.flags & ACC_PRIVATE == 0)
            && is_supertype(types, owner, position)
    });
    if has_default {
        return true;
    }
    let classes = types
        .iter()
        .enumerate()
        .filter(|(_, ty)| !ty.record.is_interface());
    let mut found = classes.filter_map(|(position, ty)| {
        let method = ty.record.methods.iter().find(is_like)?;
        Some((position, method))
    });
    found.next().is_some_and(|(position, it)| {
        !it.is_abstract()
            && (types[owner].record.is_interface() && it.flags & ACC_PUBLIC != 0
                || position < owner && is_overridable(types, owner, method.flags, position))
    })
}

/// Add bridges for the public methods that the public class `id` inherits from a class that
/// is not public, whose members reflection cannot use. A public class between the two has
/// them already.
fn add_access_bridges(
    classes: &ClassTable<'_>,
    id: ClassId,
    span: Span,
    types: &[Supertype],
    bridges: &mut Vec<Bridge>,
) -> SemaResult<()> {
    // The methods of the subclasses, which a class file tells apart by name and descriptor.
    let mut known: FxHashSet<(&str, &str)> = FxHashSet::default();
    let superclasses = types.iter().enumerate().skip(1);
    let superclasses = superclasses.filter(|(_, ty)| !ty.record.is_interface());
    let is_public = |ty: &Supertype| ty.record.declared_flags() & ACC_PUBLIC != 0;
    for (owner, ty) in superclasses.take_while(|(_, ty)| !is_public(ty)) {
        for (position, method) in ty.record.methods.iter().enumerate() {
            let is_new = known.insert((&method.name, &method.descriptor));
            let flags = method.flags & (ACC_PUBLIC | ACC_STATIC | ACC_FINAL | ACC_ABSTRACT);
            if !is_new || flags != ACC_PUBLIC || method.name == CONSTRUCTOR_NAME {
                continue;
            }
            let Some(inherited) = methods(types, &method.name) else {
                return Err(undecided_methods(&method.name, span));
            };
            if inherited
                .iter()
                .any(|it| (it.owner, it.position) == (owner, position))
            {
                bridges.push(Bridge {
                    access: ACC_PUBLIC,
                    method: invocation(classes, ClassType::Source(id), method)?,
                    target: invocation(classes, classes.superclass(id), method)?,
                    casts_result: false,
                    receiver: CallReceiver::Super,
                    exceptions: used_exceptions(classes, method)?,
                });
            }
        }
    }
    Ok(())
}

/// The exceptions that `method` declares, as classes that a class file names.
pub(super) fn used_exceptions(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
) -> Result<Vec<String>, LibraryError> {
    let names = erased_exceptions(method);
    for name in &names {
        classes.class_type(name)?;
    }
    Ok(names.into_iter().map(str::to_owned).collect())
}

/// The erasure of the `throws` clause of `method`, which decides what a method that overrides it
/// can declare (JLS 25 §8.4.8.3).
pub(super) fn erased_exceptions(method: &MethodRecord) -> Vec<&str> {
    let exceptions = method.exceptions.iter();
    exceptions.map(|it| it.class.as_str()).collect()
}

/// The call of `method` as a member of `owner`.
pub(super) fn invocation(
    classes: &ClassTable<'_>,
    owner: ClassType,
    method: &MethodRecord,
) -> Result<ResolvedInvocation, LibraryError> {
    let result = match &method.signature.result {
        Some(result) => to_type(classes, &result.erased)?,
        None => Type::Void,
    };
    let parameters = erased_parameters(classes, method)?;
    let name = method.name.clone();
    Ok(ResolvedInvocation::new(
        classes, owner, name, parameters, result,
    ))
}
