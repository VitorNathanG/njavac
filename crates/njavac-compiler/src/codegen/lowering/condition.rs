use crate::ast::{CmpOp, ExprId, ExprKind, ForInit, LogOp, Stmt, StmtKind, UnaryOp};
use crate::diagnostic::CompileResult;
use crate::sema::{Analysis, BooleanFlow, PrimitiveConstant};
use crate::span::Span;

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::*;
use super::super::stack::StackTy;
use super::Gen;

impl<'m> Gen<'_, 'm> {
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
        then_stmt: &'m Stmt,
        else_stmt: Option<&'m Stmt>,
    ) -> CompileResult<()> {
        let flow = self.analysis.boolean_flow(cond);
        if let Some(taken) = flow.code_free() {
            let arm = if taken { Some(then_stmt) } else { else_stmt };
            if let Some(arm) = arm {
                self.gen_stmt(arm)?;
            }
            return Ok(());
        }

        self.mark_line(line);
        match flow {
            BooleanFlow::Always(true) => {
                self.gen_branch(cond, None, false)
                    .map_err(|err| err.into_diagnostic(stmt_span))?;
                self.gen_stmt(then_stmt)?;
            }
            BooleanFlow::Always(false) => {
                self.gen_branch(cond, None, true)
                    .map_err(|err| err.into_diagnostic(stmt_span))?;
                if let Some(els) = else_stmt {
                    self.gen_stmt(els)?;
                }
            }
            BooleanFlow::Dynamic => {
                if let Some(els) = else_stmt.filter(|arm| stmt_emits_code(arm, self.analysis)) {
                    let else_label = self.new_label();
                    self.gen_branch(cond, Some(else_label), false)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                    self.gen_stmt(then_stmt)?;
                    let then_end = self.codegen_reachable;
                    let end_label = then_end.then(|| self.new_label());
                    if let Some(el) = end_label {
                        self.emit_goto(el)
                            .map_err(|err| err.into_diagnostic(stmt_span))?;
                    }
                    self.codegen_reachable = true;
                    self.place_label_with_frame(else_label, self.analysis.expr_when_false(cond));
                    self.gen_stmt(els)?;
                    let else_end = self.codegen_reachable;
                    if let Some(el) = end_label {
                        self.place_label_with_frame(el, self.info.exit_frame(stmt_span));
                    }
                    self.codegen_reachable = then_end || else_end;
                } else {
                    let end_label = self.new_label();
                    self.gen_branch(cond, Some(end_label), false)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                    self.gen_stmt(then_stmt)?;
                    self.place_label_with_frame(end_label, self.info.exit_frame(stmt_span));
                    self.codegen_reachable = true;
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
    pub(super) fn gen_branch(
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
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr: inner,
            } => self.gen_branch(*inner, target, !jump_when),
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
                    let left_can_short = if short_circuit {
                        left_flow.when_true()
                    } else {
                        left_flow.when_false()
                    };
                    if !left_can_short {
                        self.gen_branch(*left, None, short_circuit)?;
                        self.gen_branch(*right, target, jump_when)?;
                    } else {
                        let fallthrough = self.new_label();
                        self.gen_branch(*left, Some(fallthrough), short_circuit)?;
                        self.gen_branch(*right, target, jump_when)?;
                        let fallthrough_locals = if short_circuit {
                            self.analysis.expr_when_true(expr)
                        } else {
                            self.analysis.expr_when_false(expr)
                        };
                        self.place_label_with_frame(fallthrough, fallthrough_locals);
                    }
                }
                Ok(())
            }
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => match self.analysis.boolean_flow(*cond) {
                BooleanFlow::CodeFree(true) => self.gen_branch(*then_expr, target, jump_when),
                BooleanFlow::CodeFree(false) => self.gen_branch(*else_expr, target, jump_when),
                BooleanFlow::Always(true) => {
                    self.gen_branch(*cond, None, false)?;
                    self.gen_branch(*then_expr, target, jump_when)
                }
                BooleanFlow::Always(false) => {
                    self.gen_branch(*cond, None, true)?;
                    self.gen_branch(*else_expr, target, jump_when)
                }
                BooleanFlow::Dynamic => {
                    let else_label = self.new_label();
                    let then_flow = self.analysis.boolean_flow(*then_expr);
                    let then_can_fallthrough = if jump_when {
                        then_flow.when_false()
                    } else {
                        then_flow.when_true()
                    };
                    let fallthrough_label = then_can_fallthrough.then(|| self.new_label());
                    self.gen_branch(*cond, Some(else_label), false)?;
                    self.gen_branch(*then_expr, target, jump_when)?;
                    if let Some(fallthrough_label) = fallthrough_label {
                        self.emit_goto(fallthrough_label)?;
                    }
                    self.place_label_with_frame(else_label, self.analysis.expr_when_false(*cond));
                    self.gen_branch(*else_expr, target, jump_when)?;
                    if let Some(fallthrough_label) = fallthrough_label {
                        let fallthrough_locals = if jump_when {
                            self.analysis.expr_when_false(expr)
                        } else {
                            self.analysis.expr_when_true(expr)
                        };
                        self.place_label_with_frame(fallthrough_label, fallthrough_locals);
                    }
                    Ok(())
                }
            },
            ExprKind::Compare { op, left, right } => {
                let target = target.expect("unreachable boolean outcome emitted a branch");
                self.gen_compare_branch(expr, *op, *left, *right, target, jump_when)
            }
            _ => {
                let target = target.expect("unreachable boolean outcome emitted a branch");
                self.gen_value(expr)?;
                self.emit_cond_branch(
                    if jump_when { IFNE } else { IFEQ },
                    target,
                    self.analysis.expr_after(expr),
                )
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
            return self.emit_cond_branch(opcode, target, self.analysis.expr_after(expr));
        }
        let facts = self.analysis.binary(expr);
        let opcode = match facts.promoted_type().stack() {
            StackTy::Int => {
                let right_is_zero = matches!(
                    self.analysis.expr_primitive_constant(right),
                    Some(PrimitiveConstant::Int(0) | PrimitiveConstant::Char(0))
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
        self.emit_cond_branch(opcode, target, self.analysis.expr_after(expr))
    }

    /// Materialize a non-code-free boolean expression (`Compare`, `UnaryOp::Not`,
    /// or `Logical`) as `0` or `1` on top of the current operand stack (empty or live).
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
                self.place_label_with_frame(false_label, self.analysis.expr_when_false(expr));
                self.emit_op(ICONST_0)?;
                self.place_label_with_frame(merge_label, self.analysis.expr_after(expr));
                Ok(())
            }
            BooleanFlow::CodeFree(_) => unreachable!("checked above"),
        }
    }
}

fn for_init_emits_code(init: &ForInit) -> bool {
    match init {
        ForInit::None => false,
        ForInit::LocalDecl(decl) => decl.declarators.iter().any(|item| item.init.is_some()),
        ForInit::Exprs(exprs) => !exprs.is_empty(),
    }
}

/// Whether lowering `stmt` emits at least one bytecode instruction. Used to
/// omit trailing `goto` jumps around empty or dead `else` arms while keeping
/// runtime side-effecting conditions such as `else { if ((1 / 0 == 0) && false) {} }`.
fn stmt_emits_code(stmt: &Stmt, analysis: &Analysis) -> bool {
    match &stmt.kind {
        StmtKind::Empty => false,
        StmtKind::Block(stmts) => stmts.iter().any(|inner| stmt_emits_code(inner, analysis)),
        StmtKind::LocalDecl(decl) => decl.declarators.iter().any(|item| item.init.is_some()),
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => match analysis.boolean_flow(*cond).code_free() {
            Some(true) => stmt_emits_code(then_branch, analysis),
            Some(false) => else_branch
                .as_deref()
                .is_some_and(|arm| stmt_emits_code(arm, analysis)),
            None => true,
        },
        StmtKind::ConstructorCall { .. }
        | StmtKind::Expr(_)
        | StmtKind::Return { .. }
        | StmtKind::Break { .. }
        | StmtKind::Continue { .. }
        | StmtKind::Switch { .. } => true,
        StmtKind::Labeled { body, .. } => stmt_emits_code(body, analysis),
        StmtKind::While { cond, .. } => analysis.boolean_flow(*cond).code_free() != Some(false),
        StmtKind::Do { body, cond, .. } => {
            analysis.boolean_flow(*cond).code_free() != Some(false)
                || stmt_emits_code(body, analysis)
        }
        StmtKind::For(for_stmt) => {
            for_init_emits_code(&for_stmt.init)
                || for_stmt
                    .cond
                    .as_ref()
                    .is_none_or(|c| analysis.boolean_flow(c.expr).code_free() != Some(false))
        }
    }
}
