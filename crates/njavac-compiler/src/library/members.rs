//! The methods that a class has from its supertypes (JLS 25 §8.4.8, §9.4.1), and the identity of
//! the members that a search finds.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use super::generic::{GenericSignature, GenericType, MemberTypes};
use super::hierarchy::{Link, MAX_WAYS, Scope, SeenSupertype, Supertype, is_inherited, views_of};
use super::signature::MethodSignature;
use super::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, ClassFileRecord, FieldRecord, MethodRecord,
};
use crate::fxhash::FxHashMap;
use crate::source_type::{
    Certain, SourceType, Substitution, TypeTable, Unknown, all_hold, any_holds, both,
};

/// A method and the position of the type that declares it.
#[derive(Clone, Copy)]
pub(crate) struct Member<'t> {
    pub(crate) owner: usize,
    /// The position among the methods of that type.
    pub(crate) position: usize,
    pub(crate) method: &'t MethodRecord,
}

/// The place of a method or constructor that a search has found: its identity in all hierarchies.
#[derive(Clone, Copy)]
pub(crate) struct MethodPlace<'c> {
    declaring: &'c ClassFileRecord,
    /// The position among the methods and constructors of the record.
    position: usize,
}

impl<'c> MethodPlace<'c> {
    pub(crate) fn new(declaring: &'c ClassFileRecord, position: usize) -> Self {
        Self {
            declaring,
            position,
        }
    }

    /// The class that declares the method.
    pub(crate) fn declaring(self) -> &'c ClassFileRecord {
        self.declaring
    }

    pub(crate) fn position(self) -> usize {
        self.position
    }

    /// The record of the method.
    pub(crate) fn method(self) -> &'c MethodRecord {
        &self.declaring.methods()[self.position]
    }

    /// The method in a hierarchy that has its class.
    pub(crate) fn member_of(self, types: &[Supertype]) -> Member<'_> {
        let owner = Supertype::position_of(types, self.declaring);
        Member {
            owner,
            position: self.position,
            method: &types[owner].record.methods()[self.position],
        }
    }
}

impl PartialEq for MethodPlace<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.declaring.is_same(other.declaring) && self.position == other.position
    }
}

/// The place of a field that a search has found: its identity in all hierarchies.
#[derive(Clone, Copy)]
pub(crate) struct FieldPlace<'c> {
    declaring: &'c ClassFileRecord,
    /// The position among the fields of the record.
    position: usize,
}

impl<'c> FieldPlace<'c> {
    pub(crate) fn new(declaring: &'c ClassFileRecord, position: usize) -> Self {
        Self {
            declaring,
            position,
        }
    }

    /// The class that declares the field.
    pub(crate) fn declaring(self) -> &'c ClassFileRecord {
        self.declaring
    }

    pub(crate) fn position(self) -> usize {
        self.position
    }

    /// The record of the field.
    pub(crate) fn field(self) -> &'c FieldRecord {
        &self.declaring.fields()[self.position]
    }
}

impl PartialEq for FieldPlace<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.declaring.is_same(other.declaring) && self.position == other.position
    }
}

/// The position in one hierarchy of a method that a class has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct MemberPosition {
    /// The position of the declaring type among the types of the hierarchy.
    pub(crate) owner: usize,
    /// The position among the methods of that type.
    pub(crate) position: usize,
}

/// The methods with one name that a class has, or why this cannot be decided.
type KnownMethods = Result<Rc<[MemberPosition]>, Unknown>;

/// A class with its supertypes, and its methods with the names that were looked up.
#[derive(Debug)]
pub(crate) struct Hierarchy {
    pub(crate) types: Vec<Supertype>,
    /// How the raw type of the class sees each of them, and how one with type arguments does.
    views: [OnceCell<Vec<SeenSupertype>>; 2],
    methods: RefCell<FxHashMap<String, KnownMethods>>,
}

impl Hierarchy {
    pub(crate) fn new(types: Vec<Supertype>) -> Self {
        Self {
            types,
            views: Default::default(),
            methods: RefCell::default(),
        }
    }

    /// How a type of the class sees the one at `position`. It is raw if the class or one of its
    /// enclosing instances has type parameters and `has_arguments` does not hold.
    pub(crate) fn seen(
        &self,
        table: &TypeTable,
        has_arguments: bool,
        position: usize,
    ) -> &SeenSupertype {
        let views = &self.views[usize::from(has_arguments)];
        &views.get_or_init(|| views_of(table, &self.types, has_arguments))[position]
    }

    /// The methods named `name` that the class has, in the order of the types and then of the
    /// declarations, or why this cannot be decided.
    pub(crate) fn methods(&self, table: &TypeTable, name: &str) -> KnownMethods {
        if let Some(known) = self.methods.borrow().get(name) {
            return known.clone();
        }
        let found: KnownMethods = methods(table, &self.types, name)
            .map(|members| members.iter().map(Member::member_position).collect());
        // The search in a class and `Object` is short, unless both declare the name.
        if self.types.len() > 2 {
            let mut methods = self.methods.borrow_mut();
            methods.insert(name.to_owned(), found.clone());
        }
        found
    }
}

impl Member<'_> {
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        self.member_position() == other.member_position()
    }

    /// The place of this method, which is that of a hierarchy with `types`.
    pub(crate) fn place<'t>(&self, types: &'t [Supertype]) -> MethodPlace<'t> {
        MethodPlace::new(&types[self.owner].record, self.position)
    }

    fn member_position(&self) -> MemberPosition {
        MemberPosition {
            owner: self.owner,
            position: self.position,
        }
    }

    /// Whether the method can override others or be overridden.
    fn can_override(&self) -> bool {
        self.method.flags & (ACC_STATIC | ACC_PRIVATE) == 0
    }

    pub(crate) fn has_package_access(&self) -> bool {
        self.method.flags & (ACC_PUBLIC | ACC_PROTECTED | ACC_PRIVATE) == 0
    }
}

/// A method that a class sees: its own, or one that a supertype sees.
#[derive(Clone)]
struct Seen<'t> {
    member: Member<'t>,
    /// Whether the class has the method, declared or inherited.
    is_member: Certain,
    /// Its types in the class, and in the raw type of the class.
    types: Ways,
    raw: Ways,
}

/// The different types that a method has on the ways to its class. There is more than one
/// only for class files that no source describes, below raw types, and in the class that an
/// intersection type induces.
#[derive(Clone, PartialEq, Eq)]
struct Ways {
    first: MemberTypes,
    others: Vec<MemberTypes>,
}

impl Ways {
    fn one(types: MemberTypes) -> Self {
        Self {
            first: types,
            others: Vec::new(),
        }
    }

    fn iter(&self) -> impl Iterator<Item = &MemberTypes> {
        std::iter::once(&self.first).chain(&self.others)
    }

    /// Too many different types count as not known. Types that are not known keep the first of
    /// their reasons.
    fn add(&mut self, others: Self) {
        let reasons = self.iter().chain(others.iter()).filter_map(|it| match it {
            MemberTypes::Unreadable(reason) => Some(*reason),
            _ => None,
        });
        let reason = reasons.min();
        for types in std::iter::once(others.first).chain(others.others) {
            if self.iter().any(|it| *it == types) {
                continue;
            }
            if self.iter().count() == MAX_WAYS {
                let reason = reason.map_or(Unknown::Limit, |it| it.min(Unknown::Limit));
                *self = Self::one(MemberTypes::Unreadable(reason));
                return;
            }
            self.others.push(types);
        }
        for types in std::iter::once(&mut self.first).chain(&mut self.others) {
            if let (MemberTypes::Unreadable(kept), Some(first)) = (types, reason) {
                *kept = first;
            }
        }
    }

    fn substitute(&self, table: &TypeTable, substitution: &Substitution) -> Self {
        if substitution.is_empty() {
            return self.clone();
        }
        let substitute = |types: &MemberTypes| match types {
            MemberTypes::Generic(signature) => {
                MemberTypes::Generic(Arc::new(signature.substitute(table, substitution)))
            }
            types => types.clone(),
        };
        let mut substituted = Self::one(substitute(&self.first));
        for types in &self.others {
            substituted.add(Self::one(substitute(types)));
        }
        substituted
    }
}

/// A type in a class, and its erasure.
pub(crate) struct SeenType {
    pub(crate) erased: SourceType,
    pub(crate) ty: SourceType,
    /// Whether the method of the type has type parameters in the class.
    pub(crate) is_of_generic: bool,
}

/// The methods with one name that a class and each of its supertypes have.
pub(crate) struct NamedMethods<'t> {
    table: &'t TypeTable,
    types: &'t [Supertype],
    /// The methods that the type at each position sees.
    seen: Vec<Vec<Seen<'t>>>,
    /// Whether it is known for the type at each position which of them it has, or why it is not.
    decided: Vec<Result<(), Unknown>>,
    /// For the class at each position, its methods that override one with package access.
    over_package_access: OnceCell<Vec<Vec<Overriding>>>,
}

/// A method that overrides another one from a class (JLS 25 §8.4.8.1).
struct Overriding {
    method: MemberPosition,
    other: MemberPosition,
    /// Whether this is certain, or why it is only possible.
    certain: Result<(), Unknown>,
}

/// Whether `method` overrides `other` according to the pairs of a class.
fn is_pair(pairs: &[Overriding], method: &Member<'_>, other: &Member<'_>) -> Certain {
    let mut pairs = pairs.iter();
    let pair = pairs
        .find(|it| (it.method, it.other) == (method.member_position(), other.member_position()));
    pair.map_or(Ok(false), |it| it.certain.map(|()| true))
}

/// The methods named `name` that the class at the start of `types` has, or why this
/// cannot be decided. They are in the order of the types and then of the declarations.
pub(crate) fn methods<'t>(
    table: &'t TypeTable,
    types: &'t [Supertype],
    name: &str,
) -> Result<Vec<Member<'t>>, Unknown> {
    let mut declaring = types.iter().enumerate().filter_map(|(owner, ty)| {
        let methods = declared(ty, owner, name);
        methods.clone().next()?;
        Some((owner, ty, methods))
    });
    let (first, second) = (declaring.next(), declaring.next());
    if second.is_some() {
        return NamedMethods::new(table, types, name).members();
    }
    // The methods of one class do not replace each other, unless its type arguments make
    // their signatures equal.
    let Some((owner, ty, methods)) = first else {
        return Ok(Vec::new());
    };
    if ty.scope.has_raw_type() && methods.clone().any(|it| !it.method.signature.is_erased()) {
        return NamedMethods::new(table, types, name).members();
    }
    let is_inherited = |it: &Member<'_>| {
        let is_of_interface = ty.record.is_interface() && it.method.is_static();
        owner == 0 || !is_of_interface && is_inherited(types, owner, it.method.flags)
    };
    Ok(methods.filter(is_inherited).collect())
}

fn declared<'t>(
    ty: &'t Supertype,
    owner: usize,
    name: &str,
) -> impl Iterator<Item = Member<'t>> + Clone + use<'t> {
    let methods = ty.record.methods_named(name);
    methods.map(move |(position, method)| Member {
        owner,
        position,
        method,
    })
}

/// Whether the access of a method of `owner` lets `subclass` inherit it from a direct supertype
/// that has it.
fn is_inheritable(
    owner: &ClassFileRecord,
    method: &MethodRecord,
    subclass: &ClassFileRecord,
) -> bool {
    let flags = method.flags;
    flags & ACC_PRIVATE == 0
        && !(owner.is_interface() && method.is_static())
        && (flags & (ACC_PUBLIC | ACC_PROTECTED) != 0 || subclass.package() == owner.package())
}

/// The types of a method in the class that declares it, where the type parameters in scope
/// are those of `scope`, or none if the method is `static` (JLS 25 §6.5.5.1).
fn declared_types(table: &TypeTable, method: &MethodRecord, scope: &Scope) -> MemberTypes {
    let signature = &method.signature;
    if signature.is_erased() {
        return MemberTypes::Erased;
    }
    if signature.unmatched.is_some() {
        return MemberTypes::Unreadable(Unknown::Mismatch);
    }
    let of_method = &*signature.type_parameters;
    let no_types = Substitution::new();
    let in_scope = if method.is_static() {
        &no_types
    } else {
        &scope.types
    };
    let all = |types: &[GenericType]| {
        let types = types.iter();
        types.map(|it| in_scope.resolve(table, it)).collect()
    };
    let parameters = of_method.iter();
    let bounds: Vec<Vec<SourceType>> = parameters.map(|it| all(&it.bounds)).collect();
    let mut unreadable: Option<Unknown> = None;
    let mut read = |it: &super::TypeUse| {
        let ty = in_scope.resolve(table, &it.to_generic());
        let erasure = table.erasure(ty, &bounds);
        if erasure != Some(it.erased.resolve(table)) {
            let reason = match erasure {
                // The missing class can declare the type parameter.
                None if scope.lacks_class() => Unknown::ClassFile,
                _ => Unknown::Mismatch,
            };
            unreadable = Some(unreadable.map_or(reason, |it| it.min(reason)));
        }
        ty
    };
    let parameters = signature.parameters.iter().map(&mut read).collect();
    let result = signature.result.as_ref().map(&mut read);
    if let Some(reason) = unreadable {
        return MemberTypes::Unreadable(reason);
    }
    MemberTypes::Generic(Arc::new(GenericSignature {
        bounds,
        parameters,
        result,
    }))
}

/// Whether the signature of `a` with types `own` is a subsignature of that of `b` with types
/// `others` (JLS 25 §8.4.2).
fn is_subsignature(
    table: &TypeTable,
    a: &MethodRecord,
    own: &MemberTypes,
    b: &MethodRecord,
    others: &MemberTypes,
) -> Certain {
    let (a, b) = (&a.signature, &b.signature);
    if a.parameters.len() != b.parameters.len() {
        return Ok(false);
    }
    let erased = |it: &MethodSignature| {
        let parameters = it.parameters.iter();
        Arc::new(GenericSignature {
            bounds: Vec::new(),
            parameters: parameters.map(|it| it.erased.resolve(table)).collect(),
            result: None,
        })
    };
    match (own, others) {
        (MemberTypes::Unreadable(a), MemberTypes::Unreadable(b)) => Err(*a.min(b)),
        (MemberTypes::Unreadable(reason), _) | (_, MemberTypes::Unreadable(reason)) => Err(*reason),
        (MemberTypes::Erased, MemberTypes::Erased) => {
            let mut pairs = a.parameters.iter().zip(&b.parameters);
            Ok(pairs.all(|(a, b)| a.erased == b.erased))
        }
        (MemberTypes::Generic(own), MemberTypes::Generic(other)) => {
            own.is_subsignature_of(table, other)
        }
        (MemberTypes::Erased, MemberTypes::Generic(other)) => {
            erased(a).is_subsignature_of(table, other)
        }
        (MemberTypes::Generic(own), MemberTypes::Erased) => {
            own.is_subsignature_of(table, &erased(b))
        }
    }
}

impl<'t> Seen<'t> {
    /// The types of the method in a class that has the type `link` for the one that sees it.
    fn in_subtype(&self, table: &TypeTable, link: &Link) -> Ways {
        match link {
            Link::Raw => self.raw.clone(),
            Link::Typed(substitution) => self.types.substitute(table, substitution),
            Link::NotKnown(_) if self.types == self.raw => self.types.clone(),
            Link::NotKnown(reason) => Ways::one(MemberTypes::Unreadable(*reason)),
        }
    }

    /// Whether the signature is a subsignature of that of `other` in the same class. This is not
    /// known if the ways to the methods give different answers.
    fn is_subsignature_of(&self, table: &TypeTable, other: &Self) -> Certain {
        let (a, b) = (self.member.method, other.member.method);
        let answers = self.types.iter().flat_map(|own| {
            let others = other.types.iter();
            others.map(move |others| is_subsignature(table, a, own, b, others))
        });
        let open = Err(Unknown::TypeArguments);
        let answer = answers.reduce(|a, b| match both(a, b)? {
            (a, b) if a == b => Ok(a),
            _ => open,
        });
        answer.unwrap_or(open)
    }

    fn is_of_interface(&self, types: &[Supertype]) -> bool {
        types[self.member.owner].record.is_interface()
    }

    /// The class does not have the method if `is_replaced` holds.
    fn lose(&mut self, is_replaced: Certain) {
        self.is_member = all_hold([self.is_member, is_replaced.map(|it| !it)]);
    }
}

impl<'t> NamedMethods<'t> {
    pub(crate) fn new(table: &'t TypeTable, types: &'t [Supertype], name: &str) -> Self {
        let mut named = Self {
            table,
            types,
            seen: types.iter().map(|_| Vec::new()).collect(),
            decided: vec![Ok(()); types.len()],
            over_package_access: OnceCell::new(),
        };
        // Each type comes before its supertypes.
        for position in (0..types.len()).rev() {
            let mut seen = named.inherited(position);
            let own = declared(&types[position], position, name).map(|member| {
                let types = &types[position];
                let declared = declared_types(table, member.method, &types.scope);
                let keeps_types =
                    member.method.is_static() || matches!(declared, MemberTypes::Unreadable(_));
                let raw = if keeps_types {
                    declared.clone()
                } else {
                    MemberTypes::Erased
                };
                Seen {
                    member,
                    is_member: Ok(true),
                    types: Ways::one(declared),
                    raw: Ways::one(raw),
                }
            });
            let own: Vec<Seen<'_>> = own.collect();
            named.replace(position, &own, &mut seen);
            let parents = &types[position].parents;
            let of_parents = parents.iter().filter_map(|&it| named.decided[it].err());
            let reasons = seen.iter().filter_map(|it| it.is_member.err());
            named.decided[position] = reasons.chain(of_parents).min().map_or(Ok(()), Err);
            seen.extend(own);
            named.seen[position] = seen;
        }
        named
    }

    /// The methods that the direct supertypes of the class at `position` see. One is a member
    /// if a supertype has it and the class can inherit it from there.
    fn inherited(&self, position: usize) -> Vec<Seen<'t>> {
        let class = &self.types[position];
        let mut inherited: Vec<Seen<'t>> = Vec::new();
        for (&parent, link) in class.parents.iter().zip(&class.links) {
            let of_raw = link.through(self.table, &self.types[parent], &Link::Raw);
            // One supertype sees each method once.
            let of_others = inherited.len();
            for seen in &self.seen[parent] {
                let owner = &self.types[seen.member.owner].record;
                let is_inherited = is_inheritable(owner, seen.member.method, &class.record);
                let found = Seen {
                    member: seen.member,
                    is_member: if is_inherited {
                        seen.is_member
                    } else {
                        Ok(false)
                    },
                    types: seen.in_subtype(self.table, link),
                    raw: seen.in_subtype(self.table, &of_raw),
                };
                let mut known = inherited[..of_others].iter_mut();
                let Some(known) = known.find(|it| it.member.is_same(&found.member)) else {
                    inherited.push(found);
                    continue;
                };
                // Only the ways on which the method can be a member count, if there is one.
                match (known.is_member != Ok(false), found.is_member != Ok(false)) {
                    (true, false) => {}
                    (false, true) => *known = found,
                    _ => {
                        known.is_member = any_holds([known.is_member, found.is_member]);
                        known.types.add(found.types);
                        known.raw.add(found.raw);
                    }
                }
            }
        }
        inherited
    }

    /// Find the methods of `inherited` that the class at `position`, which declares `own`,
    /// does not have because of another one.
    fn replace(&self, position: usize, own: &[Seen<'t>], inherited: &mut [Seen<'t>]) {
        let parents = &self.types[position].parents;
        for seen in &mut *inherited {
            if seen.is_member == Ok(false) {
                continue;
            }
            let by_own = own.iter().map(|it| it.is_subsignature_of(self.table, seen));
            let is_of_interface = seen.is_of_interface(self.types);
            let parents = parents.iter().filter(|_| is_of_interface);
            let by_others = parents.map(|&it| self.is_overridden(it, &seen.member));
            seen.lose(any_holds(by_own.chain(by_others)));
        }
        // A class has the concrete methods of its superclass rather than those of interfaces
        // and abstract ones.
        let is_concrete =
            |it: &Seen<'_>| !it.member.method.is_abstract() && !it.is_of_interface(self.types);
        for index in 0..inherited.len() {
            let seen = &inherited[index];
            if seen.is_member == Ok(false) || is_concrete(seen) {
                continue;
            }
            let concrete = inherited.iter().filter(|it| is_concrete(it));
            let concrete = concrete.filter(|it| it.is_member != Ok(false));
            let is_replaced = any_holds(
                concrete
                    .map(|it| all_hold([it.is_member, it.is_subsignature_of(self.table, seen)])),
            );
            inherited[index].lose(is_replaced);
        }
    }

    /// Whether a method overrides `other` from the type at `position` (JLS 25 §8.4.8.1,
    /// §9.4.1.1).
    pub(crate) fn is_overridden(&self, position: usize, other: &Member<'_>) -> Certain {
        let Some(other) = self.overridable_in(position, other) else {
            return Ok(false);
        };
        let seen = self.seen[position].iter();
        any_holds(seen.map(|it| self.is_overriding(position, it, other)))
    }

    /// Whether `method` overrides `other` from the type at `position` (JLS 25 §8.4.8.1,
    /// §9.4.1.1).
    pub(crate) fn overrides(
        &self,
        position: usize,
        method: &Member<'_>,
        other: &Member<'_>,
    ) -> Certain {
        let other = self.overridable_in(position, other);
        let mut seen = self.seen[position].iter();
        let method = seen.find(|it| it.member.is_same(method));
        method.zip(other).map_or(Ok(false), |(method, other)| {
            self.is_overriding(position, method, other)
        })
    }

    /// Whether `method` overrides `other` from the first type or one of its supertypes.
    pub(crate) fn overrides_in_any(&self, method: &Member<'_>, other: &Member<'_>) -> Certain {
        let positions = (0..=method.owner.min(other.owner)).rev();
        any_holds(positions.map(|it| self.overrides(it, method, other)))
    }

    /// Whether a method overrides `other` from the first type or one of its supertypes.
    pub(crate) fn is_overridden_in_any(&self, other: &Member<'_>) -> Certain {
        let positions = (0..other.owner).rev();
        any_holds(positions.map(|it| self.is_overridden(it, other)))
    }

    /// Whether the first type or one of its supertypes has both methods, and their signatures are
    /// override-equivalent there.
    pub(crate) fn are_equivalent_members(&self, a: &Member<'_>, b: &Member<'_>) -> Certain {
        any_holds((0..self.types.len()).map(|it| self.are_equivalent_members_in(it, a, b)))
    }

    /// Whether the type at `position` has both methods, and their signatures are
    /// override-equivalent there.
    pub(crate) fn are_equivalent_members_in(
        &self,
        position: usize,
        a: &Member<'_>,
        b: &Member<'_>,
    ) -> Certain {
        let find = |member: &Member<'_>| {
            let mut seen = self.seen[position].iter();
            seen.find(|it| it.member.is_same(member) && it.is_member != Ok(false))
        };
        let Some((a, b)) = find(a).zip(find(b)) else {
            return Ok(false);
        };
        let is_equivalent = any_holds([
            a.is_subsignature_of(self.table, b),
            b.is_subsignature_of(self.table, a),
        ]);
        all_hold([a.is_member, b.is_member, is_equivalent])
    }

    /// `other` as the type at `position` sees it, if a method can override it from there.
    fn overridable_in(&self, position: usize, other: &Member<'_>) -> Option<&Seen<'t>> {
        let mut seen = self.seen[position].iter();
        seen.find(|it| {
            it.member.is_same(other)
                && it.member.can_override()
                && it.member.owner != position
                && it.is_member != Ok(true)
        })
    }

    /// Whether `method` overrides `other`, which `overridable_in` gave.
    fn is_overriding(&self, position: usize, method: &Seen<'_>, other: &Seen<'_>) -> Certain {
        if !method.member.can_override() || method.is_member == Ok(false) {
            return Ok(false);
        }
        if other.member.has_package_access() && !other.is_of_interface(self.types) {
            let pairs = &self.over_package_access;
            let pairs = pairs.get_or_init(|| self.find_over_package_access());
            return is_pair(&pairs[position], &method.member, &other.member);
        }
        self.has_overriding_signature(method, other)
    }

    /// Whether a method overrides another one if the access permits it.
    fn has_overriding_signature(&self, method: &Seen<'_>, other: &Seen<'_>) -> Certain {
        if method.member.is_same(&other.member) {
            return Ok(false);
        }
        let is_missing = other.is_member.map(|it| !it);
        all_hold([
            method.is_member,
            is_missing,
            method.is_subsignature_of(self.table, other),
        ])
    }

    /// The methods that override one with package access, from the class at each position. A class
    /// between them can pass this on: a method overrides one with package access also if it
    /// overrides another method that does so from a superclass.
    fn find_over_package_access(&self) -> Vec<Vec<Overriding>> {
        let mut found: Vec<Vec<Overriding>> = self.types.iter().map(|_| Vec::new()).collect();
        // The superclasses are in order.
        for position in (0..self.types.len()).rev() {
            if self.types[position].record.is_interface() {
                continue;
            }
            let seen = &self.seen[position];
            let others = seen.iter().filter(|it| it.member.has_package_access());
            let others = others.filter_map(|it| self.overridable_in(position, &it.member));
            let mut candidates: Vec<(&Seen<'_>, &Seen<'_>, Certain)> = others
                .flat_map(|other| {
                    let methods = seen.iter().filter(|it| it.member.can_override());
                    methods.map(move |it| (it, other, self.has_overriding_signature(it, other)))
                })
                .filter(|(_, _, has_signature)| *has_signature != Ok(false))
                .collect();
            // A method can override one through others of the class, so that each new pair can
            // give another one.
            loop {
                let mut is_changed = false;
                candidates.retain(|&(method, other, has_signature)| {
                    let is_permitted = self.permits_access(position, method, other, &found);
                    let answer = all_hold([is_permitted, has_signature]);
                    let (method, other) = (&method.member, &other.member);
                    // The reason for a missing answer does not count.
                    if answer.ok() != is_pair(&found[position], method, other).ok() {
                        let (method, other) = (method.member_position(), other.member_position());
                        let pairs = &mut found[position];
                        pairs.retain(|it| (it.method, it.other) != (method, other));
                        pairs.push(Overriding {
                            method,
                            other,
                            certain: answer.map(|_| ()),
                        });
                        is_changed = true;
                    }
                    answer != Ok(true)
                });
                if !is_changed {
                    break;
                }
            }
        }
        found
    }

    /// Whether `method` can override `other`, which has package access, from the class at
    /// `position`: within the package, because it does so from a superclass, or because it
    /// overrides a third method that does so. `found` has the pairs of each class.
    fn permits_access(
        &self,
        position: usize,
        method: &Seen<'_>,
        other: &Seen<'_>,
        found: &[Vec<Overriding>],
    ) -> Certain {
        let from_superclass = |method: &Member<'_>| {
            let superclasses = found[position + 1..].iter();
            any_holds(superclasses.map(|it| is_pair(it, method, &other.member)))
        };
        let through = |third: &Seen<'_>| {
            let passes_on = from_superclass(&third.member);
            if passes_on == Ok(false) {
                return passes_on;
            }
            let Some(third) = self.overridable_in(position, &third.member) else {
                return Ok(false);
            };
            let overrides = if third.member.has_package_access() {
                is_pair(&found[position], &method.member, &third.member)
            } else {
                self.has_overriding_signature(method, third)
            };
            all_hold([passes_on, overrides])
        };
        let direct = [
            self.permits_in_package(position, &method.member, &other.member),
            from_superclass(&method.member),
        ];
        any_holds(
            direct
                .into_iter()
                .chain(self.seen[position].iter().map(through)),
        )
    }

    /// Whether `method` can override `other`, which has package access, because the class at
    /// `position` is in its package and declares `method` or has a superclass with `other`.
    fn permits_in_package(
        &self,
        position: usize,
        method: &Member<'_>,
        other: &Member<'_>,
    ) -> Certain {
        let package = self.types[position].record.package();
        if self.types[other.owner].record.package() != package {
            return Ok(false);
        }
        if method.owner == position {
            return Ok(true);
        }
        let mut parents = self.types[position].parents.iter();
        let superclass = parents.find(|it| !self.types[**it].record.is_interface());
        let mut seen = superclass.into_iter().flat_map(|&it| &self.seen[it]);
        let other = seen.find(|it| it.member.is_same(other));
        other.map_or(Ok(false), |it| it.is_member)
    }

    /// Whether it is known which methods the first type has, or why it is not.
    pub(crate) fn decided(&self) -> Result<(), Unknown> {
        self.decided[0]
    }

    /// The methods that the first type has, or why this cannot be decided.
    pub(crate) fn members(&self) -> Result<Vec<Member<'t>>, Unknown> {
        self.decided()?;
        let members = self.seen().into_iter().filter(|(_, it)| *it == Ok(true));
        Ok(members.map(|(member, _)| member).collect())
    }

    /// The methods that the first type and its supertypes declare, and whether it has them.
    pub(crate) fn seen(&self) -> Vec<(Member<'t>, Certain)> {
        let seen = self.seen[0].iter();
        let mut seen: Vec<_> = seen.map(|it| (it.member, it.is_member)).collect();
        seen.sort_unstable_by_key(|(it, _)| it.member_position());
        seen
    }

    fn seen_in_first(&self, member: &Member<'_>) -> &Seen<'t> {
        let mut seen = self.seen[0].iter();
        let found = seen.find(|it| it.member.is_same(member));
        found.expect("the type sees the methods of its supertypes")
    }

    /// Whether the signature of `method` is a subsignature of that of `other` in the first type.
    pub(crate) fn is_subsignature(&self, method: &Member<'_>, other: &Member<'_>) -> Certain {
        let other = self.seen_in_first(other);
        self.seen_in_first(method)
            .is_subsignature_of(self.table, other)
    }

    /// Whether the signature of one of the methods is a subsignature of that of the other in
    /// the first type (JLS 25 §8.4.2).
    pub(crate) fn is_equivalent(&self, a: &Member<'_>, b: &Member<'_>) -> Certain {
        any_holds([(a, b), (b, a)].map(|(a, b)| self.is_subsignature(a, b)))
    }

    /// The result of `method` in the first type, which is not `void`, if it is known.
    pub(crate) fn result(&self, method: &Member<'_>) -> Option<SeenType> {
        let seen = self.seen_in_first(method);
        let declared = method.method.signature.result.as_ref()?;
        if !seen.types.others.is_empty() {
            return None;
        }
        match &seen.types.first {
            MemberTypes::Unreadable(_) => None,
            MemberTypes::Erased => {
                let erased = declared.erased.resolve(self.table);
                Some(SeenType {
                    erased,
                    ty: erased,
                    is_of_generic: false,
                })
            }
            MemberTypes::Generic(signature) => {
                let ty = signature.result?;
                let erased = self.table.erasure(ty, &signature.bounds)?;
                Some(SeenType {
                    erased,
                    ty,
                    is_of_generic: !signature.bounds.is_empty(),
                })
            }
        }
    }
}
