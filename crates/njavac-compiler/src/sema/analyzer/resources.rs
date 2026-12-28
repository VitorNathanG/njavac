//! Resources of `try` statements (JLS 25 §14.20.3) and effectively final variables (§4.12.4).

use crate::ast::{ExprArena, ExprId, Name, Resource, TryResource};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::{JAVA_LANG_AUTO_CLOSEABLE, JAVA_LANG_THROWABLE};
use crate::span::Span;

use super::super::conversion::is_below_by_path;
use super::super::subtyping::is_reference_subtype;
use super::super::{ClosedResource, Finality, ResolvedVar};
use super::attribution::{MethodQualifier, ResultUse};
use super::type_variables::MemberKind;
use super::{Assignments, MethodAnalyzer};
use crate::source_type::{SourceType, UpperType};

impl<'m> MethodAnalyzer<'_, '_, 'm> {
    /// Validate a `try` statement with a resource. Return whether it can complete normally.
    #[inline(never)]
    pub(super) fn validate_try_resource(
        &mut self,
        statement: &'m TryResource,
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        // The handler of the block names the class.
        self.class.classes.class_type(JAVA_LANG_THROWABLE)?;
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
        self.validate_close(statement, ty, span, exprs)?;
        if let Resource::Variable(expr) = statement.resource {
            self.require_final_resource(expr, span)?;
        }
        // Closing assigns nothing, so each way out of the block keeps its state.
        let completes = self.validate_block(&statement.block, exprs)?;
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
            text: "close".to_owned(),
            span,
        };
        self.require_accessible_type(upper, &name)?;
        self.require_no_private_member(ty, &name, MemberKind::Method)?;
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
        self.closed_resources.insert(statement.id, closed);
        Ok(())
    }

    /// Require that the variable `expr`, which is a resource, is `final` or effectively final.
    fn require_final_resource(&mut self, expr: ExprId, span: Span) -> SemaResult<()> {
        let is_final_field = match self.expr_facts.denoted_variable(expr) {
            Some(ResolvedVar::Local(id)) => {
                if self.locals[id.0].finality == Finality::Mutable {
                    self.effectively_final_uses.push((id, span));
                }
                return Ok(());
            }
            // Each use in a class in the scope is checked.
            Some(ResolvedVar::Outer(_)) => return Ok(()),
            Some(ResolvedVar::Field { id, .. }) => {
                self.class.fields[id.index()].finality != Finality::Mutable
            }
            Some(ResolvedVar::LibraryField { id, .. }) => {
                self.expr_facts.library_field(id).is_final
            }
            Some(ResolvedVar::Accessed(_)) | None => unreachable!("the resource is a variable"),
        };
        if is_final_field {
            return Ok(());
        }
        let message = "a field that is a resource must be `final`";
        Err(Diagnostic::semantic(span, message).into())
    }

    /// Check that the locals used as resources are effectively final, once each
    /// assignment is known.
    pub(super) fn require_effectively_final(&self) -> SemaResult<()> {
        for &(id, span) in &self.effectively_final_uses {
            if self.assignments[id.0] == Assignments::Repeated {
                let message = format!(
                    "the resource `{}` is neither `final` nor effectively final",
                    self.locals[id.0].name
                );
                return Err(Diagnostic::semantic(span, message).into());
            }
        }
        Ok(())
    }
}
