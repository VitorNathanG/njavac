//! The superclasses of the source classes (JLS 25 §8.1.4).

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use super::scope::{Scope, UnitScope};
use crate::ast::{Class, ClassId, ClassTable, ClassType, QualifiedName};
use crate::diagnostic::{CompileError, Diagnostic, SemaError, SemaResult};
use crate::fxhash::FxHashSet;
use crate::library::{
    ACC_FINAL, ACC_STATIC, ClassFileRecord, JAVA_LANG_OBJECT, LibraryError, Origin, Supertype,
    direct_supertypes,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Open,
    /// The `extends` clause is being resolved.
    InProgress,
    Resolved,
    /// The superclasses of all its supertypes are resolved too, without a cycle.
    Complete,
}

/// The `extends` clauses of a program. One is resolved when the name in another one or an
/// import needs the members of its class.
pub(super) struct Superclasses<'a> {
    classes: &'a ClassTable<'a>,
    source_classes: &'a [Class],
    scopes: &'a [UnitScope],
    states: Vec<Cell<State>>,
    /// The source classes on which each class directly depends (JLS 25 §8.1.4).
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

/// The `extends` clause of `class` that is being resolved.
#[derive(Clone, Copy)]
pub(super) struct Header<'a> {
    superclasses: &'a Superclasses<'a>,
    class: ClassId,
}

impl Header<'_> {
    /// Resolve what is needed to find the members of `class`, which qualifies a name in
    /// the clause.
    pub(super) fn require_qualifier(self, class: ClassType) -> SemaResult<()> {
        self.superclasses.add_dependencies(self.class, class)?;
        self.superclasses.complete(class)
    }

    /// The supertypes of `class`, whose members an import gives, if some of them are not
    /// known yet, which is possible because an import is no dependency. A class whose clause
    /// is not resolved has no superclass then.
    pub(super) fn known_supertypes(
        self,
        class: ClassType,
    ) -> Result<Option<Vec<Supertype>>, LibraryError> {
        let superclasses = self.superclasses;
        let depth = superclasses.import_depth.get();
        superclasses.import_depth.set(depth + 1);
        let known = match superclasses.complete(class) {
            Ok(()) => Ok(None),
            Err(SemaError::Source(_)) => superclasses.known_supertypes(class).map(Some),
            Err(SemaError::Library(error)) => Err(*error),
        };
        superclasses.import_depth.set(depth);
        // An error in a clause is found again when its own class is resolved.
        superclasses.error.take();
        let known = known?;
        if known.is_some() {
            superclasses.unsure.borrow_mut().insert(self.class);
            superclasses.is_undecided.set(true);
        }
        Ok(known)
    }

    /// Check that the lookup of an import by name, which gave no class, did not miss one. A
    /// class that is found in another scope could be the wrong one (JLS 25 §6.4.1).
    pub(super) fn require_known_imports(self) -> SemaResult<()> {
        let superclasses = self.superclasses;
        if superclasses.unsure.borrow().contains(&self.class) {
            Err(superclasses.undecided(self.class))
        } else {
            Ok(())
        }
    }
}

/// Resolve the superclass of each source class.
pub(super) fn resolve_superclasses(
    source_classes: &[Class],
    scopes: &[UnitScope],
    classes: &ClassTable<'_>,
) -> Result<(), CompileError> {
    if source_classes
        .iter()
        .all(|class| class.superclass.is_none())
    {
        return Ok(());
    }
    let superclasses = Superclasses {
        classes,
        source_classes,
        scopes,
        states: source_classes
            .iter()
            .map(|_| Cell::new(State::Open))
            .collect(),
        dependencies: source_classes.iter().map(|_| RefCell::default()).collect(),
        error: RefCell::default(),
        unsure: RefCell::default(),
        is_undecided: Cell::new(false),
        import_depth: Cell::new(0),
    };
    let ids = source_classes.iter().map(|class| {
        let scope = Scope::outside(classes, &scopes[class.unit]);
        scope.own_class(&class.name)
    });
    superclasses.resolve_all(ids.collect())
}

impl Superclasses<'_> {
    /// Resolve the clauses of `open`. One that is undecided waits for the others. If all of
    /// them wait, they are resolved with what is known and checked at the end.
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
            if self.states[class.index()].get() != State::Open {
                continue;
            }
            match self.find(class) {
                Ok(superclass) => {
                    let is_unsure = self.unsure.borrow_mut().remove(&class);
                    let dependencies = self.dependencies[class.index()].take();
                    found.push((class, superclass, dependencies, is_unsure));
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
        for (class, superclass, dependencies, is_unsure) in found {
            if is_unsure {
                self.unsure.borrow_mut().insert(class);
            }
            self.dependencies[class.index()].replace(dependencies);
            self.store(class, superclass);
        }
        Ok(())
    }

    /// Resolve the clause of `class` and those that it needs, unless they are undecided. An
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
            let name = self.source_classes[class.index()].superclass.as_ref();
            let found = self.find_superclass(class, name.expect("the class has a clause"));
            let found = found.map_err(|error| self.error_of(class, error))?;
            if found != self.classes.superclass(class) {
                return Err(self.error_of(class, self.undecided(class)));
            }
        }
        Ok(())
    }

    fn undecided(&self, class: ClassId) -> SemaError {
        let name = self.source_classes[class.index()].superclass.as_ref();
        let span = name.expect("the class has a clause").span();
        let message = format!(
            "the superclass of `{}` depends on imports between classes whose superclasses need each other, which is unsupported",
            self.classes.source_name(class)
        );
        Diagnostic::unsupported_semantic(span, message).into()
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

    /// Resolve the superclass of each source class among `class` and its supertypes, and
    /// that of each one that they need.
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
            if self.states[class.index()].get() != State::Complete {
                self.resolve(class)?;
                path.members.insert(class);
                path.open.push((class, 0));
            }
            Ok(())
        };
        enter(&mut path, class)?;
        while let Some((class, position)) = path.open.last_mut() {
            let class = *class;
            let dependencies = &self.dependencies[class.index()];
            let next = dependencies.borrow().get(*position).copied();
            if let Some(next) = next {
                *position += 1;
                enter(&mut path, next)?;
            } else {
                self.states[class.index()].set(State::Complete);
                path.members.remove(&class);
                path.open.pop();
            }
        }
        Ok(())
    }

    fn resolve(&self, class: ClassId) -> SemaResult<()> {
        let state = &self.states[class.index()];
        match state.get() {
            State::Open => {}
            State::InProgress => return Err(self.cycle(class)),
            State::Resolved | State::Complete => return Ok(()),
        }
        // Imports of imports would take exponential time, and their classes are resolved
        // later anyway.
        if self.source_classes[class.index()].superclass.is_some() && self.import_depth.get() > 1 {
            self.is_undecided.set(true);
            return Err(self.undecided(class));
        }
        let superclass = self.find(class)?;
        if self.unsure.borrow_mut().remove(&class) {
            self.dependencies[class.index()].take();
            return Err(self.error_in(class, self.undecided(class)));
        }
        self.store(class, superclass);
        Ok(())
    }

    /// The superclass that the clause of the open class `class` names. The class stays
    /// open.
    fn find(&self, class: ClassId) -> SemaResult<ClassType> {
        let Some(name) = &self.source_classes[class.index()].superclass else {
            return Ok(ClassType::Object);
        };
        let state = &self.states[class.index()];
        state.set(State::InProgress);
        let superclass = self.find_superclass(class, name).and_then(|superclass| {
            self.add_dependencies(class, superclass)?;
            self.add_enclosing_dependencies(class, superclass)?;
            Ok(superclass)
        });
        state.set(State::Open);
        superclass.map_err(|error| {
            self.unsure.borrow_mut().remove(&class);
            self.dependencies[class.index()].take();
            self.error_in(class, error)
        })
    }

    fn store(&self, class: ClassId, superclass: ClassType) {
        if superclass != ClassType::Object {
            self.classes.set_superclass(class, superclass);
        }
        self.states[class.index()].set(State::Resolved);
    }

    fn known_supertypes(&self, class: ClassType) -> Result<Vec<Supertype>, LibraryError> {
        let is_open = |class: ClassId| {
            let state = self.states[class.index()].get();
            matches!(state, State::Open | State::InProgress)
        };
        let mut open = self.source_supertypes(class)?;
        let mut known: FxHashSet<ClassId> = FxHashSet::default();
        while let Some(class) = open.pop() {
            if !known.insert(class) {
                continue;
            }
            match self.resolve(class) {
                Ok(()) => open.extend(self.source_supertypes(self.classes.superclass(class))?),
                Err(SemaError::Source(_)) => {}
                Err(SemaError::Library(error)) => return Err(*error),
            }
        }
        // A cycle is reported when one of its classes is resolved.
        if known.iter().any(|it| self.reachable(*it).contains(it)) {
            return Ok(Vec::new());
        }
        let find_source = |name: &str| {
            let class = self.classes.find(name)?;
            Some(if is_open(class) {
                let flags = self.source_classes[class.index()].flags();
                let superclass = JAVA_LANG_OBJECT.to_owned();
                Arc::new(ClassFileRecord::declared(
                    name.to_owned(),
                    flags,
                    superclass,
                ))
            } else {
                Arc::clone(self.classes.source_record(class))
            })
        };
        let library = self.classes.library().library();
        let name = class.internal_name(self.classes);
        let record = match find_source(name) {
            Some(record) => record,
            None => library.require(name)?,
        };
        library.supertypes(&record, &find_source)
    }

    fn add_dependencies(&self, class: ClassId, on: ClassType) -> Result<(), LibraryError> {
        let dependencies = self.source_supertypes(on)?;
        self.dependencies[class.index()]
            .borrow_mut()
            .extend(dependencies);
        Ok(())
    }

    /// Add the classes that enclose the superclass, which qualify its name whether or not the
    /// clause spells them (JLS 25 §8.1.4).
    fn add_enclosing_dependencies(
        &self,
        class: ClassId,
        superclass: ClassType,
    ) -> Result<(), LibraryError> {
        // A source class is a top-level class, and its record needs its superclass.
        if matches!(superclass, ClassType::Source(_)) {
            return Ok(());
        }
        let Some(record) = self.classes.record(superclass)? else {
            return Ok(());
        };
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
        let Some(record) = self.classes.record(class)? else {
            return Ok(found);
        };
        // The JDK extends no class of a program.
        if record.origin == Origin::Jdk {
            return Ok(found);
        }
        let library = self.classes.library().library();
        let mut known: FxHashSet<String> = FxHashSet::default();
        known.insert(JAVA_LANG_OBJECT.to_owned());
        let mut open: Vec<String> = direct_supertypes(record).map(str::to_owned).collect();
        while let Some(name) = open.pop() {
            if let Some(class) = self.classes.find(&name) {
                found.push(class);
            } else if known.insert(name.clone()) {
                let record = library.require(&name)?;
                if record.origin != Origin::Jdk {
                    open.extend(direct_supertypes(&record).map(str::to_owned));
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
        let declaration = &self.source_classes[first.index()];
        let superclass = declaration.superclass.as_ref();
        let span = superclass.map_or(declaration.name_span, QualifiedName::span);
        let message = format!(
            "class `{}` depends on itself through its superclass",
            self.classes.source_name(first)
        );
        self.error_in(first, Diagnostic::semantic(span, message).into())
    }

    /// The classes on which `class` depends, as far as they are known.
    fn reachable(&self, class: ClassId) -> FxHashSet<ClassId> {
        let mut reached = FxHashSet::default();
        let mut open = vec![class];
        while let Some(class) = open.pop() {
            for &next in &*self.dependencies[class.index()].borrow() {
                if reached.insert(next) {
                    open.push(next);
                }
            }
        }
        reached
    }

    /// The class that the clause `extends name` of `class` names.
    fn find_superclass(&self, class: ClassId, name: &QualifiedName) -> SemaResult<ClassType> {
        let unit = &self.scopes[self.source_classes[class.index()].unit];
        let header = Header {
            superclasses: self,
            class,
        };
        let scope = Scope::in_header(self.classes, unit, header);
        let span = name.span();
        let superclass = scope.resolve_class(name, span)?;
        let source_name = &name.name.text;
        let refuse = |reason: &str| {
            let message = format!("`{source_name}` {reason}");
            Err(Diagnostic::semantic(span, message).into())
        };
        let record = match superclass {
            ClassType::Source(superclass) if self.classes.is_final(superclass) => {
                return refuse("is final");
            }
            // Its record needs its superclass.
            ClassType::Source(_) => return Ok(superclass),
            _ => self.classes.record(superclass)?,
        };
        let Some(record) = record else {
            return Ok(superclass);
        };
        let own_name = self.classes.internal_name(class);
        let is_permitted = record.permitted.iter().any(|it| it == own_name);
        if record.is_interface() {
            return refuse("is an interface");
        }
        if record.flags & ACC_FINAL != 0 {
            return refuse("is final");
        }
        if matches!(record.name.as_str(), "java/lang/Enum" | "java/lang/Record") {
            return refuse("cannot be extended directly");
        }
        if !record.permitted.is_empty() && !is_permitted {
            return refuse("is sealed and does not permit this class");
        }
        let own_entry = record.own_inner_class();
        if own_entry.is_some_and(|it| it.flags & ACC_STATIC == 0) {
            return refuse("is an inner class, which needs an enclosing instance");
        }
        let kind = if is_permitted {
            "sealed"
        } else if record.is_generic() {
            "generic"
        } else {
            return Ok(superclass);
        };
        let message = format!("extending the {kind} class `{source_name}` is unsupported");
        Err(Diagnostic::unsupported_semantic(span, message).into())
    }
}
