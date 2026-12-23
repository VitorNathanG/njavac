use crate::ast::{
    BinOp, ClassId, ClassType, CmpOp, ExprArena, ExprId, ExprKind, LogOp, Name, NewArrayExpr,
    NewArrayKind, NewObjectExpr, PrimitiveType, Type, UnaryOp,
};
use std::fmt;
use std::num::NonZeroU8;

use crate::diagnostic::{CompileResult, Diagnostic};
use crate::span::Span;

use super::super::constants::{
    BooleanFlow, CompileConstant, ConcatFact, ConstantFact, PrimitiveConstant, eval_boolean_flow,
    eval_constant,
};
use super::super::{
    BinaryExpressionFacts, CallReceiver, CompoundAssignmentFacts, ConditionalFacts, ConstructorId,
    Conversion, DirectAttribution, ExprFacts, FieldAccess, FieldId, InvocationOwner, MethodHeader,
    ResolvedCall, ResolvedInvocation, ResolvedVar, ValueConversion, binary_promote,
    conditional_numeric_type, is_assignment_convertible, is_implicit_constant_narrowing,
    is_integral, is_numeric, is_reference_comparable, is_reference_subtype, is_strict_applicable,
    lub_reference, resolve_class, resolve_type, unary_promote,
};
use super::{ActiveTarget, BoolFlowState, DaDuState, MethodAnalyzer, intersect};

impl<'c> MethodAnalyzer<'_, 'c, '_> {
    fn eval_expr_facts(
        &self,
        exprs: &ExprArena,
        expr: ExprId,
        ty: Type,
    ) -> (ConstantFact, BooleanFlow) {
        let constant = eval_constant(
            exprs,
            expr,
            ty,
            &|child| self.expr_facts.constant_fact(child),
            &|span| match self.resolutions.get(&span) {
                Some(ResolvedVar::Local(id)) => self.locals[id.0].constant.clone(),
                Some(ResolvedVar::Field {
                    id,
                    access: FieldAccess::Direct,
                }) => self.class.fields[id.index()].constant_value.clone(),
                // JLS 25 §15.29 admits only simple names and `TypeName.Identifier`.
                Some(ResolvedVar::Field {
                    access: FieldAccess::Expression,
                    ..
                })
                | None => None,
            },
        );
        let flow = eval_boolean_flow(exprs, expr, ty, constant.primitive(), &|child| {
            self.expr_facts.boolean_flow(child)
        });
        (constant, flow)
    }

    fn record_expr_facts(
        &mut self,
        expr: ExprId,
        exprs: &ExprArena,
        ty: Type,
        attribution: DirectAttribution,
    ) -> (ConstantFact, BooleanFlow) {
        let (constant, flow) = self.eval_expr_facts(exprs, expr, ty);
        self.expr_facts
            .record_expr(expr, ty, attribution, constant.clone(), flow);
        (constant, flow)
    }

    fn const_bool_flow(&self, value: bool, after: super::DaDuState) -> BoolFlowState {
        if value {
            BoolFlowState {
                when_true: after,
                when_false: self.vacuous(),
            }
        } else {
            BoolFlowState {
                when_true: self.vacuous(),
                when_false: after,
            }
        }
    }

    pub(super) fn validate_expr_value(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<Type> {
        let (ty, _) = self.validate_expr(expr, span, exprs, false)?;
        Ok(ty)
    }

    /// Record a call whose expression has type `ty`.
    fn record_call(&mut self, expr: ExprId, ty: Type, call: ResolvedCall, exprs: &ExprArena) {
        let (constant, flow) = self.eval_expr_facts(exprs, expr, ty);
        self.expr_facts.record_call(expr, ty, call, constant, flow);
    }

    fn record_method_call(&mut self, expr: ExprId, call: ResolvedCall, exprs: &ExprArena) -> Type {
        let return_type = call.invocation().return_type();
        self.record_call(expr, return_type, call, exprs);
        return_type
    }

    fn resolve_target(
        &mut self,
        target: ExprId,
        span: Span,
        exprs: &ExprArena,
        is_simple_assign: bool,
    ) -> CompileResult<ActiveTarget> {
        let inner = exprs.unwrap_parens(target);
        match &exprs[inner] {
            ExprKind::Name(name) => {
                if let Some(local) = self.lookup_local(&name.text) {
                    self.record_var_resolution(name.span, ResolvedVar::Local(local.id));
                    return Ok(ActiveTarget::Local(local));
                }
                if let Some(fid) = self.lookup_field(&name.text) {
                    self.check_unqualified_field_context(fid, name.span, is_simple_assign)?;
                    if !is_simple_assign {
                        self.check_unqualified_field_order(fid, name.span)?;
                    }
                    self.record_var_resolution(
                        name.span,
                        ResolvedVar::Field {
                            id: fid,
                            access: FieldAccess::Direct,
                        },
                    );
                    return Ok(ActiveTarget::Field {
                        id: fid,
                        qualified: false,
                    });
                }
                Err(Diagnostic::semantic(
                    name.span,
                    format!("cannot find symbol `{}`", name.text),
                ))
            }
            ExprKind::Select { qualifier, name } => {
                self.resolve_select_target(*qualifier, name, span, exprs, is_simple_assign)
            }
            ExprKind::Index { array, index } => {
                let array_ty = self.validate_expr_value(*array, span, exprs)?;
                let element = self.apply_index(inner, array_ty, *index, span, exprs)?;
                Ok(ActiveTarget::ArrayElement(element))
            }
            _ => Err(Diagnostic::semantic(
                span,
                "left-hand side must be a variable",
            )),
        }
    }

    fn resolve_select_target(
        &mut self,
        qualifier: ExprId,
        name: &Name,
        span: Span,
        exprs: &ExprArena,
        is_simple_assign: bool,
    ) -> CompileResult<ActiveTarget> {
        if let Some(root) = select_chain_root(exprs, qualifier)
            && !self.is_variable_in_scope(&root.text)
        {
            let is_direct = matches!(exprs[qualifier], ExprKind::Name(_));
            let Some(class) = self.class.classes.find(&root.text) else {
                if is_direct
                    && root.text == "System"
                    && matches!(name.text.as_str(), "out" | "in" | "err")
                {
                    return Err(Diagnostic::semantic(
                        name.span,
                        format!("cannot assign a value to final variable `{}`", name.text),
                    ));
                }
                return Err(Diagnostic::unsupported_semantic(
                    name.span,
                    "external qualified field assignment is unsupported",
                ));
            };
            if is_direct {
                let id = self.resolve_class_field(class, name)?;
                return Ok(ActiveTarget::Field {
                    id,
                    qualified: true,
                });
            }
        }
        let is_this = is_this(exprs, qualifier);
        let early_construction = self.early_construction;
        // The target of a simple assignment may name `this` before the
        // constructor call returns. No frame is recorded for such a qualifier.
        self.early_construction &= !(is_this && is_simple_assign);
        let receiver = self.validate_expr_value(qualifier, span, exprs);
        self.early_construction = early_construction;
        let receiver = receiver?;
        if let Type::Class(ClassType::Source(class)) = receiver {
            let id = self.resolve_member_field(class, name, FieldAccess::Expression)?;
            if is_this {
                self.check_early_assignment(id, name.span)?;
            }
            return Ok(ActiveTarget::Field {
                id,
                qualified: !is_this,
            });
        }
        let message = if receiver.is_array() && name.text == "length" {
            "cannot assign a value to final variable `length`".to_owned()
        } else {
            format!("cannot assign to member `{}`", name.text)
        };
        Err(Diagnostic::semantic(name.span, message))
    }

    /// Resolve `name` as a field selected through the name of `class`.
    fn resolve_class_field(&mut self, class: ClassId, name: &Name) -> CompileResult<FieldId> {
        let id = self.resolve_member_field(class, name, FieldAccess::Direct)?;
        if !self.class.fields[id.index()].is_static {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "non-static field `{}` cannot be referenced through the class name",
                    name.text
                ),
            ));
        }
        Ok(id)
    }

    /// Resolve `name` as a member of `class`.
    fn resolve_member_field(
        &mut self,
        class: ClassId,
        name: &Name,
        access: FieldAccess,
    ) -> CompileResult<FieldId> {
        let members = self.class.members_of(class);
        let Some(&id) = members.field_by_name.get(name.text.as_str()) else {
            return Err(Diagnostic::semantic(
                name.span,
                format!("cannot find symbol `{}`", name.text),
            ));
        };
        let visibility = self.class.fields[id.index()].visibility;
        if !self.class.is_accessible(class, visibility) {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "field `{}` has private access in `{}`",
                    name.text,
                    self.class.classes.name(class)
                ),
            ));
        }
        self.record_var_resolution(name.span, ResolvedVar::Field { id, access });
        Ok(id)
    }

    pub(super) fn validate_expr(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        match &exprs[expr] {
            ExprKind::IntLit(_)
            | ExprKind::LongLit(_)
            | ExprKind::FloatLit(_)
            | ExprKind::DoubleLit(_)
            | ExprKind::NullLit
            | ExprKind::CharLit(_)
            | ExprKind::StringLit(_) => {
                let ty = match &exprs[expr] {
                    ExprKind::IntLit(_) => PrimitiveType::Int.into(),
                    ExprKind::LongLit(_) => PrimitiveType::Long.into(),
                    ExprKind::FloatLit(_) => PrimitiveType::Float.into(),
                    ExprKind::DoubleLit(_) => PrimitiveType::Double.into(),
                    ExprKind::NullLit => Type::Null,
                    ExprKind::CharLit(_) => PrimitiveType::Char.into(),
                    ExprKind::StringLit(_) => Type::string(),
                    _ => unreachable!(),
                };
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                Ok((ty, None))
            }
            ExprKind::BoolLit(value) => {
                let ty: Type = PrimitiveType::Boolean.into();
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                let bool_state = self.const_bool_flow(*value, self.flow.clone());
                Ok((ty, Some(bool_state)))
            }
            ExprKind::Name(name) => {
                let ty = self.read_name(name)?;
                let (constant, flow) =
                    self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                self.finish_leaf_expr(expr, ty, constant, flow, in_branch_ctx, false)
            }
            ExprKind::This => {
                if !self.has_this {
                    return Err(Diagnostic::semantic(
                        span,
                        "`this` cannot be referenced from a static context",
                    ));
                }
                if self.early_construction {
                    return Err(Diagnostic::semantic(
                        span,
                        "`this` cannot be referenced before the constructor call returns",
                    ));
                }
                let ty = self.this_type();
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                Ok((ty, None))
            }
            ExprKind::Select { .. } | ExprKind::Index { .. } => {
                self.validate_postfix_chain(expr, span, exprs, in_branch_ctx)
            }
            ExprKind::NewObject(new_object) => {
                let ty = self.validate_new_object(expr, new_object, span, exprs)?;
                Ok((ty, None))
            }
            ExprKind::NewArray(new_array) => {
                let ty = self.validate_new_array(expr, new_array, span, exprs)?;
                Ok((ty, None))
            }
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr: inner,
            } => self.validate_not(expr, *inner, span, exprs),
            ExprKind::Unary { op, expr: inner } => {
                self.validate_unary_non_not(expr, *op, *inner, span, exprs)
            }
            ExprKind::Paren(inner) => {
                let (ty, inner_bool) = self.validate_expr(*inner, span, exprs, in_branch_ctx)?;
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                if !ty.is_boolean() {
                    return Ok((ty, None));
                }
                if self.bytecode_reachable && in_branch_ctx {
                    self.expr_facts.copy_frames(expr, *inner);
                }
                Ok((ty, inner_bool))
            }
            ExprKind::Cast { ty, expr: inner } => {
                let source = self.validate_expr_value(*inner, span, exprs)?;
                let target = *ty;
                if !((is_numeric(source) && is_numeric(target))
                    || (source.is_boolean() && target.is_boolean()))
                {
                    return Err(Diagnostic::semantic(span, "invalid primitive cast"));
                }
                let attribution = DirectAttribution::Operand(Conversion::new(
                    source.primitive(),
                    target.primitive(),
                ));
                let (constant, flow) = self.record_expr_facts(expr, exprs, target, attribution);
                self.finish_leaf_expr(expr, target, constant, flow, in_branch_ctx, false)
            }
            ExprKind::Binary { .. } => self.validate_binary_chain(expr, span, exprs, in_branch_ctx),
            ExprKind::Compare { op, left, right } => {
                let left_ty = self.validate_expr_value(*left, span, exprs)?;
                let right_ty = self.validate_expr_value(*right, span, exprs)?;
                let attribution = self.validate_compare(*op, left_ty, right_ty, span)?;
                let ty: Type = PrimitiveType::Boolean.into();
                let (constant, flow) = self.record_expr_facts(expr, exprs, ty, attribution);
                self.finish_leaf_expr(expr, ty, constant, flow, in_branch_ctx, true)
            }
            ExprKind::Logical { .. } => self.validate_logical(expr, span, exprs, in_branch_ctx),
            ExprKind::Conditional { .. } => {
                self.validate_conditional(expr, span, exprs, in_branch_ctx)
            }
            ExprKind::Assign { .. } => self.validate_assign(expr, span, exprs, in_branch_ctx),
            ExprKind::CompoundAssign { .. } => {
                self.validate_compound_assign(expr, span, exprs, in_branch_ctx)
            }
            ExprKind::Update { target, .. } => self.validate_update(expr, *target, span, exprs),
            ExprKind::Call { target, args } => {
                let return_type = self.validate_call(expr, *target, args, span, exprs, true)?;
                if return_type.is_void() {
                    return Err(Diagnostic::semantic(
                        span,
                        "void expression cannot be used as a value",
                    ));
                }
                let constant = self.expr_facts.constant_fact(expr).clone();
                let flow = self.expr_facts.boolean_flow(expr);
                self.finish_leaf_expr(expr, return_type, constant, flow, in_branch_ctx, false)
            }
        }
    }

    /// Validate consecutive member selections and array accesses iteratively, so
    /// chain length never adds native recursion.
    fn validate_postfix_chain(
        &mut self,
        root: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        let mut steps = Vec::new();
        let mut base = root;
        while let ExprKind::Select {
            qualifier: inner, ..
        }
        | ExprKind::Index { array: inner, .. } = &exprs[base]
        {
            steps.push(base);
            base = *inner;
        }

        let class_field = match (&exprs[base], steps.last().map(|&step| &exprs[step])) {
            (ExprKind::Name(root), Some(ExprKind::Select { name, .. }))
                if !self.is_variable_in_scope(&root.text) =>
            {
                let Some(class) = self.class.classes.find(&root.text) else {
                    return Err(Diagnostic::unsupported_semantic(
                        name.span,
                        "external qualified field access is unsupported",
                    ));
                };
                Some((class, name))
            }
            _ => None,
        };
        let mut ty = if let Some((class, name)) = class_field {
            let id = self.resolve_class_field(class, name)?;
            let ty = self.class.fields[id.index()].ty;
            let step = steps.pop().expect("class field selection is a chain step");
            self.record_expr_facts(step, exprs, ty, DirectAttribution::Leaf);
            ty
        } else {
            self.validate_expr_value(base, span, exprs)?
        };
        for &step in steps.iter().rev() {
            ty = match (&exprs[step], ty) {
                (ExprKind::Select { qualifier, name }, Type::Class(ClassType::Source(class))) => {
                    let id = self.resolve_member_field(class, name, FieldAccess::Expression)?;
                    if is_this(exprs, *qualifier) {
                        self.require_field_assigned(id, name.span)?;
                    }
                    let field_ty = self.class.fields[id.index()].ty;
                    self.record_expr_facts(step, exprs, field_ty, DirectAttribution::Leaf);
                    field_ty
                }
                (ExprKind::Select { name, .. }, _) => {
                    if !ty.is_array() || name.text != "length" {
                        return Err(Diagnostic::semantic(
                            name.span,
                            format!("cannot access member `{}`", name.text),
                        ));
                    }
                    let length = PrimitiveType::Int.into();
                    self.record_expr_facts(step, exprs, length, DirectAttribution::ArrayLength);
                    length
                }
                (ExprKind::Index { index, .. }, _) => {
                    self.apply_index(step, ty, *index, span, exprs)?
                }
                _ => unreachable!("chain steps are selections and array accesses"),
            };
        }

        let constant = self.expr_facts.constant_fact(root).clone();
        let flow = self.expr_facts.boolean_flow(root);
        self.finish_leaf_expr(root, ty, constant, flow, in_branch_ctx, false)
    }

    /// Validate `index` against an already attributed array and record the type
    /// of the array access `expr`.
    fn apply_index(
        &mut self,
        expr: ExprId,
        array_ty: Type,
        index: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<Type> {
        let Some(array) = array_ty.as_array() else {
            return Err(Diagnostic::semantic(span, "array required for indexing"));
        };
        let index_ty = self.validate_expr_value(index, span, exprs)?;
        self.require_int_promotable(index_ty, span, "array index")?;
        let component = array.component_type();
        self.record_expr_facts(expr, exprs, component, DirectAttribution::Leaf);
        Ok(component)
    }

    fn validate_new_array(
        &mut self,
        expr: ExprId,
        new_array: &NewArrayExpr,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<Type> {
        let dims = match &new_array.kind {
            NewArrayKind::Dims {
                dim_exprs,
                empty_dims,
            } => dim_exprs.len().saturating_add(*empty_dims as usize),
            NewArrayKind::Init { dims, .. } => *dims as usize,
        };
        let ty = resolve_type(
            &new_array.base,
            dims,
            new_array.base_span,
            self.class.classes,
        )?;
        match &new_array.kind {
            NewArrayKind::Dims { dim_exprs, .. } => {
                for &dim in dim_exprs {
                    let dim_ty = self.validate_expr_value(dim, span, exprs)?;
                    self.require_int_promotable(dim_ty, span, "array dimension")?;
                }
            }
            NewArrayKind::Init { init, .. } => self.validate_array_init(*init, ty, exprs)?,
        }
        self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
        Ok(ty)
    }

    fn validate_not(
        &mut self,
        expr: ExprId,
        inner: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        let (inner_ty, inner_bool) = self.validate_expr(inner, span, exprs, true)?;
        self.require_boolean(inner_ty, span, "unary `!`")?;
        let inner_bool = inner_bool.expect("boolean operand must yield BoolFlowState");
        let ty: Type = PrimitiveType::Boolean.into();
        let attribution = DirectAttribution::Operand(Conversion::new(
            PrimitiveType::Boolean,
            PrimitiveType::Boolean,
        ));
        let (_, flow) = self.record_expr_facts(expr, exprs, ty, attribution);
        let mut bool_state = BoolFlowState {
            when_true: inner_bool.when_false,
            when_false: inner_bool.when_true,
        };
        if self.bytecode_reachable && flow.code_free().is_none() {
            self.record_bool_frames(expr, flow, &mut bool_state);
        }
        Ok((ty, Some(bool_state)))
    }

    fn validate_unary_non_not(
        &mut self,
        expr: ExprId,
        op: UnaryOp,
        inner: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        let inner_ty = self.validate_expr_value(inner, span, exprs)?;
        match op {
            UnaryOp::Plus => self.require_numeric(inner_ty, span, "unary `+`")?,
            UnaryOp::Neg => self.require_numeric(inner_ty, span, "unary `-`")?,
            UnaryOp::BitNot => self.require_integral(inner_ty, span, "unary `~`")?,
            UnaryOp::Not => unreachable!("handled above"),
        }
        let promoted: Type = unary_promote(inner_ty.primitive()).into();
        let attribution =
            DirectAttribution::Operand(Conversion::new(inner_ty.primitive(), promoted.primitive()));
        self.record_expr_facts(expr, exprs, promoted, attribution);
        Ok((promoted, None))
    }

    /// Validate any binary/parenthesized expression tree iteratively so deep
    /// left- or right-associated `+` chains stay O(1) in Rust call-stack depth
    /// and O(total UTF-16 units) in time and memory while preserving strict
    /// left-to-right attribution order.
    fn validate_binary_chain(
        &mut self,
        root: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        enum Work {
            Eval(ExprId),
            FinishParen(ExprId),
            EvalRight {
                expr: ExprId,
                op: BinOp,
                right: ExprId,
            },
            CombineBinary {
                expr: ExprId,
                op: BinOp,
            },
        }

        fn absorb_pending(
            expr_facts: &mut ExprFacts,
            expr: ExprId,
            pending_attr: Option<DirectAttribution>,
        ) {
            if let Some(attr) = pending_attr {
                expr_facts.record_expr(
                    expr,
                    Type::string(),
                    attr,
                    ConstantFact::NonConstant,
                    BooleanFlow::Dynamic,
                );
            }
        }

        fn flush_pending(
            expr_facts: &mut ExprFacts,
            expr: ExprId,
            val: ConcatFact,
            pending_attr: Option<DirectAttribution>,
        ) -> ConstantFact {
            let fact = val.into_fact();
            if let Some(attr) = pending_attr {
                expr_facts.record_expr(
                    expr,
                    Type::string(),
                    attr,
                    fact.clone(),
                    BooleanFlow::Dynamic,
                );
            }
            fact
        }

        let mut work = vec![Work::Eval(root)];
        let mut stack: Vec<(ExprId, Type, ConcatFact, Option<DirectAttribution>)> = Vec::new();

        while let Some(step) = work.pop() {
            match step {
                Work::Eval(expr) => match &exprs[expr] {
                    ExprKind::Paren(inner) => {
                        work.push(Work::FinishParen(expr));
                        work.push(Work::Eval(*inner));
                    }
                    ExprKind::Binary { op, left, right } => {
                        work.push(Work::EvalRight {
                            expr,
                            op: *op,
                            right: *right,
                        });
                        work.push(Work::Eval(*left));
                    }
                    _ => {
                        let ty = self.validate_expr_value(expr, span, exprs)?;
                        let fact = self.expr_facts.constant_fact(expr).clone();
                        stack.push((expr, ty, ConcatFact::Fact(fact), None));
                    }
                },
                Work::FinishParen(expr) => {
                    let (inner_expr, ty, inner_val, inner_attr) =
                        stack.pop().expect("missing parenthesized operand");
                    if inner_attr.is_some() {
                        absorb_pending(self.expr_facts, inner_expr, inner_attr);
                        stack.push((
                            expr,
                            ty,
                            inner_val.fold_paren(),
                            Some(DirectAttribution::Leaf),
                        ));
                    } else {
                        let (fact, _) =
                            self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                        stack.push((expr, ty, ConcatFact::Fact(fact), None));
                    }
                }
                Work::EvalRight { expr, op, right } => {
                    work.push(Work::CombineBinary { expr, op });
                    work.push(Work::Eval(right));
                }
                Work::CombineBinary { expr, op } => {
                    let (right_expr, right_ty, right_val, right_attr) =
                        stack.pop().expect("missing right binary operand");
                    let (left_expr, left_ty, left_val, left_attr) =
                        stack.pop().expect("missing left binary operand");
                    let (ty, attribution) = self.validate_binary(op, left_ty, right_ty, span)?;
                    if matches!(attribution, DirectAttribution::StringConcat) {
                        if left_val.is_constant_value() && right_val.is_constant_value() {
                            absorb_pending(self.expr_facts, left_expr, left_attr);
                            absorb_pending(self.expr_facts, right_expr, right_attr);
                            stack.push((
                                expr,
                                ty,
                                ConcatFact::combine(left_val, right_val),
                                Some(DirectAttribution::StringConcat),
                            ));
                        } else {
                            let lf = flush_pending(self.expr_facts, left_expr, left_val, left_attr);
                            let rf =
                                flush_pending(self.expr_facts, right_expr, right_val, right_attr);
                            let fact =
                                ConcatFact::combine(ConcatFact::Fact(lf), ConcatFact::Fact(rf))
                                    .into_fact();
                            self.expr_facts.record_expr(
                                expr,
                                ty,
                                DirectAttribution::StringConcat,
                                fact.clone(),
                                BooleanFlow::Dynamic,
                            );
                            stack.push((expr, ty, ConcatFact::Fact(fact), None));
                        }
                    } else {
                        debug_assert!(left_attr.is_none() && right_attr.is_none());
                        let (fact, _) = self.record_expr_facts(expr, exprs, ty, attribution);
                        stack.push((expr, ty, ConcatFact::Fact(fact), None));
                    }
                }
            }
        }

        debug_assert_eq!(stack.len(), 1);
        let (root_expr, ty, root_val, root_attr) = stack.pop().expect("missing binary root");
        debug_assert_eq!(root_expr, root);
        let flow = if root_attr.is_some() {
            BooleanFlow::Dynamic
        } else {
            self.expr_facts.boolean_flow(root)
        };
        let constant = flush_pending(self.expr_facts, root, root_val, root_attr);
        self.finish_leaf_expr(root, ty, constant, flow, in_branch_ctx, false)
    }

    fn validate_logical(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        let ExprKind::Logical { op, left, right } = exprs[expr] else {
            unreachable!()
        };
        let incoming_reachable = self.bytecode_reachable;
        let (left_ty, left_bool) = self.validate_expr(left, span, exprs, true)?;
        self.require_boolean(left_ty, span, "logical operator")?;
        let left_bool = left_bool.expect("boolean left operand must yield BoolFlowState");
        let left_flow = self.expr_facts.boolean_flow(left);
        let post_left = self.flow.clone();
        let right_in_branch = in_branch_ctx || left_flow.code_free() != Some(op == LogOp::And);

        let BoolFlowState {
            when_true: left_wt,
            when_false: left_wf,
        } = left_bool;
        let (right_entry, right_reachable, short_state) = match op {
            LogOp::And => (
                left_wt,
                incoming_reachable && left_flow.when_true(),
                left_wf,
            ),
            LogOp::Or => (
                left_wf,
                incoming_reachable && left_flow.when_false(),
                left_wt,
            ),
        };
        self.flow = right_entry;
        self.bytecode_reachable = right_reachable;
        let right_res = self.validate_expr(right, span, exprs, right_in_branch);
        self.bytecode_reachable = incoming_reachable;
        let (right_ty, right_bool) = right_res?;
        self.require_boolean(right_ty, span, "logical operator")?;
        let right_bool = right_bool.expect("boolean right operand must yield BoolFlowState");
        let (when_true, when_false) = match op {
            LogOp::And => (
                right_bool.when_true,
                intersect(short_state, &right_bool.when_false, Some(&post_left)),
            ),
            LogOp::Or => (
                intersect(short_state, &right_bool.when_true, Some(&post_left)),
                right_bool.when_false,
            ),
        };

        let ty: Type = PrimitiveType::Boolean.into();
        let attribution = DirectAttribution::Binary(BinaryExpressionFacts {
            left: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
            right: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
            promoted_type: PrimitiveType::Boolean,
        });
        let (constant, flow) = self.record_expr_facts(expr, exprs, ty, attribution);
        let mut bool_state = self.finalize_bool_flow(
            post_left,
            constant,
            BoolFlowState {
                when_true,
                when_false,
            },
        );
        if self.bytecode_reachable && flow.code_free().is_none() && right_in_branch {
            self.record_bool_frames(expr, flow, &mut bool_state);
        }
        Ok((ty, Some(bool_state)))
    }

    fn validate_conditional(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        let ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } = exprs[expr]
        else {
            unreachable!()
        };
        let incoming_reachable = self.bytecode_reachable;
        let (cond_ty, cond_bool) = self.validate_expr(cond, span, exprs, true)?;
        self.require_boolean(cond_ty, span, "conditional condition")?;
        let cond_bool = cond_bool.expect("boolean condition must yield BoolFlowState");
        let cond_flow = self.expr_facts.boolean_flow(cond);
        let post_cond = self.flow.clone();

        self.flow = cond_bool.when_true;
        self.bytecode_reachable = incoming_reachable && cond_flow.when_true();
        let then_res = self.validate_expr(then_expr, span, exprs, in_branch_ctx);
        self.bytecode_reachable = incoming_reachable;
        let (then_ty, then_bool) = then_res?;
        let then_after = std::mem::replace(&mut self.flow, cond_bool.when_false);

        self.bytecode_reachable = incoming_reachable && cond_flow.when_false();
        let else_res = self.validate_expr(else_expr, span, exprs, in_branch_ctx);
        self.bytecode_reachable = incoming_reachable;
        let (else_ty, else_bool) = else_res?;
        let else_after = std::mem::replace(&mut self.flow, DaDuState::entry());

        if then_ty.is_boolean() && else_ty.is_boolean() {
            let then_bool = then_bool.expect("boolean then arm must yield BoolFlowState");
            let else_bool = else_bool.expect("boolean else arm must yield BoolFlowState");
            let when_true = intersect(then_bool.when_true, &else_bool.when_true, Some(&post_cond));
            let when_false = intersect(
                then_bool.when_false,
                &else_bool.when_false,
                Some(&post_cond),
            );
            let ty: Type = PrimitiveType::Boolean.into();
            let facts = ConditionalFacts {
                then_conv: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                else_conv: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
            };
            let (constant, flow) =
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Conditional(facts));
            let mut bool_state = self.finalize_bool_flow(
                post_cond,
                constant,
                BoolFlowState {
                    when_true,
                    when_false,
                },
            );
            if self.bytecode_reachable
                && flow.code_free().is_none()
                && (in_branch_ctx || cond_flow == BooleanFlow::Dynamic)
            {
                self.record_bool_frames(expr, flow, &mut bool_state);
            }
            return Ok((ty, Some(bool_state)));
        }

        if is_numeric(then_ty) && is_numeric(else_ty) {
            let t = then_ty.primitive();
            let e = else_ty.primitive();
            let result_prim = conditional_numeric_type(
                t,
                e,
                self.expr_facts.expr_primitive_constant(then_expr),
                self.expr_facts.expr_primitive_constant(else_expr),
            );
            let ty: Type = result_prim.into();
            let facts = ConditionalFacts {
                then_conv: Conversion::new(t, result_prim),
                else_conv: Conversion::new(e, result_prim),
            };
            self.flow = intersect(then_after, &else_after, Some(&post_cond));
            self.record_expr_facts(expr, exprs, ty, DirectAttribution::Conditional(facts));
            if self.bytecode_reachable && cond_flow == BooleanFlow::Dynamic {
                let after_id = self.materialize_frame_locals();
                self.expr_facts.record_same_frame(expr, after_id);
            }
            return Ok((ty, None));
        }

        if then_ty.is_reference_or_null() && else_ty.is_reference_or_null() {
            let ty = lub_reference(then_ty, else_ty);
            self.flow = intersect(then_after, &else_after, Some(&post_cond));
            self.record_expr_facts(expr, exprs, ty, DirectAttribution::RefConditional);
            if self.bytecode_reachable && cond_flow == BooleanFlow::Dynamic {
                let after_id = self.materialize_frame_locals();
                self.expr_facts.record_same_frame(expr, after_id);
            }
            return Ok((ty, None));
        }

        Err(Diagnostic::unsupported_semantic(
            span,
            "conditional expression requires matching boolean, numeric, or reference arms",
        ))
    }

    fn validate_assign(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        let ExprKind::Assign { target, value } = exprs[expr] else {
            unreachable!()
        };
        let var = self.resolve_target(target, span, exprs, true)?;
        self.require_target_writable(var, span)?;
        let target_ty = self.target_type(var);
        let source_ty = self.validate_expr_value(value, span, exprs)?;
        let conversion = self.require_assignable(target_ty, source_ty, value, span)?;
        self.require_target_blank_final_unassigned(var, span)?;
        self.record_blank_final_assign(var, span);
        self.mark_target_assigned(var);
        let (constant, flow) = self.record_expr_facts(
            expr,
            exprs,
            target_ty,
            DirectAttribution::Assign(conversion),
        );
        self.finish_leaf_expr(expr, target_ty, constant, flow, in_branch_ctx, false)
    }

    fn validate_compound_assign(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        let ExprKind::CompoundAssign { op, target, value } = exprs[expr] else {
            unreachable!()
        };
        let var = self.resolve_target(target, span, exprs, false)?;
        self.require_target_writable(var, span)?;
        self.require_target_assigned(var, span)?;
        let target_ty = self.target_type(var);
        let source_ty = self.validate_expr_value(value, span, exprs)?;
        let attribution = if target_ty.as_primitive().is_none() {
            if op == BinOp::Add
                && (target_ty.is_string()
                    || (source_ty.is_string() && is_reference_subtype(source_ty, target_ty)))
            {
                DirectAttribution::StringConcat
            } else {
                return Err(Diagnostic::semantic(
                    span,
                    "invalid compound assignment operands",
                ));
            }
        } else {
            DirectAttribution::Compound(self.require_compound(op, target_ty, source_ty, span)?)
        };
        self.require_target_blank_final_unassigned(var, span)?;
        self.record_blank_final_assign(var, span);
        self.mark_target_assigned(var);
        let (constant, flow) = self.record_expr_facts(expr, exprs, target_ty, attribution);
        self.finish_leaf_expr(expr, target_ty, constant, flow, in_branch_ctx, false)
    }

    fn validate_update(
        &mut self,
        expr: ExprId,
        target: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        let var = self.resolve_target(target, span, exprs, false)?;
        self.require_target_writable(var, span)?;
        self.require_target_assigned(var, span)?;
        let target_ty = self.target_type(var);
        self.require_numeric(target_ty, span, "increment/decrement operator")?;
        self.require_target_blank_final_unassigned(var, span)?;
        let target_prim = target_ty.primitive();
        let conversion = Conversion::new(unary_promote(target_prim), target_prim);
        self.record_blank_final_assign(var, span);
        self.mark_target_assigned(var);
        self.record_expr_facts(
            expr,
            exprs,
            target_ty,
            DirectAttribution::Operand(conversion),
        );
        Ok((target_ty, None))
    }

    fn finalize_bool_flow(
        &mut self,
        incoming: super::DaDuState,
        constant: ConstantFact,
        structural: BoolFlowState,
    ) -> BoolFlowState {
        if let ConstantFact::Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(v))) =
            constant
        {
            self.flow = incoming.clone();
            self.const_bool_flow(v, incoming)
        } else {
            self.flow = intersect(
                structural.when_true.clone(),
                &structural.when_false,
                Some(&incoming),
            );
            structural
        }
    }

    fn finish_leaf_expr(
        &mut self,
        expr: ExprId,
        ty: Type,
        constant: ConstantFact,
        flow: BooleanFlow,
        in_branch_ctx: bool,
        always_materialize: bool,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        if !ty.is_boolean() {
            return Ok((ty, None));
        }
        if let ConstantFact::Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(v))) =
            constant
        {
            let bool_state = self.const_bool_flow(v, self.flow.clone());
            return Ok((ty, Some(bool_state)));
        }
        if self.bytecode_reachable
            && flow.code_free().is_none()
            && (in_branch_ctx || always_materialize)
        {
            let id = self.materialize_frame_locals();
            self.expr_facts.record_same_frame(expr, id);
        }
        let after = self.flow.clone();
        Ok((
            ty,
            Some(BoolFlowState {
                when_true: after.clone(),
                when_false: after,
            }),
        ))
    }

    /// The methods named `name` that are members of the source class `class`, or
    /// of `java.lang.Object` without one.
    fn method_candidates(&self, class: Option<ClassId>, name: &str) -> Vec<MethodCandidate<'c>> {
        let mut candidates = Vec::new();
        if let Some(class) = class {
            let members = self.class.members_of(class);
            let declared = members.methods_by_name.get(name).into_iter().flatten();
            candidates.extend(declared.map(|id| MethodCandidate::Declared {
                owner: class,
                header: &members.method_headers[id.index()],
            }));
        }
        let declared_count = candidates.len();
        for method in OBJECT_METHODS.iter().filter(|method| method.name == name) {
            let is_overridden = candidates[..declared_count]
                .iter()
                .any(|declared| declared.params() == method.params);
            if !is_overridden {
                candidates.push(MethodCandidate::Inherited(method));
            }
        }
        candidates
    }

    /// The access that keeps the analyzed class from selecting `candidate`
    /// through a value of `class`, with the class that restricts it.
    fn denied_access(
        &self,
        candidate: &MethodCandidate<'_>,
        class: Option<ClassId>,
    ) -> Option<(&'static str, &'c str)> {
        match candidate {
            MethodCandidate::Declared { owner, header } => {
                (!self.class.is_accessible(*owner, header.visibility))
                    .then(|| ("private", self.class.classes.name(*owner)))
            }
            MethodCandidate::Inherited(method) => (method.is_protected
                && class != Some(self.class.this_class()))
            .then_some(("protected", "java.lang.Object")),
        }
    }

    /// Validate the arguments and select the most specific applicable candidate
    /// that is accessible.
    fn select_candidate<'k>(
        &mut self,
        candidates: Vec<MethodCandidate<'k>>,
        callee: Callee<'_>,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        in_value_context: bool,
    ) -> CompileResult<(MethodCandidate<'k>, Vec<Type>)> {
        let mut arity_matches = candidates;
        arity_matches.retain(|candidate| candidate.params().len() == args.len());
        let mut denied = None;
        arity_matches.retain(|candidate| {
            let access = self.denied_access(candidate, callee.class);
            denied = denied.or(access);
            access.is_none()
        });
        if arity_matches.is_empty() {
            let message = match denied {
                Some((access, owner)) => format!("{callee} has {access} access in `{owner}`"),
                None => format!("cannot find {callee} with {} argument(s)", args.len()),
            };
            return Err(Diagnostic::semantic(callee.name.span, message));
        }
        if in_value_context && arity_matches.iter().all(MethodCandidate::is_void) {
            return Err(Diagnostic::semantic(
                span,
                "void expression cannot be used as a value",
            ));
        }

        let mut arg_types = Vec::with_capacity(args.len());
        for &arg in args {
            arg_types.push(self.validate_expr_value(arg, span, exprs)?);
        }

        match select_strict_overload(&arity_matches, |candidate| candidate.params(), &arg_types) {
            Ok(&chosen) => Ok((chosen, arg_types)),
            Err(OverloadError::NoneApplicable) => Err(Diagnostic::semantic(
                callee.name.span,
                format!("no suitable overload found for {callee}"),
            )),
            Err(OverloadError::Ambiguous) => Err(Diagnostic::semantic(
                callee.name.span,
                format!("reference to {callee} is ambiguous"),
            )),
        }
    }

    fn resolve_method_call(
        &mut self,
        qualifier: MethodQualifier,
        name: &Name,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        in_value_context: bool,
    ) -> CompileResult<ResolvedCall> {
        let class = match qualifier {
            MethodQualifier::None => Some(self.class.this_class()),
            MethodQualifier::ClassName(class)
            | MethodQualifier::Expression(Type::Class(ClassType::Source(class))) => Some(class),
            MethodQualifier::Expression(_) => None,
        };
        let candidates = self.method_candidates(class, &name.text);
        let callee = Callee {
            kind: "method",
            class,
            name,
        };
        let (chosen, arg_types) =
            self.select_candidate(candidates, callee, args, span, exprs, in_value_context)?;

        let is_static =
            matches!(chosen, MethodCandidate::Declared { header, .. } if header.is_static);
        let receiver = match (qualifier, is_static) {
            (MethodQualifier::None | MethodQualifier::ClassName(_), true) => CallReceiver::None,
            (MethodQualifier::Expression(_), true) => CallReceiver::DiscardedQualifier,
            (MethodQualifier::Expression(_), false) => CallReceiver::Qualifier,
            (MethodQualifier::None, false) if self.early_construction => {
                return Err(Diagnostic::semantic(
                    name.span,
                    format!("{callee} cannot be called before the constructor call returns"),
                ));
            }
            (MethodQualifier::None, false) if self.has_this => CallReceiver::This,
            (MethodQualifier::None | MethodQualifier::ClassName(_), false) => {
                return Err(Diagnostic::semantic(
                    name.span,
                    format!("non-static {callee} cannot be referenced from a static context"),
                ));
            }
        };
        match chosen {
            MethodCandidate::Declared { owner, header } => Ok(ResolvedCall::declared(
                self.class.classes,
                owner,
                receiver,
                header,
                &arg_types,
            )),
            MethodCandidate::Inherited(method) => match method.call {
                ObjectMethodCall::Supported { return_type } => {
                    // `String` overrides every supported method.
                    let owner = match qualifier {
                        MethodQualifier::Expression(receiver) if receiver.is_string() => {
                            ClassType::String
                        }
                        _ => ClassType::Object,
                    };
                    let invocation = ResolvedInvocation::new(
                        self.class.classes,
                        InvocationOwner::Class(owner),
                        method.name,
                        method.params.to_vec(),
                        return_type,
                    );
                    Ok(ResolvedCall::new(receiver, invocation, &arg_types))
                }
                ObjectMethodCall::Unsupported => Err(Diagnostic::unsupported_semantic(
                    name.span,
                    format!("`java.lang.Object` {callee} is unsupported"),
                )),
                ObjectMethodCall::Throws => Err(Diagnostic::semantic(
                    name.span,
                    format!("unreported checked exception thrown by {callee}"),
                )),
            },
        }
    }

    /// Validate the arguments and select a constructor of `class`. Return its
    /// identifier and the call.
    pub(super) fn select_constructor(
        &mut self,
        class: ClassId,
        name: &Name,
        args: &[ExprId],
        receiver: CallReceiver,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<(ConstructorId, ResolvedCall)> {
        let headers = &self.class.members_of(class).constructor_headers;
        let candidates = headers
            .iter()
            .map(|header| MethodCandidate::Declared {
                owner: class,
                header,
            })
            .collect();
        let callee = Callee {
            kind: "constructor",
            class: Some(class),
            name,
        };
        let (chosen, arg_types) =
            self.select_candidate(candidates, callee, args, span, exprs, false)?;
        let index = headers
            .iter()
            .position(|header| header.params == chosen.params())
            .expect("selected constructor is declared");
        let call = ResolvedCall::declared(
            self.class.classes,
            class,
            receiver,
            &headers[index],
            &arg_types,
        );
        Ok((ConstructorId(index), call))
    }

    fn validate_new_object(
        &mut self,
        expr: ExprId,
        new_object: &NewObjectExpr,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<Type> {
        let name = &new_object.class;
        let class_type = resolve_class(&name.text, name.span, self.class.classes)?;
        let (call, class_type) = match class_type {
            ClassType::Source(class) => {
                let (_, call) = self.select_constructor(
                    class,
                    name,
                    &new_object.args,
                    CallReceiver::NewObject,
                    span,
                    exprs,
                )?;
                (call, class_type)
            }
            ClassType::Object if new_object.args.is_empty() => {
                let invocation = ResolvedInvocation::object_constructor(self.class.classes);
                let call = ResolvedCall::new(CallReceiver::NewObject, invocation, &[]);
                (call, class_type)
            }
            ClassType::Object => {
                return Err(Diagnostic::semantic(
                    name.span,
                    "the constructor of `java.lang.Object` takes no arguments",
                ));
            }
            ClassType::String | ClassType::Serializable | ClassType::CloneableSerializable => {
                return Err(Diagnostic::unsupported_semantic(
                    name.span,
                    format!("creating an object of class `{}` is unsupported", name.text),
                ));
            }
        };
        let ty = Type::Class(class_type);
        self.record_call(expr, ty, call, exprs);
        Ok(ty)
    }

    pub(super) fn validate_call(
        &mut self,
        expr: ExprId,
        target: ExprId,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        in_value_context: bool,
    ) -> CompileResult<Type> {
        let (qualifier, method_name) = match &exprs[target] {
            ExprKind::Name(method_name) => {
                let call = self.resolve_method_call(
                    MethodQualifier::None,
                    method_name,
                    args,
                    span,
                    exprs,
                    in_value_context,
                )?;
                return Ok(self.record_method_call(expr, call, exprs));
            }
            ExprKind::Select { qualifier, name } => (*qualifier, name),
            other => panic!("parser produced an invalid call target: {other:?}"),
        };

        if let Some(root) = select_chain_root(exprs, qualifier)
            && !self.is_variable_in_scope(&root.text)
        {
            let Some(class) = self.class.classes.find(&root.text) else {
                if root.text == "System"
                    && let ExprKind::Select {
                        qualifier: system,
                        name: field,
                    } = &exprs[qualifier]
                    && matches!(exprs[*system], ExprKind::Name(_))
                    && field.text == "out"
                    && let Some(member) = print_member(&method_name.text)
                {
                    let call =
                        self.resolve_print_call(member, args, span, exprs, in_value_context)?;
                    return Ok(self.record_method_call(expr, call, exprs));
                }
                return Err(Diagnostic::unsupported_semantic(
                    method_name.span,
                    "only System.out.println/print(...) external calls are supported",
                ));
            };
            if matches!(exprs[qualifier], ExprKind::Name(_)) {
                let call = self.resolve_method_call(
                    MethodQualifier::ClassName(class),
                    method_name,
                    args,
                    span,
                    exprs,
                    in_value_context,
                )?;
                return Ok(self.record_method_call(expr, call, exprs));
            }
        }

        let receiver = self.validate_expr_value(qualifier, span, exprs)?;
        if receiver.is_array() && method_name.text == "clone" && args.is_empty() {
            self.record_expr_facts(expr, exprs, receiver, DirectAttribution::ArrayClone);
            return Ok(receiver);
        }
        if receiver.is_string() && !is_object_method_of_string(&method_name.text) {
            return Err(Diagnostic::unsupported_semantic(
                method_name.span,
                format!("`String` method `{}` is unsupported", method_name.text),
            ));
        }
        if !receiver.is_reference() {
            return Err(Diagnostic::semantic(
                method_name.span,
                format!(
                    "cannot invoke `{}` on a value of type `{}`",
                    method_name.text,
                    receiver.source_name(self.class.classes)
                ),
            ));
        }
        let call = self.resolve_method_call(
            MethodQualifier::Expression(receiver),
            method_name,
            args,
            span,
            exprs,
            in_value_context,
        )?;
        Ok(self.record_method_call(expr, call, exprs))
    }

    fn resolve_print_call(
        &mut self,
        member: &'static str,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        in_value_context: bool,
    ) -> CompileResult<ResolvedCall> {
        if args.len() > 1 || (args.is_empty() && member == "print") {
            return Err(Diagnostic::semantic(
                span,
                format!("no suitable overload found for System.out.{member}"),
            ));
        }
        if in_value_context {
            return Err(Diagnostic::semantic(
                span,
                "void expression cannot be used as a value",
            ));
        }
        let &[argument] = args else {
            return Ok(ResolvedCall::print_stream(
                self.class.classes,
                "println",
                None,
            ));
        };

        let arg_ty = self.validate_expr_value(argument, span, exprs)?;
        let candidates = [
            Type::Primitive(PrimitiveType::Boolean),
            Type::Primitive(PrimitiveType::Char),
            Type::Primitive(PrimitiveType::Int),
            Type::Primitive(PrimitiveType::Long),
            Type::Primitive(PrimitiveType::Float),
            Type::Primitive(PrimitiveType::Double),
            Type::array(PrimitiveType::Char, NonZeroU8::MIN),
            Type::string(),
            Type::object(),
        ];
        match select_strict_overload(&candidates, std::slice::from_ref, &[arg_ty]) {
            Ok(&chosen) => Ok(ResolvedCall::print_stream(
                self.class.classes,
                member,
                Some((arg_ty, chosen)),
            )),
            Err(OverloadError::NoneApplicable) => Err(Diagnostic::semantic(
                span,
                format!("no suitable overload found for System.out.{member}"),
            )),
            Err(OverloadError::Ambiguous) => Err(Diagnostic::semantic(
                span,
                format!("reference to `{member}` is ambiguous"),
            )),
        }
    }

    fn validate_binary(
        &self,
        op: BinOp,
        left: Type,
        right: Type,
        span: Span,
    ) -> CompileResult<(Type, DirectAttribution)> {
        if op == BinOp::Add && (left.is_string() || right.is_string()) {
            return Ok((Type::string(), DirectAttribution::StringConcat));
        }
        if matches!(op, BinOp::And | BinOp::Or | BinOp::Xor)
            && left.is_boolean()
            && right.is_boolean()
        {
            return Ok((
                PrimitiveType::Boolean.into(),
                DirectAttribution::Binary(BinaryExpressionFacts {
                    left: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    right: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    promoted_type: PrimitiveType::Boolean,
                }),
            ));
        }
        if op.is_shift() {
            self.require_integral(left, span, "shift operator")?;
            self.require_integral(right, span, "shift operator")?;
            let promoted = unary_promote(left.primitive());
            let right_promoted = unary_promote(right.primitive());
            return Ok((
                promoted.into(),
                DirectAttribution::Binary(BinaryExpressionFacts {
                    left: Conversion::new(left.primitive(), promoted),
                    right: Conversion::new(right.primitive(), right_promoted),
                    promoted_type: promoted,
                }),
            ));
        }
        if matches!(op, BinOp::And | BinOp::Or | BinOp::Xor) {
            self.require_integral(left, span, "bitwise operator")?;
            self.require_integral(right, span, "bitwise operator")?;
        } else {
            self.require_numeric(left, span, "arithmetic operator")?;
            self.require_numeric(right, span, "arithmetic operator")?;
        }
        let result = binary_promote(left.primitive(), right.primitive());
        Ok((
            result.into(),
            DirectAttribution::Binary(BinaryExpressionFacts {
                left: Conversion::new(left.primitive(), result),
                right: Conversion::new(right.primitive(), result),
                promoted_type: result,
            }),
        ))
    }

    fn validate_compare(
        &self,
        op: CmpOp,
        left: Type,
        right: Type,
        span: Span,
    ) -> CompileResult<DirectAttribution> {
        if matches!(op, CmpOp::Eq | CmpOp::Ne) {
            if left.is_reference_or_null() && right.is_reference_or_null() {
                if is_reference_comparable(left, right) {
                    return Ok(DirectAttribution::RefCompare);
                }
                return Err(Diagnostic::semantic(
                    span,
                    format!(
                        "incomparable types: `{}` and `{}`",
                        left.source_name(self.class.classes),
                        right.source_name(self.class.classes)
                    ),
                ));
            }
            if left.is_boolean() && right.is_boolean() {
                return Ok(DirectAttribution::Binary(BinaryExpressionFacts {
                    left: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    right: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    promoted_type: PrimitiveType::Boolean,
                }));
            }
            if !(is_numeric(left) && is_numeric(right)) {
                return Err(Diagnostic::semantic(span, "invalid equality operands"));
            }
        } else {
            self.require_numeric(left, span, "relational operator")?;
            self.require_numeric(right, span, "relational operator")?;
        }
        let promoted = binary_promote(left.primitive(), right.primitive());
        Ok(DirectAttribution::Binary(BinaryExpressionFacts {
            left: Conversion::new(left.primitive(), promoted),
            right: Conversion::new(right.primitive(), promoted),
            promoted_type: promoted,
        }))
    }

    pub(super) fn require_assignable(
        &self,
        target: Type,
        source: Type,
        expr: ExprId,
        span: Span,
    ) -> CompileResult<ValueConversion> {
        if is_assignment_convertible(target, source) {
            return Ok(ValueConversion::from_convertible(source, target));
        }
        if is_implicit_constant_narrowing(
            target,
            source,
            self.expr_facts.expr_primitive_constant(expr),
        ) {
            return Ok(ValueConversion::Primitive(Conversion::new(
                source.primitive(),
                target.primitive(),
            )));
        }
        Err(Diagnostic::semantic(
            span,
            format!(
                "cannot assign `{}` to `{}`",
                source.source_name(self.class.classes),
                target.source_name(self.class.classes)
            ),
        ))
    }

    pub(super) fn require_compound(
        &self,
        op: BinOp,
        target: Type,
        source: Type,
        span: Span,
    ) -> CompileResult<CompoundAssignmentFacts> {
        let valid = if op.is_shift() {
            is_integral(target) && is_integral(source)
        } else if matches!(op, BinOp::And | BinOp::Or | BinOp::Xor) {
            (is_integral(target) && is_integral(source))
                || (target.is_boolean() && source.is_boolean())
        } else {
            is_numeric(target) && is_numeric(source)
        };
        if valid {
            let promoted = if op.is_shift() {
                unary_promote(target.primitive())
            } else if target.is_boolean() {
                PrimitiveType::Boolean
            } else {
                binary_promote(target.primitive(), source.primitive())
            };
            let right_target = if op.is_shift() {
                unary_promote(source.primitive())
            } else {
                promoted
            };
            Ok(CompoundAssignmentFacts {
                left: Conversion::new(target.primitive(), promoted),
                right: Conversion::new(source.primitive(), right_target),
                result: Conversion::new(promoted, target.primitive()),
                promoted_type: promoted,
            })
        } else {
            Err(Diagnostic::semantic(
                span,
                "invalid compound assignment operands",
            ))
        }
    }

    fn require_numeric(&self, ty: Type, span: Span, context: &str) -> CompileResult<()> {
        if is_numeric(ty) {
            Ok(())
        } else {
            Err(Diagnostic::semantic(
                span,
                format!("{context} requires numeric operands"),
            ))
        }
    }

    fn require_integral(&self, ty: Type, span: Span, context: &str) -> CompileResult<()> {
        if is_integral(ty) {
            Ok(())
        } else {
            Err(Diagnostic::semantic(
                span,
                format!("{context} requires integral operands"),
            ))
        }
    }

    /// Require a type that unary numeric promotion turns into `int`.
    fn require_int_promotable(&self, ty: Type, span: Span, context: &str) -> CompileResult<()> {
        if is_integral(ty) && unary_promote(ty.primitive()) == PrimitiveType::Int {
            Ok(())
        } else {
            Err(Diagnostic::semantic(
                span,
                format!("{context} must have type byte, short, char, or int"),
            ))
        }
    }

    pub(super) fn require_boolean(&self, ty: Type, span: Span, context: &str) -> CompileResult<()> {
        if ty.is_boolean() {
            Ok(())
        } else {
            Err(Diagnostic::semantic(
                span,
                format!("{context} requires boolean operands"),
            ))
        }
    }
}

/// Whether calls of this method on a `String` resolve among the methods of
/// `Object`. Every other name is refused, because `String` may declare more.
fn is_object_method_of_string(name: &str) -> bool {
    OBJECT_METHODS
        .iter()
        .any(|method| method.name == name && !matches!(method.call, ObjectMethodCall::Unsupported))
}

/// The invoked member as diagnostics name it.
#[derive(Clone, Copy)]
struct Callee<'n> {
    kind: &'static str,
    /// The source class whose member is called.
    class: Option<ClassId>,
    name: &'n Name,
}

impl fmt::Display for Callee<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} `{}`", self.kind, self.name.text)
    }
}

/// How a call names the method's class or object.
#[derive(Clone, Copy)]
enum MethodQualifier {
    /// A simple method name.
    None,
    /// The name of a source class.
    ClassName(ClassId),
    /// An expression of this type.
    Expression(Type),
}

/// A method that overload resolution can select.
#[derive(Clone, Copy)]
enum MethodCandidate<'c> {
    Declared {
        owner: ClassId,
        header: &'c MethodHeader,
    },
    Inherited(&'static ObjectMethod),
}

impl<'c> MethodCandidate<'c> {
    fn params(&self) -> &'c [Type] {
        match self {
            MethodCandidate::Declared { header, .. } => &header.params,
            MethodCandidate::Inherited(method) => method.params,
        }
    }

    fn is_void(&self) -> bool {
        match self {
            MethodCandidate::Declared { header, .. } => header.return_type.is_void(),
            MethodCandidate::Inherited(method) => method.is_void,
        }
    }
}

/// An instance method of `java.lang.Object`.
struct ObjectMethod {
    name: &'static str,
    params: &'static [Type],
    is_void: bool,
    /// Whether the method is `protected`. Then a class can call it only through
    /// its own type.
    is_protected: bool,
    call: ObjectMethodCall,
}

enum ObjectMethodCall {
    Supported {
        return_type: Type,
    },
    Unsupported,
    /// The method declares a checked exception, which the subset can neither
    /// catch nor declare.
    Throws,
}

impl ObjectMethod {
    const fn supported(name: &'static str, params: &'static [Type], return_type: Type) -> Self {
        Self {
            name,
            params,
            is_void: false,
            is_protected: false,
            call: ObjectMethodCall::Supported { return_type },
        }
    }

    const fn unsupported(name: &'static str, is_void: bool) -> Self {
        Self {
            name,
            params: &[],
            is_void,
            is_protected: false,
            call: ObjectMethodCall::Unsupported,
        }
    }

    const fn wait(params: &'static [Type]) -> Self {
        Self {
            name: "wait",
            params,
            is_void: true,
            is_protected: false,
            call: ObjectMethodCall::Throws,
        }
    }

    const fn protected(name: &'static str, is_void: bool) -> Self {
        Self {
            name,
            params: &[],
            is_void,
            is_protected: true,
            call: ObjectMethodCall::Throws,
        }
    }
}

static OBJECT_METHODS: [ObjectMethod; 11] = [
    ObjectMethod::supported("toString", &[], Type::Class(ClassType::String)),
    ObjectMethod::supported(
        "equals",
        &[Type::Class(ClassType::Object)],
        Type::Primitive(PrimitiveType::Boolean),
    ),
    ObjectMethod::supported("hashCode", &[], Type::Primitive(PrimitiveType::Int)),
    ObjectMethod::unsupported("getClass", false),
    ObjectMethod::unsupported("notify", true),
    ObjectMethod::unsupported("notifyAll", true),
    ObjectMethod::wait(&[]),
    ObjectMethod::wait(&[Type::Primitive(PrimitiveType::Long)]),
    ObjectMethod::wait(&[
        Type::Primitive(PrimitiveType::Long),
        Type::Primitive(PrimitiveType::Int),
    ]),
    ObjectMethod::protected("clone", false),
    ObjectMethod::protected("finalize", true),
];

enum OverloadError {
    NoneApplicable,
    Ambiguous,
}

fn select_strict_overload<'a, T>(
    candidates: &'a [T],
    params: impl Fn(&T) -> &[Type],
    args: &[Type],
) -> Result<&'a T, OverloadError> {
    let applicable: Vec<&'a T> = candidates
        .iter()
        .filter(|c| {
            let p = params(c);
            p.len() == args.len()
                && p.iter()
                    .zip(args)
                    .all(|(&param, &arg)| is_strict_applicable(arg, param))
        })
        .collect();
    if applicable.is_empty() {
        return Err(OverloadError::NoneApplicable);
    }
    let mut most_specific = applicable.iter().copied().filter(|cand| {
        let cp = params(cand);
        applicable.iter().all(|other| {
            cp.iter()
                .zip(params(other))
                .all(|(&c, &o)| is_strict_applicable(c, o))
        })
    });
    match (most_specific.next(), most_specific.next()) {
        (Some(chosen), None) => Ok(chosen),
        _ => Err(OverloadError::Ambiguous),
    }
}

/// The supported `java.io.PrintStream` method with this name.
fn print_member(name: &str) -> Option<&'static str> {
    match name {
        "println" => Some("println"),
        "print" => Some("print"),
        _ => None,
    }
}

/// Whether an expression is `this`, parenthesized or not.
fn is_this(exprs: &ExprArena, expr: ExprId) -> bool {
    matches!(exprs[exprs.unwrap_parens(expr)], ExprKind::This)
}

/// The leftmost name of a purely dotted chain such as `a.b.c`.
fn select_chain_root(exprs: &ExprArena, mut expr: ExprId) -> Option<&Name> {
    loop {
        match &exprs[expr] {
            ExprKind::Name(name) => return Some(name),
            ExprKind::Select { qualifier, .. } => expr = *qualifier,
            _ => return None,
        }
    }
}
