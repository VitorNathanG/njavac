//! The supertypes of a class and the type arguments that they have.

use std::sync::Arc;

use super::class_file::MAX_NESTING;
use super::generic::{
    GenericElement, GenericType, LevelArguments, Substitution, TypeArgument, all_equal,
};
use super::signature::TypeParameter;
use super::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ClassFileRecord, ErasedType, JAVA_LANG_OBJECT, Kind,
    Library, LibraryError, Origin,
};

/// A class or one of its supertypes.
#[derive(Debug)]
pub(crate) struct Supertype {
    pub(crate) record: Arc<ClassFileRecord>,
    /// The positions of the superclass and superinterfaces in the list. They are
    /// greater than that of this type.
    pub(crate) parents: Vec<usize>,
    /// How this type names each of its `parents`.
    pub(super) links: Vec<Link>,
    pub(super) scope: Scope,
}

/// How a class names a direct supertype.
#[derive(Debug)]
pub(super) enum Link {
    Raw,
    /// With a number of type arguments that the supertype does not have, which only a class file
    /// can write that was compiled against another version of it. Its methods are inherited as those
    /// of a raw type, but it is not known whether it is one.
    WrongNumber,
    /// With these types for the type parameters in scope in the supertype.
    Typed(Substitution),
}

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
            links: Vec::new(),
            scope: Scope::default(),
        })
        .collect();
    for ty in &mut types {
        ty.scope = Scope::of(library, &ty.record, source.has)?;
    }
    for position in 0..types.len() {
        let record = Arc::clone(&types[position].record);
        let declared = record.signature.as_ref();
        for (nth, name) in direct_supertypes(&record).enumerate() {
            let Some(parent) = types.iter().position(|it| it.record.name == name) else {
                continue;
            };
            let arguments = declared.and_then(|it| it.supertypes.get(nth));
            let arguments = arguments.map_or(&[][..], |it| it.as_slice());
            let link = link(library, &types[parent], arguments, &types[position].scope)?;
            types[position].parents.push(parent);
            types[position].links.push(link);
        }
    }
    Ok(types)
}

/// How a class with the type parameters `own` in scope names a direct supertype with
/// `arguments`.
fn link(
    library: &Library,
    supertype: &Supertype,
    arguments: &[LevelArguments],
    own: &Scope,
) -> Result<Link, LibraryError> {
    let (record, scope) = (&supertype.record, &supertype.scope);
    // The type is raw if an enclosing class has type parameters. Its file is needed to know.
    if arguments.is_empty() && scope.has_outer_parameters(library, record)? {
        return Ok(Link::Raw);
    }
    let mut substitution = Vec::new();
    for (class, parameters) in &scope.levels {
        let mut levels = arguments.iter();
        let level = levels.find(|it| record.name.get(..it.name_length) == Some(&**class));
        let level = level.map_or(&[][..], |it| it.arguments.as_slice());
        if level.len() != parameters.len() {
            return Ok(if arguments.is_empty() {
                Link::Raw
            } else {
                Link::WrongNumber
            });
        }
        let is_outer = **class != *record.name;
        for (parameter, argument) in parameters.iter().zip(level) {
            let ty = match argument {
                TypeArgument::Exact(ty) if is_outer && ty.has_type_parameter() => {
                    GenericType::UNKNOWN
                }
                TypeArgument::Exact(ty) => own.resolve(ty),
                // No supertype has such an argument (JLS 25 §8.1.5).
                TypeArgument::Unbounded | TypeArgument::Extends(_) | TypeArgument::Super(_) => {
                    GenericType::UNKNOWN
                }
            };
            substitution.push((Arc::clone(&parameter.name), ty));
        }
    }
    Ok(Link::Typed(substitution))
}

/// How a class type sees itself or one of its supertypes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum View {
    /// As a raw type, whose members have erased types (JLS 25 §4.8).
    Raw,
    /// With type arguments, or as a class without type parameters.
    NotRaw,
    /// The class files do not tell.
    Undecided,
}

/// How a type of the class at the start of `types` sees each of `types`. It is raw if the class
/// has type parameters and `has_arguments` does not hold.
pub(super) fn views_of(types: &[Supertype], has_arguments: bool) -> Vec<View> {
    let mut views: Vec<Option<View>> = vec![None; types.len()];
    let itself = if has_arguments {
        View::NotRaw
    } else {
        View::Raw
    };
    views[0] = Some(types[0].scope.restrict(&types[0].record, itself));
    for (position, ty) in types.iter().enumerate() {
        let view = views[position].expect("a subtype comes before each supertype");
        for (&parent, link) in ty.parents.iter().zip(&ty.links) {
            let supertype = &types[parent];
            let found = match (link, view) {
                (Link::Raw, _) => View::Raw,
                (Link::Typed(_), view) => view,
                (Link::WrongNumber, _) => View::Undecided,
            };
            let found = supertype.scope.restrict(&supertype.record, found);
            // Two ways to the type can differ.
            let known = views[parent].get_or_insert(found);
            if *known != found {
                *known = View::Undecided;
            }
        }
    }
    let known = views.into_iter();
    known
        .map(|it| it.expect("each type is a supertype of the first one"))
        .collect()
}

/// The type parameters in scope in a class (JLS 25 §6.3).
#[derive(Debug, Default)]
pub(super) struct Scope {
    /// The binary names of the class and of its enclosing instances that have type
    /// parameters, from the inside out.
    levels: Vec<(Arc<str>, Vec<TypeParameter>)>,
    /// The enclosing class whose file is missing. The search ends there.
    missing: Option<String>,
    /// Each type parameter as a type.
    pub(super) types: Substitution,
}

impl Scope {
    fn of(
        library: &Library,
        class: &ClassFileRecord,
        is_source: &dyn Fn(&str) -> bool,
    ) -> Result<Self, LibraryError> {
        let mut scope = Self::default();
        let mut add = |class: &ClassFileRecord| {
            let parameters = class.signature.as_ref().map(|it| &it.parameters);
            if let Some(parameters) = parameters.filter(|it| !it.is_empty()) {
                let level = (class.name.as_str().into(), parameters.clone());
                scope.levels.push(level);
            }
        };
        add(class);
        let mut next = enclosing_file(class, is_source);
        // A malformed class file can make a class its own outer class.
        for _ in 0..MAX_NESTING {
            let Some(name) = next else {
                break;
            };
            let Some(outer) = library.find(&name)? else {
                scope.missing = Some(name);
                break;
            };
            add(&outer);
            next = enclosing_file(&outer, is_source);
        }
        scope.types = scope.own_types();
        Ok(scope)
    }

    /// Whether the class can have a raw type, which it has if it or one of its enclosing
    /// instances has type parameters.
    pub(super) fn has_raw_type(&self) -> bool {
        !self.levels.is_empty() || self.missing.is_some()
    }

    /// How a type sees `class`, which has this scope, if the way to it gives `view`. The name of
    /// an inner class of a generic class does not tell whether it is raw: `D.In` has the type
    /// arguments of `C` if `D` extends `C<String>`, which declares `In`.
    fn restrict(&self, class: &ClassFileRecord, view: View) -> View {
        let is_own = |(level, _): &(Arc<str>, _)| **level == *class.name;
        if self.missing.is_some() || !self.levels.iter().all(is_own) {
            View::Undecided
        } else if self.levels.is_empty() {
            View::NotRaw
        } else {
            view
        }
    }

    /// Whether an enclosing instance of `class`, which has this scope, has type parameters.
    fn has_outer_parameters(
        &self,
        library: &Library,
        class: &ClassFileRecord,
    ) -> Result<bool, LibraryError> {
        if self.levels.iter().any(|(it, _)| **it != *class.name) {
            return Ok(true);
        }
        match &self.missing {
            Some(name) => library.require(name).map(|it| it.is_generic()),
            None => Ok(false),
        }
    }

    /// The type with the types of the type parameters in place of their names.
    pub(super) fn resolve(&self, ty: &GenericType) -> GenericType {
        let mut ty = ty.clone();
        ty.forget_outer_parameters();
        ty.substitute(&self.types)
    }

    fn own_types(&self) -> Substitution {
        let mut types = Vec::new();
        for (level, (_, parameters)) in self.levels.iter().enumerate() {
            for parameter in parameters {
                let name = Arc::clone(&parameter.name);
                let ty = match self.erasure(level, parameter) {
                    Some(erased) => GenericType {
                        element: GenericElement::Variable {
                            name: Arc::clone(&name),
                            erased,
                        },
                        dims: 0,
                    },
                    None => GenericType::UNKNOWN,
                };
                types.push((name, ty));
            }
        }
        types
    }

    /// The erasure of a type parameter of the class at `level` (JLS 25 §4.6).
    fn erasure<'s>(
        &'s self,
        mut level: usize,
        mut parameter: &'s TypeParameter,
    ) -> Option<ErasedType> {
        let count: usize = self.levels.iter().map(|(_, it)| it.len()).sum();
        // The bounds of a malformed signature can form a cycle.
        for _ in 0..count {
            let bound = parameter.bounds.first()?;
            let GenericElement::Named(name) = &bound.element else {
                return bound.erasure(&[]);
            };
            let mut outwards = self.levels.iter().enumerate().skip(level);
            (level, parameter) = outwards.find_map(|(level, (_, parameters))| {
                let mut parameters = parameters.iter();
                Some((level, parameters.find(|it| it.name == *name)?))
            })?;
        }
        None
    }
}

/// The name of the class of the enclosing instance. There is none if this is a source class,
/// which has no type parameters, and neither have the classes around it.
fn enclosing_file(class: &ClassFileRecord, is_source: &dyn Fn(&str) -> bool) -> Option<String> {
    let name = class.enclosing_instance()?;
    let is_replaced = class.origin != Origin::Jdk && is_source(name);
    (!is_replaced).then(|| name.to_owned())
}

/// Whether an inner class is a member of a class with type parameters, directly or through
/// other inner classes. `is_source` knows the binary names of the source classes.
pub(super) fn is_in_generic_class(
    library: &Library,
    class: &ClassFileRecord,
    is_source: &dyn Fn(&str) -> bool,
) -> Result<bool, LibraryError> {
    Scope::of(library, class, is_source)?.has_outer_parameters(library, class)
}

/// A supertype that others give different type arguments, or of which one names the raw type
/// (JLS 25 §8.1.5).
pub(crate) fn conflicting_supertype(types: &[Supertype]) -> Option<&Supertype> {
    // The first way to each type.
    let mut uses: Vec<Option<Link>> = types.iter().map(|_| None).collect();
    uses[0] = Some(Link::Typed(types[0].scope.types.clone()));
    for (position, ty) in types.iter().enumerate() {
        let used = uses[position].take();
        let used = used.expect("a subtype comes before each supertype");
        for (&parent, link) in ty.parents.iter().zip(&ty.links) {
            let supertype = &types[parent];
            let found = match (link, &used) {
                (Link::Raw | Link::WrongNumber, _) => Link::Raw,
                (Link::Typed(_), Link::Raw | Link::WrongNumber)
                    if supertype.scope.has_raw_type() =>
                {
                    Link::Raw
                }
                (Link::Typed(link), Link::Raw | Link::WrongNumber) => Link::Typed(link.clone()),
                (Link::Typed(link), Link::Typed(used)) => {
                    let link = link.iter();
                    let link = link.map(|(name, ty)| (Arc::clone(name), ty.substitute(used)));
                    Link::Typed(link.collect())
                }
            };
            let Some(known) = &uses[parent] else {
                uses[parent] = Some(found);
                continue;
            };
            let is_equal = match (known, &found) {
                (Link::Raw, Link::Raw) => Some(true),
                (Link::Typed(known), Link::Typed(found)) => {
                    all_equal(known, found, |(_, a), (_, b)| a.equals(b))
                }
                _ => Some(false),
            };
            if supertype.record.is_generic() && is_equal == Some(false) {
                return Some(supertype);
            }
        }
    }
    None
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
