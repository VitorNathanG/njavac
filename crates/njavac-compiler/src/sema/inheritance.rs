//! The rules on the methods that a class or interface inherits (JLS 25 §8.4.8.3, §8.4.8.4,
//! §9.4.1), its bridges for those of the superclass, and the check that the JVM runs the
//! methods that a class has.

use super::library_member::{has_unpermitted_exception, thrown_exceptions};
use super::member::undecided_methods;
use super::overriding::{
    Bridge, erased_exceptions, has_result_for, invocation, parameters_of, used_exceptions,
};
use super::subtyping::is_erased_subtype;
use super::{CONSTRUCTOR_NAME, CallReceiver};
use crate::ast::{ArrayElement, Class, ClassId, ClassKind, ClassTable, ClassType, Type};
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::library::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, Access, ErasedType, JAVA_LANG_OBJECT,
    JvmMethod, LibraryError, Member, NamedMethods, Selection, Supertype, any_holds,
    conflicting_supertype, is_supertype,
};
use std::cell::LazyCell;
use std::ops::Deref;

/// Whether something holds, if that is certain.
pub(super) type Certain = Option<bool>;

struct Inheritance<'a> {
    class: &'a Class,
    id: ClassId,
    classes: &'a ClassTable<'a>,
    /// The class and its supertypes.
    types: &'a [Supertype],
}

/// Check the methods that `class` inherits. Add the bridges for those of the superclass that
/// override a method of a superinterface with another descriptor.
pub(super) fn check_inherited_methods<'t>(
    class: &Class,
    id: ClassId,
    classes: &ClassTable<'_>,
    types: &'t [Supertype],
    names: &mut FxHashMap<&'t str, NamedMethods<'t>>,
    bridges: &mut Vec<Bridge>,
) -> SemaResult<()> {
    let inheritance = Inheritance::new(class, id, classes, types);
    check_type_arguments(class, id, classes, types)?;
    for name in names_of_interfaces(types) {
        let named = names
            .entry(name)
            .or_insert_with(|| NamedMethods::new(types, name));
        inheritance.check(name, named, bridges)?;
    }
    Ok(())
}

/// Check that an object of `class` runs the same methods in the JVM as in the language, for
/// calls of all methods with one of `checked`. A superclass can be a class file that is older
/// than those of its own supertypes, and a bridge can replace an unrelated method.
pub(super) fn check_run_methods<'t>(
    class: &Class,
    id: ClassId,
    classes: &ClassTable<'_>,
    types: &'t [Supertype],
    checked: &[&'t str],
    names: &mut FxHashMap<&'t str, NamedMethods<'t>>,
) -> SemaResult<()> {
    if checked.is_empty() {
        return Ok(());
    }
    let inheritance = Inheritance::new(class, id, classes, types);
    for &name in checked {
        let named = names
            .entry(name)
            .or_insert_with(|| NamedMethods::new(types, name));
        inheritance.check_run(name, named)?;
    }
    Ok(())
}

/// The names of more than one method in `types`. Nothing can take the place of the only one.
pub(super) fn repeated_names(types: &[Supertype]) -> Vec<&str> {
    let mut counts: FxHashMap<&str, usize> = FxHashMap::default();
    let mut names = Vec::new();
    for method in types.iter().flat_map(|ty| ty.record.jvm_methods()) {
        let count = counts.entry(&method.name).or_default();
        *count += 1;
        if *count == 2 && method.name != CONSTRUCTOR_NAME {
            names.push(method.name.as_str());
        }
    }
    names
}

/// The names of the instance methods that the interfaces in `types` declare. The implicit ones
/// conflict with no others.
pub(super) fn names_of_interfaces(types: &[Supertype]) -> Vec<&str> {
    let mut known: FxHashSet<&str> = FxHashSet::default();
    let interfaces = types.iter().map(|it| &it.record);
    let interfaces = interfaces.filter(|it| it.is_interface() && it.name != JAVA_LANG_OBJECT);
    interfaces
        .flat_map(|it| &it.methods)
        .filter(|it| it.flags & (ACC_STATIC | ACC_PRIVATE) == 0)
        .map(|it| it.name.as_str())
        .filter(|it| known.insert(it))
        .collect()
}

/// Check that no supertype has different type arguments on several ways (JLS 25 §8.1.5).
pub(super) fn check_type_arguments(
    class: &Class,
    id: ClassId,
    classes: &ClassTable<'_>,
    types: &[Supertype],
) -> SemaResult<()> {
    let has_interfaces = !classes.parents(id).interfaces.is_empty();
    if has_interfaces && let Some(ty) = conflicting_supertype(types) {
        let message = format!(
            "{} `{}` inherits `{}` with different type arguments",
            class.noun(),
            class.name,
            ty.record.source_name()
        );
        return Err(Diagnostic::semantic(class.name_span, message).into());
    }
    Ok(())
}

/// Whether the erased parameters of two methods are equal.
fn has_equal_erasure(a: &Member<'_>, b: &Member<'_>) -> bool {
    parameters_of(&a.method.descriptor) == parameters_of(&b.method.descriptor)
}

impl<'a> Inheritance<'a> {
    fn new(
        class: &'a Class,
        id: ClassId,
        classes: &'a ClassTable<'a>,
        types: &'a [Supertype],
    ) -> Self {
        Self {
            class,
            id,
            classes,
            types,
        }
    }

    fn refuse(&self, message: String) -> SemaError {
        Diagnostic::semantic(self.class.name_span, message).into()
    }

    fn unsupported(&self, message: String) -> SemaError {
        Diagnostic::unsupported_semantic(self.class.name_span, message).into()
    }

    fn name_of(&self, owner: usize) -> String {
        self.types[owner].record.source_name()
    }

    fn is_interface(&self, owner: usize) -> bool {
        self.types[owner].record.is_interface()
    }

    /// Whether `member` overrides `other` already from a direct supertype.
    fn overrides_above(
        &self,
        named: &NamedMethods<'_>,
        member: &Member<'_>,
        other: &Member<'_>,
    ) -> bool {
        let mut parents = self.types[0].parents.iter();
        parents.any(|&it| named.overrides(it, member, other) == Some(true))
    }

    fn check(
        &self,
        name: &str,
        named: &NamedMethods<'_>,
        bridges: &mut Vec<Bridge>,
    ) -> SemaResult<()> {
        let Some(members) = named.members() else {
            // A class that names no interface has the methods of its superclass. Whether it
            // lacks an implementation, or the JVM runs another method, is checked separately.
            return if self.types[0].record.interfaces.is_empty() {
                Ok(())
            } else {
                Err(undecided_methods(name, self.class.name_span))
            };
        };
        let declared = self.declared_methods(name);
        let of_interfaces = declared.iter().copied();
        let of_interfaces: Vec<Member<'_>> = of_interfaces
            .filter(|it| self.is_interface(it.owner) && !it.method.is_static())
            .collect();
        // Without generic signatures, methods with one erasure have one signature.
        if declared.iter().any(|it| !it.method.signature.is_erased()) {
            self.check_erasures(named, &members, &of_interfaces, &declared)?;
        }
        for member in &members {
            let is_implementation = member.owner != 0
                && !self.is_interface(member.owner)
                && !member.method.is_abstract();
            for other in of_interfaces.iter().filter(|_| is_implementation) {
                if named.is_subsignature(member, other) == Some(true)
                    && !self.overrides_above(named, member, other)
                {
                    self.check_implementation(named, member, other)?;
                    self.add_bridge(named, member, other, bridges)?;
                }
            }
        }
        self.check_equal_signatures(named, &members)
    }

    /// The methods of all types with the name, also those that are overridden.
    fn declared_methods(&self, name: &str) -> Vec<Member<'_>> {
        let mut declared = Vec::new();
        for (owner, ty) in self.types.iter().enumerate() {
            let methods = ty.record.methods_named(name);
            let methods = methods.filter(|(_, it)| it.flags & ACC_PRIVATE == 0);
            declared.extend(methods.map(|(position, method)| Member {
                owner,
                position,
                method,
            }));
        }
        declared
    }

    /// Check for each method with the name that the JVM runs the one that the language selects.
    fn check_run(&self, name: &str, named: &NamedMethods<'_>) -> SemaResult<()> {
        let declared = self.declared_methods(name);
        for method in declared.iter().filter(|it| !it.method.is_static()) {
            let Some(run) = self.dynamic_method(named, method, &declared) else {
                return Err(undecided_methods(name, self.class.name_span));
            };
            // An abstract method is implemented in a subclass, which is checked itself.
            if !run.method.is_abstract() && !self.runs(&run, method) {
                self.check_other_run(&run, method)?;
            }
        }
        Ok(())
    }

    /// The method that an object of the class runs for a call of `method` (JLS 25 §15.12.4.4),
    /// one of `declared`, or nothing if this cannot be decided.
    fn dynamic_method<'m>(
        &self,
        named: &NamedMethods<'_>,
        method: &Member<'m>,
        declared: &[Member<'m>],
    ) -> Option<Member<'m>> {
        let is_of_interface = self.is_interface(method.owner);
        let others = || {
            let others = declared.iter();
            others.filter(|it| !it.method.is_static() && !it.is_same(method))
        };
        // The superclasses are in order.
        let of_classes = others().filter(|it| {
            !self.is_interface(it.owner) && (is_of_interface || it.owner < method.owner)
        });
        for other in of_classes {
            if self.takes_place(named, other, method)? {
                // A class below can override this method and not see that it takes that place.
                return self.dynamic_method(named, other, declared);
            }
        }
        if !is_of_interface {
            return self.implementation(named, method, declared);
        }
        let mut specific = *method;
        for other in others().filter(|it| self.is_interface(it.owner)) {
            if is_supertype(self.types, specific.owner, other.owner)
                && self.takes_place(named, other, method)?
            {
                specific = *other;
            }
        }
        if specific.is_same(method) {
            return Some(specific);
        }
        self.dynamic_method(named, &specific, declared)
    }

    /// `method` of a class, or if it is abstract, the method that implements it. One of the same
    /// class or above can have its signature only in a subclass.
    fn implementation<'m>(
        &self,
        named: &NamedMethods<'_>,
        method: &Member<'m>,
        declared: &[Member<'m>],
    ) -> Option<Member<'m>> {
        if !method.method.is_abstract() {
            return Some(*method);
        }
        let of_classes = || {
            let declared = declared.iter();
            declared.filter(|it| !self.is_interface(it.owner) && !it.method.is_static())
        };
        let concrete =
            of_classes().filter(|it| it.owner >= method.owner && !it.method.is_abstract());
        for other in concrete {
            let replacing = of_classes().filter(|it| it.owner < other.owner);
            let is_replaced = any_holds(replacing.map(|it| self.takes_place(named, it, other)))?;
            if !is_replaced && self.takes_place(named, other, method)? {
                return Some(*other);
            }
        }
        Some(*method)
    }

    /// Whether an object of the class runs `member` or a method that overrides it for a call of
    /// `other`. A class that does not inherit `member`, or a raw type, can hide this from its
    /// subclasses. Without an answer, methods with one erasure do, because a class cannot have
    /// both otherwise (JLS 25 §8.4.8.3).
    fn takes_place(
        &self,
        named: &NamedMethods<'_>,
        member: &Member<'_>,
        other: &Member<'_>,
    ) -> Certain {
        // A `default` method beside an abstract one of a superclass acts as if it were abstract
        // (JLS 25 §8.4.8.4).
        let is_beside = !self.is_interface(member.owner)
            && member.method.is_abstract()
            && self.is_interface(other.owner);
        let is_equivalent = is_beside.then(|| named.are_equivalent_members(member, other));
        let overrides = std::iter::once_with(|| named.overrides_in_any(member, other));
        let answer = any_holds(overrides.chain(is_equivalent));
        answer.or_else(|| has_equal_erasure(member, other).then_some(true))
    }

    /// Refuse the class because its objects run another method than `member` for a call of
    /// `other`, unless this is no problem of the class or another error.
    fn check_other_run(&self, member: &Member<'_>, other: &Member<'_>) -> SemaResult<()> {
        let name = &other.method.name;
        if self.is_interface(member.owner) {
            let found = self.selected(other);
            if let Some(found) = found.filter(|it| !self.is_interface(it.owner)) {
                // An object has another class than an abstract one, and a class that does not
                // implement an `abstract` method is another error.
                let flags = found.method.flags;
                let has_package_access = flags & (ACC_PUBLIC | ACC_PROTECTED) == 0;
                if self.class.kind == ClassKind::Abstract
                    || found.method.is_abstract() && !has_package_access
                {
                    return Ok(());
                }
                let problem = if has_package_access {
                    "beside one with package access of a superclass"
                } else {
                    "for which the JVM finds a method of a superclass"
                };
                return Err(self.unsupported(format!(
                    "inheriting the default method `{name}` of `{}` {problem} is unsupported",
                    self.name_of(member.owner)
                )));
            }
        }
        Err(self.unsupported(if member.owner == 0 {
            format!(
                "overriding the method `{name}` of `{}` for which the JVM finds another method with its descriptor is unsupported",
                self.name_of(other.owner)
            )
        } else if other.method.descriptor == member.method.descriptor {
            format!(
                "inheriting the method `{name}` of `{}` for which the JVM finds another method with its descriptor is unsupported",
                self.name_of(member.owner)
            )
        } else {
            format!(
                "inheriting the method `{name}` that overrides that of `{}` without a bridge is unsupported",
                self.name_of(other.owner)
            )
        }))
    }

    /// Whether `runs` holds because of a method or bridge of a superclass, which a method of an
    /// interface below it cannot replace.
    fn is_run_by_superclass(&self, member: &Member<'_>, other: &Member<'_>) -> bool {
        let found = self.selected(other);
        found.is_some_and(|it| !self.is_interface(it.owner)) && self.runs(member, other)
    }

    /// The method that an object of the class runs for a call of `method`.
    fn selected(&self, method: &Member<'_>) -> Option<JvmMethod<'_>> {
        let owner = method.owner;
        let method = &self.types[owner].record.methods[method.position];
        JvmMethod { owner, method }.selected(self.types)
    }

    /// Whether an object of the class runs `member` for a call of `other`.
    fn runs(&self, member: &Member<'_>, other: &Member<'_>) -> bool {
        let Some(found) = self.selected(other) else {
            return false;
        };
        // An interface reaches no other method.
        if self.is_interface(other.owner) && found.method.flags & ACC_PUBLIC == 0 {
            return false;
        }
        let mut path = found.path(self.types);
        path.any(|it| std::ptr::eq(it.method, member.method))
    }

    /// The erased parameters of `member` and of the methods that it overrides, and whether it is
    /// certain that it does.
    fn erasures(
        &self,
        named: &NamedMethods<'_>,
        member: &Member<'_>,
        declared: &[Member<'_>],
    ) -> Vec<(Vec<ErasedType>, bool)> {
        let overridden = declared.iter().filter_map(|it| {
            let is_overridden = named.overrides_in_any(member, it);
            (is_overridden != Some(false)).then_some((it, is_overridden == Some(true)))
        });
        std::iter::once((member, true))
            .chain(overridden)
            .map(|(it, is_certain)| {
                let parameters = it.method.signature.parameters.iter();
                (parameters.map(|it| it.erased.clone()).collect(), is_certain)
            })
            .collect()
    }

    /// Check that none of `members` takes the place of an interface method in the class file
    /// without having its signature (JLS 25 §8.4.8.3).
    fn check_erasures(
        &self,
        named: &NamedMethods<'_>,
        members: &[Member<'_>],
        of_interfaces: &[Member<'_>],
        declared: &[Member<'_>],
    ) -> SemaResult<()> {
        // Each list is needed for many pairs, or for none.
        let erasures = |it| LazyCell::new(move || self.erasures(named, it, declared));
        let others: Vec<_> = of_interfaces.iter().map(|it| (it, erasures(it))).collect();
        for member in members {
            let own = erasures(member);
            for (other, others) in &others {
                self.check_erasure(named, member, &own, other, others)?;
            }
        }
        Ok(())
    }

    fn check_erasure(
        &self,
        named: &NamedMethods<'_>,
        member: &Member<'_>,
        erasures: &impl Deref<Target = Vec<(Vec<ErasedType>, bool)>>,
        other: &Member<'_>,
        others: &impl Deref<Target = Vec<(Vec<ErasedType>, bool)>>,
    ) -> SemaResult<()> {
        if member.is_same(other) {
            return Ok(());
        }
        // An implementation must have a subsignature. For other methods, one of the two must
        // have one (JLS 25 §8.4.8.3, §8.4.8.4).
        let is_implementation = !self.is_interface(member.owner) && !member.method.is_abstract();
        let has_signature = if is_implementation {
            named.is_subsignature(member, other)
        } else {
            named.is_equivalent(member, other)
        };
        if has_signature == Some(true) {
            return Ok(());
        }
        let pairs = erasures
            .iter()
            .flat_map(|a| others.iter().map(move |b| (a, b)));
        let equal = pairs.filter(|((a, _), (b, _))| a == b);
        let is_replaced = any_holds(
            equal.map(|((_, is_first), (_, is_second))| (*is_first && *is_second).then_some(true)),
        );
        if is_replaced == Some(false) && has_signature.is_some() {
            return Ok(());
        }
        // Below a raw type, the signatures can differ although one method overrides the other.
        let is_pair = [(member, other), (other, member)]
            .iter()
            .any(|(a, b)| named.overrides_in_any(a, b) == Some(true));
        if is_pair {
            return Ok(());
        }
        let (name, owner) = (&member.method.name, self.name_of(member.owner));
        let other_owner = self.name_of(other.owner);
        Err(match has_signature.and(is_replaced) {
            None => self.unsupported(format!(
                "inheriting the generic method `{name}` from `{owner}` and `{other_owner}` is unsupported"
            )),
            Some(_) => self.refuse(format!(
                "`{name}` of `{owner}` has the erased parameters of a method of `{other_owner}` that it does not override"
            )),
        })
    }

    /// Check that the inherited `member` of a superclass can override `other`.
    fn check_implementation(
        &self,
        named: &NamedMethods<'_>,
        member: &Member<'_>,
        other: &Member<'_>,
    ) -> SemaResult<()> {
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
        match has_result_for(self.classes, named, member, other)? {
            Some(true) => {}
            Some(false) => return refuse("has another result than the method"),
            None => {
                return Err(self.unsupported(format!(
                    "implementing `{name}` of `{other_owner}` with another generic result is unsupported"
                )));
            }
        }
        let thrown = thrown_exceptions(self.classes, self.types, member.owner, member.method)?;
        if has_unpermitted_exception(self.classes, &thrown, &erased_exceptions(other.method))? {
            return refuse("throws a checked exception that is not permitted by the method");
        }
        Ok(())
    }

    /// Check the inherited methods with one signature of which none overrides the others
    /// (JLS 25 §8.4.8.4, §9.4.1.3).
    fn check_equal_signatures(
        &self,
        named: &NamedMethods<'_>,
        members: &[Member<'_>],
    ) -> SemaResult<()> {
        let is_interface = |it: &Member<'_>| self.is_interface(it.owner);
        let is_candidate = |it: &&Member<'_>| {
            it.owner != 0 && !it.method.is_static() && (is_interface(it) || it.method.is_abstract())
        };
        let members: Vec<&Member<'_>> = members.iter().filter(is_candidate).collect();
        // Two methods can both be equivalent to a third one and not to each other, so each method
        // has a group of its own.
        for &first in &members {
            let is_equal = |it: &&&Member<'_>| named.is_equivalent(first, it) == Some(true);
            let equal: Vec<_> = members.iter().filter(is_equal).copied().collect();
            let are_equal_above = |a: &Member<'_>, b: &Member<'_>| {
                let mut parents = self.types[0].parents.iter();
                parents.any(|&it| named.are_equivalent_members_in(it, a, b) == Some(true))
            };
            let is_new = |a: &Member<'_>| {
                let mut equal = equal.iter();
                equal.any(|b| !a.is_same(b) && !are_equal_above(a, b))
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
                    let replaces = has_result_for(self.classes, named, a, b)?;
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

    /// Add the bridge with the descriptor of `other` to the inherited `member`, unless a
    /// superclass has it.
    fn add_bridge(
        &self,
        named: &NamedMethods<'_>,
        member: &Member<'_>,
        other: &Member<'_>,
        bridges: &mut Vec<Bridge>,
    ) -> SemaResult<()> {
        let (name, descriptor) = (&member.method.name, &other.method.descriptor);
        let is_known =
            |it: &Bridge| it.method.member() == name && it.method.descriptor() == descriptor;
        if *descriptor == member.method.descriptor
            || bridges.iter().any(is_known)
            || self.is_run_by_superclass(member, other)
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
                        && named.overrides(0, member, &other) != Some(true)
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
            && !is_erased_subtype(classes, target_result, result)?;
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
            exceptions: used_exceptions(self.classes, other.method)?,
        });
        Ok(())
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
        let own_class = self.classes.find(&own.name);
        let own_class = own_class.expect("the class is of the source");
        let access = Access {
            package: own.package(),
            bodies: &self.classes.bodies(own_class)?,
            selection: Selection::Own,
        };
        match class {
            ClassType::Source(class) => Ok(self.classes.is_accessible(class, access)),
            ClassType::Library(_) => {
                let name = class.internal_name(self.classes);
                self.classes.library().library().is_accessible(name, access)
            }
            _ => Ok(true),
        }
    }
}
