//! The supertypes of a class and the methods it has from them.

use std::sync::Arc;

use super::class_file::MAX_NESTING;
use super::signature::{TypeArgument, TypeParameter};
use super::{
    ACC_ABSTRACT, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, ClassFileRecord, ErasedType,
    JAVA_LANG_OBJECT, Kind, Library, LibraryError, MethodRecord, Origin, TypeUse,
};

/// A class or one of its supertypes.
#[derive(Debug)]
pub(crate) struct Supertype {
    pub(crate) record: Arc<ClassFileRecord>,
    /// The positions of the superclass and superinterfaces in the list. They are
    /// greater than that of this type.
    pub(crate) parents: Vec<usize>,
    /// Whether it is a raw type (JLS 25 §4.8).
    is_raw: bool,
    /// The type argument for each type parameter, or `None` if it is not known. A raw
    /// type has none.
    arguments: Vec<(String, Option<KnownType>)>,
}

/// The erasure of a type, and its type arguments.
pub(crate) type KnownType = (ErasedType, Vec<TypeArgument>);

/// The source classes by their binary names. They take the place of those of the library.
#[derive(Clone, Copy)]
pub(crate) struct SourceClasses<'f> {
    pub(crate) has: &'f dyn Fn(&str) -> bool,
    /// The declarations of a class, whose supertypes cannot change after this.
    pub(crate) record_of: &'f dyn Fn(&str) -> Option<Arc<ClassFileRecord>>,
    /// Whether the class is local or anonymous or in one, so that no class file can mean it.
    pub(crate) is_in_local: &'f dyn Fn(&str) -> bool,
}

/// The class and its supertypes, each once and before its own supertypes, without
/// `Object`.
pub(super) fn supertypes(
    library: &Library,
    class: &Arc<ClassFileRecord>,
    source: SourceClasses<'_>,
) -> Result<Vec<Supertype>, LibraryError> {
    struct Visit {
        record: Arc<ClassFileRecord>,
        next: usize,
    }
    // Finish each type after its supertypes, then reverse the order.
    let mut open = vec![Visit {
        record: Arc::clone(class),
        next: 0,
    }];
    let mut finished: Vec<Arc<ClassFileRecord>> = Vec::new();
    while let Some(visit) = open.last_mut() {
        let kind = match visit.record.superclass {
            Some(_) if visit.next == 0 => Kind::Class,
            _ => Kind::Interface,
        };
        let is_jdk = visit.record.origin == Origin::Jdk;
        let Some(name) = direct_supertypes(&visit.record)
            .nth(visit.next)
            .map(str::to_owned)
        else {
            finished.extend(open.pop().map(|visit| visit.record));
            continue;
        };
        visit.next += 1;
        if name == JAVA_LANG_OBJECT && kind == Kind::Class {
            continue;
        }
        if visit.record.origin == Origin::ClassPath && (source.is_in_local)(&name) {
            return Err(library.local_supertype(&visit.record.name, &name));
        }
        // The JDK extends no class of a program, also if one has the same name.
        let own = if is_jdk {
            None
        } else {
            (source.record_of)(&name)
        };
        let record = match own {
            Some(record) => record,
            None => library.require(&name)?,
        };
        library.check_kind(&record, kind)?;
        if finished.iter().any(|it| it.name == name) {
            continue;
        }
        if open.iter().any(|it| it.record.name == name) {
            return Err(library.error_of(&name, format!("{name}: the class is its own supertype")));
        }
        open.push(Visit { record, next: 0 });
    }
    finished.reverse();

    let mut types: Vec<Supertype> = finished
        .into_iter()
        .map(|record| Supertype {
            record,
            parents: Vec::new(),
            is_raw: false,
            arguments: Vec::new(),
        })
        .collect();
    let mut substituted = vec![false; types.len()];
    // The source cannot name type arguments, so the first type is raw if it or a class that
    // encloses it has type parameters.
    types[0].is_raw = is_in_generic_class(library, class, source.has)?;
    for position in 0..types.len() {
        let record = Arc::clone(&types[position].record);
        let declared = record.signature.as_ref();
        // The supertypes of a raw type are raw too (JLS 25 §4.8).
        let is_raw = types[position].is_raw || !substituted[position] && record.is_generic();
        types[position].is_raw = is_raw;
        for (nth, name) in direct_supertypes(&record).enumerate() {
            let Some(parent) = types.iter().position(|it| it.record.name == name) else {
                continue;
            };
            types[position].parents.push(parent);
            let named = declared.and_then(|it| it.supertypes.get(nth));
            let arguments = named.map_or(&[][..], |it| it.arguments.as_slice());
            // So is an inner class of a raw type.
            let has_outer_arguments = !is_raw && named.is_some_and(|it| it.has_outer_arguments);
            if !has_outer_arguments && !types[parent].record.is_interface() {
                types[parent].is_raw =
                    is_in_generic_class(library, &types[parent].record, source.has)?;
            }
            let parameters = types[parent].record.signature.as_ref();
            let parameters = parameters.map_or(&[][..], |it| it.parameters.as_slice());
            if !is_raw
                && !substituted[parent]
                && !arguments.is_empty()
                && arguments.len() == parameters.len()
            {
                types[parent].arguments = std::iter::zip(parameters, arguments)
                    .map(|(it, argument)| (it.clone(), types[position].substitute(argument, &[])))
                    .collect();
                substituted[parent] = true;
            }
        }
    }
    Ok(types)
}

/// Whether an inner class is a member of a class with type parameters, directly or through
/// other inner classes. `is_source` knows the binary names of the source classes.
pub(super) fn is_in_generic_class(
    library: &Library,
    class: &ClassFileRecord,
    is_source: &dyn Fn(&str) -> bool,
) -> Result<bool, LibraryError> {
    let outer_file = |class: &ClassFileRecord| {
        let name = class.enclosing_instance()?;
        // A source class has no type parameters, and neither have the classes around it.
        let is_replaced = class.origin != Origin::Jdk && is_source(name);
        (!is_replaced).then(|| name.to_owned())
    };
    let mut next = outer_file(class);
    // A malformed class file can make a class its own outer class.
    for _ in 0..MAX_NESTING {
        let Some(name) = next else {
            return Ok(false);
        };
        let outer = library.require(&name)?;
        if outer.is_generic() {
            return Ok(true);
        }
        next = outer_file(&outer);
    }
    Ok(false)
}

/// A supertype that others give different type arguments, or of which one names the raw type
/// (JLS 25 §8.1.5).
pub(crate) fn conflicting_supertype(types: &[Supertype]) -> Option<&Supertype> {
    types.iter().find_map(|ty| {
        let declared = ty.record.signature.as_ref();
        let mut parents = direct_supertypes(&ty.record).enumerate();
        parents.find_map(|(nth, name)| {
            let parent = types.iter().find(|it| it.record.name == name)?;
            let named = declared.and_then(|it| it.supertypes.get(nth));
            let named = named.filter(|_| !ty.is_raw);
            let arguments = named.map_or(&[][..], |it| it.arguments.as_slice());
            let is_equal = arguments.len() == parent.arguments.len() && {
                let mut pairs = arguments.iter().zip(&parent.arguments);
                pairs.all(|(own, (_, known))| {
                    let own = ty.substitute(own, &[]);
                    own.is_none() || known.is_none() || own == *known
                })
            };
            (parent.record.is_generic() && !is_equal).then_some(parent)
        })
    })
}

/// For each direct supertype of the class at the start of `types`, without `Object`, whether
/// it is or has the supertype at each position.
pub(crate) fn types_above_parents(types: &[Supertype]) -> Vec<Vec<bool>> {
    let above = |&parent: &usize| {
        let mut reached = vec![false; types.len()];
        reached[parent] = true;
        for position in parent..types.len() {
            if reached[position] {
                let parents = &types[position].parents;
                parents.iter().for_each(|&parent| reached[parent] = true);
            }
        }
        reached
    };
    types[0].parents.iter().map(above).collect()
}

/// The superclass and then the superinterfaces.
pub(crate) fn direct_supertypes(record: &ClassFileRecord) -> impl Iterator<Item = &str> {
    let interfaces = record.interfaces.iter().map(String::as_str);
    record.superclass.as_deref().into_iter().chain(interfaces)
}

impl Supertype {
    /// The positions of the first types that satisfy `declares` on each path from the
    /// class at the start of `types` upwards.
    pub(crate) fn declaring(
        types: &[Supertype],
        declares: impl Fn(&ClassFileRecord) -> bool,
    ) -> Vec<usize> {
        let mut reached = vec![false; types.len()];
        let mut found = Vec::new();
        for (position, ty) in types.iter().enumerate() {
            if position != 0 && !reached[position] {
                continue;
            }
            if declares(&ty.record) {
                found.push(position);
            } else {
                ty.parents.iter().for_each(|&parent| reached[parent] = true);
            }
        }
        found
    }

    /// The type of a method parameter or type argument in this class, after the type
    /// arguments of the class are put in place of its type parameters. The result is
    /// `None` for a type parameter of an enclosing class. The type parameters `hiding` of
    /// a method hide those of the class, and the result for them is the erasure of the
    /// bound.
    pub(crate) fn substitute(&self, ty: &TypeUse, hiding: &[TypeParameter]) -> Option<KnownType> {
        // The members of a raw type have erased types (JLS 25 §4.8).
        let arguments = if self.is_raw {
            &[]
        } else {
            ty.arguments.as_slice()
        };
        let declared = || (ty.erased.clone(), arguments.to_vec());
        let Some((mut variable, dims)) = ty.variable.as_ref().map(|(name, dims)| (name, dims))
        else {
            return Some(declared());
        };
        let mut bounds = 0;
        while let Some(parameter) = hiding.iter().find(|it| it.name == *variable) {
            let Some(bound) = &parameter.bound else {
                return Some(declared());
            };
            // Only a malformed signature has a cycle of bounds.
            if bounds == hiding.len() {
                return None;
            }
            bounds += 1;
            variable = bound;
        }
        if let Some((_, argument)) = self.arguments.iter().find(|(name, _)| name == variable) {
            let (erased, mut arguments) = argument.clone()?;
            let dims = erased.dims.checked_add(*dims)?;
            if bounds != 0 {
                arguments.clear();
            }
            return Some((ErasedType { dims, ..erased }, arguments));
        }
        self.is_raw.then(declared)
    }
}

/// A method and the position of the type that declares it.
#[derive(Clone, Copy)]
pub(crate) struct Member<'t> {
    pub(crate) owner: usize,
    /// The position among the methods of that type.
    pub(crate) position: usize,
    pub(crate) method: &'t MethodRecord,
}

/// The methods named `name` of the class whose supertypes are `types`, without those
/// that another one overrides or hides (JLS 25 §8.4.8), and without static methods of
/// superinterfaces. A method is kept if it is not certain that another one replaces it.
pub(crate) fn methods<'t>(types: &'t [Supertype], name: &str) -> Vec<Member<'t>> {
    let mut members: Vec<Member<'t>> = Vec::new();
    for (owner, ty) in types.iter().enumerate() {
        let methods = ty.record.methods.iter().enumerate();
        for (position, method) in methods.filter(|(_, it)| it.name == name) {
            let is_inherited = owner == 0 || !ty.record.is_interface() || {
                method.flags & (ACC_STATIC | ACC_PRIVATE) == 0
            };
            if is_inherited {
                members.push(Member {
                    owner,
                    position,
                    method,
                });
            }
        }
    }
    // The methods of one class do not override each other.
    if members.iter().any(|it| it.owner != members[0].owner) {
        let parameters: Vec<Option<Vec<KnownType>>> = members
            .iter()
            .map(|it| {
                let signature = &it.method.signature;
                let parameters = signature.parameters.iter();
                let hiding = &signature.type_parameters;
                parameters
                    .map(|ty| types[it.owner].substitute(ty, hiding))
                    .collect()
            })
            .collect();
        // Whether the signature of `other` is certainly a subsignature of that of the
        // member at `position` (JLS 25 §8.4.2).
        let is_subsignature = |other: usize, position: usize| {
            let signature = &members[other].method.signature;
            let is_generic = !signature.type_parameters.is_empty()
                || signature.parameters.iter().any(|it| it.mentions_variable);
            if is_generic {
                return false;
            }
            let (Some(others), Some(own)) = (&parameters[other], &parameters[position]) else {
                return false;
            };
            let declared = |it: usize| {
                let parameters = members[it].method.signature.parameters.iter();
                parameters.map(|ty| &ty.erased)
            };
            let is_erased = || others.iter().all(|(_, arguments)| arguments.is_empty());
            others.iter().map(|it| &it.0).eq(own.iter().map(|it| &it.0))
                // With equal descriptors too, both name the same method in a class file.
                && (others == own || is_erased() || declared(other).eq(declared(position)))
        };
        let without = |candidates: &[usize], replaces: Replaces| -> Vec<usize> {
            let is_replaced = |position: usize| {
                candidates.iter().any(|&other| {
                    members[other].owner != members[position].owner
                        && is_subsignature(other, position)
                        && replaces(types, &members[other], &members[position])
                })
            };
            let candidates = candidates.iter().copied();
            candidates.filter(|&it| !is_replaced(it)).collect()
        };
        // An overridden method is not inherited, so it implements nothing.
        let all: Vec<_> = (0..members.len()).collect();
        let kept = without(&without(&all, overrides), implements);
        return kept.into_iter().map(|it| members[it]).collect();
    }
    members
}

/// Whether the first member takes the place of the second, which has the same parameters.
type Replaces = fn(&[Supertype], &Member<'_>, &Member<'_>) -> bool;

/// Whether `other` overrides or hides `member` in a subtype of its class.
fn overrides(types: &[Supertype], other: &Member<'_>, member: &Member<'_>) -> bool {
    is_supertype(types, member.owner, other.owner)
        && is_overridable(types, member.owner, member.method.flags, other.owner)
}

/// Whether a method in the class at `subclass` can override or hide one with `flags` of
/// the class at `owner`, whatever classes are between them (JLS 25 §8.4.8.1).
pub(crate) fn is_overridable(
    types: &[Supertype],
    owner: usize,
    flags: u16,
    subclass: usize,
) -> bool {
    let is_same_package = || types[owner].record.package() == types[subclass].record.package();
    flags & ACC_PRIVATE == 0 && (flags & (ACC_PUBLIC | ACC_PROTECTED) != 0 || is_same_package())
}

/// Whether `other` is an inherited method of a class that implements the interface method
/// `member`.
fn implements(types: &[Supertype], other: &Member<'_>, member: &Member<'_>) -> bool {
    let class = &types[other.owner].record;
    let flags = other.method.flags;
    types[member.owner].record.is_interface()
        && !class.is_interface()
        && flags & (ACC_ABSTRACT | ACC_PRIVATE) == 0
        && is_inherited(types, other.owner, flags)
}

/// Whether the class at the start of `types` has a member with `flags` that the class at
/// `owner` declares. A `private` one is not inherited, and one with package access only
/// from subclass to subclass within the package (JLS 25 §8.2).
pub(crate) fn is_inherited(types: &[Supertype], owner: usize, flags: u16) -> bool {
    if flags & ACC_PRIVATE != 0 {
        return owner == 0;
    }
    // The superclasses are in order, and interfaces have no member with package access.
    let subclasses = types[..owner].iter().map(|it| &it.record);
    let mut subclasses = subclasses.filter(|it| !it.is_interface());
    let package = types[owner].record.package();
    flags & (ACC_PUBLIC | ACC_PROTECTED) != 0 || subclasses.all(|it| it.package() == package)
}

/// Whether the type at `supertype` is a proper supertype of the one at `of`.
pub(crate) fn is_supertype(types: &[Supertype], supertype: usize, of: usize) -> bool {
    let mut reached = vec![false; types.len()];
    reached[of] = true;
    // Parents come after their subtypes, so one pass reaches every supertype.
    for position in of..supertype {
        if reached[position] {
            let parents = &types[position].parents;
            parents.iter().for_each(|&parent| reached[parent] = true);
        }
    }
    of != supertype && reached[supertype]
}
