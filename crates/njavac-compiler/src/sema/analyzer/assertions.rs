//! `assert` statements (JLS 25 §14.10).

use super::MethodAnalyzer;
use crate::ast::{ExprArena, ExprId};
use crate::diagnostic::SemaResult;
use crate::span::Span;

impl MethodAnalyzer<'_, '_, '_> {
    /// Validate `assert condition : message;`.
    #[inline(never)]
    pub(super) fn validate_assert(
        &mut self,
        condition: ExprId,
        message: Option<ExprId>,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        self.validate_condition(condition, exprs, "assertion")?;
        let has_code = self.expr_facts.assertion_has_code(condition);
        if let Some(message) = message {
            let types = self.class.classes.types();
            let around = types.start_expression();
            let ty = self.omit_if(!has_code, |analyzer| {
                analyzer.validate_expr_value(message, exprs)
            })?;
            self.take_any_object(message, ty, exprs)?;
            types.end_expression(around);
        }
        if has_code && !self.is_omitted {
            self.live_assertion.get_or_insert(span);
        }
        Ok(())
    }
}
