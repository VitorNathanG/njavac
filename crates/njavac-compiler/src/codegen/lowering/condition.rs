use crate::ast::{CmpOp, ExprId, ExprKind, LogOp, Stmt, UnaryOp};
use crate::sema::PrimitiveConstant;
use crate::span::Span;

use super::super::instruction::*;
use super::super::ops::*;
use super::super::stack::StackTy;
use super::super::{ClassResult, CodegenError};
use super::Gen;

impl<'m> Gen<'_, 'm> {
    /// Emit an `if` statement. If the condition is decided without code, there is only the arm
    /// that is taken, and no line for the condition.
    pub(super) fn gen_if(
        &mut self,
        stmt_span: Span,
        line: u32,
        cond: ExprId,
        then_stmt: &'m Stmt,
        else_stmt: Option<&'m Stmt>,
    ) -> ClassResult<()> {
        if let Some(taken) = self.analysis.decided_condition(cond) {
            let arm = if taken { Some(then_stmt) } else { else_stmt };
            return arm.map_or(Ok(()), |arm| self.gen_stmt(arm));
        }
        self.mark_line(line);
        let then_label = self.new_label();
        let else_label = self.new_label();
        self.gen_condition(cond, then_label, else_label, true)
            .map_err(|err| err.at(stmt_span))?;
        self.place_label(then_label);
        self.gen_stmt(then_stmt)?;
        let Some(else_stmt) = else_stmt else {
            self.place_label(else_label);
            return Ok(());
        };
        let end = self.new_label();
        self.start_else(else_label, end)
            .map_err(|err| err.at(stmt_span))?;
        self.gen_stmt(else_stmt)?;
        self.place_label(end);
        Ok(())
    }

    /// End the code for one outcome of a condition with a jump to `end`, and start that for the
    /// other outcome at `else_label`.
    pub(super) fn start_else(&mut self, else_label: Label, end: Label) -> Result<(), CodegenError> {
        self.emit_goto(end)?;
        self.place_label(else_label);
        Ok(())
    }

    /// Emit a condition that jumps to `when_true` or `when_false`. The caller places the label of
    /// the outcome `next` behind the code, so no jump to it is needed at the end. No path leads to
    /// the label of an outcome that is impossible. The operand stack stays as it is.
    pub(super) fn gen_condition(
        &mut self,
        expr: ExprId,
        when_true: Label,
        when_false: Label,
        next: bool,
    ) -> Result<(), CodegenError> {
        // The analysis can lack facts of an operand that is left out.
        if !self.emitter.is_reachable() {
            return Ok(());
        }
        if let Some(value) = self.analysis.decided_condition(expr) {
            return if value == next {
                Ok(())
            } else {
                self.emit_goto(if value { when_true } else { when_false })
            };
        }
        let other = if next { when_false } else { when_true };
        match &self.exprs[expr] {
            // An unboxed value, whatever the expression is.
            _ if self.analysis.is_unboxed(expr) => self.gen_value_branch(expr, other, !next),
            ExprKind::Paren(inner) => self.gen_condition(*inner, when_true, when_false, next),
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr: inner,
            } => self.gen_condition(*inner, when_false, when_true, !next),
            ExprKind::Logical { op, left, right } => {
                let right_label = self.new_label();
                match op {
                    LogOp::And => self.gen_condition(*left, right_label, when_false, true)?,
                    LogOp::Or => self.gen_condition(*left, when_true, right_label, false)?,
                }
                self.place_label(right_label);
                self.gen_condition(*right, when_true, when_false, next)
            }
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => {
                let then_label = self.new_label();
                let else_label = self.new_label();
                self.gen_condition(*cond, then_label, else_label, true)?;
                self.place_label(then_label);
                self.gen_condition(*then_expr, when_true, when_false, next)?;
                self.start_else(else_label, if next { when_true } else { when_false })?;
                self.gen_condition(*else_expr, when_true, when_false, next)
            }
            ExprKind::Compare { op, left, right } => {
                self.gen_compare_branch(expr, *op, *left, *right, other, !next)
            }
            _ => self.gen_value_branch(expr, other, !next),
        }
    }

    fn gen_value_branch(
        &mut self,
        expr: ExprId,
        target: Label,
        jump_when: bool,
    ) -> Result<(), CodegenError> {
        self.gen_value(expr)?;
        self.emit_cond_branch(if jump_when { IFNE } else { IFEQ }, target)
    }

    fn gen_compare_branch(
        &mut self,
        expr: ExprId,
        op: CmpOp,
        left: ExprId,
        right: ExprId,
        target: Label,
        jump_when: bool,
    ) -> Result<(), CodegenError> {
        if self.analysis.is_ref_compare(expr) {
            let left_is_null = matches!(
                self.exprs[self.exprs.unwrap_parens(left)],
                ExprKind::NullLit
            );
            let right_is_null = matches!(
                self.exprs[self.exprs.unwrap_parens(right)],
                ExprKind::NullLit
            );
            let opcode = if right_is_null {
                self.gen_value(left)?;
                ref_null_branch(op, jump_when)
            } else if left_is_null {
                self.gen_value(right)?;
                ref_null_branch(op, jump_when)
            } else {
                self.gen_value(left)?;
                self.gen_value(right)?;
                ref_acmp_branch(op, jump_when)
            };
            return self.emit_cond_branch(opcode, target);
        }
        let opcode = match self.analysis.binary_type(expr).stack() {
            StackTy::Int => {
                let right_is_zero = matches!(
                    self.analysis.expr_primitive_constant(right),
                    Some(PrimitiveConstant::Int(0) | PrimitiveConstant::Char(0))
                ) || self.analysis.decided_condition(right) == Some(false);
                if right_is_zero {
                    self.gen_value(left)?;
                    int_zero_branch(op, jump_when)
                } else {
                    self.gen_value(left)?;
                    self.gen_value(right)?;
                    int_icmp_branch(op, jump_when)
                }
            }
            StackTy::Long => {
                self.gen_value(left)?;
                self.gen_value(right)?;
                self.emit_op(LCMP)?;
                int_zero_branch(op, jump_when)
            }
            StackTy::Float => {
                self.gen_value(left)?;
                self.gen_value(right)?;
                self.emit_op(if matches!(op, CmpOp::Lt | CmpOp::Le) {
                    FCMPG
                } else {
                    FCMPL
                })?;
                int_zero_branch(op, jump_when)
            }
            StackTy::Double => {
                self.gen_value(left)?;
                self.gen_value(right)?;
                self.emit_op(if matches!(op, CmpOp::Lt | CmpOp::Le) {
                    DCMPG
                } else {
                    DCMPL
                })?;
                int_zero_branch(op, jump_when)
            }
        };
        self.emit_cond_branch(opcode, target)
    }

    /// Emit a `boolean` operator whose value is not decided without code as `0` or `1` on the
    /// operand stack.
    pub(super) fn gen_bool_value(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        if let ExprKind::Logical { left, right, .. } = &self.exprs[expr]
            && self.analysis.decided_condition(*left).is_some()
        {
            return self.gen_value(*right);
        }
        let true_label = self.new_label();
        let false_label = self.new_label();
        let end = self.new_label();
        self.gen_condition(expr, true_label, false_label, true)?;
        self.place_label(true_label);
        self.emit_op(ICONST_1)?;
        self.start_else(false_label, end)?;
        self.emit_op(ICONST_0)?;
        self.place_label(end);
        Ok(())
    }
}
