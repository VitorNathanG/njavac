use crate::ast::{
    BinOp, ClassType, ExprId, ExprKind, ForExpr, ForInit, JAVA_LANG_STRING, LocalDecl,
    PrimitiveType, Stmt, StmtKind, SwitchGroup, Type, UnaryOp, UpdateForm, UpdateOp,
};
use crate::diagnostic::CompileResult;
use crate::sema::{
    BooleanFlow, CallReceiver, CompileConstant, Conversion, FrameLocalsId, InvocationOwner,
    LocalId, PrimitiveConstant, ResolvedCall, SwitchDispatch, ValueConversion,
};
use crate::span::Span;

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::*;
use super::super::stack::{StackTy, StackValue};
use super::variable::VariableTarget;
use super::{
    ContinueTarget, ControlLabels, Gen, parameter_values, stack_value, stack_value_or_void,
};

impl<'a, 'm> Gen<'a, 'm> {
    /// Emit one statement. Each reachable statement starts with an empty operand
    /// stack. Empty statements, blocks, uninitialized declarators, labeled empty
    /// statements, code-free `if` conditions, and zero-code loops emit no line
    /// entry of their own.
    pub(super) fn gen_stmt(&mut self, stmt: &'m Stmt) -> CompileResult<()> {
        self.gen_stmt_with_label(stmt, None)
    }

    fn gen_stmt_with_label(
        &mut self,
        stmt: &'m Stmt,
        immediate_label: Option<&'m str>,
    ) -> CompileResult<()> {
        if !self.codegen_reachable {
            return Ok(());
        }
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
            StmtKind::LocalDecl(decl) => self.gen_local_decl(decl),
            StmtKind::Expr(expr) => {
                self.mark_line(stmt.line);
                self.gen_expr_stmt(*expr)
                    .map_err(|err| err.into_diagnostic(stmt.span))?;
                Ok(())
            }
            StmtKind::SuperCall { .. } => {
                unreachable!("validated `super()` is the first statement of a constructor")
            }
            StmtKind::Return { expr } => {
                self.mark_line(stmt.line);
                match expr {
                    None => {
                        self.emit_op(RETURN)
                            .map_err(|err| err.into_diagnostic(stmt.span))?;
                    }
                    Some(expr_id) => {
                        let conversion = self.info.return_conversion(stmt.span);
                        let ret_ty = self.return_type;
                        self.gen_converted_value(*expr_id, conversion, ret_ty)
                            .and_then(|()| self.emit_return_value(ret_ty))
                            .map_err(|err| err.into_diagnostic(stmt.span))?;
                    }
                }
                self.codegen_reachable = false;
                Ok(())
            }
            StmtKind::Labeled { label, body } => {
                let name = label.text.as_str();
                self.control_stack.push(ControlLabels::Labeled {
                    name,
                    break_label: None,
                });
                let child_label = body.kind.is_loop().then_some(name);
                self.gen_stmt_with_label(body, child_label)?;
                let ControlLabels::Labeled { break_label, .. } =
                    self.control_stack.pop().expect("control_stack underflow")
                else {
                    unreachable!()
                };
                if let Some(bl) = break_label {
                    self.place_label_with_frame(bl, self.info.exit_frame(stmt.span));
                    self.codegen_reachable = true;
                }
                Ok(())
            }
            StmtKind::Break { label } => {
                self.mark_line(stmt.line);
                let target = self.resolve_break_label(label.as_ref().map(|n| n.text.as_str()));
                self.emit_goto(target)
                    .map_err(|err| err.into_diagnostic(stmt.span))?;
                self.codegen_reachable = false;
                Ok(())
            }
            StmtKind::Continue { label } => {
                self.mark_line(stmt.line);
                let target = self.resolve_continue_label(label.as_ref().map(|n| n.text.as_str()));
                self.emit_goto(target)
                    .map_err(|err| err.into_diagnostic(stmt.span))?;
                self.codegen_reachable = false;
                Ok(())
            }
            StmtKind::While {
                cond,
                cond_line,
                body,
            } => self.gen_pretest_loop(
                stmt.span,
                stmt.line,
                Some((*cond, *cond_line, stmt.span)),
                body,
                &[],
                immediate_label,
            ),
            StmtKind::For(for_stmt) => {
                match &for_stmt.init {
                    ForInit::None => {}
                    ForInit::LocalDecl(decl) => self.gen_local_decl(decl)?,
                    ForInit::Exprs(exprs) => {
                        for item in exprs {
                            self.mark_line(item.line);
                            self.gen_expr_stmt(item.expr)
                                .map_err(|err| err.into_diagnostic(item.span))?;
                        }
                    }
                }
                self.gen_pretest_loop(
                    stmt.span,
                    stmt.line,
                    for_stmt
                        .cond
                        .as_ref()
                        .map(|c| (c.expr, self.exprs.line(c.expr), c.span)),
                    &for_stmt.body,
                    &for_stmt.update,
                    immediate_label,
                )
            }
            StmtKind::Do {
                body,
                cond,
                cond_line,
            } => self.gen_do(stmt.span, body, *cond, *cond_line, immediate_label),
            StmtKind::Switch { selector, groups } => {
                self.gen_switch(stmt.span, stmt.line, *selector, groups)
            }
        }
    }

    fn gen_local_decl(&mut self, decl: &LocalDecl) -> CompileResult<()> {
        for item in &decl.declarators {
            if let Some(init) = item.init {
                self.mark_line(item.line);
                let target = self.info.declared_type(&item.name);
                let slot = self.info.slot(&item.name);
                let conversion = self.info.init_conversion(&item.name);
                self.gen_var_init(init, conversion, target)
                    .and_then(|()| self.emit_store(slot, target))
                    .map_err(|err| err.into_diagnostic(item.span))?;
            }
        }
        Ok(())
    }

    fn gen_pretest_loop(
        &mut self,
        stmt_span: Span,
        loop_line: u32,
        cond: Option<(ExprId, u32, Span)>,
        body: &'m Stmt,
        update: &[ForExpr],
        immediate_label: Option<&'m str>,
    ) -> CompileResult<()> {
        let loop_frames = self.info.loop_frames(stmt_span);
        let cond_flow = cond.map_or(BooleanFlow::CodeFree(true), |(c, _, _)| {
            self.analysis.boolean_flow(c)
        });
        match cond_flow {
            BooleanFlow::CodeFree(false) => return Ok(()),
            BooleanFlow::Always(false) => {
                let (c, c_line, c_span) = cond.expect("Always(false) requires condition");
                self.mark_line(c_line);
                self.gen_branch(c, None, true)
                    .map_err(|err| err.into_diagnostic(c_span))?;
                return Ok(());
            }
            BooleanFlow::CodeFree(true) | BooleanFlow::Always(true) | BooleanFlow::Dynamic => {}
        }

        let loop_head = loop_frames.head.map(|hf| {
            let l = self.new_label();
            self.place_label_with_frame(l, hf);
            l
        });

        let break_label = match cond_flow {
            BooleanFlow::CodeFree(true) => None,
            BooleanFlow::Always(true) => {
                let (c, c_line, c_span) = cond.expect("Always(true) requires condition");
                self.mark_line(c_line);
                self.gen_branch(c, None, false)
                    .map_err(|err| err.into_diagnostic(c_span))?;
                None
            }
            BooleanFlow::Dynamic => {
                let (c, c_line, c_span) = cond.expect("Dynamic requires condition");
                let bl = self.new_label();
                self.mark_line(c_line);
                self.gen_branch(c, Some(bl), false)
                    .map_err(|err| err.into_diagnostic(c_span))?;
                Some(bl)
            }
            BooleanFlow::CodeFree(false) | BooleanFlow::Always(false) => unreachable!(),
        };

        let continue_target = match loop_head {
            None => ContinueTarget::Unreachable,
            Some(head) if update.is_empty() => ContinueTarget::Direct(head),
            Some(_) => ContinueTarget::Lazy(None),
        };
        self.control_stack.push(ControlLabels::Loop {
            immediate_label,
            continue_target,
            break_label,
        });
        let before_body_len = self.emitter.instruction_count();
        self.gen_stmt(body)?;
        let ControlLabels::Loop {
            continue_target,
            break_label,
            ..
        } = self.control_stack.pop().expect("control_stack underflow")
        else {
            unreachable!()
        };
        let lazy_cont = match continue_target {
            ContinueTarget::Lazy(opt) => opt,
            ContinueTarget::Direct(_) | ContinueTarget::Unreachable => None,
        };

        if self.codegen_reachable || lazy_cont.is_some() {
            if let Some(cl) = lazy_cont {
                self.place_label_with_frame(
                    cl,
                    loop_frames
                        .cont
                        .expect("referenced loop continue label lost its frame"),
                );
                self.codegen_reachable = true;
            }
            for item in update {
                self.mark_line(item.line);
                self.gen_expr_stmt(item.expr)
                    .map_err(|err| err.into_diagnostic(item.span))?;
            }
            if cond_flow == BooleanFlow::CodeFree(true)
                && self.emitter.instruction_count() == before_body_len
            {
                self.mark_line(loop_line);
            }
            self.emit_goto(loop_head.expect("live back-edge lost loop head label"))
                .map_err(|err| err.into_diagnostic(stmt_span))?;
            self.codegen_reachable = false;
        }

        if let Some(bl) = break_label {
            self.place_label_with_frame(
                bl,
                loop_frames
                    .exit
                    .expect("referenced loop exit label lost its frame"),
            );
            self.codegen_reachable = true;
        }
        Ok(())
    }

    fn gen_do(
        &mut self,
        stmt_span: Span,
        body: &'m Stmt,
        cond: ExprId,
        cond_line: u32,
        immediate_label: Option<&'m str>,
    ) -> CompileResult<()> {
        let loop_frames = self.info.loop_frames(stmt_span);
        let loop_head = loop_frames.head.map(|hf| {
            let l = self.new_label();
            self.place_label_with_frame(l, hf);
            l
        });

        self.control_stack.push(ControlLabels::Loop {
            immediate_label,
            continue_target: ContinueTarget::Lazy(None),
            break_label: None,
        });
        let before_body_len = self.emitter.instruction_count();
        self.gen_stmt(body)?;
        let ControlLabels::Loop {
            continue_target,
            break_label,
            ..
        } = self.control_stack.pop().expect("control_stack underflow")
        else {
            unreachable!()
        };
        let ContinueTarget::Lazy(lazy_cont) = continue_target else {
            unreachable!()
        };

        if self.codegen_reachable || lazy_cont.is_some() {
            if let Some(cl) = lazy_cont {
                self.place_label_with_frame(
                    cl,
                    loop_frames
                        .cont
                        .expect("referenced do continue label lost its frame"),
                );
                self.codegen_reachable = true;
            }
            match self.analysis.boolean_flow(cond) {
                BooleanFlow::CodeFree(false) => {}
                BooleanFlow::CodeFree(true) => {
                    if self.emitter.instruction_count() == before_body_len {
                        self.mark_line(cond_line);
                    }
                    self.emit_goto(loop_head.expect("live do back-edge lost loop head label"))
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                    self.codegen_reachable = false;
                }
                BooleanFlow::Always(false) => {
                    self.mark_line(cond_line);
                    self.gen_branch(cond, None, true)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                }
                BooleanFlow::Always(true) => {
                    self.mark_line(cond_line);
                    self.gen_branch(cond, None, false)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                    self.emit_goto(loop_head.expect("live do back-edge lost loop head label"))
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                    self.codegen_reachable = false;
                }
                BooleanFlow::Dynamic => {
                    self.mark_line(cond_line);
                    self.gen_branch(
                        cond,
                        Some(loop_head.expect("dynamic do loop lost loop head label")),
                        true,
                    )
                    .map_err(|err| err.into_diagnostic(stmt_span))?;
                }
            }
        }

        if let Some(bl) = break_label {
            self.place_label_with_frame(
                bl,
                loop_frames
                    .exit
                    .expect("referenced do exit label lost its frame"),
            );
            self.codegen_reachable = true;
        }
        Ok(())
    }

    fn emit_int_switch(
        &mut self,
        default_label: Label,
        cases: Vec<(i32, Label)>,
    ) -> Result<(), CodegenError> {
        if cases.is_empty() {
            self.emitter.emit_lookup_switch(default_label, cases)?;
            return Ok(());
        }
        let low = cases[0].0;
        let high = cases.last().unwrap().0;
        let span = i64::from(high) - i64::from(low) + 1;
        let table_bytes = 12i64.saturating_add(span.saturating_mul(4));
        let lookup_bytes = 8i64.saturating_add((cases.len() as i64).saturating_mul(8));
        if table_bytes <= lookup_bytes {
            let mut targets = vec![
                default_label;
                usize::try_from(span)
                    .expect("selected tableswitch span fits usize")
            ];
            for (key, label) in cases {
                let offset = usize::try_from(i64::from(key) - i64::from(low))
                    .expect("tableswitch offset fits usize");
                targets[offset] = label;
            }
            self.emitter
                .emit_table_switch(low, high, default_label, targets)?;
        } else {
            self.emitter.emit_lookup_switch(default_label, cases)?;
        }
        Ok(())
    }

    fn gen_switch(
        &mut self,
        stmt_span: Span,
        line: u32,
        selector: ExprId,
        groups: &'m [SwitchGroup],
    ) -> CompileResult<()> {
        let info = self.info;
        let plan = info.switch_plan(stmt_span);

        self.mark_line(line);
        self.gen_value(selector)
            .map_err(|err| err.into_diagnostic(stmt_span))?;

        if !matches!(plan.dispatch, SwitchDispatch::Integral { .. }) {
            // The null check belongs to the `switch`, not to the last call or
            // `?:` operand of the selector.
            self.mark_line(line);
        }
        if matches!(plan.dispatch, SwitchDispatch::StringEmpty) {
            let require_non_null = self
                .lowering
                .cp
                .methodref(
                    "java/util/Objects",
                    "requireNonNull",
                    "(Ljava/lang/Object;)Ljava/lang/Object;",
                )
                .map_err(|err| CodegenError::from(err).into_diagnostic(stmt_span))?;
            let object_ref = StackValue::Class(ClassType::Object);
            self.emitter
                .emit(Emission::invoke(
                    INVOKESTATIC,
                    require_non_null,
                    None,
                    vec![object_ref],
                    Some(object_ref),
                ))
                .and_then(|_| self.emit_op(POP))
                .map_err(|err| err.into_diagnostic(stmt_span))?;

            self.control_stack
                .push(ControlLabels::Switch { break_label: None });
            if let Some(default_idx) = plan.default_group {
                for inner in &groups[default_idx].stmts {
                    self.gen_stmt(inner)?;
                }
            }
            self.finish_switch_control(plan.exit_frame);
            return Ok(());
        }

        let end_label = (plan.default_group.is_none()
            || groups.last().is_some_and(|g| g.stmts.is_empty()))
        .then(|| self.new_label());

        let mut group_labels = Vec::with_capacity(groups.len());
        for (idx, group) in groups.iter().enumerate() {
            if group.stmts.is_empty() {
                assert_eq!(
                    idx + 1,
                    groups.len(),
                    "only the final switch group may have empty statements"
                );
                group_labels
                    .push(end_label.expect("trailing empty switch group requires end_label"));
            } else {
                group_labels.push(self.new_label());
            }
        }
        let default_label = plan.default_group.map_or_else(
            || end_label.expect("switch without default requires end_label"),
            |idx| group_labels[idx],
        );

        let entry_frame = match &plan.dispatch {
            SwitchDispatch::Integral { cases, entry_frame } => {
                let entries: Vec<(i32, Label)> = cases
                    .iter()
                    .map(|&(key, group_idx)| (key, group_labels[group_idx]))
                    .collect();
                self.emit_int_switch(default_label, entries)
                    .map_err(|err| err.into_diagnostic(stmt_span))?;
                *entry_frame
            }
            SwitchDispatch::String {
                buckets,
                entry_frame,
                tmp_slot,
                dispatch_frame,
            } => {
                let string_ty = Type::string();
                let string_ref = StackValue::Class(ClassType::String);
                let object_ref = StackValue::Class(ClassType::Object);
                let hash_code_ref = self
                    .lowering
                    .cp
                    .methodref(JAVA_LANG_STRING, "hashCode", "()I")
                    .map_err(|err| CodegenError::from(err).into_diagnostic(stmt_span))?;
                let equals_ref = self
                    .lowering
                    .cp
                    .methodref(JAVA_LANG_STRING, "equals", "(Ljava/lang/Object;)Z")
                    .map_err(|err| CodegenError::from(err).into_diagnostic(stmt_span))?;

                self.emit_op(DUP)
                    .and_then(|()| self.emit_store(*tmp_slot, string_ty))
                    .and_then(|()| {
                        self.emitter.emit(Emission::invoke(
                            INVOKEVIRTUAL,
                            hash_code_ref,
                            Some(string_ref),
                            Vec::new(),
                            Some(StackValue::Primitive(StackTy::Int)),
                        ))?;
                        Ok(())
                    })
                    .map_err(|err| err.into_diagnostic(stmt_span))?;

                let bucket_labels: Vec<Label> =
                    (0..buckets.len()).map(|_| self.new_label()).collect();
                let hash_entries: Vec<(i32, Label)> = buckets
                    .iter()
                    .zip(&bucket_labels)
                    .map(|((hash, _), &label)| (*hash, label))
                    .collect();
                self.emit_int_switch(default_label, hash_entries)
                    .map_err(|err| err.into_diagnostic(stmt_span))?;

                for ((_, entries), &bucket_label) in buckets.iter().zip(&bucket_labels) {
                    self.place_label_with_frame(bucket_label, *dispatch_frame);
                    for (case_str, group_idx) in entries {
                        self.emit_load(*tmp_slot, string_ty)
                            .and_then(|()| self.emit_string_const(case_str))
                            .and_then(|()| {
                                self.emitter.emit(Emission::invoke(
                                    INVOKEVIRTUAL,
                                    equals_ref,
                                    Some(string_ref),
                                    vec![object_ref],
                                    Some(StackValue::Primitive(StackTy::Int)),
                                ))?;
                                Ok(())
                            })
                            .and_then(|()| {
                                self.emit_cond_branch(
                                    IFNE,
                                    group_labels[*group_idx],
                                    *dispatch_frame,
                                )
                            })
                            .map_err(|err| err.into_diagnostic(stmt_span))?;
                    }
                    self.emit_goto(default_label)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                }
                *entry_frame
            }
            SwitchDispatch::StringEmpty => unreachable!("handled above"),
        };

        self.control_stack.push(ControlLabels::Switch {
            break_label: end_label,
        });
        for (idx, group) in groups.iter().enumerate() {
            if group.stmts.is_empty() {
                continue;
            }
            self.place_label_with_frame(group_labels[idx], entry_frame);
            self.codegen_reachable = true;
            for inner in &group.stmts {
                self.gen_stmt(inner)?;
            }
        }
        self.finish_switch_control(plan.exit_frame);
        Ok(())
    }

    fn finish_switch_control(&mut self, exit_frame: Option<FrameLocalsId>) {
        let ControlLabels::Switch {
            break_label: end_label,
        } = self.control_stack.pop().expect("control_stack underflow")
        else {
            unreachable!()
        };
        if let Some(el) = end_label {
            self.place_label_with_frame(
                el,
                exit_frame.expect("referenced switch exit label lost its frame"),
            );
            self.codegen_reachable = true;
        }
    }

    // -------- expression statements and mutations --------

    fn gen_expr_stmt(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        match &self.exprs[expr] {
            ExprKind::Call { target, .. } if self.analysis.is_array_clone(expr) => {
                self.gen_array_clone(expr, *target)?;
                self.emit_op(POP)
            }
            ExprKind::NewObject(_) => self.gen_discarded_object(expr),
            ExprKind::Call { target, args } => {
                self.gen_call(expr, *target, args)?;
                let ret = self.analysis.call(expr).invocation().return_type();
                if !ret.is_void() {
                    self.emit_op(if ret.width() == 2 { POP2 } else { POP })?;
                }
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

    fn gen_call(
        &mut self,
        expr: ExprId,
        callee: ExprId,
        args: &[ExprId],
    ) -> Result<(), CodegenError> {
        let call = self.analysis.call(expr);
        let invocation = call.invocation();
        let qualifier = || match &self.exprs[callee] {
            ExprKind::Select { qualifier, .. } => *qualifier,
            other => panic!("call receiver without a qualifier: {other:?}"),
        };
        let mut opcode = INVOKEVIRTUAL;
        match call.receiver() {
            CallReceiver::None => opcode = INVOKESTATIC,
            CallReceiver::DiscardedQualifier => {
                self.gen_discarded_object(qualifier())?;
                opcode = INVOKESTATIC;
            }
            CallReceiver::This => self.emit_this()?,
            CallReceiver::Qualifier => self.gen_value(qualifier())?,
            CallReceiver::SystemOut => {
                let field = self.lowering.cp.fieldref(
                    "java/lang/System",
                    "out",
                    "Ljava/io/PrintStream;",
                )?;
                self.emitter
                    .emit(Emission::get_static(field, StackValue::PrintStream))?;
            }
            CallReceiver::NewObject => panic!("constructor call in a method call expression"),
        }
        self.gen_arguments(call, args)?;
        let method = self.methodref(invocation)?;
        let receiver = (opcode == INVOKEVIRTUAL).then(|| invocation.owner().into());
        self.mark_line(self.exprs.line(expr));
        self.emitter.emit(Emission::invoke(
            opcode,
            method,
            receiver,
            parameter_values(invocation),
            stack_value_or_void(invocation.return_type()),
        ))?;
        Ok(())
    }

    fn gen_arguments(&mut self, call: &ResolvedCall, args: &[ExprId]) -> Result<(), CodegenError> {
        let conversions = call.argument_conversions();
        assert_eq!(args.len(), conversions.len(), "resolved call arity changed");
        let parameters = call.invocation().parameter_types();
        for (&argument, (&conversion, &parameter)) in
            args.iter().zip(conversions.iter().zip(parameters))
        {
            self.gen_converted_value(argument, conversion, parameter)?;
        }
        Ok(())
    }

    fn gen_new_object(&mut self, expr: ExprId, args: &[ExprId]) -> Result<(), CodegenError> {
        let call = self.analysis.call(expr);
        let constructor = call.invocation();
        let InvocationOwner::Class(class) = constructor.owner() else {
            panic!("created object of a class outside the language subset")
        };
        let index = self
            .lowering
            .cp
            .class(class.internal_name(self.analysis.classes()))?;
        self.emitter.emit(Emission::new_object(index, class))?;
        self.emit_op(DUP)?;
        self.gen_arguments(call, args)?;
        self.emit_constructor_call(constructor)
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

    pub(super) fn emit_load_local(&mut self, id: LocalId) -> Result<(), CodegenError> {
        let local = self.info.local_by_id(id);
        self.emit_load(local.slot, local.ty)
    }

    fn gen_assign(
        &mut self,
        expr: ExprId,
        target: ExprId,
        value: ExprId,
        keep_value: bool,
    ) -> Result<(), CodegenError> {
        let target = self.resolve_variable_target(target);
        let conversion = self.analysis.assign_conversion(expr);
        self.gen_target_operands(target)?;
        self.gen_converted_value(value, conversion, self.target_type(target))?;
        if keep_value {
            self.emit_target_dup(target)?;
        }
        self.emit_target_store(target)
    }

    fn gen_compound(
        &mut self,
        expr: ExprId,
        op: BinOp,
        target: ExprId,
        value: ExprId,
        keep_value: bool,
    ) -> Result<(), CodegenError> {
        if self.analysis.is_string_concat(expr) {
            return self.gen_string_compound_assign(target, value, keep_value);
        }
        let target = self.resolve_variable_target(target);
        let target_ty = self.target_type(target);
        let facts = self.analysis.compound(expr);
        let p = facts.promoted_type();

        // `iinc` / `wide iinc` fast path applies only to `int` local variables.
        if let VariableTarget::Local(id) = target
            && target_ty == PrimitiveType::Int.into()
            && matches!(op, BinOp::Add | BinOp::Sub)
            && p == PrimitiveType::Int
            && let Some(c) = self.analysis.expr_primitive_constant(value)
        {
            let slot = self.info.local_by_id(id).slot;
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
                    self.emit_load(slot, target_ty)?;
                }
                return Ok(());
            }
        }

        // General form: load target before RHS, compute in promoted type `p`,
        // narrow back to `target_ty`, duplicate if value-producing, then store.
        self.gen_target_operands(target)?;
        self.emit_target_load(target)?;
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
            self.emit_target_dup(target)?;
        }
        self.emit_target_store(target)
    }

    fn gen_update(
        &mut self,
        expr: ExprId,
        op: UpdateOp,
        form: UpdateForm,
        target: ExprId,
        keep_value: bool,
    ) -> Result<(), CodegenError> {
        let target = self.resolve_variable_target(target);
        let target_ty = self.target_type(target);
        if let VariableTarget::Local(id) = target
            && target_ty == PrimitiveType::Int.into()
        {
            let slot = self.info.local_by_id(id).slot;
            let delta = match op {
                UpdateOp::Inc => 1i32,
                UpdateOp::Dec => -1i32,
            };
            match (keep_value, form) {
                (false, _) => {
                    let emitted = self.emit_iinc(slot, delta)?;
                    debug_assert!(emitted);
                    return Ok(());
                }
                (true, UpdateForm::Prefix) => {
                    let emitted = self.emit_iinc(slot, delta)?;
                    debug_assert!(emitted);
                    return self.emit_load(slot, target_ty);
                }
                (true, UpdateForm::Postfix) => {
                    self.emit_load(slot, target_ty)?;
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
        self.gen_target_operands(target)?;
        self.emit_target_load(target)?;
        if keep_value && form == UpdateForm::Postfix {
            self.emit_target_dup(target)?;
        }
        self.load_const(one)?;
        self.emit_binop(promoted, bin_op)?;
        self.emit_conversion(narrow)?;
        if keep_value && form == UpdateForm::Prefix {
            self.emit_target_dup(target)?;
        }
        self.emit_target_store(target)
    }

    // -------- expression values --------

    /// Emit `expr` leaving its attributed natural-typed value on the stack.
    pub(super) fn gen_value(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        if let Some(CompileConstant::String(s)) = self.analysis.expr_constant(expr) {
            return self.emit_string_const(s);
        }
        let ty = self.analysis.expr_type(expr);
        if let Some(primitive) = ty.as_primitive() {
            self.gen_primitive(expr, primitive, None)
        } else {
            self.gen_nonconst(expr)
        }
    }

    /// Emit an expression through a unified primitive or reference conversion.
    pub(super) fn gen_converted_value(
        &mut self,
        expr: ExprId,
        conversion: ValueConversion,
        expected: Type,
    ) -> Result<(), CodegenError> {
        match conversion {
            ValueConversion::Primitive(conv) => {
                assert_eq!(expected.as_primitive(), Some(conv.target()));
                self.gen_converted_operand(expr, conv)
            }
            ValueConversion::Reference => {
                assert!(expected.is_reference_or_null());
                self.gen_value(expr)
            }
        }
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
        if let Some(c) = self.analysis.expr_primitive_constant(expr) {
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
            ExprKind::NullLit => self.emit_op(ACONST_NULL),
            ExprKind::NewArray(new_array) => self.gen_new_array(expr, new_array),
            ExprKind::Index { array, index } => self.gen_array_read(expr, *array, *index),
            ExprKind::Select { qualifier, .. } if self.analysis.is_array_length(expr) => {
                self.gen_array_length(*qualifier)
            }
            ExprKind::Call { target, .. } if self.analysis.is_array_clone(expr) => {
                self.gen_array_clone(expr, *target)
            }
            ExprKind::Name(_) | ExprKind::Select { .. } => self.gen_variable_read(expr),
            ExprKind::This => self.emit_this(),
            ExprKind::NewObject(new_object) => self.gen_new_object(expr, &new_object.args),
            ExprKind::Call { target, args } => self.gen_call(expr, *target, args),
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
        let is_ref = self.analysis.is_ref_conditional(expr);
        let (then_conv, else_conv) = if is_ref {
            (ValueConversion::Reference, ValueConversion::Reference)
        } else {
            let facts = self.analysis.conditional(expr);
            (
                ValueConversion::Primitive(facts.then_conv()),
                ValueConversion::Primitive(facts.else_conv()),
            )
        };
        let result_ty = self.analysis.expr_type(expr);
        match self.analysis.boolean_flow(cond) {
            BooleanFlow::CodeFree(true) => {
                self.gen_converted_value(then_expr, then_conv, result_ty)
            }
            BooleanFlow::CodeFree(false) => {
                self.gen_converted_value(else_expr, else_conv, result_ty)
            }
            BooleanFlow::Always(true) => {
                self.mark_line(self.exprs.line(cond));
                self.gen_branch(cond, None, false)?;
                self.mark_line(self.exprs.line(then_expr));
                self.gen_converted_value(then_expr, then_conv, result_ty)
            }
            BooleanFlow::Always(false) => {
                self.mark_line(self.exprs.line(cond));
                self.gen_branch(cond, None, true)?;
                self.mark_line(self.exprs.line(else_expr));
                self.gen_converted_value(else_expr, else_conv, result_ty)
            }
            BooleanFlow::Dynamic => {
                let base_stack = self.emitter.stack_snapshot();
                let else_label = self.new_label();
                let merge_label = self.new_label();
                let merged_top = is_ref.then(|| stack_value(result_ty));
                self.mark_line(self.exprs.line(cond));
                self.gen_branch(cond, Some(else_label), false)?;
                self.mark_line(self.exprs.line(then_expr));
                self.gen_converted_value(then_expr, then_conv, result_ty)?;
                if let Some(target) = merged_top {
                    self.emitter.widen_stack_top(target);
                }
                self.emit_goto(merge_label)?;
                self.emitter.restore_stack(base_stack);
                self.place_label_with_frame(else_label, self.analysis.expr_when_false(cond));
                self.mark_line(self.exprs.line(else_expr));
                self.gen_converted_value(else_expr, else_conv, result_ty)?;
                if let Some(target) = merged_top {
                    self.emitter.widen_stack_top(target);
                }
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
        if let Some(c) = self.analysis.expr_primitive_constant(right) {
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
        if self.analysis.is_string_concat(expr) {
            return self.gen_string_concat(expr);
        }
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
