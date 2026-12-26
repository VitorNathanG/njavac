//! Expressions whose type is a captured type variable (JLS 25 §4.4, §5.1.10). They have the types
//! of the bounds, and this module knows where a type variable differs from its bound.

use super::MethodAnalyzer;
use crate::ast::{ExprArena, ExprId, Name, Visibility};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::ACC_PRIVATE;
use crate::sema::subtyping::boxed_value;
use crate::source_type::SourceType;

/// The kind of member that an expression selects.
#[derive(Clone, Copy)]
pub(super) enum MemberKind {
    Field,
    Method,
    Class,
}

impl MethodAnalyzer<'_, '_, '_> {
    /// Record that the type of `expr`, which has no parentheses around it, is a type variable.
    pub(super) fn record_variable_type(&mut self, expr: ExprId) {
        self.expr_facts.of_type_variables.insert(expr);
    }

    pub(super) fn is_of_type_variable(&self, expr: ExprId, exprs: &ExprArena) -> bool {
        let expr = exprs.unwrap_parens(expr);
        self.expr_facts.of_type_variables.contains(&expr)
    }

    /// Whether an operand of type `ty` makes `+` a string concatenation (JLS 25 §15.18.1), which a
    /// type variable with the bound `String` does not.
    pub(super) fn is_string_operand(
        &self,
        expr: ExprId,
        ty: SourceType,
        exprs: &ExprArena,
    ) -> bool {
        ty == SourceType::string() && !self.is_of_type_variable(expr, exprs)
    }

    /// Refuse `use_` of a value whose type is a type variable.
    pub(super) fn require_no_type_variable(
        &self,
        expr: ExprId,
        use_: &str,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        if !self.is_of_type_variable(expr, exprs) {
            return Ok(());
        }
        let message = format!("{use_} a value whose type is a type variable is unsupported");
        Err(Diagnostic::unsupported_semantic(exprs.span(expr), message).into())
    }

    /// Refuse an addition of an operand whose type is a type variable with the bound `String`.
    pub(super) fn require_no_string_variable(
        &self,
        operands: [(ExprId, SourceType); 2],
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        for (expr, ty) in operands {
            if self.class.classes.upper(ty).is_string() {
                self.require_no_type_variable(expr, "an addition of", exprs)?;
            }
        }
        Ok(())
    }

    /// Refuse a conditional expression without a target of which one operand has a type variable
    /// with a wrapper class as its bound, and the other one a primitive type or a wrapper class.
    /// It is a reference conditional (JLS 25 §15.25), but the reference compiler takes it as a
    /// boolean or numeric one.
    pub(super) fn require_no_wrapper_variable(
        &self,
        operands: [(ExprId, SourceType); 2],
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        let has_value = |ty: SourceType| {
            ty.as_primitive().is_some() || boxed_value(self.class.classes, ty).is_some()
        };
        if operands.iter().all(|&(_, ty)| has_value(ty)) {
            for (expr, _) in operands {
                self.require_no_type_variable(expr, "a conditional expression with", exprs)?;
            }
        }
        Ok(())
    }

    /// Refuse the selection of `name` from `qualifier`, which has the type `ty`, if this is a type
    /// variable whose bound declares a private member with the name. The type variable does not
    /// have it (JLS 25 §4.4, §4.9).
    pub(super) fn require_no_private_member(
        &self,
        qualifier: ExprId,
        ty: SourceType,
        name: &Name,
        kind: MemberKind,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        if !self.is_of_type_variable(qualifier, exprs) {
            return Ok(());
        }
        let class = self.class.classes.upper(ty).as_class();
        let Some(class) = class.and_then(|it| it.class.as_source()) else {
            return Ok(());
        };
        let members = self.class.all.of(class);
        let is_private = match kind {
            MemberKind::Field => self.class.fields[members.fields.clone()]
                .iter()
                .any(|it| it.name == name.text && it.visibility == Visibility::Private),
            MemberKind::Method => members
                .method_headers
                .iter()
                .any(|it| it.name == name.text && it.visibility == Visibility::Private),
            MemberKind::Class => {
                let member = self.class.classes.declared_member(class, &name.text);
                member.is_some_and(|it| it.flags & ACC_PRIVATE != 0)
            }
        };
        if !is_private {
            return Ok(());
        }
        let message = format!(
            "the private member `{}` of the bound of a type variable is unsupported",
            name.text
        );
        Err(Diagnostic::unsupported_semantic(name.span, message).into())
    }
}
