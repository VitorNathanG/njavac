//! Arguments whose primitive type the source shows. For them the erased parameters of a method can
//! tell that it is not applicable, whatever its type arguments are.

use super::MethodAnalyzer;
use crate::ast::{ExprArena, ExprId, ExprKind, UnaryOp};
use crate::sema::source_type::SourceElement;
use crate::sema::{FieldAccess, ResolvedVar};

impl MethodAnalyzer<'_, '_, '_> {
    /// Whether each of `args` has a primitive type, or is an array with primitive elements, and
    /// its form shows that type. A call does not: the type of its result depends on the selected
    /// method, which is not always the one that the specification requires.
    pub(super) fn are_evident(&self, args: &[ExprId], exprs: &ExprArena) -> bool {
        let is_primitive = |it: &ExprId| {
            let ty = self.expr_facts.expr_type(*it);
            ty.as_primitive().is_some()
                || ty
                    .as_array()
                    .is_some_and(|it| matches!(it.element(), SourceElement::Primitive(_)))
        };
        args.iter().all(is_primitive) && self.have_evident_types(args.to_vec(), exprs)
    }

    /// Whether the forms of all expressions of the list show their types.
    fn have_evident_types(&self, mut pending: Vec<ExprId>, exprs: &ExprArena) -> bool {
        while let Some(expr) = pending.pop() {
            match &exprs[expr] {
                ExprKind::IntLit(_)
                | ExprKind::LongLit(_)
                | ExprKind::FloatLit(_)
                | ExprKind::DoubleLit(_)
                | ExprKind::BoolLit(_)
                | ExprKind::CharLit(_)
                | ExprKind::Name(_)
                | ExprKind::NewArray(_)
                | ExprKind::Cast { .. }
                | ExprKind::ReferenceCast { .. }
                | ExprKind::InstanceOf { .. }
                | ExprKind::Unary {
                    op: UnaryOp::Not, ..
                }
                | ExprKind::Compare { .. }
                | ExprKind::Logical { .. } => {}
                ExprKind::Select { qualifier, .. } => {
                    match self.expr_facts.denoted_variable(expr) {
                        Some(
                            ResolvedVar::Field { access, .. }
                            | ResolvedVar::LibraryField { access, .. },
                        ) => {
                            let object = &exprs[exprs.unwrap_parens(*qualifier)];
                            if access == FieldAccess::Expression
                                && !matches!(object, ExprKind::This(_) | ExprKind::Name(_))
                            {
                                return false;
                            }
                        }
                        Some(_) => unreachable!("a selected variable is a field"),
                        // The length of an array.
                        None => pending.push(*qualifier),
                    }
                }
                ExprKind::Paren(inner)
                | ExprKind::Unary { expr: inner, .. }
                | ExprKind::Index { array: inner, .. }
                | ExprKind::Assign { target: inner, .. }
                | ExprKind::CompoundAssign { target: inner, .. }
                | ExprKind::Update { target: inner, .. } => pending.push(*inner),
                ExprKind::Binary { left, right, .. } => pending.extend([*left, *right]),
                ExprKind::Conditional {
                    then_expr,
                    else_expr,
                    ..
                } if !self.expr_facts.is_reference_kind(expr) => {
                    pending.extend([*then_expr, *else_expr]);
                }
                ExprKind::Conditional { .. }
                | ExprKind::NullLit
                | ExprKind::StringLit(_)
                | ExprKind::ClassLiteral(_)
                | ExprKind::This(_)
                | ExprKind::Super(_)
                | ExprKind::NewObject(_)
                | ExprKind::Call { .. } => return false,
            }
        }
        true
    }
}
