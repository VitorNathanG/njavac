//! Exceptions that the analyzed code throws and catches (JLS 25 §11.2, §14.18, §14.20).

use crate::ast::{CatchClause, ClassType, ExprArena, ExprId, ExprKind, Stmt, Type};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::span::Span;

use super::super::library_member::{is_checked, is_permitted, is_throwable};
use super::super::subtyping::{common_superclass, is_class_subtype};
use super::super::{Finality, LocalId, resolve_exception};
use super::{LocalBitSet, MethodAnalyzer, Permitted, intersect};

/// A `try` block that is being analyzed.
pub(super) struct TryBlock {
    /// The classes that the `catch` clauses catch.
    caught: Vec<ClassType>,
    /// The checked exception classes that the block can throw.
    thrown: Vec<ClassType>,
    /// The variables that the block assigns.
    pub(super) assigned: LocalBitSet,
}

/// A `catch` clause whose block is being analyzed.
pub(super) struct Handler<'m> {
    clause: &'m CatchClause,
    parameter: LocalId,
    /// Whether the clause assigns the parameter, once that is known.
    is_assigned: Option<bool>,
    /// The checked exception classes that `throw` throws, if its operand is the parameter and
    /// that is `final` or effectively final.
    rethrown: Vec<ClassType>,
}

impl<'m> MethodAnalyzer<'_, '_, 'm> {
    /// Outside `validate_stmt_with_label`, whose stack frame repeats for nested statements.
    #[inline(never)]
    pub(super) fn validate_throw(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        let ty = self.validate_expr_value(expr, span, exprs)?;
        if !is_throwable(self.class.classes, ty)? {
            return Err(Diagnostic::semantic(span, "the thrown value is not a `Throwable`").into());
        }
        let thrown = match (self.rethrown(expr, exprs), ty) {
            (Some(rethrown), _) => rethrown,
            (None, Type::Class(class)) => vec![class],
            (None, _) => Vec::new(),
        };
        for exception in thrown {
            self.check_exception(exception, span, &"`throw`")?;
        }
        Ok(())
    }

    /// The checked exceptions of `throw expr`, if `expr` is an exception parameter that is
    /// `final` or effectively final (JLS 25 §11.2.2).
    fn rethrown(&mut self, expr: ExprId, exprs: &ExprArena) -> Option<Vec<ClassType>> {
        let ExprKind::Name(name) = &exprs[exprs.unwrap_parens(expr)] else {
            return None;
        };
        let local = self.lookup_local(&name.text)?.id;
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
        exception: ClassType,
        span: Span,
        thrower: &dyn std::fmt::Display,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        if !is_checked(classes, exception)? {
            return Ok(());
        }
        for block in self.try_blocks.iter_mut().rev() {
            if !block.thrown.contains(&exception) {
                block.thrown.push(exception);
            }
            for &caught in &block.caught {
                if is_class_subtype(classes, exception, caught)? {
                    return Ok(());
                }
            }
        }
        let is_reported = match self.permitted {
            Permitted::Clause(clause) => is_permitted(classes, exception, clause)?,
            Permitted::Constructors(headers) => {
                let mut is_reported = true;
                for header in headers {
                    is_reported &= is_permitted(classes, exception, &header.exceptions)?;
                }
                is_reported
            }
        };
        if is_reported {
            return Ok(());
        }
        let message = format!("unreported checked exception thrown by {thrower}");
        Err(Diagnostic::semantic(span, message).into())
    }

    /// Validate a `try` statement. Return whether it can complete normally.
    #[inline(never)]
    pub(super) fn validate_try(
        &mut self,
        block: &'m [Stmt],
        catches: &'m [CatchClause],
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        let clauses = self.resolve_caught(catches)?;
        let mut before_catch = self.flow.clone();
        self.try_blocks.push(TryBlock {
            caught: clauses.concat(),
            thrown: Vec::new(),
            assigned: LocalBitSet::default(),
        });
        let mut completes = self.validate_block(block, exprs)?;
        let block = self.try_blocks.pop().expect("the block was entered");

        // An exception can leave the block after any of its assignments.
        before_catch.du.remove_all(&block.assigned);
        if let Some(outer) = self.try_blocks.last_mut() {
            outer.assigned.insert_all(&block.assigned);
        }

        let mut uncaught = block.thrown.clone();
        for (clause, caught) in catches.iter().zip(clauses) {
            self.require_thrown(clause, &caught, &block.thrown)?;
            let rethrown = self.take_caught(&mut uncaught, &caught)?;
            let after = std::mem::replace(&mut self.flow, before_catch.clone());
            completes |= self.validate_catch(clause, caught, rethrown, exprs)?;
            self.flow = intersect(after, &self.flow);
        }
        Ok(completes)
    }

    /// Validate the block of a `catch` clause for the classes `caught`.
    fn validate_catch(
        &mut self,
        clause: &'m CatchClause,
        caught: Vec<ClassType>,
        rethrown: Vec<ClassType>,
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
        self.mark_local_assigned(parameter);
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
                let class = resolve_exception(name, self.class.scope)?;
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
        thrown: &[ClassType],
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        for (name, &class) in clause.classes.iter().zip(caught) {
            let is_common = matches!(
                class.internal_name(classes),
                "java/lang/Exception" | "java/lang/Throwable"
            );
            if is_common || !is_checked(classes, class)? {
                continue;
            }
            let mut is_thrown = false;
            for &exception in thrown {
                is_thrown |= is_class_subtype(classes, exception, class)?
                    || is_class_subtype(classes, class, exception)?;
            }
            if !is_thrown {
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
        uncaught: &mut Vec<ClassType>,
        caught: &[ClassType],
    ) -> SemaResult<Vec<ClassType>> {
        let classes = self.class.classes;
        let mut arriving = Vec::new();
        let mut remaining = Vec::with_capacity(uncaught.len());
        for &exception in &*uncaught {
            let mut is_caught = false;
            for &class in caught {
                if is_class_subtype(classes, exception, class)? {
                    arriving.push(exception);
                    is_caught = true;
                } else if is_class_subtype(classes, class, exception)? {
                    arriving.push(class);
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
    ) -> SemaResult<Type> {
        if let [class] = *caught {
            return Ok(Type::Class(class));
        }
        let bound = common_superclass(self.class.classes, caught)?;
        let bound = bound.ok_or_else(|| {
            Diagnostic::unsupported_semantic(
                clause.name.span,
                "the common type of the caught exceptions is unsupported",
            )
        })?;
        Ok(Type::Class(bound))
    }
}
