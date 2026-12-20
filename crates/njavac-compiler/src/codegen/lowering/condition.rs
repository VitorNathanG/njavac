use crate::ast::{CmpOp, ExprId, ExprKind, LogOp, Stmt, StmtKind};
use crate::diagnostic::CompileResult;
use crate::sema::{Analysis, BooleanFlow, PrimitiveConstant};
use crate::span::Span;

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::*;
use super::super::stack::StackTy;
use super::Gen;

impl Gen<'_> {
    /// Lower an `if` statement directly to conditional branches and target
    /// labels. A code-free condition emits only the taken arm with no condition
    /// line and no branch. A statically decided runtime condition (such as
    /// `(1 / 0 == 0) && false`) evaluates the condition for side effects and
    /// drops the unreachable arm. An absent or code-free `else` arm emits no
    /// trailing `goto`.
    pub(super) fn gen_if(
        &mut self,
        stmt_span: Span,
        line: u32,
        cond: ExprId,
        then_b: &[Stmt],
        else_b: Option<&[Stmt]>,
    ) -> CompileResult<()> {
        let flow = self.analysis.boolean_flow(cond);
        if let Some(taken) = flow.code_free() {
            let arm = if taken { Some(then_b) } else { else_b };
            for stmt in arm.unwrap_or(&[]) {
                self.gen_stmt(stmt)?;
            }
            return Ok(());
        }

        self.mark_line(line);
        match flow {
            BooleanFlow::Always(true) => {
                self.gen_branch(cond, None, false)
                    .map_err(|err| err.into_diagnostic(stmt_span))?;
                for stmt in then_b {
                    self.gen_stmt(stmt)?;
                }
            }
            BooleanFlow::Always(false) => {
                self.gen_branch(cond, None, true)
                    .map_err(|err| err.into_diagnostic(stmt_span))?;
                if let Some(els) = else_b {
                    for stmt in els {
                        self.gen_stmt(stmt)?;
                    }
                }
            }
            BooleanFlow::Dynamic => {
                if let Some(els) = else_b.filter(|els| stmts_emit_code(els, self.analysis)) {
                    let else_label = self.new_label();
                    let end_label = self.new_label();
                    self.gen_branch(cond, Some(else_label), false)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                    for stmt in then_b {
                        self.gen_stmt(stmt)?;
                    }
                    self.emit_goto(end_label)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                    self.install_stmt_entry(stmt_span);
                    self.place_label_with_frame(else_label);
                    for stmt in els {
                        self.gen_stmt(stmt)?;
                    }
                    self.install_stmt_exit(stmt_span);
                    self.place_label_with_frame(end_label);
                } else {
                    let end_label = self.new_label();
                    self.gen_branch(cond, Some(end_label), false)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                    for stmt in then_b {
                        self.gen_stmt(stmt)?;
                    }
                    self.install_stmt_exit(stmt_span);
                    self.place_label_with_frame(end_label);
                }
            }
            BooleanFlow::CodeFree(_) => unreachable!("handled above"),
        }
        Ok(())
    }

    /// Lower `expr` as control flow: jump to `target` when `expr` evaluates to
    /// `jump_when`, and fall through otherwise. `target` is `None` only when
    /// `jump_when` is statically unreachable for `expr`. Preserves the operand
    /// stack at both `target` and fallthrough.
    fn gen_branch(
        &mut self,
        expr: ExprId,
        target: Option<Label>,
        jump_when: bool,
    ) -> Result<(), CodegenError> {
        if let Some(value) = self.analysis.boolean_flow(expr).code_free() {
            if value == jump_when {
                let target = target.expect("unreachable boolean outcome emitted a branch");
                self.emit_goto(target)?;
            }
            return Ok(());
        }
        match &self.exprs[expr] {
            ExprKind::Paren(inner) => self.gen_branch(*inner, target, jump_when),
            ExprKind::Not(inner) => self.gen_branch(*inner, target, !jump_when),
            ExprKind::Logical { op, left, right } => {
                let left_flow = self.analysis.boolean_flow(*left);
                let (short_circuit, right_reachable) = match op {
                    LogOp::And => (false, left_flow.when_true()),
                    LogOp::Or => (true, left_flow.when_false()),
                };
                if jump_when == short_circuit || !right_reachable {
                    self.gen_branch(*left, target, jump_when)?;
                    if right_reachable {
                        self.gen_branch(*right, target, jump_when)?;
                    }
                } else {
                    let fallthrough = self.new_label();
                    self.gen_branch(*left, Some(fallthrough), short_circuit)?;
                    self.gen_branch(*right, target, jump_when)?;
                    self.place_label_with_frame(fallthrough);
                }
                Ok(())
            }
            ExprKind::Compare { op, left, right } => {
                let target = target.expect("unreachable boolean outcome emitted a branch");
                self.gen_compare_branch(expr, *op, *left, *right, target, jump_when)
            }
            _ => {
                let target = target.expect("unreachable boolean outcome emitted a branch");
                self.gen_value(expr)?;
                self.emit_cond_branch(if jump_when { IFNE } else { IFEQ }, target)
            }
        }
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
        let facts = self.analysis.binary(expr);
        let opcode = match facts.promoted_type().stack() {
            StackTy::Int => {
                let right_is_zero = matches!(
                    self.analysis.expr_constant(right),
                    Some(PrimitiveConstant::Int(0))
                ) || self.analysis.boolean_flow(right).code_free()
                    == Some(false);
                if right_is_zero {
                    self.gen_converted_operand(left, facts.left())?;
                    int_zero_branch(op, jump_when)
                } else {
                    self.gen_converted_operand(left, facts.left())?;
                    self.gen_converted_operand(right, facts.right())?;
                    int_icmp_branch(op, jump_when)
                }
            }
            StackTy::Long => {
                self.gen_converted_operand(left, facts.left())?;
                self.gen_converted_operand(right, facts.right())?;
                self.emit_op(LCMP)?;
                int_zero_branch(op, jump_when)
            }
            StackTy::Float => {
                self.gen_converted_operand(left, facts.left())?;
                self.gen_converted_operand(right, facts.right())?;
                self.emit_op(if matches!(op, CmpOp::Lt | CmpOp::Le) {
                    FCMPG
                } else {
                    FCMPL
                })?;
                int_zero_branch(op, jump_when)
            }
            StackTy::Double => {
                self.gen_converted_operand(left, facts.left())?;
                self.gen_converted_operand(right, facts.right())?;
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

    /// Materialize a non-code-free boolean expression (`Compare`, `Not`, or
    /// `Logical`) as `0` or `1` on top of the current operand stack (empty or live).
    pub(super) fn gen_bool_value(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        let flow = self.analysis.boolean_flow(expr);
        debug_assert!(
            flow.code_free().is_none(),
            "code-free boolean reached gen_bool_value"
        );
        if let ExprKind::Logical { op, left, right } = &self.exprs[expr]
            && self.analysis.boolean_flow(*left).code_free() == Some(*op == LogOp::And)
        {
            return self.gen_value(*right);
        }

        match flow {
            BooleanFlow::Always(false) => {
                self.gen_branch(expr, None, true)?;
                self.emit_op(ICONST_0)
            }
            BooleanFlow::Always(true) => {
                self.gen_branch(expr, None, false)?;
                self.emit_op(ICONST_1)
            }
            BooleanFlow::Dynamic => {
                let base_stack = self.emitter.stack_snapshot();
                let false_label = self.new_label();
                let merge_label = self.new_label();
                self.gen_branch(expr, Some(false_label), false)?;
                self.emit_op(ICONST_1)?;
                self.emit_goto(merge_label)?;
                self.emitter.restore_stack(base_stack);
                self.place_label_with_frame(false_label);
                self.emit_op(ICONST_0)?;
                self.place_label_with_frame(merge_label);
                Ok(())
            }
            BooleanFlow::CodeFree(_) => unreachable!("checked above"),
        }
    }
}

/// Whether lowering `stmts` emits at least one bytecode instruction. Used to
/// omit trailing `goto` jumps around empty or dead `else` blocks while keeping
/// runtime side-effecting conditions such as `else { if ((1 / 0 == 0) && false) {} }`.
fn stmts_emit_code(stmts: &[Stmt], analysis: &Analysis) -> bool {
    stmts.iter().any(|stmt| match &stmt.kind {
        StmtKind::LocalDecl { init: None, .. } => false,
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => match analysis.boolean_flow(*cond).code_free() {
            Some(true) => stmts_emit_code(&then_branch.stmts, analysis),
            Some(false) => else_branch
                .as_ref()
                .is_some_and(|body| stmts_emit_code(&body.stmts, analysis)),
            None => true,
        },
        _ => true,
    })
}
