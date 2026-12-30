//! The superclasses and superinterfaces of the source classes (JLS 25 §8.1.4, §8.1.5,
//! §9.1.3).

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use super::scope::{Scope, UnitScope};
use crate::ast::{Class, QualifiedName};
use crate::diagnostic::{CompileError, Diagnostic, SemaError, SemaResult};
use crate::fxhash::FxHashSet;
use crate::library::{
    ACC_FINAL, Body, ClassFileRecord, Kind, LibraryError, Origin, SourceClasses, Supertype,
    direct_supertypes,
};
use crate::sema::completion::Completion;
use crate::source_type::{ClassId, ClassType, JAVA_LANG_OBJECT};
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
    /// The first error in a clause that another one needs.
    error: RefCell<Option<CompileError>>,
    /// The classes in whose clause an import needed a hierarchy that was not known yet.
    unsure: RefCell<FxHashSet<ClassId>>,
    /// Whether the current attempt met such an import.
    is_undecided: Cell<bool>,
    /// The number of imports whose hierarchy is being resolved, each for the one before.
    import_depth: Cell<u32>,
}

/// A clause of `class` that is being resolved.
#[derive(Clone, Copy)]
pub(super) struct Header<'a> {
    headers: &'a Headers<'a>,
    class: ClassId,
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
    pub(super) fn known_supertypes(
        self,
        class: ClassType,
    ) -> Result<Option<Vec<Supertype>>, LibraryError> {
        let headers = self.headers;
        let depth = headers.import_depth.get();
        headers.import_depth.set(depth + 1);
        let known = match headers.complete(class) {
            Ok(()) => Ok(None),
            Err(SemaError::Source(_)) => headers.known_supertypes(class).map(Some),
            Err(SemaError::Library(error)) => Err(*error),
        };
        headers.import_depth.set(depth);
        // An error in a clause is found again when its own class is resolved.
        headers.error.take();
        let known = known?;
        if known.is_some() {
            headers.unsure.borrow_mut().insert(self.class);
            headers.is_undecided.set(true);
        }
        Ok(known)
    }

    /// Check that the lookup of an import by name, which gave no class, did not miss one. A
    /// class that is found in another scope could be the wrong one (JLS 25 §6.4.1).
    pub(super) fn require_known_imports(self) -> SemaResult<()> {
        let headers = self.headers;
        if headers.unsure.borrow().contains(&self.class) {
            Err(headers.undecided(self.class))
        } else {
            Ok(())
        }
    }
}

/// The names in the clauses of `class`, each with the kind of type that it must name. The type
/// before the body of an anonymous class can have both kinds.
fn clauses(class: &Class) -> impl Iterator<Item = (Option<Kind>, &QualifiedName)> {
    let of_superclass = (!class.is_anonymous()).then_some(Kind::Class);
    let superclass = class
        .superclass
        .iter()
        .map(move |name| (of_superclass, name));
    let interfaces = class.interfaces.iter();
    let interfaces = interfaces.map(|name| (Some(Kind::Interface), name));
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
        error: RefCell::default(),
        unsure: RefCell::default(),
        is_undecided: Cell::new(false),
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

    /// Resolve the clauses of `open`. A class that is undecided waits for the others. If all
    /// of them wait, they are resolved with what is known and checked at the end.
    fn resolve_all(&self, mut open: Vec<ClassId>) -> Result<(), CompileError> {
        while !open.is_empty() {
            let mut waiting = Vec::new();
            for &class in &open {
                if !self.attempt(class)? {
                    waiting.push(class);
                }
            }
            if waiting.len() == open.len() {
                self.accept_unsure(&waiting)?;
            }
            open = waiting;
        }
        self.check_unsure()
    }

    /// Resolve clauses of `waiting` with what is known. None of them sees the result of
    /// another one, which would depend on the order of the source files.
    fn accept_unsure(&self, waiting: &[ClassId]) -> Result<(), CompileError> {
        let mut found = Vec::new();
        let mut first_error = None;
        for &class in waiting {
            if self.state(class) != State::Open {
                continue;
            }
            match self.find(class) {
                Ok(parents) => {
                    let is_unsure = self.unsure.borrow_mut().remove(&class);
                    let dependencies = self.dependencies(class).take();
                    found.push((class, parents, dependencies, is_unsure));
                }
                Err(error) => {
                    let known = self.error.take();
                    first_error.get_or_insert(known.unwrap_or_else(|| self.error_of(class, error)));
                }
            }
        }
        if let Some(error) = first_error.filter(|_| found.is_empty()) {
            return Err(error);
        }
        for (class, parents, dependencies, is_unsure) in found {
            if is_unsure {
                self.unsure.borrow_mut().insert(class);
            }
            self.dependencies(class).replace(dependencies);
            self.store(class, parents);
        }
        Ok(())
    }

    /// Resolve the clauses of `class` and those that they need, unless they are undecided. An
    /// error is not certain then, because a name can have another meaning later.
    fn attempt(&self, class: ClassId) -> Result<bool, CompileError> {
        self.is_undecided.set(false);
        let Err(error) = self.complete(ClassType::Source(class)) else {
            return Ok(true);
        };
        let known = self.error.take();
        if self.is_undecided.get() {
            Ok(false)
        } else {
            Err(known.unwrap_or_else(|| self.error_of(class, error)))
        }
    }

    /// Check the clauses that were resolved with a part of a hierarchy, now that all are
    /// known.
    fn check_unsure(&self) -> Result<(), CompileError> {
        let mut unsure: Vec<ClassId> = self.unsure.take().into_iter().collect();
        unsure.sort_by_key(|class| class.index());
        for class in unsure {
            let found = self.find_parents(class);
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

    /// The first name in the clauses of `class`, or the name of a class without clauses.
    fn span_of_clauses(&self, class: ClassId) -> Span {
        let class = &self.source_classes[class.index()];
        clauses(class)
            .next()
            .map_or(class.name_span, |(_, name)| name.span())
    }

    fn error_of(&self, class: ClassId, error: SemaError) -> CompileError {
        error.in_unit(self.source_classes[class.index()].unit)
    }

    /// Keep an error in `class`, which can be in another unit than the clause that needs
    /// it.
    fn error_in(&self, class: ClassId, error: SemaError) -> SemaError {
        let mut first = self.error.borrow_mut();
        first.get_or_insert_with(|| self.error_of(class, error.clone()));
        error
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
        let mut names = clauses(&self.source_classes[class.index()]);
        if names.next().is_some() && self.import_depth.get() > 1 {
            self.is_undecided.set(true);
            return Err(self.undecided(class));
        }
        let parents = self.find(class)?;
        if self.unsure.borrow_mut().remove(&class) {
            self.dependencies(class).take();
            return Err(self.error_in(class, self.undecided(class)));
        }
        self.store(class, parents);
        Ok(())
    }

    /// The types that the clauses of the open class `class` name. The class stays open.
    fn find(&self, class: ClassId) -> SemaResult<Parents> {
        self.set_state(class, State::InProgress);
        let parents = self.find_parents(class).and_then(|parents| {
            for &parent in std::iter::once(&parents.superclass).chain(&parents.interfaces) {
                self.add_dependencies(class, parent)?;
                self.add_enclosing_dependencies(class, parent)?;
            }
            Ok(parents)
        });
        self.set_state(class, State::Open);
        parents.map_err(|error| {
            self.unsure.borrow_mut().remove(&class);
            self.dependencies(class).take();
            self.error_in(class, error)
        })
    }

    fn store(&self, class: ClassId, parents: Parents) {
        if parents != Parents::NONE {
            self.classes.set_parents(class, parents);
        }
        self.set_state(class, State::Resolved);
    }

    fn known_supertypes(&self, class: ClassType) -> Result<Vec<Supertype>, LibraryError> {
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
                Err(SemaError::Source(_)) => {}
                Err(SemaError::Library(error)) => return Err(*error),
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
            None => library.require(name)?,
        };
        let supertypes = |source: SourceClasses<'_>| library.supertypes(&record, source);
        self.classes.with_records(&record_of, supertypes)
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
            let outer = self.classes.class_type(outer)?;
            // A class file does not mean a local class.
            let source = outer.as_source();
            if !source.is_some_and(|it| self.classes.is_in_local(it)) {
                self.add_dependencies(class, outer)?;
            }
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
        let named_by = |record: &ClassFileRecord| -> Vec<(String, String)> {
            let names = direct_supertypes(record);
            names
                .map(|it| (record.name.clone(), it.to_owned()))
                .collect()
        };
        let mut open = named_by(record);
        while let Some((subtype, name)) = open.pop() {
            if let Some(class) = self.classes.find(&name) {
                if self.classes.is_in_local(class) {
                    return Err(library.local_supertype(&subtype, &name));
                }
                found.push(class);
            } else if known.insert(name.clone()) {
                let record = library.require(&name)?;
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
        self.error_in(first, Diagnostic::semantic(span, message).into())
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

    fn find_parents(&self, class: ClassId) -> SemaResult<Parents> {
        let mut parents = Parents::NONE;
        let mut is_unsure = false;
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
        for (expected, name) in clauses(source) {
            // An import that was undecided for one name does not concern the next one.
            is_unsure |= self.unsure.borrow_mut().remove(&class);
            let group = self.completion.group.filter(|it| it.class == class);
            let parent = match group {
                Some(group) => group.superclass,
                None => self.resolve_parent(class, &bodies, name)?,
            };
            let kind = self.check_parent(class, parent, expected, name)?;
            match kind {
                Kind::Class => parents.superclass = parent,
                Kind::Interface if parents.interfaces.contains(&parent) => {
                    let message = format!("`{}` is named twice", name.name.text);
                    return Err(Diagnostic::semantic(name.span(), message).into());
                }
                Kind::Interface => parents.interfaces.push(parent),
            }
        }
        if is_unsure {
            self.unsure.borrow_mut().insert(class);
        }
        Ok(parents)
    }

    /// The type that `name` in a clause of `class` names.
    fn resolve_parent(
        &self,
        class: ClassId,
        bodies: &[Body<'_>],
        name: &QualifiedName,
    ) -> SemaResult<ClassType> {
        let unit = &self.scopes[self.source_classes[class.index()].unit];
        let header = Header {
            headers: self,
            class,
        };
        let scope = Scope::in_header(self.classes, unit, header, class, bodies);
        scope.resolve_class(name, name.span())
    }

    /// Check that `class` can extend or implement `parent`, called `name`. Return its kind,
    /// which must be the `expected` one.
    fn check_parent(
        &self,
        class: ClassId,
        parent: ClassType,
        expected: Option<Kind>,
        name: &QualifiedName,
    ) -> SemaResult<Kind> {
        let span = name.span();
        let source_name = &name.name.text;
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
        let property = if is_permitted {
            "sealed"
        } else if record.is_generic() || self.classes.is_in_generic_class(parent)? {
            "generic"
        } else {
            return Ok(kind);
        };
        let message = match kind {
            Kind::Class => format!("extending the {property} class `{source_name}` is unsupported"),
            Kind::Interface if self.classes.is_interface(class) => {
                format!("extending the {property} interface `{source_name}` is unsupported")
            }
            Kind::Interface => {
                format!("implementing the {property} interface `{source_name}` is unsupported")
            }
        };
        Err(Diagnostic::unsupported_semantic(span, message).into())
    }
}
