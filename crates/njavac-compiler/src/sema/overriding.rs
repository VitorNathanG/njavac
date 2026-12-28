//! The rules on methods that override, hide, or implement others (JLS 25 §8.4.8), and the
//! bridge methods that a class needs.

use std::iter;

use super::inheritance::{
    check_inherited_methods, check_run_methods, check_type_arguments, names_of_interfaces,
    repeated_names,
};
use super::library_member::{
    erased_parameters, erased_signature, has_unpermitted_exception, is_abstract, read_erasure,
    to_type,
};
use super::member::{Members, undecided_methods};
use super::relation::{CallTypes, converts_unchecked, hidden_in};
use super::subtyping::is_erased_subtype;
use super::{CONSTRUCTOR_NAME, CallReceiver, MethodHeader, ResolvedInvocation};
use crate::ast::{Class, ClassKind, ClassMember, Visibility};
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, BridgeCall,
    ClassFileRecord, LibraryError, Member, MethodRecord, NamedMethods, Origin, SearchStart,
    SeenType, Supertype, is_overridable, is_supertype, methods,
};
use crate::source_type::{
    Certain, ClassId, ClassType, Hidden, SourceElement, TypeArguments, Unknown, any_holds, known_if,
};
use crate::span::Span;
use crate::types::{ClassTable, Type};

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
    /// The bridge of the class `id` with the name and descriptor of `overridden` that calls
    /// `target`, a method that the class declares or, for `Super`, inherits.
    pub(super) fn new(
        classes: &ClassTable<'_>,
        id: ClassId,
        overridden: &MethodRecord,
        target: &MethodRecord,
        receiver: CallReceiver,
    ) -> Result<Self, LibraryError> {
        let class = ClassType::Source(id);
        let owner = match receiver {
            CallReceiver::Super => classes.superclass(id),
            _ => class,
        };
        let access = target.flags & ACCESS;
        let method = invocation(classes, class, overridden)?;
        let target = invocation(classes, owner, target)?;
        let (result, target_result) = (method.return_type(), target.return_type());
        let casts_result = !result.is_void()
            && result != target_result
            && !is_erased_subtype(classes, target_result, result)?;
        Ok(Self {
            access,
            method,
            target,
            casts_result,
            receiver,
            exceptions: used_exceptions(classes, overridden)?,
        })
    }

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
        if class.is_interface() {
            check_default_method(classes, own, span)?;
        }
        let mut has_overridden = false;
        let first_bridge = bridges.len();
        let mut bridged: Vec<&str> = Vec::new();
        let mut overloaded: Vec<(&MethodRecord, bool)> = Vec::new();
        for (owner, ty) in types.iter().enumerate().skip(1) {
            for (position, other) in ty.record.methods_named(&own.name) {
                let named = names.entry(&own.name);
                let named =
                    &*named.or_insert_with(|| NamedMethods::new(classes.types(), types, &own.name));
                if let Err(reason) = named.decided() {
                    check_type_arguments(class, id, classes, types)?;
                    return Err(undecided_methods(&own.name, reason, span));
                }
                let is_direct = is_overridable(types, owner, other.flags, 0);
                let member = Member {
                    owner,
                    position,
                    method: other,
                };
                // The static methods of an interface are not members of the class.
                if ty.record.is_interface() && other.is_static() {
                    continue;
                }
                let is_seen = if is_direct {
                    Ok(true)
                } else {
                    is_overridden_by_direct(types, named, &member)
                };
                if is_seen == Ok(false) {
                    continue;
                }
                let is_certain = is_seen == Ok(true);
                if !has_signature_of(named, &own_member, &ty.record, &member, is_certain, span)? {
                    overloaded.push((other, is_certain));
                    continue;
                }
                if !is_direct {
                    continue;
                }
                check_override(classes, header, &own_member, ty, named, &member, span)?;
                has_overridden |= !own.is_static();
                let is_new =
                    own.descriptor != other.descriptor && !bridged.contains(&&*other.descriptor);
                if !own.is_static() && is_new {
                    bridged.push(&other.descriptor);
                    bridges.push(Bridge::new(classes, id, other, own, CallReceiver::This)?);
                }
            }
        }
        // JLS 25 §9.6.4.4
        if let Some(annotation) = header.override_annotation {
            let problem = if own.is_static() {
                Some("is static and cannot override a method")
            } else if !has_overridden {
                Some("does not override a method")
            } else {
                None
            };
            if let Some(problem) = problem {
                let message = format!("method `{}` {problem}", own.name);
                return Err(Diagnostic::semantic(annotation, message).into());
            }
        }
        // A bridge also replaces an unrelated method with its descriptor (JLS 25 §8.4.8.3).
        let is_replaced = |other: &MethodRecord| {
            let mut new = bridges[first_bridge..].iter();
            new.any(|it| parameters_of(it.method.descriptor()) == parameters_of(&other.descriptor))
        };
        let replaced = overloaded.iter().filter(|(it, _)| is_replaced(it));
        if let Some(is_certain) = replaced.map(|(_, it)| *it).max() {
            if !is_certain {
                return Err(unsupported_override(own, span));
            }
            let message = format!(
                "`{}` overrides a method with the erased parameters of another one",
                own.name
            );
            return Err(Diagnostic::semantic(span, message).into());
        }
    }
    let superclass = classes.record(classes.superclass(id))?;
    let names_interfaces = !classes.parents(id).interfaces.is_empty();
    // A class that only extends one of the source has nothing that was not checked there.
    if names_interfaces || superclass.origin != Origin::Source {
        check_inherited_methods(class, id, classes, types, &mut names, &mut bridges)?;
    }
    // A superclass that is not abstract leaves nothing open.
    let inherits_open_methods = names_interfaces || is_abstract(superclass);
    if inherits_open_methods {
        check_abstract_methods(class, classes, id, types, &mut names)?;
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

/// Check that a method of an interface is no `default` one with the signature of a method of
/// `Object`, which each class has instead (JLS 25 §9.4.1.2).
fn check_default_method(
    classes: &ClassTable<'_>,
    own: &MethodRecord,
    span: Span,
) -> SemaResult<()> {
    if own.flags & (ACC_ABSTRACT | ACC_STATIC | ACC_PRIVATE) != 0 {
        return Ok(());
    }
    let object = classes.record(ClassType::Object)?;
    let is_replaced = object.methods_named(&own.name).any(|(_, it)| {
        it.flags & ACC_PRIVATE == 0
            && parameters_of(&it.descriptor) == parameters_of(&own.descriptor)
    });
    if is_replaced {
        let message = format!(
            "default method `{}` cannot override the method of java.lang.Object",
            own.name
        );
        return Err(Diagnostic::semantic(span, message).into());
    }
    Ok(())
}

/// Check that no method or bridge of the class overrides a `final` one of a superclass, for which
/// the JVM refuses to load the class (JVMS 25 §5.3.5). Two methods that the source and the class
/// files declare were compared before, so one of the two is a synthetic method or a bridge.
fn check_final_methods(class: &Class, types: &[Supertype]) -> SemaResult<()> {
    let is_instance = |it: &&MethodRecord| it.flags & (ACC_STATIC | ACC_PRIVATE) == 0;
    let has_bridges = types[0].record.undeclared_methods().next().is_some();
    let superclasses = types.iter().enumerate().skip(1);
    for (owner, ty) in superclasses.filter(|(_, ty)| !ty.record.is_interface()) {
        let declared = ty.record.methods.iter().filter(|_| has_bridges);
        let methods = declared
            .chain(ty.record.undeclared_methods())
            .filter(is_instance);
        let fixed = methods
            .filter(|it| it.flags & ACC_FINAL != 0 && is_overridable(types, owner, it.flags, 0));
        for method in fixed {
            let own = types[0].record.jvm_method(&method.name, &method.descriptor);
            if own.as_ref().is_some_and(is_instance) {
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

/// Whether a method that the class at the start of `types` can override itself overrides
/// `other`, which has package access in another package.
fn is_overridden_by_direct(
    types: &[Supertype],
    named: &NamedMethods<'_>,
    other: &Member<'_>,
) -> Certain {
    let seen = named.seen().into_iter().map(|(it, _)| it);
    let direct = seen.filter(|it| is_overridable(types, it.owner, it.method.flags, 0));
    any_holds(direct.map(|it| named.overrides_in_any(&it, other)))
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
/// `other`, which `owner` declares. If `is_certain` does not hold, it is open whether equal
/// erasures are an error.
fn has_signature_of(
    named: &NamedMethods<'_>,
    own: &Member<'_>,
    owner: &ClassFileRecord,
    other: &Member<'_>,
    is_certain: bool,
    span: Span,
) -> SemaResult<bool> {
    match named.is_subsignature(own, other) {
        Ok(true) => Ok(true),
        Ok(false) => {
            let parameters = own.method.signature.parameters.iter();
            let others = other.method.signature.parameters.iter();
            if !parameters
                .map(|it| &it.erased)
                .eq(others.map(|it| &it.erased))
            {
                return Ok(false);
            }
            if !is_certain {
                return Err(unsupported_override(own.method, span));
            }
            // JLS 25 §8.4.8.3
            let message = format!(
                "`{}` has the erased parameters of a method of `{}` that it does not override",
                other.method.name,
                owner.source_name()
            );
            Err(Diagnostic::semantic(span, message).into())
        }
        Err(_) => Err(unsupported_override(own.method, span)),
    }
}

/// Check that `own` can override or hide `other`, whose signature it has (JLS 25 §8.4.3.3,
/// §8.4.8).
fn check_override(
    classes: &ClassTable<'_>,
    header: &MethodHeader,
    own_member: &Member<'_>,
    ty: &Supertype,
    named: &NamedMethods<'_>,
    member: &Member<'_>,
    span: Span,
) -> SemaResult<()> {
    let (own, other) = (own_member.method, member.method);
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
    if has_unpermitted_exception(classes, &header.exceptions, &permitted)? {
        return refuse("throws a checked exception that is not permitted by the method");
    }
    match has_result_for(classes, named, own_member, member)? {
        Ok(true) => Ok(()),
        Ok(false) => refuse("has another result than the method"),
        Err(_) => Err(unsupported_override(own, span)),
    }
}

/// Whether the result of `member` can take the place of that of `other`, whose signature is
/// override-equivalent, in the class of `named` (JLS 25 §8.4.5).
pub(super) fn has_result_for(
    classes: &ClassTable<'_>,
    named: &NamedMethods<'_>,
    member: &Member<'_>,
    other: &Member<'_>,
) -> Result<Certain, LibraryError> {
    let is_void = |it: &Member<'_>| it.method.signature.result.is_none();
    if is_void(member) || is_void(other) {
        return Ok(Ok(is_void(member) && is_void(other)));
    }
    let (Some(own), Some(other)) = (named.result(member), named.result(other)) else {
        return Ok(Err(Unknown::TypeArguments));
    };
    let by_class = has_result_by_class(classes, &own, &other)?;
    if by_class == Ok(true)
        || !own.ty.is_reference()
        || !other.ty.is_reference()
        || classes.types().is_of_method(own.ty)
        || classes.types().is_of_method(other.ty)
    {
        return Ok(by_class);
    }
    // A type with a lower bound has type arguments, so no unchecked conversion starts from it.
    let types = CallTypes::new(classes, None, Vec::new(), iter::once(own.ty));
    let is_subtype = types.relation(own.ty, other.ty)?.is_subtype();
    let is_open = is_subtype == Err(Unknown::TypeArguments);
    if is_open && hidden_in(classes, [own.ty]) == Hidden::Nothing {
        // The classes tell more about the type arguments of enclosing classes.
        return Ok(by_class);
    }
    Ok(any_holds([by_class, is_subtype]))
}

/// The answer of `has_result_for` without the paths through the lower bounds of `own` itself.
fn has_result_by_class(
    classes: &ClassTable<'_>,
    own: &SeenType,
    other: &SeenType,
) -> Result<Certain, LibraryError> {
    let has_equal_erasure = own.erased == other.erased;
    // Only the erasure can take the place of a type parameter of the method itself.
    if classes.types().is_of_method(other.ty) {
        let is_erasure = has_equal_erasure && !own.is_of_generic && !own.ty.has_arguments();
        if is_erasure || classes.types().equals(own.ty, other.ty) == Ok(true) {
            return Ok(Ok(true));
        }
        let is_known = matches!(own.ty.element().0, SourceElement::Class(_))
            && matches!(
                own.ty.arguments(),
                TypeArguments::None | TypeArguments::Known(_)
            );
        return Ok(known_if(is_known, false));
    }
    if !has_equal_erasure {
        let erased = read_erasure(classes, other.erased)?;
        let is_subtype = erased.is_reference()
            && is_erased_subtype(classes, read_erasure(classes, own.erased)?, erased)?;
        if !is_subtype {
            // The erasure of a type parameter is that of its first bound only.
            return Ok(known_if(!classes.types().is_of_method(own.ty), false));
        }
    }
    if !other.ty.has_arguments() || has_equal_erasure && !own.ty.has_arguments() {
        return Ok(Ok(true));
    }
    converts_unchecked(classes, own.ty, other.ty)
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
fn check_abstract_methods<'t>(
    class: &Class,
    classes: &'t ClassTable<'_>,
    id: ClassId,
    types: &'t [Supertype],
    names: &mut FxHashMap<&'t str, NamedMethods<'t>>,
) -> SemaResult<()> {
    if matches!(class.kind, ClassKind::Abstract | ClassKind::Interface) {
        return Ok(());
    }
    // A superclass that is not abstract implements all methods of its supertypes.
    let superclass = classes.record(classes.superclass(id))?;
    let closed = if is_abstract(superclass) {
        None
    } else {
        let mut supertypes = types.iter();
        supertypes.position(|it| it.record.name == superclass.name)
    };
    let mut checked: FxHashSet<&str> = FxHashSet::default();
    let mut open: Option<(&MethodRecord, Unknown)> = None;
    for method in types.iter().flat_map(|ty| &ty.record.methods) {
        if !method.is_abstract() || !checked.insert(&method.name) {
            continue;
        }
        let named = names
            .entry(&method.name)
            .or_insert_with(|| NamedMethods::new(classes.types(), types, &method.name));
        for (member, is_member) in named.seen() {
            let owner = &types[member.owner].record;
            let is_closed = closed
                .is_some_and(|it| it == member.owner || is_supertype(types, member.owner, it));
            if !member.method.is_abstract() || is_closed {
                continue;
            }
            // A class of another package does not have a method with package access, but its
            // objects need an implementation.
            let is_missing = match is_member {
                Ok(false) if member.has_package_access() => {
                    named.is_overridden_in_any(&member).map(|it| !it)
                }
                is_member => is_member,
            };
            match is_missing {
                Ok(true) => {}
                Ok(false) => continue,
                Err(reason) => {
                    open.get_or_insert((member.method, reason));
                    continue;
                }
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
    open.map_or(Ok(()), |(it, reason)| {
        Err(undecided_methods(&it.name, reason, class.name_span))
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
            let inherited = methods(classes.types(), types, &method.name)
                .map_err(|reason| undecided_methods(&method.name, reason, span))?;
            if inherited
                .iter()
                .any(|it| (it.owner, it.position) == (owner, position))
            {
                bridges.push(Bridge::new(
                    classes,
                    id,
                    method,
                    method,
                    CallReceiver::Super,
                )?);
            }
        }
    }
    Ok(())
}

/// The exceptions that `method` declares, as classes that a class file names.
fn used_exceptions(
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
