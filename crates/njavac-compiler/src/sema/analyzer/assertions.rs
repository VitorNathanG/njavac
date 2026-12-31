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
        if let Some(message) = message {
            self.validate_expr_value(message, exprs)?;
            self.leave_unchecked(message, exprs)?;
        }
        if !self.is_omitted && self.expr_facts.assertion_has_code(condition) {
            self.live_assertion.get_or_insert(span);
        }
        Ok(())
    }
}
