//! The checked exceptions that bodies throw and catch (JLS 25 §11.2).
//!
//! The analysis of the bodies records what can throw. The check follows it, because what a `throw`
//! statement throws can depend on an assignment that comes later (§11.2.2).

use std::fmt;
use std::ops::Range;

use super::ConstructorId;
use super::member::Members;
use super::throws::{Knowledge, Thrown, is_checked, is_permitted, is_subclass};
use crate::ast::CatchClause;
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::source_type::{ClassId, ClassType, SourceType, any_holds, known_if};
use crate::span::Span;
use crate::types::ClassTable;

/// The code that one `throws` clause, or its absence, applies to.
#[derive(Clone, Copy)]
pub(super) enum Code {
    /// The static initializers of a class that is not anonymous. They throw nothing.
    StaticInitializers,
    /// The instance initializers of such a class. Each constructor must permit what they throw.
    InstanceInitializers,
    /// The static initializers of an anonymous class. Their expressions can throw everything
    /// (JLS 25 §11.2.3). A `throw` statement needs a `try` statement or a clause around it
    /// (§14.18).
    AnonymousStaticInitializers,
    /// The instance initializers of an anonymous class, whose constructor declares what they throw.
    AnonymousInstanceInitializers,
    Constructor(ConstructorId),
    /// The method at this position among those of the class.
    Method(usize),
}

/// A checked exception that code can throw.
pub(super) struct Throw {
    pub(super) exception: Thrown,
    pub(super) span: Span,
    pub(super) thrower: Thrower,
}

/// What throws an exception.
#[derive(PartialEq, Eq)]
pub(super) enum Thrower {
    /// A call or creation of the member with this description.
    Call(String),
    /// The creation of an object of an anonymous class, because of its instance initializers.
    InstanceInitializer,
    /// A `throw` statement.
    Statement,
}

impl fmt::Display for Thrower {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Thrower::Call(member) => f.write_str(member),
            Thrower::InstanceInitializer => f.write_str("an initializer of the class body"),
            Thrower::Statement => f.write_str("`throw`"),
        }
    }
}

/// Identity of a `catch` clause of the analyzed top-level class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HandlerId(usize);

/// A class that a clause catches and that the `try` block must be able to throw.
struct Demand {
    class: SourceType,
    name: String,
    span: Span,
}

pub(super) struct Handler {
    caught: Vec<ClassType>,
    demands: Vec<Demand>,
    /// Whether an assignment has the parameter as its target, so that it is not effectively final.
    is_assigned: bool,
    /// The exceptions of the `try` block that the clause can catch, once they are known.
    arriving: Vec<Thrown>,
}

impl Handler {
    /// `caught` has the classes that `clause` names.
    pub(super) fn new(
        classes: &ClassTable<'_>,
        clause: &CatchClause,
        caught: Vec<ClassType>,
    ) -> SemaResult<Self> {
        let mut demands = Vec::new();
        for (ty, &class) in clause.classes.iter().zip(&caught) {
            let is_common = matches!(
                class.internal_name(classes),
                "java/lang/Exception" | "java/lang/Throwable"
            );
            let class = SourceType::erased(class);
            if !is_common && is_checked(classes, class)? {
                demands.push(Demand {
                    class,
                    name: ty.simple_name().text.clone().into_string(),
                    span: ty.span(),
                });
            }
        }
        Ok(Self {
            caught,
            demands,
            is_assigned: false,
            arriving: Vec::new(),
        })
    }

    /// Require that a `try` block, which can throw the checked exceptions `thrown`, can throw
    /// what the clause catches (JLS 25 §11.2.3).
    fn require_thrown(&self, classes: &ClassTable<'_>, thrown: &[Thrown]) -> SemaResult<()> {
        for Demand { class, name, span } in &self.demands {
            let (class, span) = (*class, *span);
            let mut is_thrown = Ok(false);
            for &exception in thrown {
                let is_related = if is_subclass(classes, exception.class, class)? {
                    known_if(exception.knowledge != Knowledge::Perhaps, true)
                } else {
                    exception.is_above(classes, class)?
                };
                is_thrown = any_holds([is_thrown, is_related]);
            }
            if is_thrown.is_err() {
                let message = format!(
                    "a `catch` clause for `{name}` is unsupported here, because a thrown type is not known"
                );
                return Err(Diagnostic::unsupported_semantic(span, message).into());
            }
            if is_thrown == Ok(false) {
                let message = format!("the `try` block never throws `{name}`");
                return Err(Diagnostic::semantic(span, message).into());
            }
        }
        Ok(())
    }

    /// Find which of the exceptions `uncaught` arrive at the clause. Remove those that no later
    /// clause can catch.
    fn take_caught(
        &mut self,
        classes: &ClassTable<'_>,
        uncaught: &mut Vec<Thrown>,
    ) -> SemaResult<()> {
        let mut remaining = Vec::with_capacity(uncaught.len());
        for mut exception in uncaught.iter().copied() {
            let mut is_caught = false;
            for class in self.caught.iter().map(|&it| SourceType::erased(it)) {
                if is_subclass(classes, exception.class, class)? {
                    self.arriving.push(exception);
                    is_caught = true;
                } else {
                    match exception.is_above(classes, class)? {
                        Ok(true) => self.arriving.push(Thrown::exact(class)),
                        Ok(false) => {}
                        // Another subclass can be the one that is thrown.
                        Err(_) => {
                            self.arriving.push(Thrown::perhaps(class));
                            exception = exception.after_subclass();
                        }
                    }
                }
            }
            if !is_caught {
                remaining.push(exception);
            }
        }
        *uncaught = remaining;
        Ok(())
    }
}

/// A point of the analyzed code. The code of a class inside a body is between the points of that
/// body, where the class is declared.
enum Event {
    Begin(ClassId, Code),
    End,
    Throw(Throw),
    /// A `throw` statement whose operand is the parameter of the clause `handler`. It throws
    /// `declared`, which follows from the type of the parameter, if the clause assigns that.
    Rethrow {
        handler: HandlerId,
        declared: Thrown,
        span: Span,
    },
    /// The start of a `try` block with the `catch` clauses at these positions, if any.
    Try(Range<usize>),
    /// The end of that block. The blocks of the clauses follow.
    EndTry,
    /// The start of a `try` block with a `finally` clause.
    TryFinally,
    /// The end of that block. The `finally` block follows.
    Finally,
    /// The end of a `finally` block, which can complete normally or not.
    EndFinally {
        completes: bool,
    },
    /// The start of an anonymous class, whose type is named at this position.
    AnonymousClass(ClassId, Span),
    EndAnonymousClass,
}

/// What the bodies of one top-level class throw and catch, in the order of the analysis.
#[derive(Default)]
pub(super) struct ExceptionEvents {
    events: Vec<Event>,
    handlers: Vec<Handler>,
}

impl ExceptionEvents {
    pub(super) fn begin(&mut self, class: ClassId, code: Code) {
        self.events.push(Event::Begin(class, code));
    }

    pub(super) fn end(&mut self) {
        self.events.push(Event::End);
    }

    pub(super) fn throw(&mut self, throw: Throw) {
        self.events.push(Event::Throw(throw));
    }

    pub(super) fn rethrow(&mut self, handler: HandlerId, declared: Thrown, span: Span) {
        self.events.push(Event::Rethrow {
            handler,
            declared,
            span,
        });
    }

    /// Begin a `try` block with these `catch` clauses. Return their identities.
    pub(super) fn begin_try(
        &mut self,
        handlers: Vec<Handler>,
    ) -> impl Iterator<Item = HandlerId> + use<> {
        let start = self.handlers.len();
        self.handlers.extend(handlers);
        let handlers = start..self.handlers.len();
        self.events.push(Event::Try(handlers.clone()));
        handlers.map(HandlerId)
    }

    pub(super) fn end_try(&mut self) {
        self.events.push(Event::EndTry);
    }

    /// Begin a `try` block with a `finally` clause.
    pub(super) fn begin_try_finally(&mut self) {
        self.events.push(Event::TryFinally);
    }

    pub(super) fn begin_finally(&mut self) {
        self.events.push(Event::Finally);
    }

    pub(super) fn end_finally(&mut self, completes: bool) {
        self.events.push(Event::EndFinally { completes });
    }

    pub(super) fn begin_anonymous_class(&mut self, class: ClassId, name: Span) {
        self.events.push(Event::AnonymousClass(class, name));
    }

    pub(super) fn end_anonymous_class(&mut self) {
        self.events.push(Event::EndAnonymousClass);
    }

    /// Record an assignment to the parameter of a clause.
    pub(super) fn assign_parameter(&mut self, handler: HandlerId) {
        self.handlers[handler.0].is_assigned = true;
    }

    /// Check that a `try` statement catches each recorded exception or a `throws` clause permits
    /// it, and that each `catch` clause can catch something (JLS 25 §11.2.3). Return what the
    /// instance initializers of each anonymous class throw. No event remains.
    pub(super) fn check(
        &mut self,
        members: Members<'_>,
    ) -> SemaResult<Vec<(ClassId, Vec<Thrown>)>> {
        let mut check = Check {
            members,
            handlers: &mut self.handlers,
            levels: Vec::new(),
            delayed: Vec::new(),
            anonymous: Vec::new(),
        };
        for event in self.events.drain(..) {
            check.visit(event)?;
        }
        let anonymous = check.anonymous;
        self.handlers.clear();
        Ok(anonymous)
    }
}

/// What an exception meets on its way out of the code.
enum Level {
    /// The start of code with its own `throws` clause or without one.
    Code(ClassId, Code),
    /// The `catch` clauses at these positions, if any, and the exceptions of their `try` block.
    Catch {
        handlers: Range<usize>,
        thrown: Vec<Thrown>,
    },
    /// A `finally` clause, and the exceptions of its `try` block.
    Finally(Vec<Throw>),
    /// An anonymous class, and the exceptions of its instance initializers.
    AnonymousClass {
        class: ClassId,
        name: Span,
        thrown: Vec<Thrown>,
    },
}

/// Whether a `throws` clause permits `code` of `class` to throw `exception`.
fn permits(
    members: Members<'_>,
    class: ClassId,
    code: Code,
    exception: SourceType,
) -> SemaResult<bool> {
    let headers = &members.of(class).headers;
    let headers = match code {
        Code::StaticInitializers
        | Code::AnonymousStaticInitializers
        | Code::AnonymousInstanceInitializers => return Ok(false),
        Code::InstanceInitializers => headers.constructors(),
        Code::Constructor(ConstructorId(position)) => &headers.constructors()[position..=position],
        Code::Method(position) => &headers.methods()[position..=position],
    };
    let mut is_permitted_by_all = true;
    for header in headers {
        is_permitted_by_all &= is_permitted(members.classes, exception, &header.exceptions)?;
    }
    Ok(is_permitted_by_all)
}

struct Check<'e, 'c> {
    members: Members<'c>,
    handlers: &'e mut [Handler],
    /// Those around the current event, from the outermost on.
    levels: Vec<Level>,
    /// The exceptions of the `try` blocks whose `finally` block contains the current event. They
    /// only leave the statement if that block can complete normally.
    delayed: Vec<Vec<Throw>>,
    anonymous: Vec<(ClassId, Vec<Thrown>)>,
}

impl Check<'_, '_> {
    fn visit(&mut self, event: Event) -> SemaResult<()> {
        match event {
            Event::Begin(class, code) => self.levels.push(Level::Code(class, code)),
            Event::End => {
                self.levels.pop();
            }
            Event::Throw(throw) => self.throw(throw)?,
            Event::Rethrow {
                handler,
                declared,
                span,
            } => self.rethrow(handler, declared, span)?,
            Event::Try(handlers) => self.levels.push(Level::Catch {
                handlers,
                thrown: Vec::new(),
            }),
            Event::EndTry => self.end_try()?,
            Event::TryFinally => self.levels.push(Level::Finally(Vec::new())),
            Event::Finally => {
                let Some(Level::Finally(thrown)) = self.levels.pop() else {
                    unreachable!("the block has a `finally` clause");
                };
                self.delayed.push(thrown);
            }
            Event::EndFinally { completes } => {
                let thrown = self.delayed.pop().expect("the `try` block ended");
                if completes {
                    for throw in thrown {
                        self.throw(throw)?;
                    }
                }
            }
            Event::AnonymousClass(class, name) => self.levels.push(Level::AnonymousClass {
                class,
                name,
                thrown: Vec::new(),
            }),
            Event::EndAnonymousClass => self.end_anonymous_class()?,
        }
        Ok(())
    }

    /// Pass an exception outward to the code that catches or permits it.
    fn throw(&mut self, mut throw: Throw) -> SemaResult<()> {
        let classes = self.members.classes;
        let mut levels = self.levels.iter_mut().rev();
        let (class, code) = loop {
            match levels.next().expect("the code belongs to a class") {
                Level::Catch { handlers, thrown } => {
                    if !thrown.contains(&throw.exception) {
                        thrown.push(throw.exception);
                    }
                    let handlers = &self.handlers[handlers.clone()];
                    for &caught in handlers.iter().flat_map(|it| &it.caught) {
                        let caught = SourceType::erased(caught);
                        if is_subclass(classes, throw.exception.class, caught)? {
                            return Ok(());
                        }
                        if is_subclass(classes, caught, throw.exception.class)? {
                            throw.exception = throw.exception.after_subclass();
                        }
                    }
                }
                Level::Finally(thrown) => {
                    thrown.push(throw);
                    return Ok(());
                }
                &mut Level::Code(class, code) => break (class, code),
                Level::AnonymousClass { .. } => unreachable!("the class has only code in bodies"),
            }
        };
        let Throw {
            exception,
            span,
            thrower,
        } = throw;
        let is_reported = match code {
            // A `try` statement permits the exception if it cannot throw it (§14.18). The creation
            // of an object does not throw it (§11.2.1). Whether other code in the statement
            // throws it is not checked.
            Code::AnonymousStaticInitializers if thrower == Thrower::Statement => {
                let mut is_reported = false;
                for level in levels {
                    is_reported |= match *level {
                        Level::Catch { .. } | Level::Finally(_) => true,
                        Level::Code(class, code) => {
                            permits(self.members, class, code, exception.class)?
                        }
                        Level::AnonymousClass { .. } => false,
                    };
                }
                is_reported
            }
            Code::AnonymousStaticInitializers => true,
            Code::AnonymousInstanceInitializers => {
                let Some(Level::AnonymousClass { thrown, .. }) = levels.next() else {
                    unreachable!("the initializers are those of an anonymous class");
                };
                thrown.push(exception);
                // The constructor declares the exceptions, so each must be known.
                exception.is_exact()
            }
            _ => permits(self.members, class, code, exception.class)?,
        };
        if is_reported {
            return Ok(());
        }
        if !exception.is_exact() {
            let message =
                format!("an exception of an unknown type thrown by {thrower} is unsupported");
            return Err(Diagnostic::unsupported_semantic(span, message).into());
        }
        let message = format!("unreported checked exception thrown by {thrower}");
        Err(Diagnostic::semantic(span, message).into())
    }

    fn rethrow(&mut self, handler: HandlerId, declared: Thrown, span: Span) -> SemaResult<()> {
        let handler = &self.handlers[handler.0];
        let thrown = if handler.is_assigned {
            vec![declared]
        } else {
            handler.arriving.clone()
        };
        for exception in thrown {
            // A clause for a subclass of a checked exception can catch an unchecked one.
            if is_checked(self.members.classes, exception.class)? {
                self.throw(Throw {
                    exception,
                    span,
                    thrower: Thrower::Statement,
                })?;
            }
        }
        Ok(())
    }

    fn end_try(&mut self) -> SemaResult<()> {
        let Some(Level::Catch { handlers, thrown }) = self.levels.pop() else {
            unreachable!("the `try` block began");
        };
        let classes = self.members.classes;
        let mut uncaught = thrown.clone();
        for handler in &mut self.handlers[handlers] {
            handler.require_thrown(classes, &thrown)?;
            handler.take_caught(classes, &mut uncaught)?;
        }
        Ok(())
    }

    /// The creation of an object throws what the instance initializers of its class throw.
    fn end_anonymous_class(&mut self) -> SemaResult<()> {
        let Some(Level::AnonymousClass {
            class,
            name,
            thrown,
        }) = self.levels.pop()
        else {
            unreachable!("the class is anonymous");
        };
        for &exception in &thrown {
            self.throw(Throw {
                exception,
                span: name,
                thrower: Thrower::InstanceInitializer,
            })?;
        }
        if !thrown.is_empty() {
            self.anonymous.push((class, thrown));
        }
        Ok(())
    }
}
