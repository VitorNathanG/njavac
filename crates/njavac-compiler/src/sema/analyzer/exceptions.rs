//! Exceptions that the analyzed code throws and catches (JLS 25 §11.2, §14.18, §14.20).

use crate::ast::{CatchClause, ExprArena, ExprId, ExprKind, Stmt, Synchronized};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::JAVA_LANG_THROWABLE;
use crate::source_type::{ClassType, SourceType, UpperType, any_holds, known_if};
use crate::span::Span;
use crate::types::Type;

use super::super::conversion::{Context, Holder};
use super::super::subtyping::{is_class_subtype, least_upper_bound};
use super::super::throws::{
    Knowledge, Thrown, is_checked, is_permitted, is_subclass, is_throwable, resolve_exception,
};
use super::super::{Finality, LocalId, ResolvedVar, UseConversion};
use super::{DaDuState, Jump, LocalBitSet, MethodAnalyzer, Permitted, intersect};

/// A `try` block that is being analyzed.
pub(super) struct TryBlock {
    /// The variables that the block assigns.
    pub(super) assigned: LocalBitSet,
    clauses: Clauses,
}

/// What follows a `try` block.
enum Clauses {
    Catch {
        /// The classes that the clauses catch.
        caught: Vec<ClassType>,
        /// The types of the checked exceptions that the block can throw.
        thrown: Vec<Thrown>,
    },
    Finally(Finally),
}

/// The ways out of a block with a `finally` clause. They only leave the statement if the
/// `finally` block can complete normally, and with the assignments of that block.
pub(super) struct Finally {
    /// The number of control targets around the statement.
    control_depth: usize,
    pub(super) jumps: Vec<(Jump, DaDuState)>,
    /// The `return` statements before which not every blank `final` field is assigned.
    pub(super) returns: Vec<(Span, DaDuState)>,
    /// The checked exceptions, each with the first expression that throws it and its name.
    exceptions: Vec<(Thrown, Span, String)>,
}

impl Finally {
    /// Whether the block contains the statement of the entry `target` of the control stack.
    pub(super) fn contains(&self, target: usize) -> bool {
        target >= self.control_depth
    }
}

/// The innermost block with a `finally` clause.
pub(super) fn innermost_finally(try_blocks: &mut [TryBlock]) -> Option<&mut Finally> {
    try_blocks
        .iter_mut()
        .rev()
        .find_map(|it| match &mut it.clauses {
            Clauses::Finally(finally) => Some(finally),
            Clauses::Catch { .. } => None,
        })
}

/// A `catch` clause whose block is being analyzed.
pub(super) struct Handler<'m> {
    clause: &'m CatchClause,
    parameter: LocalId,
    /// Whether the clause assigns the parameter, once that is known.
    is_assigned: Option<bool>,
    /// The types of the checked exceptions that `throw` throws, if its operand is the parameter and
    /// that is `final` or effectively final.
    rethrown: Vec<Thrown>,
}

impl Handler<'_> {
    /// Whether `local` is the parameter of the clause.
    pub(super) fn is_for(&self, local: LocalId) -> bool {
        self.parameter == local
    }

    pub(super) fn rethrown(&self) -> &[Thrown] {
        &self.rethrown
    }
}

impl<'m> MethodAnalyzer<'_, '_, 'm> {
    /// Outside `validate_stmt_with_label`, whose stack frame repeats for nested statements.
    #[inline(never)]
    pub(super) fn validate_throw(
        &mut self,
        expr: ExprId,
        statement: Span,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        let value = self.validate_expr_value(expr, exprs)?;
        let classes = self.class.classes;
        let throwable = SourceType::erased(classes.class_type(JAVA_LANG_THROWABLE)?);
        let has_class = is_throwable(classes, classes.upper(value))?;
        if !has_class {
            let context = Context::Assignment(None, Holder::None);
            if !value.is_reference()
                || self
                    .convert(value, throwable, context, expr, exprs)?
                    .is_none()
            {
                let message = "the thrown value is not a `Throwable`";
                return Err(Diagnostic::semantic(exprs.span(expr), message).into());
            }
            // The conversion casts the object.
            self.take(expr, Type::object(), exprs)?;
        } else if self.leave_unchecked(expr, exprs)? {
            // An object that can lack the class of its type is checked only as a `Throwable`.
            let cast = UseConversion::Cast(throwable.erasure(classes));
            self.expr_facts.record_use_conversion(expr, cast);
        }
        let thrown = if !has_class {
            // Only a path through a lower bound makes it a `Throwable`. The bound on that path is
            // not looked up, so the value counts as any `Throwable`.
            vec![Thrown::exact(throwable)]
        } else if let Some(rethrown) = self.rethrown(expr, exprs) {
            rethrown
        } else {
            Vec::from_iter(Thrown::of_value(self.class.classes, value))
        };
        for exception in thrown {
            self.check_exception(exception, statement, &"`throw`")?;
        }
        Ok(())
    }

    /// Validate a `synchronized` statement. Return whether it can complete normally.
    #[inline(never)]
    pub(super) fn validate_synchronized(
        &mut self,
        statement: &'m Synchronized,
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        let ty = self.validate_expr_value(statement.object, exprs)?;
        if !ty.is_reference() {
            let message = "`synchronized` requires a value of a reference type";
            return Err(Diagnostic::semantic(exprs.span(statement.object), message).into());
        }
        self.leave_unchecked(statement.object, exprs)?;
        // The code catches and throws values of this type.
        self.class.classes.class_type(JAVA_LANG_THROWABLE)?;
        self.validate_block(&statement.block, exprs)
    }

    /// The checked exceptions of `throw expr`, if `expr` is an exception parameter that is
    /// `final` or effectively final (JLS 25 §11.2.2).
    fn rethrown(&mut self, expr: ExprId, exprs: &ExprArena) -> Option<Vec<Thrown>> {
        let inner = exprs.unwrap_parens(expr);
        let ExprKind::Name(name) = &exprs[inner] else {
            return None;
        };
        let local = match self.expr_facts.variables[inner.index()]? {
            ResolvedVar::Local(local) => local,
            // A local class can only use it if it is `final` or effectively final.
            ResolvedVar::Outer(id) => {
                return self.expr_facts.captures.variable(id).rethrown.clone();
            }
            ResolvedVar::Field { .. } | ResolvedVar::Accessed(_) => return None,
        };
        let handler = self.handlers.iter_mut().find(|it| it.parameter == local)?;
        let is_final = self.locals[local.0].finality != Finality::Mutable
            || !*handler
                .is_assigned
                .get_or_insert_with(|| exprs.assigns(&handler.clause.block_exprs, &name.text));
        is_final.then(|| handler.rethrown.clone())
    }

    /// Record that the analyzed code can throw `exception`, and check that a `try` statement
    /// catches it or a `throws` clause permits it (JLS 25 §11.2.3).
    pub(super) fn check_exception(
        &mut self,
        mut exception: Thrown,
        span: Span,
        thrower: &dyn std::fmt::Display,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        if !is_checked(classes, exception.class)? {
            return Ok(());
        }
        for block in self.try_blocks.iter_mut().rev() {
            match &mut block.clauses {
                Clauses::Catch { caught, thrown } => {
                    if !thrown.contains(&exception) {
                        thrown.push(exception);
                    }
                    for &caught in &*caught {
                        let caught = SourceType::erased(caught);
                        if is_subclass(classes, exception.class, caught)? {
                            return Ok(());
                        }
                        if is_subclass(classes, caught, exception.class)? {
                            exception = exception.after_subclass();
                        }
                    }
                }
                Clauses::Finally(finally) => {
                    if !finally.exceptions.iter().any(|it| it.0 == exception) {
                        let thrower = thrower.to_string();
                        finally.exceptions.push((exception, span, thrower));
                    }
                    return Ok(());
                }
            }
        }
        let is_reported = match self.permitted {
            Permitted::Clause(clause) => is_permitted(classes, exception.class, clause)?,
            Permitted::Constructors(headers) => {
                let mut is_reported = true;
                for header in headers {
                    is_reported &= is_permitted(classes, exception.class, &header.exceptions)?;
                }
                is_reported
            }
            // The constructor declares the exceptions, so each must be known.
            Permitted::All(thrown) => {
                thrown.borrow_mut().push(exception);
                exception.is_exact()
            }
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

    /// Validate a `try` statement with `catch` clauses. Return whether it can complete normally.
    #[inline(never)]
    pub(super) fn validate_try(
        &mut self,
        block: &'m [Stmt],
        catches: &'m [CatchClause],
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        let clauses = self.resolve_caught(catches)?;
        let entered = Clauses::Catch {
            caught: clauses.concat(),
            thrown: Vec::new(),
        };
        let (mut completes, before_catch, left) = self.validate_try_block(block, entered, exprs)?;
        let Clauses::Catch { thrown, .. } = left else {
            unreachable!("the block has `catch` clauses");
        };

        let mut uncaught = thrown.clone();
        for (clause, caught) in catches.iter().zip(clauses) {
            self.require_thrown(clause, &caught, &thrown)?;
            let rethrown = self.take_caught(&mut uncaught, &caught)?;
            let after = std::mem::replace(&mut self.flow, before_catch.clone());
            completes |= self.validate_catch(clause, caught, rethrown, exprs)?;
            self.flow = intersect(after, &self.flow);
        }
        Ok(completes)
    }

    /// Validate a `try` statement with a `finally` clause. Return whether it can complete
    /// normally.
    #[inline(never)]
    pub(super) fn validate_finally(
        &mut self,
        block: &'m [Stmt],
        finally: &'m [Stmt],
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        // The handler of the block names the class.
        self.class.classes.class_type(JAVA_LANG_THROWABLE)?;
        let entered = Clauses::Finally(Finally {
            control_depth: self.control_stack.len(),
            jumps: Vec::new(),
            returns: Vec::new(),
            exceptions: Vec::new(),
        });
        let jumps_around = std::mem::take(&mut self.jumps);
        let (block_completes, before_finally, left) =
            self.validate_try_block(block, entered, exprs)?;
        let jumps_of_block = std::mem::replace(&mut self.jumps, jumps_around);
        let Clauses::Finally(left) = left else {
            unreachable!("the block has a `finally` clause");
        };
        let after_block = std::mem::replace(&mut self.flow, before_finally);
        if !self.validate_block(finally, exprs)? {
            return Ok(false);
        }

        self.jumps.add_all(jumps_of_block);
        let after_finally = self.flow.clone();
        for (exception, span, thrower) in left.exceptions {
            self.check_exception(exception, span, &thrower)?;
        }
        for (jump, state) in left.jumps {
            self.forward_jump(jump, state.followed_by(&after_finally));
        }
        for (span, state) in left.returns {
            self.flow = state.followed_by(&after_finally);
            self.validate_return_state(span)?;
        }
        self.flow = after_block.followed_by(&after_finally);
        Ok(block_completes)
    }

    /// Validate the block of a `try` statement. Return whether it can complete normally, the
    /// state before each clause, and the clauses with what the block can throw.
    fn validate_try_block(
        &mut self,
        block: &'m [Stmt],
        clauses: Clauses,
        exprs: &ExprArena,
    ) -> SemaResult<(bool, DaDuState, Clauses)> {
        let mut before_clause = self.flow.clone();
        self.try_blocks.push(TryBlock {
            assigned: LocalBitSet::default(),
            clauses,
        });
        let completes = self.validate_block(block, exprs)?;
        let block = self.try_blocks.pop().expect("the block was entered");

        // An exception can leave the block after any of its assignments.
        before_clause.du.remove_all(&block.assigned);
        if let Some(outer) = self.try_blocks.last_mut() {
            outer.assigned.insert_all(&block.assigned);
        }
        Ok((completes, before_clause, block.clauses))
    }

    /// Validate the block of a `catch` clause for the classes `caught`.
    fn validate_catch(
        &mut self,
        clause: &'m CatchClause,
        caught: Vec<ClassType>,
        rethrown: Vec<Thrown>,
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        let ty = self.exception_parameter_type(clause, &caught)?;
        let finality = if clause.is_final || caught.len() > 1 {
            Finality::NonBlankFinal
        } else {
            Finality::Mutable
        };
        self.enter_scope();
        let parameter = self.declare(&clause.name, ty, finality)?;
        self.expr_facts.record_local(clause.id, parameter.id);
        self.caught_classes.insert(clause.id, caught);
        self.initialize_local(parameter);
        self.handlers.push(Handler {
            clause,
            parameter: parameter.id,
            is_assigned: None,
            rethrown,
        });
        let completes = self.validate_block(&clause.block, exprs)?;
        self.handlers.pop();
        self.exit_scope();
        Ok(completes)
    }

    /// The classes that each clause catches. No clause may name a class that is a subclass of
    /// another one of the clause, or that an earlier clause catches.
    fn resolve_caught(&self, catches: &[CatchClause]) -> SemaResult<Vec<Vec<ClassType>>> {
        let classes = self.class.classes;
        let mut clauses: Vec<Vec<ClassType>> = Vec::with_capacity(catches.len());
        for clause in catches {
            let mut caught = Vec::with_capacity(clause.classes.len());
            for name in &clause.classes {
                let class = resolve_exception(name, self.scope)?;
                for &earlier in clauses.iter().flatten() {
                    if is_class_subtype(classes, class, earlier)? {
                        let message = format!("`{}` has already been caught", name.name.text);
                        return Err(Diagnostic::semantic(name.span(), message).into());
                    }
                }
                for &other in &caught {
                    if is_class_subtype(classes, class, other)?
                        || is_class_subtype(classes, other, class)?
                    {
                        return Err(Diagnostic::semantic(
                            name.span(),
                            "the alternatives of a `catch` clause cannot be subclasses of each other",
                        )
                        .into());
                    }
                }
                caught.push(class);
            }
            clauses.push(caught);
        }
        Ok(clauses)
    }

    /// Require that a `try` block, which can throw the checked exceptions `thrown`, can throw
    /// what `clause` catches (JLS 25 §11.2.3).
    fn require_thrown(
        &self,
        clause: &CatchClause,
        caught: &[ClassType],
        thrown: &[Thrown],
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        for (name, &class) in clause.classes.iter().zip(caught) {
            let is_common = matches!(
                class.internal_name(classes),
                "java/lang/Exception" | "java/lang/Throwable"
            );
            let class = SourceType::erased(class);
            if is_common || !is_checked(classes, class)? {
                continue;
            }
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
                let (name, span) = (&name.name.text, name.span());
                let message = format!(
                    "a `catch` clause for `{name}` is unsupported here, because a thrown type is not known"
                );
                return Err(Diagnostic::unsupported_semantic(span, message).into());
            }
            if is_thrown == Ok(false) {
                let message = format!("the `try` block never throws `{}`", name.name.text);
                return Err(Diagnostic::semantic(name.span(), message).into());
            }
        }
        Ok(())
    }

    /// The checked exceptions of `uncaught` that arrive at a clause for the classes `caught`.
    /// Remove those that no later clause can catch.
    fn take_caught(
        &self,
        uncaught: &mut Vec<Thrown>,
        caught: &[ClassType],
    ) -> SemaResult<Vec<Thrown>> {
        let classes = self.class.classes;
        let mut arriving = Vec::new();
        let mut remaining = Vec::with_capacity(uncaught.len());
        for mut exception in uncaught.iter().copied() {
            let mut is_caught = false;
            for class in caught.iter().map(|&it| SourceType::erased(it)) {
                if is_subclass(classes, exception.class, class)? {
                    arriving.push(exception);
                    is_caught = true;
                } else {
                    match exception.is_above(classes, class)? {
                        Ok(true) => arriving.push(Thrown::exact(class)),
                        Ok(false) => {}
                        // Another subclass can be the one that is thrown.
                        Err(_) => {
                            arriving.push(Thrown::perhaps(class));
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
        Ok(arriving)
    }

    /// The least upper bound of the classes of a clause (JLS 25 §14.20).
    fn exception_parameter_type(
        &self,
        clause: &CatchClause,
        caught: &[ClassType],
    ) -> SemaResult<SourceType> {
        if let [class] = *caught {
            return Ok(SourceType::erased(class));
        }
        let types: Vec<_> = caught.iter().map(|&it| UpperType::erased(it)).collect();
        let bound = least_upper_bound(self.class.classes, &types)?;
        bound.map(UpperType::ty).ok_or_else(|| {
            let message =
                "a clause for exceptions whose common superclass is not accessible is unsupported";
            Diagnostic::unsupported_semantic(clause.name.span, message).into()
        })
    }
}
