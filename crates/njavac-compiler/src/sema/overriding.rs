//! The rules on methods that override, hide, or implement others (JLS 25 §8.4.8), and the
//! bridge methods that a class needs.

use super::inheritance::{check_inherited_methods, overrides};
use super::library_member::{
    is_abstract, redeclares_object_method, to_type, unpermitted_exception,
};
use super::member::Members;
use super::subtyping::is_reference_subtype;
use super::{CONSTRUCTOR_NAME, CallReceiver, MethodHeader, ResolvedInvocation};
use crate::ast::{Class, ClassId, ClassKind, ClassMember, ClassTable, ClassType, Type};
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::fxhash::FxHashSet;
use crate::library::{
    ACC_ABSTRACT, ACC_FINAL, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, KnownType,
    LibraryError, Member, MethodRecord, Origin, Supertype, is_inherited, is_overridable,
    is_supertype, methods, types_above_parents,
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
    for ((header, own), span) in headers.iter().zip(&types[0].record.methods).zip(spans) {
        let first_bridge = bridges.len();
        let mut descriptors = vec![own.descriptor.as_str()];
        let mut overloaded: Vec<&MethodRecord> = Vec::new();
        for (owner, ty) in types.iter().enumerate().skip(1) {
            let methods = ty.record.methods.iter().enumerate();
            for (position, other) in methods.filter(|(_, it)| it.name == own.name) {
                let is_direct = is_overridable(types, owner, other.flags, 0);
                let member = Member {
                    owner,
                    position,
                    method: other,
                };
                // The static methods of an interface are not members of the class.
                if ty.record.is_interface() && other.is_static()
                    || !is_direct && !is_overridden_by_member(types, &member)
                {
                    continue;
                }
                if !has_signature_of(own, ty, other, span)? {
                    overloaded.push(other);
                    continue;
                }
                if !is_direct {
                    continue;
                }
                check_override(classes, header, own, ty, other, span)?;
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
    if !classes.parents(id).interfaces.is_empty() || superclass.is_some_and(is_abstract) {
        check_inherited_methods(class, id, classes, types, &mut bridges)?;
        check_abstract_methods(class, classes, id, types)?;
    }
    check_inherited_bridges(class, classes, id, types)?;
    if class.is_public {
        add_access_bridges(classes, id, types, &mut bridges)?;
    }
    Ok(bridges)
}

/// Whether a method of a superclass that the class at the start of `types` can override
/// overrides `other`, which has package access in another package.
fn is_overridden_by_member(types: &[Supertype], other: &Member<'_>) -> bool {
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
                && overrides(types, &member, other) != Some(false)
        })
    })
}

/// The part of a method descriptor before the result.
fn parameters_of(descriptor: &str) -> &str {
    descriptor.split(')').next().unwrap_or(descriptor)
}

fn unsupported_override(own: &MethodRecord, span: Span) -> SemaError {
    let message = format!(
        "overriding the generic method `{}` is unsupported",
        own.name
    );
    Diagnostic::unsupported_semantic(span, message).into()
}

/// Whether the signature of `own`, which has no type arguments, is that of `other`, which
/// the supertype `ty` declares, or its erasure (JLS 25 §8.4.2).
fn has_signature_of(
    own: &MethodRecord,
    ty: &Supertype,
    other: &MethodRecord,
    span: Span,
) -> SemaResult<bool> {
    let parameters = &other.signature.parameters;
    let own_parameters = &own.signature.parameters;
    if own_parameters.len() != parameters.len() {
        return Ok(false);
    }
    let mut is_known = true;
    for (own, other_parameter) in own_parameters.iter().zip(parameters) {
        match ty.substitute(other_parameter, &other.signature.type_parameters) {
            Some((erased, _)) if erased == own.erased => {}
            Some(_) => {
                let mut pairs = own_parameters.iter().zip(parameters);
                if pairs.all(|(own, other)| own.erased == other.erased) {
                    // JLS 25 §8.4.8.3
                    let message = format!(
                        "`{}` has the erased parameters of a method of `{}` that it does not override",
                        other.name,
                        ty.record.name.replace('/', ".")
                    );
                    return Err(Diagnostic::semantic(span, message).into());
                }
                return Ok(false);
            }
            None => is_known = false,
        }
    }
    if is_known {
        Ok(true)
    } else {
        Err(unsupported_override(own, span))
    }
}

/// Check that `own` can override or hide `other`, whose signature it has (JLS 25 §8.4.3.3,
/// §8.4.8).
fn check_override(
    classes: &ClassTable<'_>,
    header: &MethodHeader,
    own: &MethodRecord,
    ty: &Supertype,
    other: &MethodRecord,
    span: Span,
) -> SemaResult<()> {
    let refuse = |problem: &str| {
        let class = ty.record.name.replace('/', ".");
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
    if unpermitted_exception(classes, &own.exceptions, &other.exceptions)?.is_some() {
        return refuse("throws a checked exception that is not permitted by the method");
    }
    let (result, other_result) = match (&own.signature.result, &other.signature.result) {
        (None, None) => return Ok(()),
        (Some(result), Some(other_result)) => (result, other_result),
        _ => return refuse("has another result than the method"),
    };
    match ty.substitute(other_result, &other.signature.type_parameters) {
        Some((erased, _)) if erased == result.erased => Ok(()),
        // Only the erasure can take the place of a type parameter of the method itself.
        _ if other.signature.has_own_result() => Err(unsupported_override(own, span)),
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
    (erased, spelling): &KnownType,
) -> Result<Option<bool>, LibraryError> {
    let erased = to_type(classes, erased)?;
    if !(erased.is_reference() && is_reference_subtype(classes, result, erased)?) {
        return Ok(Some(false));
    }
    Ok(spelling.is_none().then_some(true))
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
        for member in methods(types, &method.name) {
            let owner = &types[member.owner].record;
            if !member.method.is_abstract()
                || closed
                    .is_some_and(|it| it == member.owner || is_supertype(types, member.owner, it))
                || has_implementation(types, member.owner, member.method)
                || has_generic_implementation(types, member.owner, member.method)
                || owner.is_interface() && redeclares_object_method(classes, member.method)?
            {
                continue;
            }
            let method = &member.method.name;
            let owner_name = owner.name.replace('/', ".");
            // A method with package access of another package has no implementation here.
            if is_inherited(types, member.owner, member.method.flags)
                && can_have_implementation(types, member.owner, member.method)
            {
                let message = format!(
                    "implementing the generic method `{method}` of `{owner_name}` is unsupported"
                );
                return Err(Diagnostic::unsupported_semantic(class.name_span, message).into());
            }
            let message = format!(
                "class `{}` does not implement the abstract method `{method}` of `{owner_name}`",
                class.name
            );
            return Err(Diagnostic::semantic(class.name_span, message).into());
        }
    }
    Ok(())
}

/// Refuse a superclass from a class file that inherits or declares a method that overrides
/// one with another descriptor, without a bridge. Such class files were compiled against
/// other versions of each other. A source superclass has been checked itself.
fn check_inherited_bridges(
    class: &Class,
    classes: &ClassTable<'_>,
    id: ClassId,
    types: &[Supertype],
) -> SemaResult<()> {
    if !matches!(classes.superclass(id), ClassType::Library(_)) {
        return Ok(());
    }
    // The superclass is the first of the direct supertypes.
    let has_superclass = &types_above_parents(types)[0];
    let types_of_superclass = types
        .iter()
        .enumerate()
        .filter(|(it, _)| has_superclass[*it]);
    for (owner, ty) in types_of_superclass {
        for method in &ty.record.methods {
            if method.flags & (ACC_STATIC | ACC_PRIVATE) == 0
                && method.name != CONSTRUCTOR_NAME
                && lacks_bridge(types, owner, method)
            {
                let message = format!(
                    "inheriting the method `{}` that overrides that of `{}` without a bridge is unsupported",
                    method.name,
                    ty.record.name.replace('/', ".")
                );
                return Err(Diagnostic::unsupported_semantic(class.name_span, message).into());
            }
        }
    }
    Ok(())
}

/// Whether a superclass has a method that overrides or implements `method` of the type at
/// `owner` with another descriptor, and no class has a method with the descriptor of
/// `method` that calls it.
fn lacks_bridge(types: &[Supertype], owner: usize, method: &MethodRecord) -> bool {
    let is_interface = types[owner].record.is_interface();
    let is_override = |position: usize, it: &MethodRecord| {
        it.name == method.name
            && it.descriptor != method.descriptor
            && it.flags & (ACC_STATIC | ACC_PRIVATE) == 0
            && (!it.is_abstract() || types[position].record.origin == Origin::Source)
            && it.signature.parameters.len() == method.signature.parameters.len()
            && (!is_interface || it.flags & ACC_PUBLIC != 0)
            && (is_interface
                || position < owner
                    && is_inherited(&types[position..], owner - position, method.flags))
            && is_inherited(types, position, it.flags)
            && has_equal_parameters(&types[position], it, &types[owner], method)
    };
    let classes = || {
        let types = types.iter().enumerate();
        types.filter(|(_, ty)| !ty.record.is_interface())
    };
    let Some((overriding, _)) = classes().find(|(position, ty)| {
        let mut methods = ty.record.methods.iter();
        methods.any(|it| is_override(*position, it))
    }) else {
        return false;
    };
    // The check of a source class adds the bridges for its own supertypes.
    if types[overriding].record.origin == Origin::Source && is_supertype(types, owner, overriding) {
        return false;
    }
    let is_same =
        |name: &str, descriptor: &str| name == method.name && descriptor == method.descriptor;
    // A bridge in a superclass of the overriding class calls the overriding method, too.
    !classes().any(|(position, ty)| {
        let mut bridges = ty.record.bridges.iter();
        let mut methods = ty.record.methods.iter();
        bridges.any(|it| is_same(&it.name, &it.descriptor))
            || position <= overriding && methods.any(|it| is_same(&it.name, &it.descriptor))
    })
}

/// Whether two methods certainly have the same erased parameters in the class at the start
/// of the supertypes.
fn has_equal_parameters(
    ty: &Supertype,
    method: &MethodRecord,
    other_ty: &Supertype,
    other: &MethodRecord,
) -> bool {
    let erased = |ty: &Supertype, method: &MethodRecord, position: usize| {
        let signature = &method.signature;
        let parameter = &signature.parameters[position];
        let known = ty.substitute(parameter, &signature.type_parameters)?;
        Some(known.0)
    };
    (0..method.signature.parameters.len()).all(|position| {
        let own = erased(ty, method, position);
        own.is_some() && own == erased(other_ty, other, position)
    })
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

/// Whether a class has a method that implements `method` of the interface at `owner` with
/// the type arguments in the class at the start of `types`.
fn has_generic_implementation(types: &[Supertype], owner: usize, method: &MethodRecord) -> bool {
    let is_generic = |it: &MethodRecord| !it.signature.type_parameters.is_empty();
    types[owner].record.is_interface()
        && !is_generic(method)
        && types.iter().enumerate().any(|(position, ty)| {
            !ty.record.is_interface()
                && ty.record.methods.iter().any(|it| {
                    it.name == method.name
                        && it.flags & (ACC_ABSTRACT | ACC_STATIC) == 0
                        && it.flags & ACC_PUBLIC != 0
                        && it.signature.parameters.len() == method.signature.parameters.len()
                        && !is_generic(it)
                        && is_inherited(types, position, it.flags)
                        && has_equal_parameters(ty, it, &types[owner], method)
                })
        })
}

/// Whether a class or a subinterface has a method that can implement `method`, which the
/// type at `owner` declares, for some type arguments.
fn can_have_implementation(types: &[Supertype], owner: usize, method: &MethodRecord) -> bool {
    let is_generic = |it: &MethodRecord| {
        let signature = &it.signature;
        let mut parameters = signature.parameters.iter();
        !signature.type_parameters.is_empty() || parameters.any(|it| it.mentions_variable)
    };
    let types = types.iter().enumerate().filter(|(position, ty)| {
        !ty.record.is_interface() || is_supertype(types, owner, *position)
    });
    let mut methods = types.flat_map(|(_, ty)| &ty.record.methods);
    methods.any(|it| {
        it.name == method.name
            && it.flags & (ACC_ABSTRACT | ACC_STATIC) == 0
            && it.signature.parameters.len() == method.signature.parameters.len()
            && (is_generic(it) || is_generic(method))
    })
}

/// Add bridges for the public methods that the public class `id` inherits from a class that
/// is not public, whose members reflection cannot use. A public class between the two has
/// them already.
fn add_access_bridges(
    classes: &ClassTable<'_>,
    id: ClassId,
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
            let mut inherited = methods(types, &method.name).into_iter();
            if inherited.any(|it| (it.owner, it.position) == (owner, position)) {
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
    for name in &method.exceptions {
        classes.class_type(name)?;
    }
    Ok(method.exceptions.clone())
}

/// The call of `method` as a member of `owner`.
pub(super) fn invocation(
    classes: &ClassTable<'_>,
    owner: ClassType,
    method: &MethodRecord,
) -> Result<ResolvedInvocation, LibraryError> {
    let signature = &method.signature;
    let parameters = signature.parameters.iter();
    let parameters = parameters.map(|it| to_type(classes, &it.erased));
    let result = match &signature.result {
        Some(result) => to_type(classes, &result.erased)?,
        None => Type::Void,
    };
    let parameters = parameters.collect::<Result<_, _>>()?;
    let name = method.name.clone();
    Ok(ResolvedInvocation::new(
        classes, owner, name, parameters, result,
    ))
}
