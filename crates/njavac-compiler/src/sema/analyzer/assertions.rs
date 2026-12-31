//! `assert` statements (JLS 25 §14.10).

use super::MethodAnalyzer;
use crate::ast::{ExprArena, ExprId};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::{JAVA_LANG_ASSERTION_ERROR, JAVA_LANG_THROWABLE};
use crate::primitive::PrimitiveType;
use crate::sema::{ASSERTIONS_DISABLED, Parameters, ResolvedInvocation};
use crate::source_type::SourceType;
use crate::span::Span;
use crate::types::Type;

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
        let mut parameters = Vec::new();
        if let Some(message) = message {
            let ty = self.validate_expr_value(message, exprs)?;
            self.leave_unchecked(message, exprs)?;
            parameters.push(message_parameter(ty));
        }

        if self
            .class
            .own_fields()
            .any(|it| it.name == ASSERTIONS_DISABLED && it.source_type.is_boolean())
        {
            let message = format!(
                "an assertion beside a `boolean` field `{ASSERTIONS_DISABLED}` is unsupported"
            );
            return Err(Diagnostic::unsupported_semantic(span, message).into());
        }
        let classes = self.class.classes;
        let error = classes.class_type(JAVA_LANG_ASSERTION_ERROR)?;
        // The code throws a value of this type.
        classes.class_type(JAVA_LANG_THROWABLE)?;
        let constructor =
            ResolvedInvocation::constructor(classes, error, Parameters::declared_only(parameters));
        self.expr_facts
            .statements
            .assertion_errors
            .insert(condition, constructor);
        if !self.is_omitted && self.expr_facts.assertion_has_code(condition) {
            self.live_assertion.get_or_insert(span);
        }
        Ok(())
    }
}

/// The parameter type of the constructor of `AssertionError` that takes a message of the type
/// `ty`.
fn message_parameter(ty: SourceType) -> Type {
    match ty {
        SourceType::Primitive(PrimitiveType::Byte | PrimitiveType::Short) => {
            PrimitiveType::Int.into()
        }
        SourceType::Primitive(ty) => ty.into(),
        _ => Type::object(),
    }
}
