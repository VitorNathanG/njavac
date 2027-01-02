//! The supertypes of a class and the type arguments that they have.

use std::sync::Arc;

use super::generic::{GenericElement, GenericType, ParsedLevelArguments, ParsedTypeArgument};
use super::signature::TypeParameter;
use super::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ClassFileRecord, ErasedType, Kind, Library,
    LibraryError, Origin,
};
use crate::fxhash::FxHashSet;
use crate::source_type::{
    Capture, CaptureId, Certain, ClassType, Hidden, JAVA_LANG_OBJECT, LevelArguments,
    LibraryClassId, SourceType, Substitution, TypeArgument, TypeArguments, TypeParameterId,
    TypeTable, Unknown, Variable, all_hold, any_holds,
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
    /// Whether the bounds of its type parameters are known to have fitting arguments. Only the
    /// class at the start of the list is checked.
    has_fitting_bounds: bool,
    pub(super) scope: Scope,
}

impl Supertype {
    /// The type arguments of a type of the class that has `types` for the type parameters in scope.
    pub(crate) fn arguments_with(
        &self,
        table: &TypeTable,
        types: &Substitution,
    ) -> Result<TypeArguments, Unknown> {
        if self.scope.missing.is_some() {
            return Err(Unknown::ClassFile);
        }
        let mut types = types.types();
        let levels = self.scope.levels.iter().map(|level| LevelArguments {
            name_length: level.name.len(),
            arguments: types
                .by_ref()
                .take(level.parameters.len())
                .map(TypeArgument::Exact)
                .collect(),
        });
        let mut levels: Vec<_> = levels.collect();
        // The scope begins with the class itself, and a type with the outermost one.
        levels.reverse();
        Ok(table.type_arguments(levels))
    }

    /// The type parameters that the class declares itself.
    pub(crate) fn own_parameters(&self) -> impl Iterator<Item = &TypeParameterId> {
        let in_scope = self.scope.types.parameters();
        in_scope.filter(|it| Some(it.class) == self.scope.class)
    }

    /// Whether a type parameter in scope in the class has a bound other than `Object`, or this is
    /// not known because a class file is missing.
    pub(crate) fn has_bounded_parameter(&self) -> bool {
        let mut bounds = self.scope.parameters().flat_map(|it| &it.bounds);
        self.scope.missing.is_some() || bounds.any(|it| !it.is_object())
    }

    /// Whether `ty` is a type parameter in scope in the class that has no bound but `Object`.
    pub(crate) fn is_unbounded_parameter(&self, table: &TypeTable, ty: SourceType) -> bool {
        let Some(parameter) = table.type_parameter(ty) else {
            return false;
        };
        let position = self
            .scope
            .types
            .parameters()
            .position(|it| *it == parameter);
        let declared = position.and_then(|it| self.scope.parameters().nth(it));
        declared.is_some_and(|it| it.bounds.iter().all(GenericType::is_object))
    }
}

/// How many different types a class can have for one of its supertypes, or for a method. More
/// types of a supertype count as not known, and so do all types of a method that has more. Each
/// class on the ways to it can double the number.
pub(super) const MAX_WAYS: usize = 8;

/// The type that a class has for one of its supertypes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Link {
    Raw,
    /// With these types for the type parameters in scope in the supertype, or without type
    /// parameters.
    Typed(Substitution),
    /// The class file of an enclosing class is missing, or a class file was compiled against
    /// another version of a class, and the numbers in its type arguments do not fit. Or there are
    /// too many ways to the supertype.
    NotKnown(Unknown),
}

impl Link {
    /// The type that a class has for `supertype`, if a type of the class names it in this way
    /// and the class has the type `subtype` for that one.
    pub(super) fn through(&self, table: &TypeTable, supertype: &Supertype, subtype: &Self) -> Self {
        if !supertype.scope.has_raw_type() {
            return Self::Typed(Substitution::new());
        }
        match (self, subtype) {
            // The supertypes of a raw type are erased (JLS 25 §4.8).
            (Self::Raw, _) | (_, Self::Raw) => Self::Raw,
            (Self::NotKnown(a), Self::NotKnown(b)) => Self::NotKnown((*a).min(*b)),
            (Self::NotKnown(reason), _) | (_, Self::NotKnown(reason)) => Self::NotKnown(*reason),
            (Self::Typed(own), Self::Typed(subtype)) => {
                Self::Typed(own.replaced_by(table, subtype))
            }
        }
    }

    /// Whether both are one type, if the known parts decide this.
    fn equals(&self, table: &TypeTable, other: &Self) -> Certain {
        match (self, other) {
            (Self::NotKnown(reason), _) | (_, Self::NotKnown(reason)) => Err(*reason),
            (Self::Raw, Self::Raw) => Ok(true),
            (Self::Raw, Self::Typed(_)) | (Self::Typed(_), Self::Raw) => Ok(false),
            (Self::Typed(own), Self::Typed(other)) => own.equals(table, other),
        }
    }
}

/// The source classes. They take the place of those of the library with the same binary names.
#[derive(Clone, Copy)]
pub(crate) struct SourceClasses<'f> {
    pub(crate) table: &'f TypeTable,
    /// The declarations of a class, whose supertypes cannot change after this.
    pub(crate) record_of: &'f dyn Fn(&str) -> Option<Arc<ClassFileRecord>>,
    /// The nesting and the type parameters of a class. They do not need its supertypes, which can
    /// still change.
    pub(crate) nested: &'f dyn Fn(&str) -> Option<NestedClass<'f>>,
}

/// What a class adds to the type parameters that can have arguments in a type of it or of a
/// class in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NestedClass<'a> {
    /// The binary name with slashes.
    pub(crate) name: &'a str,
    pub(crate) parameters: &'a [TypeParameter],
    /// The class of the immediately enclosing instance, if this is an inner member class (JLS 25
    /// §8.1.3).
    pub(crate) enclosing_instance: Option<&'a str>,
}

impl<'a> From<&'a ClassFileRecord> for NestedClass<'a> {
    fn from(class: &'a ClassFileRecord) -> Self {
        let signature = class.signature.as_ref();
        Self {
            name: &class.name,
            parameters: signature.map_or(&[], |it| &it.parameters),
            enclosing_instance: class.enclosing_instance(),
        }
    }
}

/// The class and its supertypes, each once and before its own supertypes. The last one is
/// `Object`. For an interface it has the implicit members of an interface that has no direct
/// superinterface (JLS 25 §9.2). The interfaces of a class do not have it as a parent. `induced` is
/// given for the class that an intersection type induces.
pub(super) fn supertypes(
    library: &Library,
    class: &Arc<ClassFileRecord>,
    source: SourceClasses<'_>,
    induced: Option<&InducedTypes>,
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
        let subtype = Arc::clone(&visit.record);
        let Some(name) = direct_supertypes(&subtype).nth(visit.next) else {
            finished.extend(open.pop().map(|visit| visit.record));
            continue;
        };
        visit.next += 1;
        if name == JAVA_LANG_OBJECT && kind == Kind::Class {
            continue;
        }
        let record = match (source.record_of)(name) {
            Some(record) => record,
            None => library.require_beside(source.table, name)?,
        };
        library.check_kind(&subtype, &record, kind)?;
        if finished.iter().any(|it| it.name == name) {
            continue;
        }
        if open.iter().any(|it| it.record.name == name) {
            return Err(library.error_of(name, format!("{name}: the class is its own supertype")));
        }
        open.push(Visit { record, next: 0 });
    }
    finished.reverse();
    if class.name != JAVA_LANG_OBJECT {
        let object = if class.is_interface() {
            library.object_of_interfaces()?
        } else {
            library.object()?
        };
        finished.push(Arc::clone(object));
    }

    let mut types: Vec<Supertype> = finished
        .into_iter()
        .map(|record| Supertype {
            record,
            parents: Vec::new(),
            links: Vec::new(),
            has_fitting_bounds: false,
            scope: Scope::default(),
        })
        .collect();
    for (position, ty) in types.iter_mut().enumerate() {
        let induced = induced.filter(|_| position == 0);
        ty.scope = match induced {
            Some(induced) => Scope::of_induced(&ty.record, induced.class, source.table),
            None => Scope::of(library, (&*ty.record).into(), source)?,
        };
    }
    let bounds = types[0].scope.parameters().flat_map(|it| &it.bounds);
    types[0].has_fitting_bounds = all_fit(library, source, bounds)?;
    for position in 0..types.len() {
        let record = Arc::clone(&types[position].record);
        let declared = record.signature.as_ref();
        // The class file of an interface has `Object` as the superclass.
        let has_superclass =
            !record.is_interface() || class.is_interface() && record.interfaces.is_empty();
        for (nth, name) in direct_supertypes(&record).enumerate() {
            if nth == 0 && !has_superclass {
                continue;
            }
            let Some(parent) = types.iter().position(|it| it.record.name == name) else {
                continue;
            };
            let link = match induced {
                Some(induced) if position == 0 => induced.links[nth].clone(),
                _ => {
                    let arguments = declared.and_then(|it| it.supertypes.get(nth));
                    let arguments = arguments.map_or(&[][..], |it| it.as_slice());
                    link(library, source, &types[parent], arguments, &types[position])?
                }
            };
            types[position].parents.push(parent);
            types[position].links.push(link);
        }
    }
    Ok(types)
}

/// How the class that an intersection type induces names its direct supertypes, the parts.
pub(crate) struct InducedTypes {
    class: LibraryClassId,
    links: Vec<Link>,
    /// The names of the type parameters of the class with their erasures. Each stands for a type
    /// variable that the capture of a part has, because each selection of a member captures the
    /// parts anew (JLS 25 §5.1.10), or for one of another capture that is a type argument of a
    /// part.
    pub(crate) parameters: Vec<(Arc<str>, SourceType)>,
    /// For each type parameter the one of a part whose type it stands for.
    pub(crate) captured: Vec<CapturedParameter>,
    /// What a type parameter of a supertype can hide if the parts do not give its type.
    pub(crate) hidden: Hidden,
}

/// A type parameter that is in scope in the class of a part.
#[derive(Debug)]
pub(crate) struct CapturedParameter {
    pub(crate) part: usize,
    /// The position among all in scope.
    pub(crate) position: usize,
}

/// A part of an intersection type.
pub(crate) struct InducedPart<'a> {
    pub(crate) class: &'a Supertype,
    /// How the type of the part sees its class.
    pub(crate) view: View,
    pub(crate) arguments: TypeArguments,
}

impl InducedPart<'_> {
    /// The type for each type parameter in scope after the capture `id` of the part.
    pub(crate) fn types(&self, table: &TypeTable, id: CaptureId) -> Substitution {
        let types = types_of_parameters(table, self.class, self.arguments, id);
        types.unwrap_or_else(|_| unknown_types(self.class, self.arguments))
    }

    /// The erasure of the type variable that the capture has at `position` (JLS 25 §4.6, §5.1.10):
    /// that of the bound of the wildcard, or else of the first declared bound. Nothing if it is not
    /// known, or if the wildcard has a bound that is not known to be a subtype of each declared
    /// one. The reference compiler can then take another one as the leftmost bound.
    fn erasure_in_class(
        &self,
        table: &TypeTable,
        position: usize,
        is_subtype: &dyn Fn(SourceType, SourceType) -> bool,
    ) -> Option<SourceType> {
        let levels = table.levels_of(self.arguments).ok()?;
        let argument = arguments_in_scope(self.class, &levels).ok()?[position];
        let parameter = self.class.scope.parameters().nth(position)?;
        // Another type parameter as the bound can have a type argument.
        let declared = parameter.bounds.iter().map(|it| it.erasure(&[]));
        let mut declared = declared.map(|it| it.map(|it| it.resolve(table)));
        match argument {
            TypeArgument::Extends(bound) => {
                let bound = table.erasure(bound, &[])?;
                let is_below = |it: Option<SourceType>| it.is_some_and(|it| is_subtype(bound, it));
                declared.all(is_below).then_some(bound)
            }
            TypeArgument::Unbounded | TypeArgument::Super(_) | TypeArgument::Exact(_) => {
                declared.next()?
            }
        }
    }
}

impl InducedTypes {
    pub(crate) fn of(
        class: LibraryClassId,
        parts: &[InducedPart<'_>],
        table: &TypeTable,
        is_subtype: &dyn Fn(SourceType, SourceType) -> bool,
        erasure_of: &dyn Fn(SourceType) -> Option<SourceType>,
    ) -> Self {
        let mut induced = Self {
            class,
            links: Vec::with_capacity(parts.len()),
            parameters: Vec::new(),
            captured: Vec::new(),
            hidden: Hidden::Nothing,
        };
        // It is in no type of the class.
        let id = CaptureId::Comparison(0);
        let inner = captures_inside(table, parts, id);
        // The type variables of other captures with the type parameters for them.
        let mut others: Vec<(SourceType, SourceType)> = Vec::new();
        for (at, part) in parts.iter().enumerate() {
            let link = match part.view {
                View::Raw => Link::Raw,
                View::NotRaw if part.class.scope.missing.is_none() => {
                    let mut types = part.types(table, id);
                    for (position, ty) in types.types_mut().enumerate() {
                        let Some((capture, _)) = table.captured_variable(*ty) else {
                            continue;
                        };
                        if capture.id != id {
                            if let Some((_, known)) = others.iter().find(|(it, _)| it == ty) {
                                *ty = *known;
                            } else if !inner.contains(&capture)
                                && let Some(erasure) = erasure_of(*ty)
                            {
                                induced
                                    .captured
                                    .push(CapturedParameter { part: at, position });
                                let parameter = induced.add_parameter(table, erasure);
                                others.push((*ty, parameter));
                                *ty = parameter;
                            }
                            continue;
                        }
                        let erasure = part.erasure_in_class(table, position, is_subtype);
                        *ty = erasure.map_or(SourceType::Unknown(Hidden::LowerBound), |it| {
                            induced
                                .captured
                                .push(CapturedParameter { part: at, position });
                            induced.add_parameter(table, it)
                        });
                    }
                    Link::Typed(types)
                }
                View::NotRaw => Link::NotKnown(Unknown::ClassFile),
                View::Undecided(reason) => Link::NotKnown(reason),
            };
            let has_none =
                part.arguments == TypeArguments::None && !matches!(part.view, View::Undecided(_));
            if !has_none {
                induced.hidden = induced.hidden.max(part.arguments.hidden());
            }
            induced.links.push(link);
        }
        induced
    }

    fn add_parameter(&mut self, table: &TypeTable, erased: SourceType) -> SourceType {
        let position = self.parameters.len();
        let name: Arc<str> = position.to_string().into();
        self.parameters.push((Arc::clone(&name), erased));
        table.type_variable(Variable::OfClass {
            parameter: TypeParameterId {
                class: ClassType::Library(self.class),
                position,
                name,
            },
            erased,
        })
    }
}

/// The captures of which a type variable is inside a type argument of `parts`, or the element of an
/// array there. A type parameter in place of the variable alone would then not equal it.
fn captures_inside(table: &TypeTable, parts: &[InducedPart<'_>], id: CaptureId) -> Vec<Capture> {
    let mut found = Vec::new();
    for part in parts {
        for ty in part.types(table, id).types() {
            if let TypeArguments::Known(arguments) = ty.arguments() {
                found.extend(table.captures_in(arguments));
            }
            if ty.is_array() {
                found.extend(table.captured_variable(ty).map(|(capture, _)| capture));
            }
        }
    }
    found
}

/// How the class `own` names a direct supertype with `arguments`. A class file also has those of
/// enclosing classes, and no source class extends an inner class of a generic class.
fn link(
    library: &Library,
    source: SourceClasses<'_>,
    supertype: &Supertype,
    arguments: &[ParsedLevelArguments],
    own: &Supertype,
) -> Result<Link, LibraryError> {
    let (record, scope) = (&supertype.record, &supertype.scope);
    if arguments.is_empty() {
        // If no known class has type parameters, a missing enclosing class is needed to know.
        let is_raw =
            !scope.levels.is_empty() || scope.has_outer_parameters(library, &record.name)?;
        return Ok(if is_raw {
            Link::Raw
        } else {
            Link::Typed(Substitution::new())
        });
    }
    if !scope.fits(arguments) || !nested_types_fit(library, source, arguments)? {
        return Ok(Link::NotKnown(Unknown::Mismatch));
    }
    let mut types = Vec::new();
    for given in arguments.iter().rev().take(scope.levels.len()) {
        types.extend(given.arguments.iter().map(|argument| match argument {
            ParsedTypeArgument::Exact(ty) => own.scope.types.resolve(source.table, ty),
            // No supertype has such an argument (JLS 25 §8.1.4, §8.1.5).
            ParsedTypeArgument::Unbounded
            | ParsedTypeArgument::Extends(_)
            | ParsedTypeArgument::Super(_) => SourceType::Unknown(Hidden::LowerBound),
        }));
    }
    let parameters = scope.types.parameters().cloned();
    Ok(Link::Typed(parameters.zip(types).collect()))
}

/// How a class type sees itself or one of its supertypes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum View {
    /// As a raw type, whose members have erased types (JLS 25 §4.8).
    Raw,
    /// With type arguments, or as a class without type parameters.
    NotRaw,
    /// This is not known.
    Undecided(Unknown),
}

impl View {
    /// The view of a type that has one of the two.
    pub(crate) fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Undecided(a), Self::Undecided(b)) => Self::Undecided(a.min(b)),
            (Self::Undecided(reason), _) | (_, Self::Undecided(reason)) => Self::Undecided(reason),
            (Self::Raw, Self::Raw) | (Self::NotRaw, Self::NotRaw) => self,
            (Self::Raw, Self::NotRaw) | (Self::NotRaw, Self::Raw) => {
                Self::Undecided(Unknown::TypeArguments)
            }
        }
    }
}

/// The position of one of several ways to a supertype that give different types.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Way(usize);

/// How a type sees one of its supertypes.
#[derive(Debug)]
pub(crate) struct SeenSupertype {
    pub(crate) view: View,
    /// The types for the type parameters in scope in the supertype, if it is not raw and all ways
    /// to it give the same.
    pub(crate) substitution: Result<Substitution, Unknown>,
    /// The types for them on each way, if the class is one that an intersection type induces and
    /// all ways are known to give different ones. The class then has each method of the supertype
    /// once for each way.
    ways: Vec<Substitution>,
}

impl SeenSupertype {
    /// The ways for each of which the class has a method of the supertype once, if the types of
    /// that name type parameters.
    pub(crate) fn ways(&self) -> impl Iterator<Item = Way> {
        (0..self.ways.len().max(1)).map(Way)
    }

    /// The types on `way`. The first one stands for the only types if there are no several ways.
    pub(crate) fn on_way(&self, way: Way) -> Result<&Substitution, Unknown> {
        match self.ways.get(way.0) {
            Some(types) => Ok(types),
            None => self.substitution.as_ref().map_err(|it| *it),
        }
    }
}

/// Whether the class at the start of `types`, whose type has no type arguments, leads to the raw
/// type at `position` through direct supertypes without type arguments (JLS 25 §4.8, §4.10.2).
pub(crate) fn has_raw_chain(types: &[Supertype], position: usize) -> Certain {
    let mut found = vec![Ok(false); types.len()];
    found[0] = Ok(true);
    // A subtype comes before each supertype.
    for (at, ty) in types[..position].iter().enumerate() {
        // A chain reaches a generic class only as a raw type, whose supertypes are erased.
        let is_raw = !ty.scope.levels.is_empty();
        for (&parent, link) in ty.parents.iter().zip(&ty.links) {
            let is_permitted = match link {
                Link::Raw => Ok(true),
                _ if is_raw || !types[parent].scope.has_raw_type() => Ok(true),
                // The enclosing class whose file is missing can have type parameters. This type
                // is raw then, too.
                Link::Typed(_) if ty.scope.missing.is_some() => Err(Unknown::ClassFile),
                Link::Typed(_) => Ok(false),
                Link::NotKnown(reason) => Err(*reason),
            };
            found[parent] = any_holds([found[parent], all_hold([found[at], is_permitted])]);
        }
    }
    found[position]
}

/// Whether the class at the start of `types`, whose type has no type arguments, leads in this way
/// to a raw type, or this is not known.
pub(crate) fn can_lead_to_raw_type(types: &[Supertype]) -> bool {
    let mut positions = 0..types.len();
    positions.any(|at| types[at].scope.has_raw_type() && has_raw_chain(types, at) != Ok(false))
}

/// The different types that the class at the start of `types` has for each of `types` on the ways
/// to it (JLS 25 §4.10.2), if it has the type `itself`.
fn ways(table: &TypeTable, types: &[Supertype], itself: Link) -> Vec<Vec<Link>> {
    let mut ways: Vec<Vec<Link>> = types.iter().map(|_| Vec::new()).collect();
    ways[0].push(itself);
    for (position, ty) in types.iter().enumerate() {
        // A subtype comes before each supertype.
        let (known, above) = ways.split_at_mut(position + 1);
        for (&parent, link) in ty.parents.iter().zip(&ty.links) {
            let of_parent = &mut above[parent - position - 1];
            for subtype in &known[position] {
                add_way(of_parent, link.through(table, &types[parent], subtype));
            }
        }
    }
    ways
}

/// Add `found` if it is not among the `ways`. Those that are not known count as one.
fn add_way(ways: &mut Vec<Link>, found: Link) {
    if ways.contains(&found) {
        return;
    }
    let reason = match found {
        Link::NotKnown(reason) => reason,
        Link::Raw | Link::Typed(_) if ways.len() < MAX_WAYS => {
            ways.push(found);
            return;
        }
        Link::Raw | Link::Typed(_) => Unknown::Limit,
    };
    let known = ways.iter_mut().find_map(|it| match it {
        Link::NotKnown(known) => Some(known),
        Link::Raw | Link::Typed(_) => None,
    });
    match known {
        Some(known) => *known = reason.min(*known),
        None => ways.push(Link::NotKnown(reason)),
    }
}

/// Whether two of the types are certainly different.
fn certainly_differ(table: &TypeTable, ways: &[Link]) -> bool {
    let mut pairs = ways.iter().enumerate();
    pairs.any(|(index, a)| {
        ways[..index]
            .iter()
            .any(|b| a.equals(table, b) == Ok(false))
    })
}

/// The types on each of the `ways`, or none if two ways are not known to give different ones.
fn different_types(table: &TypeTable, ways: &[Link]) -> Vec<Substitution> {
    let mut different: Vec<Substitution> = Vec::with_capacity(ways.len());
    for way in ways {
        let Link::Typed(types) = way else {
            return Vec::new();
        };
        if different
            .iter()
            .any(|it| it.equals(table, types) != Ok(false))
        {
            return Vec::new();
        }
        different.push(types.clone());
    }
    different
}

/// How a type of the class at the start of `types` sees each of `types`. It is raw if the class
/// or one of its enclosing instances has type parameters and `has_arguments` does not hold.
pub(super) fn views_of(
    table: &TypeTable,
    types: &[Supertype],
    has_arguments: bool,
) -> Vec<SeenSupertype> {
    let seen = |mut ways: Vec<Link>| {
        // Two ways to the type can differ.
        let views = ways.iter().map(|it| match it {
            Link::Raw => View::Raw,
            Link::Typed(_) => View::NotRaw,
            Link::NotKnown(reason) => View::Undecided(*reason),
        });
        let view = views.reduce(View::merge);
        let view = view.expect("there is a way to each supertype");
        let is_induced = types[0].record.origin == Origin::Induced;
        let different = if is_induced && view == View::NotRaw && ways.len() > 1 {
            different_types(table, &ways)
        } else {
            Vec::new()
        };
        let substitution = match (view, &mut ways[..]) {
            (View::Undecided(reason), _) => Err(reason),
            (_, [Link::Typed(substitution)]) => Ok(std::mem::take(substitution)),
            (View::NotRaw, ways) if certainly_differ(table, ways) => Err(Unknown::Mismatch),
            (View::NotRaw | View::Raw, _) => Err(Unknown::TypeArguments),
        };
        SeenSupertype {
            view,
            substitution,
            ways: different,
        }
    };
    let itself = types[0].scope.named(has_arguments);
    ways(table, types, itself).into_iter().map(seen).collect()
}

/// The types that a type of the class at the start of `types` gives the type parameters in scope in
/// its supertype at `position`, or nothing if each way to that has a raw type. `arguments` are
/// those of the type, whose wildcards are captured as `id`. Without type arguments, the
/// class keeps its own type parameters.
pub(crate) fn types_in_supertype(
    table: &TypeTable,
    types: &[Supertype],
    arguments: TypeArguments,
    position: usize,
    id: CaptureId,
) -> Result<Option<Substitution>, Unknown> {
    let class = &types[0];
    let itself = if arguments == TypeArguments::None {
        class.scope.named(true)
    } else {
        Link::Typed(types_of_parameters(table, class, arguments, id)?)
    };
    let mut ways = ways(table, types, itself).swap_remove(position);
    match (ways.pop(), ways.is_empty()) {
        (Some(Link::Raw), true) => Ok(None),
        (Some(Link::Typed(types)), true) => Ok(Some(types)),
        (Some(Link::NotKnown(reason)), true) => Err(reason),
        // The ways give different types.
        _ => Err(Unknown::TypeArguments),
    }
}

/// The types that a type of `class` with the type arguments `arguments` gives the type parameters
/// in its scope. For a wildcard this is the type variable of the capture `id` (JLS 25 §5.1.10).
/// There are none if the arguments are not known, or if the numbers differ, as for class files of
/// different versions.
pub(crate) fn types_of_parameters(
    table: &TypeTable,
    class: &Supertype,
    arguments: TypeArguments,
    id: CaptureId,
) -> Result<Substitution, Unknown> {
    let levels = table.levels_of(arguments)?;
    let in_scope = arguments_in_scope(class, &levels)?;
    let types = in_scope.into_iter().enumerate();
    let types = types.map(|(position, argument)| match argument {
        TypeArgument::Exact(ty) => ty,
        TypeArgument::Unbounded | TypeArgument::Extends(_) | TypeArgument::Super(_) => {
            let TypeArguments::Known(arguments) = arguments else {
                unreachable!("only known type arguments have a wildcard");
            };
            let class = class.scope.class.expect("the class is in its scope");
            let capture = Capture {
                id,
                class,
                arguments,
            };
            table.type_variable(Variable::Captured(capture, position))
        }
    });
    let parameters = class.scope.types.parameters().cloned();
    Ok(parameters.zip(types).collect())
}

/// An unknown type for each type parameter in scope in `class`, for a type of it whose type
/// arguments `arguments` do not give them.
pub(crate) fn unknown_types(class: &Supertype, arguments: TypeArguments) -> Substitution {
    let parameters = class.scope.types.parameters().cloned();
    let types = parameters.map(|it| (it, SourceType::Unknown(arguments.hidden())));
    types.collect()
}

/// The declared bounds of the type parameter at `position` of all in the scope of `class`, with
/// the types that a type with the type arguments `arguments` and the capture `id` gives the type
/// parameters of the same class in them (JLS 25 §5.1.10). Those of the classes around it are
/// unknown. There are none if the numbers differ, as for class files of different
/// versions, if a bound of any type parameter in scope does not fit its class, or if this takes
/// more than `left`.
pub(crate) fn bounds_of_parameter(
    table: &TypeTable,
    class: &Supertype,
    arguments: TypeArguments,
    position: usize,
    id: CaptureId,
    left: &mut usize,
) -> Result<Vec<SourceType>, Unknown> {
    let types = types_of_parameters(table, class, arguments, id)?;
    bounds_with_types(table, class, &types, position, left)
}

/// `bounds_of_parameter` with the types that the type parameters in scope have.
pub(crate) fn bounds_with_types(
    table: &TypeTable,
    class: &Supertype,
    types: &Substitution,
    position: usize,
    left: &mut usize,
) -> Result<Vec<SourceType>, Unknown> {
    if !class.has_fitting_bounds {
        return Err(Unknown::Mismatch);
    }
    let mut inner = 0;
    for Level { parameters, .. } in &class.scope.levels {
        if let Some(parameter) = parameters.get(position - inner) {
            // The bound does not see the type parameters of inner classes. Those of the classes
            // around its own one stay type variables, which have no lower bound.
            let seen = types.parameters().cloned().zip(types.types()).skip(inner);
            let types = seen.enumerate().map(|(position, (parameter, ty))| {
                let is_own = position < parameters.len();
                let outer = SourceType::Unknown(Hidden::Nothing);
                (parameter, if is_own { ty } else { outer })
            });
            let types: Substitution = types.collect();
            let bounds = parameter.bounds.iter();
            return bounds
                .map(|it| types.resolve_within(table, it, left))
                .collect();
        }
        inner += parameters.len();
    }
    Err(Unknown::Mismatch)
}

/// The bounds of the type parameter at `position` of those that `class` declares itself, with
/// `types` for all type parameters in scope, also for those of the classes around it.
pub(crate) fn own_bounds_with_types(
    table: &TypeTable,
    class: &Supertype,
    types: &Substitution,
    position: usize,
    left: &mut usize,
) -> Result<Vec<SourceType>, Unknown> {
    if !class.has_fitting_bounds {
        return Err(Unknown::Mismatch);
    }
    let own = class.scope.levels.first().ok_or(Unknown::Mismatch)?;
    let parameter = own.parameters.get(position).ok_or(Unknown::Mismatch)?;
    let bounds = parameter.bounds.iter();
    bounds
        .map(|it| types.resolve_within(table, it, left))
        .collect()
}

/// The type arguments `levels` of a type of `class` for each type parameter in its scope. There
/// are none if the numbers differ, as for class files of different versions.
pub(crate) fn arguments_in_scope(
    class: &Supertype,
    levels: &[LevelArguments],
) -> Result<Vec<TypeArgument>, Unknown> {
    let scope = &class.scope;
    if scope.missing.is_some() {
        return Err(Unknown::ClassFile);
    }
    if scope.levels.len() != levels.len() {
        return Err(Unknown::Mismatch);
    }
    let mut arguments = Vec::new();
    // The scope begins with the class itself, and a type with the outermost one.
    for (declared, given) in scope.levels.iter().zip(levels.iter().rev()) {
        if (declared.name.len(), declared.parameters.len())
            != (given.name_length, given.arguments.len())
        {
            return Err(Unknown::Mismatch);
        }
        arguments.extend(&given.arguments);
    }
    Ok(arguments)
}

/// A class that has type parameters.
#[derive(Debug)]
struct Level {
    class: ClassType,
    /// The binary name with slashes.
    name: Arc<str>,
    parameters: Vec<TypeParameter>,
}

/// The type parameters that can have arguments in a type of a class: its own and those of its
/// enclosing instances, up to a class that is no member of another one (JLS 25 §4.8, §8.1.3). In
/// the body of a local class, others can be in scope, too. The comments here mean only the former
/// by the type parameters in scope in a class.
#[derive(Debug, Default)]
pub(super) struct Scope {
    /// The class of the scope, if there are type parameters.
    class: Option<ClassType>,
    /// The class and its enclosing instances that have type parameters, from the inside out.
    levels: Vec<Level>,
    /// The enclosing class whose file is missing. The search ends there.
    missing: Option<String>,
    /// Each type parameter as a type.
    pub(super) types: Substitution,
}

impl Scope {
    fn of(
        library: &Library,
        class: NestedClass<'_>,
        source: SourceClasses<'_>,
    ) -> Result<Self, LibraryError> {
        let table = source.table;
        let mut scope = Self::default();
        scope.add(class, |name| table.class_named(name));
        let mut next = class.enclosing_instance.map(str::to_owned);
        let mut known: FxHashSet<String> = FxHashSet::default();
        known.insert(class.name.to_owned());
        while let Some(name) = next {
            let file;
            let outer = match (source.nested)(&name) {
                Some(outer) => outer,
                // Malformed class files can form a cycle.
                None if !known.insert(name.clone()) => break,
                None => {
                    let Some(found) = library.find_beside(table, &name)? else {
                        scope.missing = Some(name);
                        break;
                    };
                    file = found;
                    NestedClass::from(&*file)
                }
            };
            scope.add(outer, |name| table.class_named(name));
            next = outer.enclosing_instance.map(str::to_owned);
        }
        if !scope.levels.is_empty() {
            scope.class = Some(table.class_named(class.name));
        }
        scope.types = scope.own_types(table);
        Ok(scope)
    }

    /// That of `record`, which an intersection type induces and which no class encloses.
    fn of_induced(record: &ClassFileRecord, class: LibraryClassId, table: &TypeTable) -> Self {
        let mut scope = Self::default();
        scope.add(record.into(), |_| ClassType::Library(class));
        scope.class = scope.levels.first().map(|it| it.class);
        scope.types = scope.own_types(table);
        scope
    }

    /// Add the type parameters of `class`, whose identifier `id_of` gives for its name.
    fn add(&mut self, class: NestedClass<'_>, id_of: impl Fn(&str) -> ClassType) {
        if !class.parameters.is_empty() {
            self.levels.push(Level {
                class: id_of(class.name),
                name: class.name.into(),
                parameters: class.parameters.to_vec(),
            });
        }
    }

    /// All type parameters in scope, from the inside out.
    fn parameters(&self) -> impl Iterator<Item = &TypeParameter> {
        self.levels.iter().flat_map(|it| &it.parameters)
    }

    /// Whether the class can have a raw type, which it has if it or one of its enclosing
    /// instances has type parameters.
    pub(super) fn has_raw_type(&self) -> bool {
        !self.levels.is_empty() || self.missing.is_some()
    }

    /// Whether a type of the class can have `arguments`: as many as there are type parameters in
    /// each level (JLS 25 §4.5). The levels from a missing class file on are not known and count
    /// as fitting. `arguments` begins with the outermost class and `levels` with the class itself.
    fn fits(&self, arguments: &[ParsedLevelArguments]) -> bool {
        let missing = self.missing.as_ref().map_or(0, String::len);
        let known = arguments
            .iter()
            .rev()
            .take_while(|it| it.name_length > missing);
        known.map(|it| (it.name_length, it.arguments.len())).eq(self
            .levels
            .iter()
            .map(|it| (it.name.len(), it.parameters.len())))
    }

    /// Whether the file of an enclosing class is missing, so that its type parameters are not
    /// known.
    pub(super) fn lacks_class(&self) -> bool {
        self.missing.is_some()
    }

    /// The type of the class that has this scope, with or without type arguments.
    fn named(&self, has_arguments: bool) -> Link {
        if !has_arguments && !self.levels.is_empty() {
            Link::Raw
        } else if self.missing.is_some() {
            Link::NotKnown(Unknown::ClassFile)
        } else {
            Link::Typed(self.types.clone())
        }
    }

    /// Whether an enclosing instance of the class `class`, which has this scope, has type
    /// parameters.
    fn has_outer_parameters(&self, library: &Library, class: &str) -> Result<bool, LibraryError> {
        if self.levels.iter().any(|it| *it.name != *class) {
            return Ok(true);
        }
        match &self.missing {
            Some(name) => library.require(name).map(|it| it.is_generic()),
            None => Ok(false),
        }
    }

    fn own_types(&self, table: &TypeTable) -> Substitution {
        let mut types = Vec::new();
        for (level, declaring) in self.levels.iter().enumerate() {
            for (position, parameter) in declaring.parameters.iter().enumerate() {
                let id = TypeParameterId {
                    class: declaring.class,
                    position,
                    name: Arc::clone(&parameter.name),
                };
                let ty = match self.erasure(level, parameter) {
                    Some(erased) => table.type_variable(Variable::OfClass {
                        parameter: id.clone(),
                        erased: erased.resolve(table),
                    }),
                    None => SourceType::Unknown(Hidden::LowerBound),
                };
                types.push((id, ty));
            }
        }
        types.into_iter().collect()
    }

    /// The erasure of a type parameter of the class at `level` (JLS 25 §4.6).
    fn erasure<'s>(
        &'s self,
        mut level: usize,
        mut parameter: &'s TypeParameter,
    ) -> Option<ErasedType> {
        let count: usize = self.levels.iter().map(|it| it.parameters.len()).sum();
        // The bounds of a malformed signature can form a cycle.
        for _ in 0..count {
            let bound = parameter.bounds.first()?;
            let GenericElement::Named(name) = &bound.element else {
                return bound.erasure(&[]);
            };
            let mut outwards = self.levels.iter().enumerate().skip(level);
            (level, parameter) = outwards.find_map(|(level, declaring)| {
                let mut parameters = declaring.parameters.iter();
                Some((level, parameters.find(|it| it.name == *name)?))
            })?;
        }
        None
    }
}

/// How a type of `class` without type arguments sees its class (JLS 25 §4.8).
pub(super) fn view_without_arguments(
    library: &Library,
    class: NestedClass<'_>,
    source: SourceClasses<'_>,
) -> Result<View, LibraryError> {
    if !class.parameters.is_empty() {
        return Ok(View::Raw);
    }
    if class.enclosing_instance.is_none() {
        return Ok(View::NotRaw);
    }
    let scope = Scope::of(library, class, source)?;
    Ok(if !scope.levels.is_empty() {
        View::Raw
    } else if scope.missing.is_some() {
        View::Undecided(Unknown::ClassFile)
    } else {
        View::NotRaw
    })
}

/// Whether each type with type arguments in `ty` has as many as its class and the enclosing
/// instances of it have type parameters (JLS 25 §4.5). That can be false for class files of
/// different versions. A missing class counts as fitting.
pub(super) fn has_fitting_arguments(
    library: &Library,
    source: SourceClasses<'_>,
    ty: &GenericType,
) -> Result<bool, LibraryError> {
    let GenericElement::Class { name, arguments } = &ty.element else {
        return Ok(true);
    };
    if arguments.is_empty() {
        return Ok(true);
    }
    let fits = match (source.nested)(name) {
        Some(class) => class_fits(library, source, class, arguments)?,
        None => match library.find_beside(source.table, name)? {
            Some(class) => class_fits(library, source, (&*class).into(), arguments)?,
            None => true,
        },
    };
    Ok(fits && nested_types_fit(library, source, arguments)?)
}

/// Whether the numbers of `arguments` fit `class`, without the types inside them.
fn class_fits(
    library: &Library,
    source: SourceClasses<'_>,
    class: NestedClass<'_>,
    arguments: &[ParsedLevelArguments],
) -> Result<bool, LibraryError> {
    if class.enclosing_instance.is_none() {
        // Most types take this way, which needs no scope.
        return Ok(matches!(arguments, [own]
            if own.name_length == class.name.len() && own.arguments.len() == class.parameters.len()));
    }
    Ok(Scope::of(library, class, source)?.fits(arguments))
}

/// `has_fitting_arguments` for each type inside `arguments`.
fn nested_types_fit(
    library: &Library,
    source: SourceClasses<'_>,
    arguments: &[ParsedLevelArguments],
) -> Result<bool, LibraryError> {
    let arguments = arguments.iter().flat_map(|it| &it.arguments);
    all_fit(
        library,
        source,
        arguments.filter_map(ParsedTypeArgument::bound),
    )
}

/// `has_fitting_arguments` for each of `types`.
fn all_fit<'t>(
    library: &Library,
    source: SourceClasses<'_>,
    types: impl Iterator<Item = &'t GenericType>,
) -> Result<bool, LibraryError> {
    for ty in types {
        if !has_fitting_arguments(library, source, ty)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether an inner class is a member of a class with type parameters, directly or through
/// other inner classes.
pub(super) fn is_in_generic_class(
    library: &Library,
    class: NestedClass<'_>,
    source: SourceClasses<'_>,
) -> Result<bool, LibraryError> {
    if class.enclosing_instance.is_none() {
        return Ok(false);
    }
    Scope::of(library, class, source)?.has_outer_parameters(library, class.name)
}

/// A supertype to which two direct supertypes give different type arguments, or which one of them
/// makes raw (JLS 25 §8.1.5). One direct supertype alone can have both.
pub(crate) fn conflicting_supertype<'t>(
    table: &TypeTable,
    types: &'t [Supertype],
) -> Option<&'t Supertype> {
    let ways = ways(table, types, Link::Typed(types[0].scope.types.clone()));
    let position = (1..types.len()).find(|&position| {
        // Of two different ways, a third one cannot equal both.
        types[position].record.is_generic()
            && certainly_differ(table, &ways[position])
            && has_two_parents_with(types, position)
    });
    position.map(|it| &types[it])
}

/// Whether two direct supertypes of the class at the start of `types` are the type at `supertype`
/// or have it as a supertype.
fn has_two_parents_with(types: &[Supertype], supertype: usize) -> bool {
    let parents = types[0].parents.iter();
    let with = parents.filter(|&&it| it == supertype || is_supertype(types, supertype, it));
    with.count() > 1
}

/// The superclass and then the superinterfaces.
pub(crate) fn direct_supertypes(record: &ClassFileRecord) -> impl Iterator<Item = &str> {
    let interfaces = record.interfaces.iter().map(String::as_str);
    record.superclass.as_deref().into_iter().chain(interfaces)
}

impl Supertype {
    /// The position of the class with `record`, which is one of `types`.
    pub(crate) fn position_of(types: &[Supertype], record: &ClassFileRecord) -> usize {
        let position = types.iter().position(|it| it.record.is_same(record));
        position.expect("the hierarchy has the class of a member that was found in it")
    }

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

#[cfg(test)]
mod tests {
    use super::Unknown::{ClassFile, Limit, Mismatch};
    use super::{
        Link, MAX_WAYS, NestedClass, Scope, SourceClasses, TypeParameterId, View, add_way,
    };
    use crate::source_type::{ClassType, Hidden, SourceElement, SourceType, TypeTable};
    use crate::test_library::class_files::class_path;

    #[test]
    fn the_first_reason_counts_for_several_ways() {
        for [a, b] in [[ClassFile, Mismatch], [Mismatch, ClassFile]] {
            let view = View::Undecided(a).merge(View::Undecided(b));
            assert_eq!(view, View::Undecided(Mismatch));
            let mut ways = vec![Link::Raw];
            add_way(&mut ways, Link::NotKnown(a));
            add_way(&mut ways, Link::NotKnown(b));
            assert_eq!(ways, [Link::Raw, Link::NotKnown(Mismatch)]);
        }
    }

    #[test]
    fn a_shadowed_type_parameter_is_another_one() {
        let (_root, library) = class_path(
            "class Outer = <T:{O}>{O}
             class Outer$In = <T:{O}>{O}",
        );
        let class = library.require("Outer$In").unwrap();
        let table = TypeTable::default();
        let source = SourceClasses {
            table: &table,
            record_of: &|_| None,
            nested: &|_| None,
        };
        let types = Scope::of(&library, (&*class).into(), source).unwrap().types;
        let given =
            [1, 2].map(|dims| SourceType::with_dims(SourceElement::Unknown(Hidden::Nothing), dims));
        let arguments = types.parameters().cloned().zip(given).collect();
        assert_eq!(types.replaced_by(&table, &arguments), arguments);
        assert_eq!(table.equals(types.at(0), types.at(1)), Ok(false));
    }

    #[test]
    fn the_type_parameters_around_several_source_classes_count() {
        let (_root, library) = class_path(
            "class Declared = <T:{O}>{O}
             class Outer$Mid$In",
        );
        let declared = library.require("Declared").unwrap();
        let mut table = TypeTable::default();
        let id = table.add_source_class("Outer", false);
        table.add_source_class("Outer$Mid", false);
        let outer = NestedClass {
            name: "Outer",
            ..NestedClass::from(&*declared)
        };
        let middle = NestedClass {
            name: "Outer$Mid",
            parameters: &[],
            enclosing_instance: Some("Outer"),
        };
        let source = SourceClasses {
            table: &table,
            record_of: &|_| None,
            nested: &|name| [outer, middle].into_iter().find(|it| it.name == name),
        };
        let class = library.require("Outer$Mid$In").unwrap();
        let types = Scope::of(&library, (&*class).into(), source).unwrap().types;
        let found: Vec<_> = types.parameters().map(|it| (it.class, &*it.name)).collect();
        assert_eq!(found, [(ClassType::Source(id), "T")]);
    }

    #[test]
    fn too_many_ways_are_a_limit() {
        let way = |dims| {
            let ty = SourceType::with_dims(SourceElement::Unknown(Hidden::Nothing), dims);
            let parameter = TypeParameterId {
                class: ClassType::Object,
                position: 0,
                name: "T".into(),
            };
            Link::Typed([(parameter, ty)].into_iter().collect())
        };
        let mut ways = Vec::new();
        for dims in 0..=MAX_WAYS {
            add_way(&mut ways, way(u8::try_from(dims).unwrap()));
        }
        assert_eq!(ways.len(), MAX_WAYS + 1);
        assert_eq!(ways[MAX_WAYS], Link::NotKnown(Limit));
    }
}
