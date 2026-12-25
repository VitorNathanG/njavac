//! The rules on the methods that a class or interface with superinterfaces or an abstract
//! superclass inherits (JLS 25 §8.4.8.3, §8.4.8.4, §9.4.1), its bridges for those of the
//! superclass, and the check that the JVM runs the methods that a class has.

use super::library_member::{thrown_exceptions, to_type, unpermitted_exception};
use super::member::undecided_methods;
use super::overriding::{
    Bridge, erased_exceptions, invocation, overridden_result, parameters_of, used_exceptions,
};
use super::subtyping::is_erased_subtype;
use super::{CONSTRUCTOR_NAME, CallReceiver};
use crate::ast::{ArrayElement, Class, ClassId, ClassKind, ClassTable, ClassType, Type};
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::library::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, Access, ErasedType, JvmMethod,
    LibraryError, Member, NamedMethods, Selection, Supertype, any_holds, conflicting_supertype,
    is_overridable, is_supertype, types_above_parents,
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

/// The names of the instance methods of the interfaces in `types`.
pub(super) fn names_of_interfaces(types: &[Supertype]) -> Vec<&str> {
    let mut known: FxHashSet<&str> = FxHashSet::default();
    let interfaces = types.iter().filter(|it| it.record.is_interface());
    interfaces
        .flat_map(|it| &it.record.methods)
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

/// Whether `member` overrides `other` of a supertype of its class, directly or through the
/// methods of classes between them (JLS 25 §8.4.8.1).
pub(super) fn overrides(
    types: &[Supertype],
    named: &NamedMethods<'_>,
    member: &Member<'_>,
    other: &Member<'_>,
) -> Certain {
    if !is_supertype(types, other.owner, member.owner) || other.method.flags & ACC_PRIVATE != 0 {
        return Some(false);
    }
    let has_signature = named.is_subsignature(member.owner, member, other);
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
            if !is_supertype(types, other.owner, owner) {
                continue;
            }
            let is_certain = match named.is_subsignature(owner, &between, other) {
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

/// Whether the erased parameters of two methods are equal.
fn has_equal_erasure(a: &Member<'_>, b: &Member<'_>) -> bool {
    parameters_of(&a.method.descriptor) == parameters_of(&b.method.descriptor)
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

impl<'a> Inheritance<'a> {
    fn new(
        class: &'a Class,
        id: ClassId,
        classes: &'a ClassTable<'a>,
        types: &'a [Supertype],
    ) -> Self {
        let has_superclass = classes.superclass(id) != ClassType::Object;
        Self {
            class,
            id,
            classes,
            types,
            above_parents: types_above_parents(types),
            superclass: has_superclass.then_some(0),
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

    /// Whether one direct supertype has both types.
    fn is_checked_before(&self, a: usize, b: usize) -> bool {
        self.above_parents.iter().any(|above| above[a] && above[b])
    }

    fn is_new(&self, owner: usize) -> bool {
        self.superclass
            .is_none_or(|entry| !self.above_parents[entry][owner])
    }

    fn check(
        &self,
        name: &str,
        named: &NamedMethods<'_>,
        bridges: &mut Vec<Bridge>,
    ) -> SemaResult<()> {
        let Some(members) = named.members() else {
            return Err(undecided_methods(name, self.class.name_span));
        };
        let declared = self.declared_methods(name);
        let of_interfaces = declared.iter().copied();
        let of_interfaces: Vec<Member<'_>> = of_interfaces
            .filter(|it| self.is_interface(it.owner) && !it.method.is_static())
            .collect();
        self.check_erasures(named, &members, &of_interfaces, &declared)?;
        if !self.class.is_interface() {
            self.check_object_method(name, &members, &of_interfaces)?;
        }
        for member in &members {
            let is_implementation = member.owner != 0
                && !self.is_interface(member.owner)
                && !member.method.is_abstract();
            for other in of_interfaces.iter().filter(|_| is_implementation) {
                if !self.is_checked_before(member.owner, other.owner)
                    && named.is_subsignature(0, member, other) == Some(true)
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
            let methods = ty.record.methods.iter().enumerate();
            let methods = methods.filter(|(_, it)| it.name == name && it.flags & ACC_PRIVATE == 0);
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
            let is_replaced = any_holds(replacing.map(|it| {
                let is_overridden = overrides(self.types, named, it, other);
                is_overridden.or_else(|| has_equal_erasure(it, other).then_some(true))
            }))?;
            if !is_replaced && self.takes_place(named, other, method)? {
                return Some(*other);
            }
        }
        Some(*method)
    }

    /// Whether `member` overrides or implements `other` in one of the types that have both.
    /// A raw type can hide this from its subclasses. Without an answer, methods with one
    /// erasure do, because a class cannot have both otherwise (JLS 25 §8.4.8.3).
    fn takes_place(
        &self,
        named: &NamedMethods<'_>,
        member: &Member<'_>,
        other: &Member<'_>,
    ) -> Certain {
        let types = self.types;
        let is_between_classes = !self.is_interface(other.owner);
        let by_class = is_between_classes.then(|| overrides(types, named, member, other));
        let is_possible = !is_between_classes
            || is_overridable(types, other.owner, other.method.flags, member.owner);
        let has_both = |&it: &usize| {
            let has = |owner| owner == it || is_supertype(types, owner, it);
            let is_member = |method| named.can_have(it, method);
            has(other.owner) && has(member.owner) && is_member(member) && is_member(other)
        };
        // Types without type parameters are the same in each class.
        let is_erased = |it: &Member<'_>| it.method.signature.is_erased();
        let is_uniform = is_erased(member) && is_erased(other);
        let positions = (0..types.len()).filter(|_| is_possible).filter(has_both);
        let positions = positions.take(if is_uniform { 1 } else { types.len() });
        let in_types = positions.map(|it| named.is_subsignature(it, member, other));
        any_holds(by_class.into_iter().chain(in_types))
            .or_else(|| has_equal_erasure(member, other).then_some(true))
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

    /// The erased parameters of `member` and of the methods that it overrides.
    fn erasures(
        &self,
        named: &NamedMethods<'_>,
        member: &Member<'_>,
        declared: &[Member<'_>],
    ) -> Vec<Vec<ErasedType>> {
        // A class can override the methods of its interfaces with inherited ones (JLS 25
        // §8.4.8.1).
        let is_of_class = !self.is_interface(member.owner);
        let overridden = declared.iter().filter(|it| {
            overrides(self.types, named, member, it) != Some(false)
                || is_of_class
                    && self.is_interface(it.owner)
                    && named.is_subsignature(0, member, it) == Some(true)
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
        erasures: &impl Deref<Target = Vec<Vec<ErasedType>>>,
        other: &Member<'_>,
        others: &impl Deref<Target = Vec<Vec<ErasedType>>>,
    ) -> SemaResult<()> {
        if self.is_checked_before(member.owner, other.owner) {
            return Ok(());
        }
        // An implementation must have a subsignature. For other methods, one of the two must
        // have one (JLS 25 §8.4.8.3, §8.4.8.4).
        let is_implementation = !self.is_interface(member.owner) && !member.method.is_abstract();
        let has_signature = if is_implementation {
            named.is_subsignature(0, member, other)
        } else {
            named.is_equivalent(member, other)
        };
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
        match self.has_result_for(named, member, other)? {
            Some(true) => {}
            Some(false) => return refuse("has another result than the method"),
            None => {
                return Err(self.unsupported(format!(
                    "implementing `{name}` of `{other_owner}` with another generic result is unsupported"
                )));
            }
        }
        let thrown = thrown_exceptions(self.classes, self.types, member.owner, member.method)?;
        if unpermitted_exception(self.classes, &thrown, &erased_exceptions(other.method))?.is_some()
        {
            return refuse("throws a checked exception that is not permitted by the method");
        }
        Ok(())
    }

    /// Whether the result of `member` can take the place of that of `other` (JLS 25
    /// §8.4.5).
    fn has_result_for(
        &self,
        named: &NamedMethods<'_>,
        member: &Member<'_>,
        other: &Member<'_>,
    ) -> SemaResult<Certain> {
        let is_void = |it: &Member<'_>| it.method.signature.result.is_none();
        if is_void(member) || is_void(other) {
            return Ok(Some(is_void(member) && is_void(other)));
        }
        let (Some(own), Some(other)) = (named.result(member), named.result(other)) else {
            return Ok(None);
        };
        // Only the erasure can take the place of a type parameter of the method itself.
        if other.ty.is_of_method()
            && (own.erased != other.erased
                || own.is_of_generic && own.ty.equals(&other.ty) != Some(true))
        {
            return Ok(None);
        }
        if own.erased == other.erased {
            let is_certain = own.ty.equals(&other.ty) == Some(true)
                || !own.ty.has_arguments()
                || !other.ty.has_arguments();
            return Ok(is_certain.then_some(true));
        }
        Ok(overridden_result(
            self.classes,
            to_type(self.classes, &own.erased)?,
            &other,
        )?)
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
        for (position, &first) in members.iter().enumerate() {
            let is_equal = |it: &&&Member<'_>| named.is_equivalent(first, it) == Some(true);
            if members[..position].iter().any(|it| is_equal(&it)) {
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
                    let replaces = self.has_result_for(named, a, b)?;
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
                        && overrides(self.types, named, member, &other) != Some(true)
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
