use crate::ast::{
    BinOp, ExprId, ExprKind, PrimitiveType, Stmt, StmtKind, UnaryOp, UpdateForm, UpdateOp,
};
use crate::diagnostic::CompileResult;
use crate::sema::{ArgumentConversion, BooleanFlow, Conversion, PrimitiveConstant};

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::*;
use super::super::stack::{StackTy, StackValue};
use super::{Gen, invocation_opcode, stack_value, stack_value_or_void};

impl Gen<'_> {
    /// Emit one statement. Each statement starts with an empty operand stack.
    /// Empty statements, blocks, uninitialized declarators, and code-free `if`
    /// conditions emit no line entry of their own.
    pub(super) fn gen_stmt(&mut self, stmt: &Stmt) -> CompileResult<()> {
        self.emitter.assert_stack_empty();
        match &stmt.kind {
            StmtKind::Empty => Ok(()),
            StmtKind::Block(stmts) => {
                for inner in stmts {
                    self.gen_stmt(inner)?;
                }
                Ok(())
            }
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => self.gen_if(
                stmt.span,
                stmt.line,
                *cond,
                then_branch,
                else_branch.as_deref(),
            ),
            StmtKind::LocalDecl { declarators, .. } => {
                for decl in declarators {
                    if let Some(init) = decl.init {
                        self.mark_line(decl.line);
                        let target = self.info.ty(&decl.name);
                        let slot = self.info.slot(&decl.name);
                        let conversion = self.info.init_conversion(&decl.name);
                        assert_eq!(conversion.target(), target);
                        self.gen_converted_operand(init, conversion)
                            .and_then(|()| self.emit_store(slot, target))
                            .map_err(|err| err.into_diagnostic(decl.span))?;
                    }
                }
                Ok(())
            }
            StmtKind::Expr(expr) => {
                self.mark_line(stmt.line);
                self.gen_expr_stmt(*expr)
                    .map_err(|err| err.into_diagnostic(stmt.span))?;
                Ok(())
            }
        }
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
            ExprKind::Assign { target, value } => self.gen_assign(expr, *target, *value, false),
            ExprKind::CompoundAssign { op, target, value } => {
                self.gen_compound(expr, *op, *target, *value, false)
            }
            ExprKind::Update { op, form, target } => {
                self.gen_update(expr, *op, *form, *target, false)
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

    fn emit_dup(&mut self, ty: PrimitiveType) -> Result<(), CodegenError> {
        self.emit_op(if ty.width() == 2 { DUP2 } else { DUP })
    }

    fn emit_iinc(&mut self, slot: u16, delta: i32) -> Result<bool, CodegenError> {
        if slot <= 0xff && (-128..=127).contains(&delta) {
            self.emitter.emit(Instruction::Iinc {
                slot: slot as u8,
                delta: delta as i8,
            })?;
            return Ok(true);
        }
        if (-32768..=32767).contains(&delta) {
            self.emitter.emit(Instruction::WideIinc {
                slot,
                delta: delta as i16,
            })?;
            return Ok(true);
        }
        Ok(false)
    }

    fn gen_assign(
        &mut self,
        expr: ExprId,
        target: ExprId,
        value: ExprId,
        keep_value: bool,
    ) -> Result<(), CodegenError> {
        let name = self
            .exprs
            .unwrap_name(target)
            .expect("validated assignment target must be a variable");
        let target_ty = self.info.ty(name);
        let slot = self.info.slot(name);
        let conversion = self.analysis.operand_conversion(expr);
        assert_eq!(conversion.target(), target_ty);
        self.gen_converted_operand(value, conversion)?;
        if keep_value {
            self.emit_dup(target_ty)?;
        }
        self.emit_store(slot, target_ty)
    }

    fn gen_compound(
        &mut self,
        expr: ExprId,
        op: BinOp,
        target: ExprId,
        value: ExprId,
        keep_value: bool,
    ) -> Result<(), CodegenError> {
        let name = self
            .exprs
            .unwrap_name(target)
            .expect("validated compound assignment target must be a variable");
        let target_ty = self.info.ty(name);
        let slot = self.info.slot(name);
        let facts = self.analysis.compound(expr);
        let p = facts.promoted_type();

        // `iinc` / `wide iinc` fast path for `int` additive constant deltas.
        if target_ty == PrimitiveType::Int
            && matches!(op, BinOp::Add | BinOp::Sub)
            && p == PrimitiveType::Int
            && let Some(c) = self.analysis.expr_constant(value)
        {
            let k = c.to_i32();
            let delta = if op == BinOp::Add {
                Some(k)
            } else {
                k.checked_neg()
            };
            if let Some(delta) = delta
                && self.emit_iinc(slot, delta)?
            {
                if keep_value {
                    self.emit_load(slot, PrimitiveType::Int)?;
                }
                return Ok(());
            }
        }

        // General form: load target before RHS, compute in promoted type `p`,
        // narrow back to `target_ty`, duplicate if value-producing, then store.
        self.emit_load(slot, target_ty)?;
        self.emit_conversion(facts.left())?;
        if op.is_shift() {
            self.gen_shift_distance(value, facts.right())?;
            self.emit_shift(p, op)?;
        } else {
            self.gen_converted_operand(value, facts.right())?;
            self.emit_binop(p, op)?;
        }
        self.emit_conversion(facts.result())?;
        if keep_value {
            self.emit_dup(target_ty)?;
        }
        self.emit_store(slot, target_ty)
    }

    fn gen_update(
        &mut self,
        expr: ExprId,
        op: UpdateOp,
        form: UpdateForm,
        target: ExprId,
        keep_value: bool,
    ) -> Result<(), CodegenError> {
        let name = self
            .exprs
            .unwrap_name(target)
            .expect("validated update target must be a variable");
        let target_ty = self.info.ty(name);
        let slot = self.info.slot(name);
        let delta = match op {
            UpdateOp::Inc => 1i32,
            UpdateOp::Dec => -1i32,
        };
        if target_ty == PrimitiveType::Int {
            match (keep_value, form) {
                (false, _) => {
                    let emitted = self.emit_iinc(slot, delta)?;
                    debug_assert!(emitted);
                    return Ok(());
                }
                (true, UpdateForm::Prefix) => {
                    let emitted = self.emit_iinc(slot, delta)?;
                    debug_assert!(emitted);
                    return self.emit_load(slot, PrimitiveType::Int);
                }
                (true, UpdateForm::Postfix) => {
                    self.emit_load(slot, PrimitiveType::Int)?;
                    let emitted = self.emit_iinc(slot, delta)?;
                    debug_assert!(emitted);
                    return Ok(());
                }
            }
        }

        let narrow = self.analysis.operand_conversion(expr);
        let promoted = narrow.source();
        let bin_op = match op {
            UpdateOp::Inc => BinOp::Add,
            UpdateOp::Dec => BinOp::Sub,
        };
        let one = PrimitiveConstant::Int(1).convert(promoted);
        self.emit_load(slot, target_ty)?;
        if keep_value && form == UpdateForm::Postfix {
            self.emit_dup(target_ty)?;
        }
        self.load_const(one)?;
        self.emit_binop(promoted, bin_op)?;
        self.emit_conversion(narrow)?;
        if keep_value && form == UpdateForm::Prefix {
            self.emit_dup(target_ty)?;
        }
        self.emit_store(slot, target_ty)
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
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Plus => {
                    let conversion = self.analysis.operand_conversion(expr);
                    self.gen_converted_operand(*inner, conversion)
                }
                UnaryOp::Neg => {
                    let conversion = self.analysis.operand_conversion(expr);
                    self.gen_converted_operand(*inner, conversion)?;
                    let p = conversion.target();
                    self.emit_op(neg_op(p.stack()))
                }
                UnaryOp::BitNot => {
                    let conversion = self.analysis.operand_conversion(expr);
                    self.gen_converted_operand(*inner, conversion)?;
                    let p = conversion.target();
                    self.emit_bitnot(p)
                }
                UnaryOp::Not => self.gen_bool_value(expr),
            },
            ExprKind::Paren(e) => self.gen_value(*e),
            ExprKind::Cast { expr: inner, .. } => {
                let conversion = self.analysis.operand_conversion(expr);
                self.gen_converted_operand(*inner, conversion)
            }
            ExprKind::Binary { op, left, right } => self.gen_binary(expr, *op, *left, *right),
            ExprKind::Compare { .. } | ExprKind::Logical { .. } => self.gen_bool_value(expr),
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => self.gen_conditional_value(expr, *cond, *then_expr, *else_expr),
            ExprKind::Assign { target, value } => self.gen_assign(expr, *target, *value, true),
            ExprKind::CompoundAssign { op, target, value } => {
                self.gen_compound(expr, *op, *target, *value, true)
            }
            ExprKind::Update { op, form, target } => {
                self.gen_update(expr, *op, *form, *target, true)
            }
            other => panic!("not a value expression: {other:?}"),
        }
    }

    fn gen_conditional_value(
        &mut self,
        expr: ExprId,
        cond: ExprId,
        then_expr: ExprId,
        else_expr: ExprId,
    ) -> Result<(), CodegenError> {
        let facts = self.analysis.conditional(expr);
        match self.analysis.boolean_flow(cond) {
            BooleanFlow::CodeFree(true) => self.gen_converted_operand(then_expr, facts.then_conv()),
            BooleanFlow::CodeFree(false) => {
                self.gen_converted_operand(else_expr, facts.else_conv())
            }
            BooleanFlow::Always(true) => {
                self.gen_branch(cond, None, false)?;
                self.gen_converted_operand(then_expr, facts.then_conv())
            }
            BooleanFlow::Always(false) => {
                self.gen_branch(cond, None, true)?;
                self.gen_converted_operand(else_expr, facts.else_conv())
            }
            BooleanFlow::Dynamic => {
                let base_stack = self.emitter.stack_snapshot();
                let else_label = self.new_label();
                let merge_label = self.new_label();
                self.gen_branch(cond, Some(else_label), false)?;
                self.gen_converted_operand(then_expr, facts.then_conv())?;
                self.emit_goto(merge_label)?;
                self.emitter.restore_stack(base_stack);
                self.place_label_with_frame(else_label, self.analysis.expr_when_false(cond));
                self.gen_converted_operand(else_expr, facts.else_conv())?;
                self.place_label_with_frame(merge_label, self.analysis.expr_after(expr));
                Ok(())
            }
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
