//! Resources of `try` statements (JLS 25 §14.20.3).

use crate::ast::{ExprArena, ExprId, Name, Resource, TryResource};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::JAVA_LANG_AUTO_CLOSEABLE;
use crate::span::Span;

use super::super::conversion::is_below_by_path;
use super::super::subtyping::is_reference_subtype;
use super::super::{ClosedResource, ResolvedVar};
use super::MethodAnalyzer;
use super::attribution::{MethodQualifier, ResultUse};
use super::type_variables::MemberKind;
use crate::source_type::{SourceType, UpperType};

impl<'m> MethodAnalyzer<'_, '_, 'm> {
    /// Validate a `try` statement with a resource. Return whether it can complete normally.
    #[inline(never)]
    pub(super) fn validate_try_resource(
        &mut self,
        statement: &'m TryResource,
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        self.enter_scope();
        let ty = match &statement.resource {
            Resource::Declaration(decl) => {
                self.validate_local_decl(decl, exprs)?;
                let local = self.expr_facts.declared_locals[statement.id.0 as usize];
                self.local_type(local.expect("the resource is declared"))
            }
            Resource::Variable(expr) => self.validate_expr_value(*expr, exprs)?,
        };
        let span = match statement.resource {
            Resource::Declaration(_) => statement.span,
            Resource::Variable(expr) => exprs.span(expr),
        };
        // The captures of its initializer do not count for the call on a declared variable.
        let types = self.class.classes.types();
        let is_declared = matches!(statement.resource, Resource::Declaration(_));
        let around = is_declared.then(|| types.start_expression());
        self.validate_close(statement, ty, span, exprs)?;
        if let Some(around) = around {
            types.end_expression(around);
        }
        if let Resource::Variable(expr) = statement.resource {
            self.require_final_resource(expr, span)?;
        }
        // Without a `catch` clause, this is a `try` block for `throw` statements, too (§14.18).
        let _ = self.expr_facts.exceptions.begin_try(Vec::new());
        let completes = self.validate_block(&statement.block, exprs)?;
        self.expr_facts.exceptions.end_try();
        self.exit_scope();
        Ok(completes)
    }

    /// Resolve the implicit call of `close()` on a resource of type `ty`.
    fn validate_close(
        &mut self,
        statement: &TryResource,
        ty: SourceType,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        let classes = self.class.classes;
        let closeable = UpperType::erased(classes.class_type(JAVA_LANG_AUTO_CLOSEABLE)?);
        let upper = classes.upper(ty);
        if !ty.is_reference() || !is_reference_subtype(classes, upper, closeable)? {
            let name = ty.source_name(classes);
            // The type need not have a method `close()` then.
            if ty.is_reference() && is_below_by_path(classes, ty, closeable.ty())? != Ok(false) {
                let message = format!(
                    "a resource of type `{name}`, which only a lower bound can make an `AutoCloseable`, is unsupported"
                );
                return Err(Diagnostic::unsupported_semantic(span, message).into());
            }
            let message = format!("a resource of type `{name}` is not an `AutoCloseable`");
            return Err(Diagnostic::semantic(span, message).into());
        }
        let name = Name {
            text: "close".into(),
            can_name_type: true,
            span,
        };
        self.require_accessible_type(upper, &name)?;
        self.require_no_private_member(ty, &name, MemberKind::Method)?;
        self.refuse_other_class(ty, &name)?;
        let (call, _) = self.resolve_method_call(
            MethodQualifier::Expression(ty),
            &name,
            &[],
            exprs,
            ResultUse::Discarded,
        )?;
        let closed = ClosedResource {
            ty: ty.erasure(self.class.classes),
            call,
        };
        self.expr_facts
            .statements
            .closed_resources
            .insert(statement.id, closed);
        Ok(())
    }

    /// Require that the variable `expr`, which is a resource, is `final` if it is a field.
    fn require_final_resource(&self, expr: ExprId, span: Span) -> SemaResult<()> {
        let is_final_field = match self.expr_facts.variable(expr) {
            // Whether a local is effectively final depends on all of its assignments.
            Some(ResolvedVar::Local(_)) => return Ok(()),
            Some(ResolvedVar::Field(it)) => self.field_facts(it.field).is_final,
            None => unreachable!("the resource is a variable"),
        };
        if is_final_field {
            return Ok(());
        }
        let message = "a field that is a resource must be `final`";
        Err(Diagnostic::semantic(span, message).into())
    }
}
