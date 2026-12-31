//! Exceptions that the analyzed code throws and catches (JLS 25 §11.2, §14.18, §14.20).

use crate::ast::{CatchClause, ExprArena, ExprId, StatementId, Stmt, Synchronized};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::JAVA_LANG_THROWABLE;
use crate::source_type::{ClassType, SourceType, UpperType};
use crate::span::Span;
use crate::types::Type;

use super::super::conversion::{Context, Holder};
use super::super::exceptions::{Handler, HandlerId, Throw, Thrower};
use super::super::subtyping::{is_class_subtype, least_upper_bound};
use super::super::throws::{Thrown, is_checked, is_throwable, resolve_exception};
use super::super::{Finality, ResolvedVar, UseConversion};
use super::MethodAnalyzer;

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
        if !has_class {
            // Only a path through a lower bound makes it a `Throwable`. The bound on that path is
            // not looked up, so the value counts as any `Throwable`.
            self.record_throw(Thrown::exact(throwable), statement, || Thrower::Statement)?;
        } else if let Some(exception) = Thrown::of_value(classes, value) {
            if let Some(handler) = self.rethrown_handler(expr, exprs) {
                let events = &mut self.expr_facts.exceptions;
                events.rethrow(handler, exception, statement);
            } else {
                self.record_throw(exception, statement, || Thrower::Statement)?;
            }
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

    /// The clause whose exception parameter `expr` names. If the clause does not assign the
    /// parameter, `throw expr` throws what the clause catches (JLS 25 §11.2.2).
    fn rethrown_handler(&self, expr: ExprId, exprs: &ExprArena) -> Option<HandlerId> {
        match self.expr_facts.variables[exprs.unwrap_parens(expr).index()]? {
            ResolvedVar::Local(local) => self.expr_facts.locals[local].handler,
            ResolvedVar::Field { .. } | ResolvedVar::Accessed(_) => None,
        }
    }

    /// Record that the analyzed code can throw `exception`, if that is checked.
    pub(super) fn record_throw(
        &mut self,
        exception: Thrown,
        span: Span,
        thrower: impl FnOnce() -> Thrower,
    ) -> SemaResult<()> {
        if is_checked(self.class.classes, exception.class)? {
            self.expr_facts.exceptions.throw(Throw {
                exception,
                span,
                thrower: thrower(),
            });
        }
        Ok(())
    }

    /// Validate a `try` statement with `catch` clauses. Return whether it can complete normally.
    #[inline(never)]
    pub(super) fn validate_try(
        &mut self,
        block: &'m [Stmt],
        catches: &'m [CatchClause],
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        let classes = self.class.classes;
        let caught = self.resolve_caught(catches)?;
        let mut clauses = Vec::with_capacity(catches.len());
        for (clause, caught) in catches.iter().zip(&caught) {
            clauses.push(Handler::new(classes, clause, caught.clone())?);
        }
        let handlers = self.expr_facts.exceptions.begin_try(clauses);
        let mut completes = self.validate_block(block, exprs)?;
        self.expr_facts.exceptions.end_try();

        for ((clause, caught), handler) in catches.iter().zip(caught).zip(handlers) {
            completes |= self.validate_catch(clause, caught, handler, exprs)?;
        }
        Ok(completes)
    }

    /// Validate a `try` statement with a `finally` clause. Return whether it can complete normally.
    #[inline(never)]
    pub(super) fn validate_finally(
        &mut self,
        statement: StatementId,
        block: &'m [Stmt],
        finally: &'m [Stmt],
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        // The handler of the block names the class.
        self.class.classes.class_type(JAVA_LANG_THROWABLE)?;
        let jumps_around = std::mem::take(&mut self.jumps);
        self.expr_facts.exceptions.begin_try_finally();
        let block_completes = self.validate_block(block, exprs)?;
        let jumps_of_block = std::mem::replace(&mut self.jumps, jumps_around);
        self.expr_facts.exceptions.begin_finally();
        let completes = self.validate_block(finally, exprs)?;
        self.expr_facts.exceptions.end_finally(completes);
        if !completes {
            self.expr_facts.statements.abrupt_finally.insert(statement);
            return Ok(false);
        }

        self.jumps.add_all(jumps_of_block);
        Ok(block_completes)
    }

    /// Validate the block of a `catch` clause for the classes `caught`.
    fn validate_catch(
        &mut self,
        clause: &'m CatchClause,
        caught: Vec<ClassType>,
        handler: HandlerId,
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
        self.expr_facts.record_local(clause.id, parameter);
        self.expr_facts
            .statements
            .caught_classes
            .insert(clause.id, caught);
        self.expr_facts.locals[parameter].handler = Some(handler);
        let completes = self.validate_block(&clause.block, exprs)?;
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
            for ty in &clause.classes {
                let class = resolve_exception(ty, self.scope)?;
                for &earlier in clauses.iter().flatten() {
                    if is_class_subtype(classes, class, earlier)? {
                        let message =
                            format!("`{}` has already been caught", ty.simple_name().text);
                        return Err(Diagnostic::semantic(ty.span(), message).into());
                    }
                }
                for &other in &caught {
                    if is_class_subtype(classes, class, other)?
                        || is_class_subtype(classes, other, class)?
                    {
                        return Err(Diagnostic::semantic(
                            ty.span(),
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
