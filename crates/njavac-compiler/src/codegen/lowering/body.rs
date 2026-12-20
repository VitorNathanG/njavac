use crate::ast::{BinOp, ExprId, ExprKind, Name, PrimitiveType, Stmt, StmtKind};
use crate::diagnostic::CompileResult;
use crate::sema::{ArgumentConversion, Conversion, PrimitiveConstant};

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::*;
use super::super::stack::{StackTy, StackValue};
use super::{Gen, invocation_opcode, stack_value, stack_value_or_void};

impl Gen<'_> {
    /// Emit one statement. Each statement starts with an empty operand stack; a
    /// leaf statement marks its source line for the `LineNumberTable` when
    /// within `u16`, while an `if` marks its condition line only when runtime
    /// condition code is emitted. Uninitialized local declarations emit no
    /// bytecode and no line.
    pub(super) fn gen_stmt(&mut self, stmt: &Stmt) -> CompileResult<()> {
        self.emitter.assert_stack_empty();
        self.install_stmt_entry(stmt.span);
        match &stmt.kind {
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.gen_if(
                    stmt.span,
                    stmt.line,
                    *cond,
                    &then_branch.stmts,
                    else_branch.as_ref().map(|body| body.stmts.as_slice()),
                )?;
            }
            StmtKind::LocalDecl { init: None, .. } => {}
            StmtKind::LocalDecl {
                name,
                init: Some(init),
                ..
            } => {
                self.mark_line(stmt.line);
                self.store_to(stmt.span, name, *init)
                    .map_err(|err| err.into_diagnostic(stmt.span))?;
            }
            StmtKind::Assign { name, value } => {
                self.mark_line(stmt.line);
                self.store_to(stmt.span, name, *value)
                    .map_err(|err| err.into_diagnostic(stmt.span))?;
            }
            StmtKind::CompoundAssign { name, op, value } => {
                self.mark_line(stmt.line);
                self.gen_compound(stmt.span, name, *op, *value)
                    .map_err(|err| err.into_diagnostic(stmt.span))?;
            }
            StmtKind::Expr(expr) => {
                self.mark_line(stmt.line);
                self.gen_expr_stmt(*expr)
                    .map_err(|err| err.into_diagnostic(stmt.span))?;
            }
        }
        self.semantic_locals = None;
        Ok(())
    }

    // -------- statements --------

    fn gen_expr_stmt(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        match &self.exprs[expr] {
            ExprKind::Call { args, .. } => {
                self.gen_call(expr, args)?;
                assert!(
                    self.analysis
                        .call(expr)
                        .invocation()
                        .return_type()
                        .is_void(),
                    "value-returning expression statement is unsupported"
                );
                Ok(())
            }
            other => panic!("unsupported expression statement: {other:?}"),
        }
    }

    fn gen_call(&mut self, expr: ExprId, args: &crate::ast::CallArgs) -> Result<(), CodegenError> {
        let call = self.analysis.call(expr);
        let receiver = call.receiver();
        let field = self
            .cp
            .fieldref(receiver.owner(), receiver.member(), receiver.descriptor())?;
        self.emitter.emit(Emission::field(
            GETSTATIC,
            field,
            stack_value(receiver.ty()),
        ))?;
        assert_eq!(args.len(), 1, "resolved call arity changed");
        let argument = args.first.expect("resolved call lost its argument");
        match call.argument_conversion() {
            ArgumentConversion::Primitive(conversion) => {
                self.gen_converted_operand(argument, *conversion)?;
            }
            ArgumentConversion::IdentityReference => self.gen_value(argument)?,
        }
        let invocation = call.invocation();
        let method = self.cp.methodref(
            invocation.owner(),
            invocation.member(),
            invocation.descriptor(),
        )?;
        self.emitter.emit(Emission::invoke(
            invocation_opcode(invocation.kind()),
            method,
            stack_value(receiver.ty()),
            invocation.parameter_types().next().map(stack_value),
            stack_value_or_void(invocation.return_type()),
        ))?;
        Ok(())
    }

    /// Assign `value` into local `name`, coercing to the local's declared type.
    fn store_to(
        &mut self,
        span: crate::span::Span,
        name: &Name,
        value: ExprId,
    ) -> Result<(), CodegenError> {
        let target = self.info.ty(name);
        let slot = self.info.slot(name);
        let conversion = self.info.assignment_conversion(span);
        assert_eq!(conversion.target(), target);
        self.gen_converted_operand(value, conversion)?;
        self.emit_store(slot, target)
    }

    /// Compound assignment `name op= value` (also `++`/`--`, which arrive as
    /// `op ∈ {Add,Sub}` with `value == 1`).
    fn gen_compound(
        &mut self,
        span: crate::span::Span,
        name: &Name,
        op: BinOp,
        value: ExprId,
    ) -> Result<(), CodegenError> {
        let target = self.info.ty(name);
        let slot = self.info.slot(name);
        let facts = self.info.compound_assignment(span);
        let p = facts.promoted_type();

        // `iinc` / `wide iinc` fast path for `int` additive constant deltas.
        if target == PrimitiveType::Int
            && matches!(op, BinOp::Add | BinOp::Sub)
            && p == PrimitiveType::Int
            && let Some(c) = self.analysis.expr_constant(value)
        {
            let k = c.to_i32();
            let delta = if op == BinOp::Add {
                k
            } else {
                k.wrapping_neg()
            };
            if slot <= 0xff && (-128..=127).contains(&delta) {
                self.emitter.emit(Instruction::Iinc {
                    slot: slot as u8,
                    delta: delta as i8,
                })?;
                return Ok(());
            }
            if (-32768..=32767).contains(&delta) {
                self.emitter.emit(Instruction::WideIinc {
                    slot,
                    delta: delta as i16,
                })?;
                return Ok(());
            }
        }

        // General form: name = (target)(name op value), computed in the promoted
        // type `p`, then narrowed back to `target`.
        self.emit_load(slot, target)?;
        self.emit_conversion(facts.left())?;
        if op.is_shift() {
            self.gen_shift_distance(value, facts.right())?;
            self.emit_shift(p, op)?;
        } else {
            self.gen_converted_operand(value, facts.right())?;
            self.emit_binop(p, op)?;
        }
        self.emit_conversion(facts.result())?;
        self.emit_store(slot, target)
    }

    // -------- expression values --------

    /// Emit `expr` leaving its attributed natural-typed value on the stack.
    pub(super) fn gen_value(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        if let ExprKind::Paren(inner) = &self.exprs[expr] {
            return self.gen_value(*inner);
        }
        if let ExprKind::StringLit(s) = &self.exprs[expr] {
            let idx = self.cp.string(s)?;
            return self.emit_ldc(
                idx,
                StackValue::from_type(self.analysis.expr_type(expr)).unwrap(),
            );
        }
        let primitive = self.analysis.expr_type(expr).primitive();
        self.gen_primitive(expr, primitive, None)
    }

    /// Emit an expression through the conversion selected by attribution. A
    /// constant or code-free boolean is loaded directly in the target type;
    /// runtime values emit the lowering-owned JVM conversion sequence.
    pub(super) fn gen_converted_operand(
        &mut self,
        expr: ExprId,
        conversion: Conversion,
    ) -> Result<(), CodegenError> {
        self.gen_primitive(expr, conversion.target(), Some(conversion))
    }

    fn gen_primitive(
        &mut self,
        expr: ExprId,
        target: PrimitiveType,
        conversion: Option<Conversion>,
    ) -> Result<(), CodegenError> {
        if let Some(c) = self.analysis.expr_constant(expr) {
            self.load_const(c.convert(target))
        } else if target == PrimitiveType::Boolean
            && let Some(value) = self.analysis.boolean_flow(expr).code_free()
        {
            self.load_const(PrimitiveConstant::Boolean(value))
        } else {
            self.gen_nonconst(expr)?;
            if let Some(conversion) = conversion {
                self.emit_conversion(conversion)?;
            }
            Ok(())
        }
    }

    /// Emit a non-constant expression in its attributed static type.
    fn gen_nonconst(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        let exprs = self.exprs;
        match &exprs[expr] {
            ExprKind::Name(n) => {
                let ty = self.info.ty(n);
                self.emit_load(self.info.slot(n), ty)
            }
            ExprKind::Neg(e) => {
                let conversion = self.analysis.operand_conversion(expr);
                self.gen_converted_operand(*e, conversion)?;
                let p = conversion.target();
                self.emit_op(neg_op(p.stack()))
            }
            ExprKind::BitNot(e) => {
                let conversion = self.analysis.operand_conversion(expr);
                self.gen_converted_operand(*e, conversion)?;
                let p = conversion.target();
                self.emit_bitnot(p)
            }
            ExprKind::Paren(e) => self.gen_value(*e),
            ExprKind::Cast { expr: inner, .. } => {
                let conversion = self.analysis.operand_conversion(expr);
                self.gen_converted_operand(*inner, conversion)
            }
            ExprKind::Binary { op, left, right } => self.gen_binary(expr, *op, *left, *right),
            ExprKind::Compare { .. } | ExprKind::Not(_) | ExprKind::Logical { .. } => {
                self.gen_bool_value(expr)
            }
            other => panic!("not a value expression: {other:?}"),
        }
    }

    /// Emit a shift distance (always consumed as `int` by the JVM). Constant
    /// distances narrow at compile time; runtime `long` distances emit `l2i`.
    fn gen_shift_distance(
        &mut self,
        right: ExprId,
        conversion: Conversion,
    ) -> Result<(), CodegenError> {
        if let Some(c) = self.analysis.expr_constant(right) {
            self.emit_int_const(c.to_i32())
        } else {
            self.gen_converted_operand(right, conversion)?;
            if conversion.target().stack() == StackTy::Long {
                self.emit_op(L2I)?;
            }
            Ok(())
        }
    }

    fn gen_binary(
        &mut self,
        expr: ExprId,
        op: BinOp,
        left: ExprId,
        right: ExprId,
    ) -> Result<(), CodegenError> {
        let facts = self.analysis.binary(expr);
        let p = facts.promoted_type();

        if op.is_shift() {
            self.gen_converted_operand(left, facts.left())?;
            self.gen_shift_distance(right, facts.right())?;
            self.emit_shift(p, op)
        } else {
            self.gen_converted_operand(left, facts.left())?;
            self.gen_converted_operand(right, facts.right())?;
            self.emit_binop(p, op)
        }
    }
}
