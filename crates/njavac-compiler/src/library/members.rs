//! The methods that a class has from its supertypes (JLS 25 §8.4.8, §9.4.1).

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use super::generic::{GenericSignature, GenericType, MemberTypes, Substitution, any_holds};
use super::hierarchy::{Link, MAX_WAYS, Scope, Supertype, View, is_inherited, views_of};
use super::signature::{ErasedType, MethodSignature};
use super::{ACC_ABSTRACT, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ClassFileRecord, MethodRecord};
use crate::fxhash::FxHashMap;

/// A method and the position of the type that declares it.
#[derive(Clone, Copy)]
pub(crate) struct Member<'t> {
    pub(crate) owner: usize,
    /// The position among the methods of that type.
    pub(crate) position: usize,
    pub(crate) method: &'t MethodRecord,
}

/// The place of a method that a class has.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MemberPosition {
    /// The position of the declaring type among the types of the hierarchy.
    pub(crate) owner: usize,
    /// The position among the methods of that type.
    pub(crate) position: usize,
}

/// The methods with one name that a class has, or nothing if this cannot be decided.
type KnownMethods = Option<Rc<[MemberPosition]>>;

/// A class with its supertypes, and its methods with the names that were looked up.
#[derive(Debug)]
pub(crate) struct Hierarchy {
    pub(crate) types: Vec<Supertype>,
    /// How the raw type of the class sees each of them, and how one with type arguments does.
    views: [OnceCell<Vec<View>>; 2],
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

    /// How a type of the class sees the one at `position`. It is raw if the class has type
    /// parameters and `has_arguments` does not hold.
    pub(crate) fn view(&self, has_arguments: bool, position: usize) -> View {
        let views = &self.views[usize::from(has_arguments)];
        views.get_or_init(|| views_of(&self.types, has_arguments))[position]
    }

    /// The methods named `name` that the class has, in the order of the types and then of the
    /// declarations, or nothing if this cannot be decided.
    pub(crate) fn methods(&self, name: &str) -> KnownMethods {
        if let Some(known) = self.methods.borrow().get(name) {
            return known.clone();
        }
        let found: KnownMethods = methods(&self.types, name).map(|members| {
            let members = members.iter();
            members
                .map(|it| MemberPosition {
                    owner: it.owner,
                    position: it.position,
                })
                .collect()
        });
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
        (self.owner, self.position) == (other.owner, other.position)
    }
}

/// Whether a class has a method of one of its supertypes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Member,
    /// The access or `static` keeps the class from having it.
    NotInherited,
    /// Another method overrides or hides it, or is inherited in its place.
    Replaced,
}

/// A method that a class sees: its own, or one that a supertype sees.
#[derive(Clone)]
struct Seen<'t> {
    member: Member<'t>,
    status: Status,
    /// Its types in the class, and in the raw type of the class.
    types: Ways,
    raw: Ways,
}

/// The different types that a method has on the ways to its class. There is more than one
/// only for class files that no source describes, and below raw types.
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

    /// Too many different types count as unreadable.
    fn add(&mut self, others: Self) {
        for types in std::iter::once(others.first).chain(others.others) {
            if self.iter().any(|it| *it == types) {
                continue;
            }
            if self.iter().count() == MAX_WAYS {
                *self = Self::one(MemberTypes::Unreadable);
                return;
            }
            self.others.push(types);
        }
    }

    fn substitute(&self, substitution: &Substitution) -> Self {
        let mut ways = self.iter().map(|types| match types {
            MemberTypes::Generic(signature) if !substitution.is_empty() => {
                MemberTypes::Generic(Arc::new(signature.substitute(substitution)))
            }
            types => types.clone(),
        });
        let mut substituted = Self::one(ways.next().expect("there is one way"));
        ways.for_each(|it| substituted.add(Self::one(it)));
        substituted
    }
}

/// A type in a class, and its erasure.
pub(crate) struct SeenType {
    pub(crate) erased: ErasedType,
    pub(crate) ty: GenericType,
    /// Whether the method of the type has type parameters in the class.
    pub(crate) is_of_generic: bool,
}

/// The methods with one name that a class and each of its supertypes have.
pub(crate) struct NamedMethods<'t> {
    types: &'t [Supertype],
    /// The methods that the type at each position sees.
    seen: Vec<Vec<Seen<'t>>>,
    /// Whether it is known for the type at each position which of them it has.
    is_decided: Vec<bool>,
}

/// The methods named `name` that the class at the start of `types` has, or nothing if this
/// cannot be decided. They are in the order of the types and then of the declarations.
pub(crate) fn methods<'t>(types: &'t [Supertype], name: &str) -> Option<Vec<Member<'t>>> {
    let mut declaring = types.iter().enumerate().filter_map(|(owner, ty)| {
        let methods = declared(ty, owner, name);
        methods.clone().next()?;
        Some((owner, ty, methods))
    });
    let (first, second) = (declaring.next(), declaring.next());
    if second.is_some() {
        return NamedMethods::new(types, name).members();
    }
    // The methods of one class do not replace each other, unless its type arguments make
    // their signatures equal.
    let Some((owner, ty, methods)) = first else {
        return Some(Vec::new());
    };
    if ty.scope.has_raw_type() && methods.clone().any(|it| !it.method.signature.is_erased()) {
        return NamedMethods::new(types, name).members();
    }
    let is_inherited = |it: &Member<'_>| {
        let is_of_interface = ty.record.is_interface() && it.method.is_static();
        owner == 0 || !is_of_interface && is_inherited(types, owner, it.method.flags)
    };
    Some(methods.filter(is_inherited).collect())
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
/// are those of `scope`.
fn declared_types(signature: &MethodSignature, scope: &Scope) -> MemberTypes {
    if signature.is_erased() {
        return MemberTypes::Erased;
    }
    if signature.omits_parameters {
        return MemberTypes::Unreadable;
    }
    let of_method = &*signature.type_parameters;
    let all = |types: &[GenericType]| {
        let types = types.iter();
        types.map(|it| scope.resolve(it)).collect()
    };
    let parameters = of_method.iter();
    let bounds: Vec<Vec<GenericType>> = parameters.map(|it| all(&it.bounds)).collect();
    let mut is_readable = true;
    let mut read = |it: &super::TypeUse| {
        let ty = scope.resolve(&it.to_generic());
        is_readable &= ty.erasure(&bounds).as_ref() == Some(&it.erased);
        ty
    };
    let parameters = signature.parameters.iter().map(&mut read).collect();
    let result = signature.result.as_ref().map(&mut read);
    if !is_readable {
        return MemberTypes::Unreadable;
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
    a: &MethodRecord,
    own: &MemberTypes,
    b: &MethodRecord,
    others: &MemberTypes,
) -> Option<bool> {
    let (a, b) = (&a.signature, &b.signature);
    if a.parameters.len() != b.parameters.len() {
        return Some(false);
    }
    let erased = |it: &MethodSignature| {
        let parameters = it.parameters.iter();
        Arc::new(GenericSignature {
            bounds: Vec::new(),
            parameters: parameters
                .map(|it| GenericType::of_erased(&it.erased))
                .collect(),
            result: None,
        })
    };
    match (own, others) {
        (MemberTypes::Unreadable, _) | (_, MemberTypes::Unreadable) => None,
        (MemberTypes::Erased, MemberTypes::Erased) => {
            let mut pairs = a.parameters.iter().zip(&b.parameters);
            Some(pairs.all(|(a, b)| a.erased == b.erased))
        }
        (MemberTypes::Generic(own), MemberTypes::Generic(other)) => own.is_subsignature_of(other),
        (MemberTypes::Erased, MemberTypes::Generic(other)) => erased(a).is_subsignature_of(other),
        (MemberTypes::Generic(own), MemberTypes::Erased) => own.is_subsignature_of(&erased(b)),
    }
}

impl<'t> Seen<'t> {
    /// The types of the method in a class that has the type `link` for the one that sees it.
    fn in_subtype(&self, link: &Link) -> Ways {
        match link {
            Link::Raw => self.raw.clone(),
            Link::Typed(substitution) => self.types.substitute(substitution),
            Link::NotKnown if self.types == self.raw => self.types.clone(),
            Link::NotKnown => Ways::one(MemberTypes::Unreadable),
        }
    }

    /// Whether the signature is a subsignature of that of `other` in the same class. Nothing
    /// if the ways to the methods give different answers.
    fn is_subsignature_of(&self, other: &Self) -> Option<bool> {
        let (a, b) = (self.member.method, other.member.method);
        let mut answers = self.types.iter().flat_map(|own| {
            let others = other.types.iter();
            others.map(move |others| is_subsignature(a, own, b, others))
        });
        let first = answers.next().flatten();
        answers.all(|it| it == first).then_some(first).flatten()
    }

    fn is_of_interface(&self, types: &[Supertype]) -> bool {
        types[self.member.owner].record.is_interface()
    }
}

impl<'t> NamedMethods<'t> {
    pub(crate) fn new(types: &'t [Supertype], name: &str) -> Self {
        let mut named = Self {
            types,
            seen: types.iter().map(|_| Vec::new()).collect(),
            is_decided: vec![true; types.len()],
        };
        // Each type comes before its supertypes.
        for position in (0..types.len()).rev() {
            let mut seen = named.inherited(position);
            let own = declared(&types[position], position, name).map(|member| {
                let types = &types[position];
                let declared = declared_types(&member.method.signature, &types.scope);
                let keeps_types = member.method.is_static() || declared == MemberTypes::Unreadable;
                let raw = if keeps_types {
                    declared.clone()
                } else {
                    MemberTypes::Erased
                };
                Seen {
                    member,
                    status: Status::Member,
                    types: Ways::one(declared),
                    raw: Ways::one(raw),
                }
            });
            let own: Vec<Seen<'_>> = own.collect();
            let is_decided = named.replace(position, &own, &mut seen);
            let parents = &types[position].parents;
            named.is_decided[position] =
                is_decided == Some(()) && parents.iter().all(|&it| named.is_decided[it]);
            seen.extend(own);
            named.seen[position] = seen;
        }
        named
    }

    /// The methods that the direct supertypes of the class at `position` see. One is a member
    /// if the class can inherit it from one of them.
    fn inherited(&self, position: usize) -> Vec<Seen<'t>> {
        let class = &self.types[position];
        let mut inherited: Vec<Seen<'t>> = Vec::new();
        for (&parent, link) in class.parents.iter().zip(&class.links) {
            let of_raw = link.through(&self.types[parent], &Link::Raw);
            // One supertype sees each method once.
            let of_others = inherited.len();
            for seen in &self.seen[parent] {
                let owner = &self.types[seen.member.owner].record;
                let is_inherited = is_inheritable(owner, seen.member.method, &class.record);
                let found = Seen {
                    member: seen.member,
                    status: match seen.status {
                        Status::Member if !is_inherited => Status::NotInherited,
                        status => status,
                    },
                    types: seen.in_subtype(link),
                    raw: seen.in_subtype(&of_raw),
                };
                let mut known = inherited[..of_others].iter_mut();
                match known.find(|it| it.member.is_same(&found.member)) {
                    // Only the ways on which the method is a member count.
                    Some(known) if known.status == found.status => {
                        known.types.add(found.types);
                        known.raw.add(found.raw);
                    }
                    Some(known) if found.status == Status::Member => *known = found,
                    Some(_) => {}
                    None => inherited.push(found),
                }
            }
        }
        inherited
    }

    /// Find the methods of `inherited` that the class at `position`, which declares `own`,
    /// does not have because of another one. Nothing if this cannot be decided.
    fn replace(&self, position: usize, own: &[Seen<'t>], inherited: &mut [Seen<'t>]) -> Option<()> {
        let class = &self.types[position];
        for seen in &mut *inherited {
            let is_member = seen.status == Status::Member;
            let owner = &self.types[seen.member.owner].record;
            // A method can override one with package access that a superclass in another
            // package does not inherit.
            let is_overridable = seen.status == Status::NotInherited
                && is_inheritable(owner, seen.member.method, &class.record);
            let own = own.iter().filter(|_| is_member || is_overridable);
            let by_own = own.map(|it| it.is_subsignature_of(seen));
            let parents = class.parents.iter();
            let parents = parents.filter(|_| is_member && owner.is_interface());
            let by_others = parents.map(|&it| self.is_replaced_in(it, &seen.member));
            if any_holds(by_own.chain(by_others))? {
                seen.status = Status::Replaced;
            }
        }
        // A class has the concrete methods of its superclass rather than those of interfaces
        // and abstract ones.
        let is_concrete = |it: &Seen<'_>| {
            it.member.method.flags & ACC_ABSTRACT == 0 && !it.is_of_interface(self.types)
        };
        let mut replaced = Vec::new();
        for (index, seen) in inherited.iter().enumerate() {
            if seen.status != Status::Member || is_concrete(seen) {
                continue;
            }
            let concrete = inherited
                .iter()
                .filter(|it| it.status == Status::Member && is_concrete(it));
            if any_holds(concrete.map(|it| it.is_subsignature_of(seen)))? {
                replaced.push(index);
            }
        }
        for index in replaced {
            inherited[index].status = Status::Replaced;
        }
        Some(())
    }

    /// Whether the type at `position` sees `method` of an interface without having it, and one
    /// of its members overrides it from there (JLS 25 §8.4.8.1, §9.4.1.1).
    pub(crate) fn is_replaced_in(&self, position: usize, method: &Member<'_>) -> Option<bool> {
        let mut seen = self.seen[position].iter();
        let Some(method) = seen.find(|it| it.member.is_same(method)) else {
            return Some(false);
        };
        if !self.is_decided[position] {
            return None;
        }
        if method.status == Status::Member {
            return Some(false);
        }
        let members = self.seen[position].iter();
        let members =
            members.filter(|it| it.status == Status::Member && !it.member.method.is_static());
        any_holds(members.map(|it| {
            let is_subsignature = it.is_subsignature_of(method);
            // The specification does not say whether a private method overrides.
            let is_private = it.member.method.flags & ACC_PRIVATE != 0;
            is_subsignature.filter(|it| !(*it && is_private))
        }))
    }

    /// Whether it is known which methods the first type has.
    pub(crate) fn is_decided(&self) -> bool {
        self.is_decided[0]
    }

    /// The methods that the first type has, or nothing if this cannot be decided.
    pub(crate) fn members(&self) -> Option<Vec<Member<'t>>> {
        self.is_decided[0].then(|| self.with(|it| it == Status::Member))
    }

    /// Whether the access of `member` lets the type at `position`, which sees it, have it if no
    /// other method replaces it.
    pub(crate) fn can_have(&self, position: usize, member: &Member<'_>) -> bool {
        self.seen_in(position, member).status != Status::NotInherited
    }

    /// The methods that the first type sees and that no other one replaces. Some with package
    /// access are not members.
    pub(crate) fn not_replaced(&self) -> Option<Vec<Member<'t>>> {
        self.is_decided[0].then(|| self.with(|it| it != Status::Replaced))
    }

    fn with(&self, is_wanted: impl Fn(Status) -> bool) -> Vec<Member<'t>> {
        let seen = self.seen[0].iter().filter(|it| is_wanted(it.status));
        let mut members: Vec<_> = seen.map(|it| it.member).collect();
        members.sort_unstable_by_key(|it| (it.owner, it.position));
        members
    }

    fn seen_in(&self, position: usize, member: &Member<'_>) -> &Seen<'t> {
        let mut seen = self.seen[position].iter();
        let found = seen.find(|it| it.member.is_same(member));
        found.expect("the type sees the methods of its supertypes")
    }

    /// Whether the signature of `method` is a subsignature of that of `other` in the type at
    /// `position`, which sees both.
    pub(crate) fn is_subsignature(
        &self,
        position: usize,
        method: &Member<'_>,
        other: &Member<'_>,
    ) -> Option<bool> {
        let other = self.seen_in(position, other);
        self.seen_in(position, method).is_subsignature_of(other)
    }

    /// Whether the signature of one of the methods is a subsignature of that of the other in
    /// the first type (JLS 25 §8.4.2).
    pub(crate) fn is_equivalent(&self, a: &Member<'_>, b: &Member<'_>) -> Option<bool> {
        any_holds([(a, b), (b, a)].map(|(a, b)| self.is_subsignature(0, a, b)))
    }

    /// The result of `method` in the first type, which is not `void`, if it is known.
    pub(crate) fn result(&self, method: &Member<'_>) -> Option<SeenType> {
        let seen = self.seen_in(0, method);
        let declared = method.method.signature.result.as_ref()?;
        if !seen.types.others.is_empty() {
            return None;
        }
        match &seen.types.first {
            MemberTypes::Unreadable => None,
            MemberTypes::Erased => Some(SeenType {
                erased: declared.erased.clone(),
                ty: GenericType::of_erased(&declared.erased),
                is_of_generic: false,
            }),
            MemberTypes::Generic(signature) => {
                let ty = signature.result.clone()?;
                let erased = ty.erasure(&signature.bounds)?;
                Some(SeenType {
                    erased,
                    ty,
                    is_of_generic: !signature.bounds.is_empty(),
                })
            }
        }
    }
}
