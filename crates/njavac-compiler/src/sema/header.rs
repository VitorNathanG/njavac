//! The superclasses and superinterfaces of the source classes (JLS 25 §8.1.4, §8.1.5,
//! §9.1.3).

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use super::scope::{Scope, UnitScope};
use crate::ast::{Class, ClassTypeSyntax};
use crate::diagnostic::{CompileError, Diagnostic, HeaderError, SemaError, SemaResult};
use crate::fxhash::FxHashSet;
use crate::library::{
    ACC_FINAL, Body, ClassFileRecord, Kind, LibraryError, Origin, SourceClasses, Supertype,
    direct_supertypes,
};
use crate::sema::completion::{Completion, Group};
use crate::source_type::{ClassId, ClassType, JAVA_LANG_OBJECT, TypeArguments};
use crate::span::Span;
use crate::types::{ClassTable, Parents};

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Open,
    /// Its clauses are being resolved.
    InProgress,
    Resolved,
    /// The clauses of all its supertypes are resolved too, without a cycle.
    Complete,
}

/// The `extends` and `implements` clauses of classes that are completed together. Those of one class
/// are resolved together, when the name in another one or an import needs the members of the class.
pub(super) struct Headers<'a> {
    classes: &'a ClassTable<'a>,
    source_classes: &'a [Class],
    scopes: &'a [UnitScope],
    /// The classes whose clauses are resolved. All others count as complete: theirs are resolved
    /// already, or no clause here can name them.
    completion: &'a Completion,
    /// By the position among those of `completion`.
    states: Vec<Cell<State>>,
    /// The source classes on which each class directly depends (JLS 25 §8.1.4), by the same
    /// position.
    dependencies: Vec<RefCell<Vec<ClassId>>>,
    /// The number of imports whose hierarchy is being resolved, each for the one before.
    import_depth: Cell<u32>,
}

/// The clauses of a class, resolved with the supertypes that are known now.
struct Resolution {
    parents: Parents,
    /// The source classes on which the class directly depends.
    dependencies: Vec<ClassId>,
    /// Whether an import needed supertypes that were not known.
    is_provisional: bool,
}

/// A name in a clause of `class` that is being resolved.
#[derive(Clone, Copy)]
pub(super) struct Header<'a> {
    headers: &'a Headers<'a>,
    class: ClassId,
    /// Whether an import needed supertypes that are not known yet.
    is_provisional: &'a Cell<bool>,
}

impl Header<'_> {
    /// Resolve what is needed to find the members of `class`, which qualifies a name in
    /// the clause.
    pub(super) fn require_qualifier(self, class: ClassType) -> SemaResult<()> {
        self.headers.add_dependencies(self.class, class)?;
        self.headers.complete(class)
    }

    /// The supertypes of `class`, whose members an import gives, if some of them are not
    /// known yet, which is possible because an import is no dependency. A class whose clauses
    /// are not resolved has no supertypes then.
    pub(super) fn known_supertypes(self, class: ClassType) -> SemaResult<Option<Vec<Supertype>>> {
        let headers = self.headers;
        let depth = headers.import_depth.get();
        headers.import_depth.set(depth + 1);
        let known = match headers.complete(class) {
            Ok(()) => Ok(None),
            // The error is found again when its own class is resolved.
            Err(error) if error.library().is_none() => {
                self.is_provisional.set(true);
                headers.known_supertypes(class).map(Some)
            }
            Err(error) => Err(error),
        };
        headers.import_depth.set(depth);
        known
    }

    /// Check that the lookup of an import by name, which gave no class, did not miss one. A
    /// class that is found in another scope could be the wrong one (JLS 25 §6.4.1).
    pub(super) fn require_known_imports(self) -> SemaResult<()> {
        if self.is_provisional.get() {
            Err(self.headers.undecided(self.class))
        } else {
            Ok(())
        }
    }
}

/// The types in the clauses of `class`, each with the kind that it must have. The type
/// before the body of an anonymous class can have both kinds.
fn clauses(class: &Class) -> impl Iterator<Item = (Option<Kind>, &ClassTypeSyntax)> {
    let of_superclass = (!class.is_anonymous()).then_some(Kind::Class);
    let superclass = class.superclass.iter().map(move |ty| (of_superclass, ty));
    let interfaces = class.interfaces.iter();
    let interfaces = interfaces.map(|ty| (Some(Kind::Interface), ty));
    superclass.chain(interfaces)
}

/// Resolve the direct supertypes of the classes of `completion`.
pub(super) fn resolve_headers(
    source_classes: &[Class],
    scopes: &[UnitScope],
    classes: &ClassTable<'_>,
    completion: &Completion,
) -> Result<(), CompileError> {
    let positions = completion.positions.clone();
    if source_classes[positions.clone()]
        .iter()
        .all(|class| clauses(class).next().is_none())
    {
        return Ok(());
    }
    let headers = Headers {
        classes,
        source_classes,
        scopes,
        completion,
        states: positions.clone().map(|_| Cell::new(State::Open)).collect(),
        dependencies: positions.map(|_| RefCell::default()).collect(),
        import_depth: Cell::new(0),
    };
    headers.resolve_all(completion.classes(classes).collect())
}

impl Headers<'_> {
    fn state(&self, class: ClassId) -> State {
        if self.completion.contains(self.classes, class) {
            self.states[self.position(class)].get()
        } else {
            State::Complete
        }
    }

    fn set_state(&self, class: ClassId, state: State) {
        self.states[self.position(class)].set(state);
    }

    fn position(&self, class: ClassId) -> usize {
        class.index() - self.completion.positions.start
    }

    /// The classes on which `class`, whose clauses are resolved here, directly depends.
    fn dependencies(&self, class: ClassId) -> &RefCell<Vec<ClassId>> {
        &self.dependencies[self.position(class)]
    }

    /// Resolve the clauses of `open`. A class whose result or error is provisional waits for the
    /// others. If all of them wait, they are resolved with what is known and checked at the end.
    fn resolve_all(&self, mut open: Vec<ClassId>) -> Result<(), CompileError> {
        let mut accepted = Vec::new();
        while !open.is_empty() {
            let mut waiting = Vec::new();
            for &class in &open {
                match self.complete(ClassType::Source(class)) {
                    Ok(()) => {}
                    Err(SemaError::Header(error)) if error.is_provisional => waiting.push(class),
                    Err(error) => return Err(self.error_of(class, error)),
                }
            }
            if waiting.len() == open.len() {
                accepted.extend(self.accept(&waiting)?);
            }
            open = waiting;
        }
        accepted.sort_by_key(|class| class.index());
        self.check_accepted(&accepted)
    }

    /// Resolve clauses of `waiting` with what is known and return the classes whose result is
    /// provisional. None of them sees the result of another one, which would depend on the order of
    /// the source files.
    fn accept(&self, waiting: &[ClassId]) -> Result<Vec<ClassId>, CompileError> {
        let mut found = Vec::new();
        let mut first_error = None;
        for &class in waiting {
            if self.state(class) != State::Open {
                continue;
            }
            match self.find(class) {
                Ok(resolution) => found.push((class, resolution)),
                Err(error) => {
                    first_error.get_or_insert_with(|| self.error_of(class, error));
                }
            }
        }
        if let Some(error) = first_error.filter(|_| found.is_empty()) {
            return Err(error);
        }
        let mut provisional = Vec::new();
        for (class, resolution) in found {
            if resolution.is_provisional {
                provisional.push(class);
            }
            self.store(class, resolution);
        }
        Ok(provisional)
    }

    /// Check the clauses that were resolved with a part of a hierarchy, now that all are
    /// known.
    fn check_accepted(&self, accepted: &[ClassId]) -> Result<(), CompileError> {
        for &class in accepted {
            let found = self.find_parents(class, &Cell::new(false));
            let found = found.map_err(|error| self.error_of(class, error))?;
            if found != *self.classes.parents(class) {
                return Err(self.error_of(class, self.undecided(class)));
            }
        }
        Ok(())
    }

    fn undecided(&self, class: ClassId) -> SemaError {
        let span = self.span_of_clauses(class);
        let message = format!(
            "the supertypes of `{}` depend on imports between classes whose supertypes need each other, which is unsupported",
            self.classes.source_name(class)
        );
        Diagnostic::unsupported_semantic(span, message).into()
    }

    /// The first type in the clauses of `class`, or the name of a class without clauses.
    fn span_of_clauses(&self, class: ClassId) -> Span {
        let class = &self.source_classes[class.index()];
        clauses(class)
            .next()
            .map_or(class.name_span, |(_, ty)| ty.span())
    }

    fn error_of(&self, class: ClassId, error: SemaError) -> CompileError {
        error.in_unit(self.source_classes[class.index()].unit)
    }

    /// The error of the clauses of `class`. An error in another class that they need stays its own.
    fn error_in(&self, class: ClassId, error: SemaError, is_provisional: bool) -> SemaError {
        SemaError::Header(match error {
            SemaError::Header(mut error) => {
                error.is_provisional |= is_provisional;
                error
            }
            SemaError::Source(_) | SemaError::Library(_) | SemaError::Constant(_) => {
                Box::new(HeaderError {
                    error: self.error_of(class, error),
                    is_provisional,
                })
            }
        })
    }

    /// Resolve the clauses of each source class among `class` and its supertypes, and those
    /// that they need.
    fn complete(&self, class: ClassType) -> SemaResult<()> {
        for class in self.source_supertypes(class)? {
            self.complete_source(class)?;
        }
        Ok(())
    }

    fn complete_source(&self, class: ClassId) -> SemaResult<()> {
        /// The classes that are being completed, each with its next dependency.
        #[derive(Default)]
        struct Path {
            open: Vec<(ClassId, usize)>,
            members: FxHashSet<ClassId>,
        }
        let mut path = Path::default();
        let enter = |path: &mut Path, class: ClassId| {
            if path.members.contains(&class) {
                return Err(self.cycle(class));
            }
            if self.state(class) != State::Complete {
                self.resolve(class)?;
                path.members.insert(class);
                path.open.push((class, 0));
            }
            Ok(())
        };
        enter(&mut path, class)?;
        while let Some((class, position)) = path.open.last_mut() {
            let class = *class;
            let dependencies = self.dependencies(class);
            let next = dependencies.borrow().get(*position).copied();
            if let Some(next) = next {
                *position += 1;
                enter(&mut path, next)?;
            } else {
                self.set_state(class, State::Complete);
                path.members.remove(&class);
                path.open.pop();
            }
        }
        Ok(())
    }

    fn resolve(&self, class: ClassId) -> SemaResult<()> {
        match self.state(class) {
            State::Open => {}
            State::InProgress => return Err(self.cycle(class)),
            State::Resolved | State::Complete => return Ok(()),
        }
        // Imports of imports would take exponential time, and their classes are resolved
        // later anyway.
        let mut types = clauses(&self.source_classes[class.index()]);
        if types.next().is_some() && self.import_depth.get() > 1 {
            return Err(self.error_in(class, self.undecided(class), true));
        }
        let resolution = self.find(class)?;
        if resolution.is_provisional {
            return Err(self.error_in(class, self.undecided(class), true));
        }
        self.store(class, resolution);
        Ok(())
    }

    /// The types that the clauses of the open class `class` name. The class stays open.
    fn find(&self, class: ClassId) -> SemaResult<Resolution> {
        let is_provisional = Cell::new(false);
        self.set_state(class, State::InProgress);
        let parents = self
            .find_parents(class, &is_provisional)
            .and_then(|parents| {
                for &parent in std::iter::once(&parents.superclass).chain(&parents.interfaces) {
                    self.add_dependencies(class, parent)?;
                    self.add_enclosing_dependencies(class, parent)?;
                }
                Ok(parents)
            });
        self.set_state(class, State::Open);
        let dependencies = self.dependencies(class).take();
        let is_provisional = is_provisional.get();
        match parents {
            Ok(parents) => Ok(Resolution {
                parents,
                dependencies,
                is_provisional,
            }),
            Err(error) => Err(self.error_in(class, error, is_provisional)),
        }
    }

    fn store(&self, class: ClassId, resolution: Resolution) {
        if resolution.parents != Parents::NONE {
            self.classes.set_parents(class, resolution.parents);
        }
        self.dependencies(class).replace(resolution.dependencies);
        self.set_state(class, State::Resolved);
    }

    fn known_supertypes(&self, class: ClassType) -> SemaResult<Vec<Supertype>> {
        let is_open = |class: ClassId| {
            let state = self.state(class);
            matches!(state, State::Open | State::InProgress)
        };
        let mut open = self.source_supertypes(class)?;
        let mut known: FxHashSet<ClassId> = FxHashSet::default();
        while let Some(class) = open.pop() {
            if !known.insert(class) {
                continue;
            }
            match self.resolve(class) {
                Ok(()) => {
                    let parents = self.classes.parents(class);
                    open.extend(self.source_supertypes(parents.superclass)?);
                    for &interface in &parents.interfaces {
                        open.extend(self.source_supertypes(interface)?);
                    }
                }
                Err(error) if error.library().is_none() => {}
                Err(error) => return Err(error),
            }
        }
        // A cycle is reported when one of its classes is resolved.
        if known.iter().any(|it| self.reachable(*it).contains(it)) {
            return Ok(Vec::new());
        }
        let record_of = |name: &str| {
            let class = self.classes.find(name)?;
            Some(if is_open(class) {
                let flags = self.classes.access_flags(class);
                let superclass = JAVA_LANG_OBJECT.to_owned();
                Arc::new(ClassFileRecord::declared(
                    Origin::Source(class),
                    name.to_owned(),
                    flags,
                    superclass,
                    Vec::new(),
                    self.classes.nesting(class),
                ))
            } else {
                Arc::clone(self.classes.source_record(class))
            })
        };
        let library = self.classes.library().library();
        let name = class.internal_name(self.classes);
        let record = match record_of(name) {
            Some(record) => record,
            None => library.require_beside(self.classes.types(), name)?,
        };
        let supertypes = |source: SourceClasses<'_>| library.supertypes(&record, source);
        Ok(self.classes.with_records(&record_of, supertypes)?)
    }

    fn add_dependencies(&self, class: ClassId, on: ClassType) -> Result<(), LibraryError> {
        let dependencies = self.source_supertypes(on)?;
        self.dependencies(class).borrow_mut().extend(dependencies);
        Ok(())
    }

    /// Add the classes that enclose the direct supertype `parent`, which qualify its name
    /// whether or not the clause spells them (JLS 25 §8.1.4).
    fn add_enclosing_dependencies(
        &self,
        class: ClassId,
        parent: ClassType,
    ) -> Result<(), LibraryError> {
        // The record of a source class needs its supertypes.
        if let ClassType::Source(parent) = parent {
            let mut enclosing = self.classes.outer(parent);
            while let Some(outer) = enclosing {
                self.add_dependencies(class, ClassType::Source(outer))?;
                enclosing = self.classes.outer(outer);
            }
            return Ok(());
        }
        let record = self.classes.record(parent)?;
        // The JDK is in no class of a program.
        if record.origin == Origin::Jdk {
            return Ok(());
        }
        let entries = &record.inner_classes;
        let outer_of = |name: &str| {
            let entry = entries.iter().find(|it| it.class == name)?;
            entry.outer.as_deref()
        };
        let enclosing = std::iter::successors(outer_of(&record.name), |name| outer_of(name));
        // A damaged file can have a cycle of entries.
        for outer in enclosing.take(entries.len()) {
            self.add_dependencies(class, self.classes.class_type(outer)?)?;
        }
        Ok(())
    }

    /// `class` itself if the source declares it, else the source classes that its class
    /// file and those of its supertypes name as supertypes.
    fn source_supertypes(&self, class: ClassType) -> Result<Vec<ClassId>, LibraryError> {
        if let ClassType::Source(class) = class {
            return Ok(vec![class]);
        }
        let mut found = Vec::new();
        let record = self.classes.record(class)?;
        // The JDK extends no class of a program.
        if record.origin == Origin::Jdk {
            return Ok(found);
        }
        let library = self.classes.library().library();
        let mut known: FxHashSet<String> = FxHashSet::default();
        known.insert(JAVA_LANG_OBJECT.to_owned());
        let named_by = |record: &ClassFileRecord| -> Vec<String> {
            direct_supertypes(record).map(str::to_owned).collect()
        };
        let mut open = named_by(record);
        while let Some(name) = open.pop() {
            if let Some(class) = self.classes.find(&name) {
                found.push(class);
            } else if known.insert(name.clone()) {
                let record = library.require_beside(self.classes.types(), &name)?;
                if record.origin != Origin::Jdk {
                    open.extend(named_by(&record));
                }
            }
        }
        Ok(found)
    }

    /// Report the cycle that contains `class` at its first class.
    fn cycle(&self, class: ClassId) -> SemaError {
        let mut reached: Vec<ClassId> = self.reachable(class).into_iter().collect();
        reached.sort_by_key(|class| class.index());
        let on_cycle = |it: &ClassId| self.reachable(*it).contains(&class);
        let first = reached.into_iter().find(on_cycle).unwrap_or(class);
        let span = self.span_of_clauses(first);
        let message = format!(
            "{} `{}` depends on itself through its supertypes",
            self.source_classes[first.index()].noun(),
            self.classes.source_name(first)
        );
        self.error_in(first, Diagnostic::semantic(span, message).into(), false)
    }

    /// The classes on which `class` depends, as far as they are known.
    fn reachable(&self, class: ClassId) -> FxHashSet<ClassId> {
        let mut reached = FxHashSet::default();
        let mut open = vec![class];
        while let Some(class) = open.pop() {
            if !self.completion.contains(self.classes, class) {
                continue;
            }
            for &next in &*self.dependencies(class).borrow() {
                if reached.insert(next) {
                    open.push(next);
                }
            }
        }
        reached
    }

    /// The types that the clauses of `class` name. `is_provisional` is set if an import for one of
    /// them needed supertypes that are not known yet.
    fn find_parents(&self, class: ClassId, is_provisional: &Cell<bool>) -> SemaResult<Parents> {
        let mut parents = Parents::NONE;
        let source = &self.source_classes[class.index()];
        let outer = self.classes.outer(class);
        let mut bodies = Vec::new();
        if let Some(outer) = outer.filter(|_| clauses(source).next().is_some()) {
            // The members of the enclosing classes are in scope, also the inherited ones.
            let enclosing = std::iter::successors(Some(outer), |&it| self.classes.outer(it));
            let enclosing: Vec<ClassId> = enclosing.collect();
            for &class in enclosing.iter().rev() {
                self.complete(ClassType::Source(class))?;
            }
            bodies = self.classes.bodies(outer)?;
        }
        for (expected, ty) in clauses(source) {
            let group = self.completion.group.filter(|it| it.class == class);
            let parent = match group {
                Some(group) => group.superclass,
                None => self.resolve_parent(class, &bodies, ty, is_provisional)?,
            };
            let kind = self.check_parent(class, parent, expected, ty)?;
            match kind {
                Kind::Class => parents.superclass = parent,
                Kind::Interface if parents.interfaces.contains(&parent) => {
                    let message = format!("`{}` is named twice", ty.simple_name().text);
                    return Err(Diagnostic::semantic(ty.span(), message).into());
                }
                Kind::Interface => parents.interfaces.push(parent),
            }
        }
        Ok(parents)
    }

    /// The class of the type `ty` in a clause of `class`. `is_provisional` is set as in
    /// `find_parents`.
    fn resolve_parent(
        &self,
        class: ClassId,
        bodies: &[Body<'_>],
        ty: &ClassTypeSyntax,
        is_provisional: &Cell<bool>,
    ) -> SemaResult<ClassType> {
        let unit = &self.scopes[self.source_classes[class.index()].unit];
        let header = Header {
            headers: self,
            class,
            // An import that is provisional for one name does not concern the next one.
            is_provisional: &Cell::new(false),
        };
        let scope = Scope::in_header(self.classes, unit, Some(header), class, bodies);
        let parent = scope.resolve_class(&ty.name, ty.span());
        is_provisional.set(is_provisional.get() || header.is_provisional.get());
        parent
    }

    /// Check that `class` can extend or implement `parent`, the class of `ty`. Return its kind,
    /// which must be the `expected` one.
    fn check_parent(
        &self,
        class: ClassId,
        parent: ClassType,
        expected: Option<Kind>,
        ty: &ClassTypeSyntax,
    ) -> SemaResult<Kind> {
        let span = ty.span();
        let source_name = &ty.simple_name().text;
        let refuse = |reason: &str| {
            let message = format!("`{source_name}` {reason}");
            Err(Diagnostic::semantic(span, message).into())
        };
        let record = match parent {
            // Its record needs its supertypes.
            ClassType::Source(_) => None,
            _ => Some(self.classes.record(parent)?),
        };
        let is_interface = match parent {
            ClassType::Source(source) => self.classes.is_interface(source),
            _ => record.is_some_and(|it| it.is_interface()),
        };
        let kind = match (expected, is_interface) {
            (Some(Kind::Class), true) => return refuse("is an interface"),
            (Some(Kind::Interface), false) => {
                return refuse("is a class, but an interface is expected");
            }
            (_, true) => Kind::Interface,
            (_, false) => Kind::Class,
        };
        if matches!(parent, ClassType::Source(source) if self.classes.is_final(source)) {
            return refuse("is final");
        }
        let Some(record) = record else {
            return Ok(kind);
        };
        let own_name = self.classes.internal_name(class);
        let is_permitted = record.permitted.iter().any(|it| it == own_name);
        if record.flags & ACC_FINAL != 0 {
            return refuse("is final");
        }
        if matches!(record.name.as_str(), "java/lang/Enum" | "java/lang/Record") {
            return refuse("cannot be extended directly");
        }
        if !record.permitted.is_empty() && !is_permitted {
            return refuse("is sealed and does not permit this type");
        }
        if !is_permitted {
            return Ok(kind);
        }
        let message = match kind {
            Kind::Class => format!("extending the sealed class `{source_name}` is unsupported"),
            Kind::Interface if self.classes.is_interface(class) => {
                format!("extending the sealed interface `{source_name}` is unsupported")
            }
            Kind::Interface => {
                format!("implementing the sealed interface `{source_name}` is unsupported")
            }
        };
        Err(Diagnostic::unsupported_semantic(span, message).into())
    }
}

/// Check the types in the clauses of the classes of `completion`, once the supertypes and the
/// imports of all of them are known. A class depends only on the classes that its clauses name (JLS
/// 25 §8.1.4, §9.1.3), which `resolve_headers` finds.
pub(super) fn check_clause_types(
    source_classes: &[Class],
    scopes: &[UnitScope],
    classes: &ClassTable<'_>,
    completion: &Completion,
) -> Result<(), CompileError> {
    for id in completion.classes(classes) {
        let class = &source_classes[id.index()];
        let unit = &scopes[class.unit];
        let group = completion.group.filter(|it| it.class == id);
        check_types_of(class, id, unit, classes, group).map_err(|it| it.in_unit(class.unit))?;
    }
    Ok(())
}

/// Check the types in the clauses of `class`. `group` is given for an anonymous class whose
/// superclass the qualifier of its creation decides.
fn check_types_of(
    class: &Class,
    id: ClassId,
    unit: &UnitScope,
    classes: &ClassTable<'_>,
    group: Option<Group>,
) -> SemaResult<()> {
    let parents = classes.parents(id);
    // A generic class or a type with type arguments can stand in the middle of a name.
    let mut needs_type = clauses(class).any(|(_, ty)| !ty.name.qualifier.is_empty());
    for &parent in std::iter::once(&parents.superclass).chain(&parents.interfaces) {
        // Only a class file can have a generic class. The simple name of a top-level one denotes
        // its raw type.
        if let ClassType::Library(_) = parent {
            needs_type |= classes.record(parent)?.own_inner_class().is_some();
        }
    }
    if !needs_type {
        return Ok(());
    }
    let bodies = match classes.outer(id) {
        Some(outer) => classes.bodies(outer)?,
        None => Vec::new(),
    };
    let scope = Scope::in_header(classes, unit, None, id, &bodies);
    for (_, ty) in clauses(class) {
        let has_arguments = match group {
            // The type of the qualifier can give some.
            Some(group) => classes.is_in_generic_class(group.superclass)?,
            None => scope.resolve_class_type(ty, ty.span())?.arguments != TypeArguments::None,
        };
        if has_arguments {
            let message = format!(
                "extending the inner class `{}` of a generic class is unsupported",
                ty.simple_name().text
            );
            return Err(Diagnostic::unsupported_semantic(ty.span(), message).into());
        }
    }
    Ok(())
}
