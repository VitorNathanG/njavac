//! The rules on the methods that a class or interface with superinterfaces or an abstract
//! superclass inherits (JLS 25 §8.4.8.3, §8.4.8.4, §9.4.1), and its bridges for those of the
//! superclass.

use super::CallReceiver;
use super::library_member::{is_checked, to_type};
use super::overriding::{Bridge, invocation, overridden_result};
use super::subtyping::is_reference_subtype;
use crate::ast::{ArrayElement, Class, ClassId, ClassKind, ClassTable, ClassType, Type};
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::fxhash::FxHashSet;
use crate::library::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, Access, ErasedType, LibraryError, Member,
    Origin, Selection, Supertype, conflicting_supertype, is_inherited, is_overridable,
    is_supertype, methods, types_above_parents,
};
use std::cell::LazyCell;
use std::ops::Deref;

/// Whether something holds, if that is certain.
type Certain = Option<bool>;

struct Inheritance<'a> {
    class: &'a Class,
    id: ClassId,
    classes: &'a ClassTable<'a>,
    /// The class and its supertypes.
    types: &'a [Supertype],
    /// For each direct supertype, whether it is or has the supertype at each position. The
    /// methods of one direct supertype were checked together before.
    above_parents: Vec<Vec<bool>>,
    /// The entry of the superclass, if it is not `Object`.
    superclass: Option<usize>,
}

/// Check the methods that `class` inherits. Add the bridges for those of the superclass that
/// override a method of a superinterface with another descriptor.
pub(super) fn check_inherited_methods(
    class: &Class,
    id: ClassId,
    classes: &ClassTable<'_>,
    types: &[Supertype],
    bridges: &mut Vec<Bridge>,
) -> SemaResult<()> {
    let has_superclass = classes.superclass(id) != ClassType::Object;
    let inheritance = Inheritance {
        class,
        id,
        classes,
        types,
        above_parents: types_above_parents(types),
        superclass: has_superclass.then_some(0),
    };
    let has_interfaces = !classes.parents(id).interfaces.is_empty();
    if has_interfaces && let Some(ty) = conflicting_supertype(types) {
        return Err(inheritance.refuse(format!(
            "{} `{}` inherits `{}` with different type arguments",
            class.noun(),
            class.name,
            ty.record.name.replace('/', ".")
        )));
    }
    let mut names: FxHashSet<&str> = FxHashSet::default();
    for ty in types.iter().filter(|it| it.record.is_interface()) {
        for method in &ty.record.methods {
            if method.flags & (ACC_STATIC | ACC_PRIVATE) == 0 && names.insert(&method.name) {
                inheritance.check(&method.name, bridges)?;
            }
        }
    }
    Ok(())
}

/// Whether two methods have the same signature in the class at the start of `types`.
/// Parameters with equal erasures count as equal.
fn has_signature_of(types: &[Supertype], member: &Member<'_>, other: &Member<'_>) -> Certain {
    let (a, b) = (&member.method.signature, &other.method.signature);
    if a.parameters.len() != b.parameters.len() {
        return Some(false);
    }
    let erased = |it: &Member<'_>, position: usize| {
        let signature = &it.method.signature;
        let parameter = &signature.parameters[position];
        let known = types[it.owner].substitute(parameter, &signature.type_parameters);
        known.map(|(erased, _)| erased)
    };
    let mut is_known = true;
    let mut is_equal = true;
    for position in 0..a.parameters.len() {
        match (erased(member, position), erased(other, position)) {
            (Some(own), Some(other)) => is_equal &= own == other,
            _ => is_known = false,
        }
    }
    if is_equal && !is_known {
        return None;
    }
    // A method of the source has no parameterized types, so it can have the erasure of the
    // other signature (JLS 25 §8.4.2).
    let is_generic = !a.type_parameters.is_empty()
        || !b.type_parameters.is_empty() && types[member.owner].record.origin != Origin::Source;
    (!is_equal || !is_generic).then_some(is_equal)
}

/// Whether `member` overrides `other` of a supertype of its class, directly or through the
/// methods of classes between them (JLS 25 §8.4.8.1).
pub(super) fn overrides(types: &[Supertype], member: &Member<'_>, other: &Member<'_>) -> Certain {
    if !is_supertype(types, other.owner, member.owner) || other.method.flags & ACC_PRIVATE != 0 {
        return Some(false);
    }
    let has_signature = has_signature_of(types, member, other);
    if has_signature == Some(false)
        || is_overridable(types, other.owner, other.method.flags, member.owner)
    {
        return has_signature;
    }
    // Only a method with package access gets here, so `other` is in a class. Collect the
    // methods that override it, from its class down, and whether that is certain.
    let mut overriding = vec![(*other, true)];
    for owner in (member.owner + 1..other.owner).rev() {
        let methods = types[owner].record.methods.iter().enumerate();
        for (position, method) in methods.filter(|(_, it)| it.name == other.method.name) {
            let between = Member {
                owner,
                position,
                method,
            };
            let is_certain = match has_signature_of(types, &between, other) {
                Some(false) => continue,
                it => it == Some(true),
            };
            if let Some(through) = replaces_any(types, owner, &overriding) {
                overriding.push((between, is_certain && through));
            }
        }
    }
    match replaces_any(types, member.owner, &overriding) {
        Some(true) => has_signature,
        Some(false) => None,
        None => Some(false),
    }
}

/// Whether a method in the class at `owner` can override one of `methods`, and whether
/// that is certain for one of them.
fn replaces_any(types: &[Supertype], owner: usize, methods: &[(Member<'_>, bool)]) -> Option<bool> {
    let replaced = methods.iter().filter(|(it, _)| {
        is_supertype(types, it.owner, owner)
            && is_overridable(types, it.owner, it.method.flags, owner)
    });
    replaced.map(|(_, is_certain)| *is_certain).max()
}

/// Whether a direct supertype other than the interface at `interface` has a method that
/// overrides `method`, which this interface has (JLS 25 §15.12.3).
pub(super) fn is_overridden_beside(
    types: &[Supertype],
    interface: usize,
    method: &Member<'_>,
) -> bool {
    let overrides_from = |direct: usize| {
        if !is_supertype(types, method.owner, direct) {
            return false;
        }
        let supertypes = types.iter().enumerate().skip(direct);
        let supertypes =
            supertypes.filter(|(owner, _)| *owner == direct || is_supertype(types, *owner, direct));
        let mut has_class_method = false;
        for (owner, ty) in supertypes {
            let mut others = ty.record.methods.iter().enumerate();
            let other = others.find(|(position, other)| {
                let member = Member {
                    owner,
                    position: *position,
                    method: other,
                };
                other.name == method.method.name
                    && other.flags & (ACC_STATIC | ACC_PRIVATE) == 0
                    && is_inherited(&types[direct..], owner - direct, other.flags)
                    && has_signature_of(types, &member, method) == Some(true)
            });
            let Some((_, other)) = other else {
                continue;
            };
            if is_supertype(types, method.owner, owner) {
                return true;
            }
            // Of the superclasses, only the first one with such a method counts. If it is
            // abstract, the direct supertype inherits both methods.
            if !ty.record.is_interface() && !has_class_method {
                if !other.is_abstract() {
                    return true;
                }
                has_class_method = true;
            }
        }
        false
    };
    let mut direct = types[0].parents.iter();
    direct.any(|&it| it != interface && overrides_from(it))
}

impl Inheritance<'_> {
    fn refuse(&self, message: String) -> SemaError {
        Diagnostic::semantic(self.class.name_span, message).into()
    }

    fn unsupported(&self, message: String) -> SemaError {
        Diagnostic::unsupported_semantic(self.class.name_span, message).into()
    }

    fn name_of(&self, owner: usize) -> String {
        self.types[owner].record.name.replace('/', ".")
    }

    fn is_interface(&self, owner: usize) -> bool {
        self.types[owner].record.is_interface()
    }

    /// Whether one direct supertype has both types.
    fn is_checked_before(&self, a: usize, b: usize) -> bool {
        self.above_parents.iter().any(|above| above[a] && above[b])
    }

    fn is_new(&self, owner: usize) -> bool {
        self.superclass
            .is_none_or(|entry| !self.above_parents[entry][owner])
    }

    fn check(&self, name: &str, bridges: &mut Vec<Bridge>) -> SemaResult<()> {
        let mut members = methods(self.types, name);
        members.retain(|it| is_inherited(self.types, it.owner, it.method.flags));
        // The type arguments can show that a method with type variables overrides another
        // one, which `methods` does not decide.
        let is_overridden = |it: &Member<'_>| {
            members
                .iter()
                .any(|by| by.owner != it.owner && overrides(self.types, by, it) == Some(true))
        };
        let members: Vec<Member<'_>> = members
            .iter()
            .copied()
            .filter(|it| !is_overridden(it))
            .collect();
        // All methods with the name, also those that are overridden.
        let declared: Vec<Member<'_>> = self
            .types
            .iter()
            .enumerate()
            .flat_map(|(owner, ty)| {
                let methods = ty.record.methods.iter().enumerate();
                let methods =
                    methods.filter(|(_, it)| it.name == name && it.flags & ACC_PRIVATE == 0);
                methods.map(move |(position, method)| Member {
                    owner,
                    position,
                    method,
                })
            })
            .collect();
        let of_interfaces: Vec<Member<'_>> = declared
            .iter()
            .copied()
            .filter(|it| self.is_interface(it.owner) && !it.method.is_static())
            .collect();
        self.check_erasures(&members, &of_interfaces, &declared)?;
        if !self.class.is_interface() {
            self.check_object_method(name, &members, &of_interfaces)?;
        }
        for member in &members {
            let is_implementation = member.owner != 0
                && !self.is_interface(member.owner)
                && !member.method.is_abstract();
            for other in of_interfaces.iter().filter(|_| is_implementation) {
                if !self.is_checked_before(member.owner, other.owner)
                    && has_signature_of(self.types, member, other) == Some(true)
                {
                    self.check_implementation(member, other)?;
                    self.add_bridge(member, other, bridges)?;
                }
            }
        }
        self.check_equal_signatures(&members)?;
        self.check_default_methods(&members, &of_interfaces)
    }

    /// The erased parameters of `member` and of the methods that it overrides.
    fn erasures(&self, member: &Member<'_>, declared: &[Member<'_>]) -> Vec<Vec<ErasedType>> {
        // A class can override the methods of its interfaces with inherited ones (JLS 25
        // §8.4.8.1).
        let is_of_class = !self.is_interface(member.owner);
        let overridden = declared.iter().filter(|it| {
            overrides(self.types, member, it) != Some(false)
                || is_of_class
                    && self.is_interface(it.owner)
                    && has_signature_of(self.types, member, it) == Some(true)
        });
        std::iter::once(member)
            .chain(overridden)
            .map(|it| {
                let parameters = it.method.signature.parameters.iter();
                parameters.map(|it| it.erased.clone()).collect()
            })
            .collect()
    }

    /// Check that none of `members` takes the place of an interface method in the class file
    /// without having its signature (JLS 25 §8.4.8.3).
    fn check_erasures(
        &self,
        members: &[Member<'_>],
        of_interfaces: &[Member<'_>],
        declared: &[Member<'_>],
    ) -> SemaResult<()> {
        // Each list is needed for many pairs, or for none.
        let erasures = |it| LazyCell::new(move || self.erasures(it, declared));
        let others: Vec<_> = of_interfaces.iter().map(|it| (it, erasures(it))).collect();
        for member in members {
            let own = erasures(member);
            for (other, others) in &others {
                self.check_erasure(member, &own, other, others)?;
            }
        }
        Ok(())
    }

    fn check_erasure(
        &self,
        member: &Member<'_>,
        erasures: &impl Deref<Target = Vec<Vec<ErasedType>>>,
        other: &Member<'_>,
        others: &impl Deref<Target = Vec<Vec<ErasedType>>>,
    ) -> SemaResult<()> {
        if self.is_checked_before(member.owner, other.owner) {
            return Ok(());
        }
        let has_signature = has_signature_of(self.types, member, other);
        if has_signature == Some(true) {
            return Ok(());
        }
        let is_replaced = others.iter().any(|it| erasures.contains(it));
        if !is_replaced && has_signature.is_some() {
            return Ok(());
        }
        let (name, owner) = (&member.method.name, self.name_of(member.owner));
        let other_owner = self.name_of(other.owner);
        Err(match has_signature {
            None => self.unsupported(format!(
                "inheriting the generic method `{name}` from `{owner}` and `{other_owner}` is unsupported"
            )),
            Some(_) => self.refuse(format!(
                "`{name}` of `{owner}` has the erased parameters of a method of `{other_owner}` that it does not override"
            )),
        })
    }

    /// `Object` has `clone` and `finalize` with `protected` access, so they implement no
    /// method of an interface.
    fn check_object_method(
        &self,
        name: &str,
        members: &[Member<'_>],
        of_interfaces: &[Member<'_>],
    ) -> SemaResult<()> {
        let has_parameters = |it: &&Member<'_>| !it.method.signature.parameters.is_empty();
        let is_declared = || {
            let mut members = members.iter().filter(|it| !has_parameters(it));
            members.any(|it| !self.is_interface(it.owner))
        };
        let mut of_interfaces = of_interfaces.iter().filter(|it| !has_parameters(it));
        let other = of_interfaces.find(|it| self.is_new(it.owner));
        let Some(other) = other.filter(|_| matches!(name, "clone" | "finalize")) else {
            return Ok(());
        };
        if is_declared() {
            return Ok(());
        }
        let owner = self.name_of(other.owner);
        Err(self.refuse(format!(
            "method `{name}` of `java.lang.Object` has weaker access than the method of `{owner}`"
        )))
    }

    /// Check that the inherited `member` of a superclass can override `other`.
    fn check_implementation(&self, member: &Member<'_>, other: &Member<'_>) -> SemaResult<()> {
        let (name, owner) = (&member.method.name, self.name_of(member.owner));
        let other_owner = self.name_of(other.owner);
        let refuse = |problem: &str| {
            let message =
                format!("the inherited method `{name}` of `{owner}` {problem} of `{other_owner}`");
            Err(self.refuse(message))
        };
        if member.method.is_static() {
            return refuse("is static and cannot hide the instance method");
        }
        if member.method.flags & ACC_PUBLIC == 0 {
            return refuse("has weaker access than the method");
        }
        match self.has_result_for(member, other)? {
            Some(true) => {}
            Some(false) => return refuse("has another result than the method"),
            None => {
                return Err(self.unsupported(format!(
                    "implementing `{name}` of `{other_owner}` with another generic result is unsupported"
                )));
            }
        }
        for exception in &member.method.exceptions {
            let exception = self.classes.class_type(exception)?;
            if !is_checked(self.classes, exception)? {
                continue;
            }
            let supertypes = self.classes.supertypes(exception)?;
            let mut permitted = other.method.exceptions.iter();
            if !permitted.any(|it| supertypes.iter().any(|ty| ty.record.name == *it)) {
                return refuse("throws a checked exception that is not permitted by the method");
            }
        }
        Ok(())
    }

    /// Whether the result of `member` can take the place of that of `other` (JLS 25
    /// §8.4.5).
    fn has_result_for(&self, member: &Member<'_>, other: &Member<'_>) -> SemaResult<Certain> {
        let result = |it: &Member<'_>| {
            let signature = &it.method.signature;
            let ty = &self.types[it.owner];
            let result = signature.result.as_ref();
            result.map(|result| ty.substitute(result, &signature.type_parameters))
        };
        let is_of_method = other.method.signature.has_own_result();
        let (own, other) = match (result(member), result(other)) {
            (None, None) => return Ok(Some(true)),
            (Some(own), Some(other)) => (own, other),
            _ => return Ok(Some(false)),
        };
        let (Some(own), Some(other)) = (own, other) else {
            return Ok(None);
        };
        // Only the erasure can take the place of a type parameter of the method itself.
        if is_of_method && own.0 != other.0 {
            return Ok(None);
        }
        if own.0 == other.0 {
            let is_certain = own.1 == other.1 || own.1.is_none() || other.1.is_none();
            return Ok(is_certain.then_some(true));
        }
        Ok(overridden_result(
            self.classes,
            to_type(self.classes, &own.0)?,
            &other,
        )?)
    }

    /// Check the inherited methods with one signature of which none overrides the others
    /// (JLS 25 §8.4.8.4, §9.4.1.3).
    fn check_equal_signatures(&self, members: &[Member<'_>]) -> SemaResult<()> {
        let is_interface = |it: &Member<'_>| self.is_interface(it.owner);
        let is_candidate = |it: &&Member<'_>| {
            it.owner != 0 && !it.method.is_static() && (is_interface(it) || it.method.is_abstract())
        };
        // Its rules are checked for each of the methods that it implements.
        let is_implemented = |other: &Member<'_>| {
            members.iter().any(|it| {
                !is_interface(it)
                    && !it.method.is_abstract()
                    && has_signature_of(self.types, it, other) == Some(true)
            })
        };
        let members: Vec<&Member<'_>> = members.iter().filter(is_candidate).collect();
        for (position, &first) in members.iter().enumerate() {
            let is_equal =
                |it: &&&Member<'_>| has_signature_of(self.types, first, it) == Some(true);
            if members[..position].iter().any(|it| is_equal(&it)) || is_implemented(first) {
                continue;
            }
            let equal: Vec<_> = members[position..]
                .iter()
                .filter(is_equal)
                .copied()
                .collect();
            let is_new = |a: &Member<'_>| {
                let mut equal = equal.iter();
                equal.any(|b| !self.is_checked_before(a.owner, b.owner))
            };
            if !equal.iter().any(|it| is_new(it)) {
                continue;
            }
            let name = &first.method.name;
            let owners = || {
                let owners = equal
                    .iter()
                    .map(|it| format!("`{}`", self.name_of(it.owner)));
                owners.collect::<Vec<_>>().join(" and ")
            };
            let mut defaults = equal.iter().filter(|it| !it.method.is_abstract());
            if defaults.any(|it| is_new(it)) && equal.iter().all(|it| is_interface(it)) {
                return Err(self.refuse(format!(
                    "{} `{}` inherits a default method `{name}` and another one from {}",
                    self.class.noun(),
                    self.class.name,
                    owners()
                )));
            }
            let mut is_certain = true;
            let mut has_result = false;
            for a in &equal {
                let mut replaces_all = true;
                for b in &equal {
                    let replaces = self.has_result_for(a, b)?;
                    is_certain &= replaces.is_some();
                    replaces_all &= replaces == Some(true);
                }
                has_result |= replaces_all;
            }
            if has_result {
                continue;
            }
            return Err(if is_certain {
                self.refuse(format!(
                    "the methods `{name}` of {} have incompatible results",
                    owners()
                ))
            } else {
                self.unsupported(format!(
                    "inheriting `{name}` with different generic results from {} is unsupported",
                    owners()
                ))
            });
        }
        Ok(())
    }

    /// Check that the JVM selects each inherited default method, also for a call of a method
    /// that it overrides (JVMS 25 §5.4.6).
    fn check_default_methods(
        &self,
        members: &[Member<'_>],
        of_interfaces: &[Member<'_>],
    ) -> SemaResult<()> {
        let defaults = members.iter();
        let defaults = defaults
            .filter(|it| self.is_interface(it.owner) && !it.method.is_abstract())
            .filter(|it| !it.method.is_static());
        for default in defaults {
            let name = &default.method.name;
            let overridden = of_interfaces.iter().filter(|it| {
                is_supertype(self.types, it.owner, default.owner)
                    && has_signature_of(self.types, default, it) == Some(true)
            });
            for method in std::iter::once(default).chain(overridden) {
                let descriptor = &method.method.descriptor;
                if self.class.kind != ClassKind::Abstract && self.captures(name, descriptor) {
                    return Err(self.unsupported(format!(
                        "inheriting the default method `{name}` of `{}` beside one with package access of a superclass is unsupported",
                        self.name_of(default.owner)
                    )));
                }
                let mut subtypes = self.types[..method.owner].iter().enumerate();
                let mut has_bridge = || {
                    subtypes.any(|(position, ty)| {
                        let mut bridges = ty.record.bridges.iter();
                        is_supertype(self.types, method.owner, position)
                            && bridges.any(|it| (&it.name, &it.descriptor) == (name, descriptor))
                    })
                };
                // An interface of the JDK or the source has the bridges that it needs.
                if *descriptor != default.method.descriptor
                    && self.types[default.owner].record.origin == Origin::ClassPath
                    && !has_bridge()
                {
                    return Err(self.unsupported(format!(
                        "inheriting the method `{name}` that overrides that of `{}` without a bridge is unsupported",
                        self.name_of(method.owner)
                    )));
                }
            }
        }
        Ok(())
    }

    /// Whether the JVM selects a method with package access of a superclass for a method of
    /// an interface.
    fn captures(&self, name: &str, descriptor: &str) -> bool {
        let superclasses = self.types.iter().skip(1).map(|it| &it.record);
        let mut selected = superclasses
            .filter(|it| !it.is_interface())
            .flat_map(|it| it.methods.iter().chain(&it.bridges))
            .filter(|it| it.name == name && it.descriptor == descriptor)
            .filter(|it| it.flags & (ACC_STATIC | ACC_PRIVATE) == 0);
        let access = ACC_PUBLIC | ACC_PROTECTED;
        selected.next().is_some_and(|it| it.flags & access == 0)
    }

    /// Add the bridge with the descriptor of `other` to the inherited `member`, unless a
    /// superclass has it.
    fn add_bridge(
        &self,
        member: &Member<'_>,
        other: &Member<'_>,
        bridges: &mut Vec<Bridge>,
    ) -> SemaResult<()> {
        let (name, descriptor) = (&member.method.name, &other.method.descriptor);
        let is_known =
            |it: &Bridge| it.method.member() == name && it.method.descriptor() == descriptor;
        if *descriptor == member.method.descriptor
            || bridges.iter().any(is_known)
            || self.has_bridge(member, descriptor)
        {
            return Ok(());
        }
        let package = self.types[0].record.package();
        let is_replaced = self.types.iter().enumerate().skip(1).any(|(owner, ty)| {
            let mut methods = ty.record.methods.iter().enumerate();
            let access = ACC_PUBLIC | ACC_PROTECTED | ACC_PRIVATE | ACC_STATIC;
            !ty.record.is_interface()
                && ty.record.package() == package
                && methods.any(|(position, method)| {
                    let other = Member {
                        owner,
                        position,
                        method,
                    };
                    method.name == *name
                        && method.descriptor == *descriptor
                        && method.flags & access == 0
                        && overrides(self.types, member, &other) != Some(true)
                })
        });
        if is_replaced {
            return Err(self.unsupported(format!(
                "a bridge for the inherited method `{name}` that overrides one with package access is unsupported"
            )));
        }
        let classes = self.classes;
        let method = invocation(classes, ClassType::Source(self.id), other.method)?;
        let target = invocation(classes, classes.superclass(self.id), member.method)?;
        let (result, target_result) = (method.return_type(), target.return_type());
        let casts_result = !result.is_void()
            && result != target_result
            && !is_reference_subtype(classes, target_result, result)?;
        let parameters = method
            .parameter_types()
            .iter()
            .zip(target.parameter_types());
        let mut casts: Vec<Type> = parameters
            .filter(|(a, b)| a != b)
            .map(|(_, &b)| b)
            .collect();
        casts.extend(casts_result.then_some(result));
        for ty in casts {
            if !self.is_accessible(ty)? {
                return Err(self.unsupported(format!(
                    "a bridge for the inherited method `{name}` that needs an inaccessible class is unsupported"
                )));
            }
        }
        bridges.push(Bridge {
            access: ACC_PUBLIC,
            method,
            target,
            casts_result,
            receiver: CallReceiver::Super,
        });
        Ok(())
    }

    /// Whether the class that declares `member`, or a class between it and this one, has a
    /// bridge with `descriptor`.
    fn has_bridge(&self, member: &Member<'_>, descriptor: &str) -> bool {
        let name = &member.method.name;
        // The bridges of a source class follow from the methods of its supertypes.
        let needs_bridge = |class: usize| {
            let mut supertypes = self.types.iter().enumerate().skip(class + 1);
            supertypes.any(|(owner, ty)| {
                let mut methods = ty.record.methods.iter().enumerate();
                is_supertype(self.types, owner, class)
                    && (ty.record.is_interface() || class == member.owner)
                    && methods.any(|(position, method)| {
                        let other = Member {
                            owner,
                            position,
                            method,
                        };
                        method.name == *name
                            && method.descriptor == descriptor
                            && !method.is_static()
                            && is_overridable(self.types, owner, method.flags, member.owner)
                            && has_signature_of(self.types, member, &other) == Some(true)
                    })
            })
        };
        let classes = self.types[..=member.owner].iter().enumerate().skip(1);
        let mut classes = classes.filter(|(_, ty)| !ty.record.is_interface());
        classes.any(|(position, ty)| {
            if ty.record.origin == Origin::Source {
                return needs_bridge(position);
            }
            // One with package access calls another method.
            let mut bridges = ty.record.bridges.iter();
            bridges.any(|it| {
                it.name == *name && it.descriptor == descriptor && it.flags & ACC_PUBLIC != 0
            })
        })
    }

    /// Whether code of the class can name the element type of `ty`.
    fn is_accessible(&self, ty: Type) -> Result<bool, LibraryError> {
        let class = match ty {
            Type::Class(class) => class,
            Type::Array(array) => match array.element() {
                ArrayElement::Class(class) => class,
                ArrayElement::Primitive(_) => return Ok(true),
            },
            _ => return Ok(true),
        };
        let own = &self.types[0].record;
        let access = Access {
            package: own.package(),
            class: Some(&own.name),
            supertypes: self.types,
            selection: Selection::Own,
        };
        match class {
            ClassType::Source(class) => {
                Ok(self.classes.is_public(class) || self.classes.package(class) == own.package())
            }
            ClassType::Library(_) => {
                let name = class.internal_name(self.classes);
                self.classes.library().library().is_accessible(name, access)
            }
            _ => Ok(true),
        }
    }
}
