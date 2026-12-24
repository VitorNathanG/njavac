use crate::ast::{
    BinOp, ClassType, ExprId, ExprKind, ForExpr, ForInit, LocalDecl, NewObjectExpr, PrimitiveType,
    Stmt, StmtKind, SwitchGroup, Type, UnaryOp, UpdateForm, UpdateOp,
};
use crate::diagnostic::CompileResult;
use crate::library::JAVA_LANG_STRING;
use crate::sema::{
    BooleanFlow, BoxConversion, CallReceiver, CompileConstant, Conversion, EnclosingInstance,
    LocalId, PrimitiveConstant, ResolvedCall, ResolvedInvocation, SwitchDispatch, ValueConversion,
};
use crate::span::Span;

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::*;
use super::super::stack::{StackTy, StackValue};
use super::variable::VariableTarget;
use super::{ControlScope, Gen, stack_value};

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
        if !self.emitter.is_reachable() {
            // A later group of a `switch` can use a local that is declared here.
            return match &stmt.kind {
                StmtKind::LocalDecl(decl) => self.gen_local_decl(decl),
                _ => Ok(()),
            };
        }
        self.emitter.assert_stack_empty();
        match &stmt.kind {
            StmtKind::Empty | StmtKind::LocalClass(_) => Ok(()),
            StmtKind::Block(stmts) => self.gen_block(stmts),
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
            StmtKind::ConstructorCall { .. } => {
                unreachable!("validated constructor call is the first statement of a constructor")
            }
            StmtKind::Return { expr } => self.gen_return(stmt.span, stmt.line, *expr),
            StmtKind::Synchronized(statement) => {
                self.gen_synchronized(stmt.span, stmt.line, statement)
            }
            StmtKind::Assert { condition, message } => self
                .gen_assert(stmt.line, *condition, *message)
                .map_err(|err| err.into_diagnostic(stmt.span)),
            StmtKind::Throw { expr } => {
                self.mark_line(stmt.line);
                self.gen_value(*expr)
                    .and_then(|()| self.emit_throw())
                    .map_err(|err| err.into_diagnostic(stmt.span))
            }
            StmtKind::Try { block, catches } => self.gen_try(stmt.span, block, catches),
            StmtKind::TryFinally { block, finally } => {
                self.gen_try_finally(stmt.span, block, finally)
            }
            StmtKind::TryResource(statement) => self.gen_try_resource(stmt.line, statement),
            StmtKind::Labeled { label, body } => {
                let name = label.text.as_str();
                let break_label = self.new_label();
                self.control_stack
                    .push(ControlScope::Labeled { name, break_label });
                let child_label = body.kind.is_loop().then_some(name);
                self.gen_stmt_with_label(body, child_label)?;
                self.control_stack.pop();
                self.place_label(break_label);
                Ok(())
            }
            StmtKind::Break { label } => {
                self.mark_line(stmt.line);
                let target = self.break_target(label.as_ref().map(|n| n.text.as_str()));
                self.gen_jump(stmt.span, target)
            }
            StmtKind::Continue { label } => {
                self.mark_line(stmt.line);
                let target = self.continue_target(label.as_ref().map(|n| n.text.as_str()));
                self.gen_jump(stmt.span, target)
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
                let first_free = self.emitter.first_free_local();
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
                        .map(|c| (c.expr, self.operand_line(c.expr), c.span)),
                    &for_stmt.body,
                    &for_stmt.update,
                    immediate_label,
                )?;
                self.emitter.free_locals_from(first_free);
                Ok(())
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

    /// Emit the statements of a scope.
    pub(super) fn gen_block(&mut self, stmts: &'m [Stmt]) -> CompileResult<()> {
        let first_free = self.emitter.first_free_local();
        self.gen_stmts(stmts)?;
        self.emitter.free_locals_from(first_free);
        Ok(())
    }

    /// Emit statements up to the last one that can be reached.
    pub(super) fn gen_stmts(&mut self, stmts: &'m [Stmt]) -> CompileResult<()> {
        for stmt in stmts {
            if !self.emitter.is_reachable() {
                break;
            }
            self.gen_stmt(stmt)?;
        }
        Ok(())
    }

    pub(super) fn gen_local_decl(&mut self, decl: &LocalDecl) -> CompileResult<()> {
        for item in &decl.declarators {
            // The initializer can already use the local.
            let id = self.analysis.declared_local(item.id);
            let ty = self.info.local_by_id(id).ty;
            let slot = self
                .emitter
                .take_local(ty)
                .map_err(|err| err.into_diagnostic(item.name.span))?;
            self.slots[id.index()] = Some(slot);
            if let Some(init) = item.init
                && self.emitter.is_reachable()
            {
                self.mark_line(item.line);
                let conversion = self.info.init_conversion(id);
                self.gen_var_init(init, conversion, ty)
                    .and_then(|()| self.emit_store(slot, ty))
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

        let loop_head = self.new_label();
        let break_label = self.new_label();
        let continue_label = if update.is_empty() {
            loop_head
        } else {
            self.new_label()
        };
        self.place_label(loop_head);
        if let Some((c, c_line, c_span)) = cond.filter(|_| cond_flow.code_free().is_none()) {
            let exit = (cond_flow == BooleanFlow::Dynamic).then_some(break_label);
            self.mark_line(c_line);
            self.gen_branch(c, exit, false)
                .map_err(|err| err.into_diagnostic(c_span))?;
        }

        self.control_stack.push(ControlScope::Loop {
            immediate_label,
            continue_label,
            break_label,
        });
        let before_body_len = self.emitter.instruction_count();
        self.gen_stmt(body)?;
        self.control_stack.pop();
        if !update.is_empty() {
            self.place_label(continue_label);
        }

        if self.emitter.is_reachable() {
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
            self.emit_goto(loop_head)
                .map_err(|err| err.into_diagnostic(stmt_span))?;
        }
        self.place_label(break_label);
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
        let loop_head = self.new_label();
        let continue_label = self.new_label();
        let break_label = self.new_label();
        self.place_label(loop_head);

        self.control_stack.push(ControlScope::Loop {
            immediate_label,
            continue_label,
            break_label,
        });
        let before_body_len = self.emitter.instruction_count();
        self.gen_stmt(body)?;
        self.control_stack.pop();
        self.place_label(continue_label);

        if self.emitter.is_reachable() {
            match self.analysis.boolean_flow(cond) {
                BooleanFlow::CodeFree(false) => {}
                BooleanFlow::CodeFree(true) => {
                    if self.emitter.instruction_count() == before_body_len {
                        self.mark_line(cond_line);
                    }
                    self.emit_goto(loop_head)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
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
                    self.emit_goto(loop_head)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                }
                BooleanFlow::Dynamic => {
                    self.mark_line(cond_line);
                    self.gen_branch(cond, Some(loop_head), true)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                }
            }
        }

        self.place_label(break_label);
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
        let plan = info.switch_plan(selector);

        self.mark_line(line);
        self.gen_value(selector)
            .map_err(|err| err.into_diagnostic(stmt_span))?;

        if !matches!(plan.dispatch, SwitchDispatch::Integral { .. }) {
            // The null check belongs to the `switch`, not to the last call or
            // `?:` operand of the selector.
            self.mark_line(line);
        }
        let end_label = self.new_label();
        let first_free = self.emitter.first_free_local();
        if matches!(plan.dispatch, SwitchDispatch::StringEmpty) {
            self.emit_null_check()
                .map_err(|err| err.into_diagnostic(stmt_span))?;

            self.control_stack.push(ControlScope::Switch {
                break_label: end_label,
            });
            if let Some(default_idx) = plan.default_group {
                for inner in &groups[default_idx].stmts {
                    self.gen_stmt(inner)?;
                }
            }
            self.finish_switch(first_free, end_label);
            return Ok(());
        }

        let mut group_labels = Vec::with_capacity(groups.len());
        for (idx, group) in groups.iter().enumerate() {
            if group.stmts.is_empty() {
                assert_eq!(
                    idx + 1,
                    groups.len(),
                    "only the final switch group may have empty statements"
                );
                group_labels.push(end_label);
            } else {
                group_labels.push(self.new_label());
            }
        }
        let default_label = plan
            .default_group
            .map_or(end_label, |idx| group_labels[idx]);

        match &plan.dispatch {
            SwitchDispatch::Integral { cases } => {
                let entries: Vec<(i32, Label)> = cases
                    .iter()
                    .map(|&(key, group_idx)| (key, group_labels[group_idx]))
                    .collect();
                self.emit_int_switch(default_label, entries)
                    .map_err(|err| err.into_diagnostic(stmt_span))?;
            }
            SwitchDispatch::String { buckets } => {
                let string_ty = Type::string();
                let selector_slot = self
                    .emitter
                    .take_local(string_ty)
                    .map_err(|err| err.into_diagnostic(stmt_span))?;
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
                    .and_then(|()| self.emit_store(selector_slot, string_ty))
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
                    self.place_label(bucket_label);
                    for (case_str, group_idx) in entries {
                        self.emit_load(selector_slot, string_ty)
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
                            .and_then(|()| self.emit_cond_branch(IFNE, group_labels[*group_idx]))
                            .map_err(|err| err.into_diagnostic(stmt_span))?;
                    }
                    self.emit_goto(default_label)
                        .map_err(|err| err.into_diagnostic(stmt_span))?;
                }
                self.emitter.free_locals_from(first_free);
            }
            SwitchDispatch::StringEmpty => unreachable!("handled above"),
        }

        self.control_stack.push(ControlScope::Switch {
            break_label: end_label,
        });
        for (idx, group) in groups.iter().enumerate() {
            if group.stmts.is_empty() {
                continue;
            }
            self.place_label(group_labels[idx]);
            for inner in &group.stmts {
                self.gen_stmt(inner)?;
            }
        }
        self.finish_switch(first_free, end_label);
        Ok(())
    }

    /// End the scope of the body of a `switch`.
    fn finish_switch(&mut self, first_free: u16, end_label: Label) {
        self.control_stack.pop();
        self.emitter.free_locals_from(first_free);
        self.place_label(end_label);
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
        let mut opcode = if invocation.has_interface_owner() {
            INVOKEINTERFACE
        } else {
            INVOKEVIRTUAL
        };
        match call.receiver() {
            CallReceiver::None => opcode = INVOKESTATIC,
            CallReceiver::DiscardedQualifier => {
                self.gen_discarded_object(qualifier())?;
                opcode = INVOKESTATIC;
            }
            CallReceiver::This => self.emit_this()?,
            CallReceiver::Enclosing(class) => self.emit_instance(class)?,
            CallReceiver::Super => {
                self.emit_this()?;
                opcode = INVOKESPECIAL;
            }
            CallReceiver::Qualifier => self.gen_value(qualifier())?,
            CallReceiver::NewObject => panic!("constructor call in a method call expression"),
        }
        self.gen_arguments(call, args)?;
        self.mark_line(self.exprs.line(expr));
        match call.accessor() {
            Some(accessor) => self.emit_accessor_call(accessor),
            None => self.emit_method_call(opcode, invocation),
        }
    }

    pub(super) fn gen_arguments(
        &mut self,
        call: &ResolvedCall,
        args: &[ExprId],
    ) -> Result<(), CodegenError> {
        self.gen_arguments_after(0, call, args)
    }

    /// Evaluate the arguments of a call of which the first `passed` are on the stack already.
    fn gen_arguments_after(
        &mut self,
        passed: usize,
        call: &ResolvedCall,
        args: &[ExprId],
    ) -> Result<(), CodegenError> {
        let conversions = &call.arguments().conversions()[passed..];
        assert_eq!(args.len(), conversions.len(), "resolved call arity changed");
        let mut parameters = &call.invocation().parameter_types()[passed..];
        let mut packed = None;
        if call.arguments().is_variable_arity() {
            let Some((&Type::Array(array), fixed)) = parameters.split_last() else {
                unreachable!("a method of variable arity has an array parameter at the end");
            };
            parameters = fixed;
            packed = Some(array);
        }
        let (args, packed_args) = args.split_at(parameters.len());
        let (conversions, packed_conversions) = conversions.split_at(parameters.len());
        for (&argument, (&conversion, &parameter)) in
            args.iter().zip(conversions.iter().zip(parameters))
        {
            self.gen_converted_value(argument, conversion, parameter)?;
        }
        if let Some(array) = packed {
            self.gen_array(
                array,
                packed_args,
                packed_conversions,
                Self::gen_converted_value,
            )?;
        }
        self.emit_captured_arguments(call.invocation())
    }

    /// Load the captured variables that a call passes behind its arguments.
    pub(super) fn emit_captured_arguments(
        &mut self,
        invocation: &ResolvedInvocation,
    ) -> Result<(), CodegenError> {
        for variable in self.analysis.captured_arguments(invocation) {
            self.emit_captured(variable.id)?;
        }
        Ok(())
    }

    /// The object is allocated, which initializes its class, after the qualifier and before the
    /// arguments (JLS 25 §15.9.4).
    fn gen_new_object(
        &mut self,
        expr: ExprId,
        new_object: &NewObjectExpr,
    ) -> Result<(), CodegenError> {
        let call = self.analysis.call(expr);
        let constructor = call.invocation();
        let class = constructor.owner();
        let index = self
            .lowering
            .cp
            .class(class.internal_name(self.analysis.classes()))?;
        if let Some(qualifier) = new_object.qualifier {
            self.gen_enclosing_qualifier(qualifier)?;
        }
        self.emitter.emit(Emission::new_object(index, class))?;
        if new_object.qualifier.is_some() {
            self.emit_op(DUP_X1)?;
            self.emit_op(SWAP)?;
        } else {
            self.emit_op(DUP)?;
        }
        if let Some(EnclosingInstance::Current(outer)) = call.enclosing() {
            self.emit_instance(outer)?;
            if new_object.qualifier.is_some() {
                self.emit_op(SWAP)?;
            }
        }
        // The constructor of an anonymous class has a parameter for the qualifier.
        let is_argument = new_object.qualifier.is_some() && new_object.body.is_some();
        self.gen_arguments_after(usize::from(is_argument), call, &new_object.args)?;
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
        self.emit_load(self.local_slot(id), self.info.local_by_id(id).ty)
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

    /// The wrapper class of the variable `target`, whose value an assignment unboxes and boxes
    /// again, and the type of the value.
    fn boxed_variable(&self, target: ExprId) -> Option<(ClassType, PrimitiveType)> {
        match self
            .analysis
            .box_conversion(self.exprs.unwrap_parens(target))?
        {
            BoxConversion::Unboxing { wrapper, value, .. } => Some((wrapper, value)),
            BoxConversion::Boxing { .. } => unreachable!("a variable is not boxed"),
        }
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
        let boxed = self.boxed_variable(target);
        let target_line = self.exprs.first_line(self.exprs.unwrap_parens(target));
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
            let slot = self.local_slot(id);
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
        if let Some((wrapper, value)) = boxed {
            self.mark_line(target_line);
            self.emit_unboxing(wrapper, value)?;
        }
        self.emit_conversion(facts.left())?;
        if op.is_shift() {
            self.gen_shift_distance(value, facts.right())?;
            self.emit_shift(p, op)?;
        } else {
            self.gen_converted_operand(value, facts.right())?;
            self.emit_binop(p, op)?;
        }
        self.emit_conversion(facts.result())?;
        if let Some((wrapper, value)) = boxed {
            self.mark_line(target_line);
            self.emit_boxing(wrapper, value)?;
        }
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
        let boxed = self.boxed_variable(target);
        let target_line = self.exprs.first_line(self.exprs.unwrap_parens(target));
        let target = self.resolve_variable_target(target);
        let target_ty = self.target_type(target);
        if let VariableTarget::Local(id) = target
            && target_ty == PrimitiveType::Int.into()
        {
            let slot = self.local_slot(id);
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
        if let Some((wrapper, value)) = boxed {
            self.mark_line(target_line);
            self.emit_unboxing(wrapper, value)?;
        }
        self.load_const(one)?;
        self.emit_binop(promoted, bin_op)?;
        self.emit_conversion(narrow)?;
        if let Some((wrapper, value)) = boxed {
            self.mark_line(target_line);
            self.emit_boxing(wrapper, value)?;
        }
        if keep_value && form == UpdateForm::Prefix {
            self.emit_target_dup(target)?;
        }
        self.emit_target_store(target)
    }

    // -------- expression values --------

    /// The line where the code of a condition or of an operand of `?:` starts.
    fn operand_line(&self, expr: ExprId) -> u32 {
        match self.analysis.box_conversion(expr) {
            Some(_) => self.exprs.first_line(expr),
            None => self.exprs.line(expr),
        }
    }

    /// Emit `expr`, leaving its value on the stack, boxed or unboxed if its context needs that.
    pub(super) fn gen_value(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        match self.analysis.box_conversion(expr) {
            None => self.gen_unconverted(expr),
            Some(BoxConversion::Boxing { value, wrapper }) => {
                self.gen_primitive(expr, value.target(), Some(value))?;
                self.mark_line(self.exprs.first_line(expr));
                self.emit_boxing(wrapper, value.target())
            }
            Some(BoxConversion::Unboxing {
                wrapper,
                value,
                is_checked,
            }) => {
                self.gen_unconverted(expr)?;
                if is_checked {
                    self.emit_check_cast(Type::Class(wrapper))?;
                }
                self.mark_line(self.exprs.first_line(expr));
                self.emit_unboxing(wrapper, value)
            }
        }
    }

    /// Emit `expr`, leaving a value of its own type on the stack.
    fn gen_unconverted(&mut self, expr: ExprId) -> Result<(), CodegenError> {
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
            if self.analysis.is_unboxed(expr) {
                self.gen_value(expr)?;
            } else {
                self.gen_nonconst(expr)?;
            }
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
            ExprKind::ClassLiteral(_) => self.gen_class_literal(expr),
            ExprKind::This(None) => self.emit_this(),
            ExprKind::This(Some(_)) => match self.analysis.expr_type(expr) {
                Type::Class(ClassType::Source(class)) => self.emit_instance(class),
                other => panic!("`C.this` has the type {other:?}"),
            },
            ExprKind::Super(_) => panic!("`super` is only a qualifier"),
            ExprKind::NewObject(new_object) => self.gen_new_object(expr, new_object),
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
            ExprKind::ReferenceCast { expr: inner, .. } => self.gen_reference_cast(expr, *inner),
            ExprKind::InstanceOf { expr: inner, .. } => {
                self.gen_value(*inner)?;
                let index = self.class_index(self.analysis.tested_type(expr))?;
                self.emitter.emit(Emission::instance_of(index))?;
                Ok(())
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

    fn gen_reference_cast(&mut self, expr: ExprId, inner: ExprId) -> Result<(), CodegenError> {
        self.gen_value(inner)?;
        if self.analysis.is_checked_cast(expr) {
            self.emit_check_cast(self.analysis.expr_type(expr))?;
        }
        Ok(())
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
                self.mark_line(self.operand_line(cond));
                self.gen_branch(cond, None, false)?;
                self.mark_line(self.operand_line(then_expr));
                self.gen_converted_value(then_expr, then_conv, result_ty)
            }
            BooleanFlow::Always(false) => {
                self.mark_line(self.operand_line(cond));
                self.gen_branch(cond, None, true)?;
                self.mark_line(self.operand_line(else_expr));
                self.gen_converted_value(else_expr, else_conv, result_ty)
            }
            BooleanFlow::Dynamic => {
                let base_stack = self.emitter.stack_snapshot();
                let else_label = self.new_label();
                let merge_label = self.new_label();
                let merged_top = is_ref.then(|| stack_value(result_ty));
                self.mark_line(self.operand_line(cond));
                self.gen_branch(cond, Some(else_label), false)?;
                self.mark_line(self.operand_line(then_expr));
                self.gen_converted_value(then_expr, then_conv, result_ty)?;
                if let Some(target) = merged_top {
                    self.emitter.widen_stack_top(target);
                }
                self.emit_goto(merge_label)?;
                self.emitter.restore_stack(base_stack);
                self.place_label(else_label);
                self.mark_line(self.operand_line(else_expr));
                self.gen_converted_value(else_expr, else_conv, result_ty)?;
                if let Some(target) = merged_top {
                    self.emitter.widen_stack_top(target);
                }
                self.place_label(merge_label);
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
