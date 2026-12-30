//! Enhanced `for` statements (JLS 25 §14.14.2).

use crate::ast::{EnhancedFor, ExprArena, ExprId, LocalDeclId};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::JAVA_LANG_ITERABLE;
use crate::span::Span;

use super::super::conversion::{Context, Holder, conversion, has_paths, is_below_by_path};
use super::super::relation::permits_other_classes;
use super::super::subtyping::{is_erased_subtype, is_of_interface, is_reference_subtype};
use super::super::{Finality, UseConversion, resolve_declared_type};
use super::{DaDuState, LoopClose, MethodAnalyzer, merge_with_opt};
use crate::source_type::{SourceType, UpperType};
use crate::types::Type;

impl<'m> MethodAnalyzer<'_, '_, 'm> {
    /// Validate a statement that can be reached. It can always complete normally.
    #[inline(never)]
    pub(super) fn validate_enhanced_for(
        &mut self,
        statement: &'m EnhancedFor,
        immediate_label: Option<&'m str>,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        let component = self.validate_iterated(statement.array, exprs)?;
        let break_active_base = self.active_vars.len();
        self.enter_scope();
        let ty = resolve_declared_type(&statement.ty, 0, self.scope)?;
        let finality = if statement.is_final {
            Finality::NonBlankFinal
        } else {
            Finality::Mutable
        };
        let local = self.declare(&statement.name, ty, finality)?;
        self.expr_facts.record_local(statement.id, local.id);
        let declared = self.declared_element(statement.array, exprs);
        let span = exprs.span(statement.array);
        self.convert_element(statement.id, declared, component, ty, span)?;
        self.initialize_local(local);

        let continue_active_base = self.active_vars.len();
        self.push_loop(immediate_label, break_active_base, continue_active_base);
        // The condition only compares the index with the length, so it assigns nothing, and the
        // state after it is the same whether it is true or false.
        let cond_when_false = self.flow.clone();
        self.validate_stmt(&statement.body, exprs, true)?;
        let after_body = std::mem::replace(&mut self.flow, DaDuState::entry());
        let mut back_edge = merge_with_opt(after_body, self.take_top_loop_continue());
        back_edge.truncate_above(continue_active_base);
        self.finalize_loop(LoopClose {
            cond_when_false,
            du_back_edge: back_edge.du,
            has_for_scope: true,
        })?;
        Ok(())
    }

    /// Validate the expression after the `:`. Returns the component type of the array.
    fn validate_iterated(&mut self, expr: ExprId, exprs: &ExprArena) -> SemaResult<SourceType> {
        let ty = self.validate_expr_value(expr, exprs)?;
        let classes = self.class.classes;
        let span = exprs.span(expr);
        // An array is a subtype of `Iterable` only by a path, which comes first (JLS 25 §14.14.2).
        if ty.is_reference() && ty != SourceType::Null && (!ty.is_array() || has_paths(classes, ty))
        {
            let iterable = classes.class_type(JAVA_LANG_ITERABLE)?;
            let is_iterable =
                is_reference_subtype(classes, classes.upper(ty), UpperType::erased(iterable))?
                    || is_below_by_path(classes, ty, SourceType::erased(iterable))? != Ok(false);
            if is_iterable {
                let message = "an enhanced `for` over an `Iterable` is unsupported";
                return Err(Diagnostic::unsupported_semantic(span, message).into());
            }
        }
        if let Some(array) = ty.as_array() {
            self.take_array(expr, array, exprs)?;
            return Ok(array.component_type());
        }
        let ty = ty.source_name(classes);
        let message = format!("cannot iterate over a value of type `{ty}`");
        Err(Diagnostic::semantic(span, message).into())
    }

    /// Record how an element of the type `source`, which has the type `declared` by the class of
    /// the array, becomes the value of the variable of the type `target`, as in an assignment.
    fn convert_element(
        &mut self,
        variable: LocalDeclId,
        declared: Type,
        source: SourceType,
        target: SourceType,
        span: Span,
    ) -> SemaResult<()> {
        let context = Context::Assignment(None, Holder::None);
        let found = conversion(self.class.classes, source, target, context)?;
        if !self.is_converted(found, source, target, span)? {
            return Err(self.not_assignable(source, target, span).into());
        }
        // Nothing checks that the elements of an array have an interface. The class of an array
        // whose elements have several bounds tells one of them, or none, and that of an array whose
        // type has a lower bound outside its bound can be any.
        let classes = self.class.classes;
        let erased = target.erasure(classes);
        let step = match found.step {
            None if source.is_reference()
                && (!is_erased_subtype(classes, declared, erased)?
                    || is_of_interface(classes, erased)
                        && permits_other_classes(classes, source)) =>
            {
                Some(UseConversion::Cast(erased))
            }
            Some(UseConversion::Unboxing { wrapper, value, .. })
                if declared != Type::Class(wrapper) =>
            {
                Some(UseConversion::Unboxing {
                    wrapper,
                    value,
                    is_checked: true,
                })
            }
            step => step,
        };
        if let Some(step) = step.filter(|it| !it.is_identity()) {
            self.element_conversions.insert(variable, step);
        }
        Ok(())
    }
}
