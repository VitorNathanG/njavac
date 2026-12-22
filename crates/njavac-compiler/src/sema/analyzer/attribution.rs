use crate::ast::{
    BinOp, CmpOp, ExprArena, ExprId, ExprKind, LogOp, Name, PrimitiveType, Type, UnaryOp,
};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::span::Span;

use super::super::constants::{
    BooleanFlow, CompileConstant, ConcatFact, ConstantFact, PrimitiveConstant, eval_boolean_flow,
    eval_constant,
};
use super::super::{
    BinaryExpressionFacts, CompoundAssignmentFacts, ConditionalFacts, Conversion,
    DirectAttribution, ExprFacts, MethodHeader, ResolvedCall, ResolvedVar, ValueConversion,
    binary_promote, conditional_numeric_type, conditional_reference_type,
    is_assignment_convertible, is_implicit_constant_narrowing, is_integral, is_numeric,
    is_reference_subtype, is_strict_applicable, unary_promote,
};
use super::{ActiveTarget, BoolFlowState, DaDuState, MethodAnalyzer, intersect};

impl MethodAnalyzer<'_, '_, '_> {
    fn eval_expr_facts(
        &self,
        exprs: &ExprArena,
        expr: ExprId,
        ty: &Type,
    ) -> (ConstantFact, BooleanFlow) {
        let constant = eval_constant(
            exprs,
            expr,
            ty,
            &|child| self.expr_facts.constant_fact(child),
            &|span| match self.resolutions.get(&span) {
                Some(ResolvedVar::Local(id)) => self.locals[id.0].constant.clone(),
                Some(ResolvedVar::StaticField(id)) => {
                    self.class.fields[id.index()].constant_value.clone()
                }
                None => None,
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
        ty: &Type,
        attribution: DirectAttribution,
    ) -> (ConstantFact, BooleanFlow) {
        let (constant, flow) = self.eval_expr_facts(exprs, expr, ty);
        self.expr_facts
            .record_expr(expr, ty.clone(), attribution, constant.clone(), flow);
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

    pub(super) fn validate_call(
        &mut self,
        expr: ExprId,
        target: ExprId,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        in_value_context: bool,
    ) -> CompileResult<Type> {
        let call = self.resolve_call(target, args, span, exprs, in_value_context)?;
        let return_type = call.invocation().return_type().clone();
        let (constant, flow) = self.eval_expr_facts(exprs, expr, &return_type);
        self.expr_facts
            .record_call(expr, return_type.clone(), call, constant, flow);
        Ok(return_type)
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
                if let Some(fid) = self.lookup_static_field(&name.text) {
                    if !is_simple_assign {
                        self.check_unqualified_field_order(fid, name.span)?;
                    }
                    self.record_var_resolution(name.span, ResolvedVar::StaticField(fid));
                    return Ok(ActiveTarget::StaticField {
                        id: fid,
                        qualified: false,
                    });
                }
                Err(Diagnostic::semantic(
                    name.span,
                    format!("cannot find symbol `{}`", name.text),
                ))
            }
            ExprKind::Select { name, .. } => {
                let Some(segments) = flatten_select_chain(exprs, inner) else {
                    return Err(Diagnostic::semantic(
                        span,
                        "left-hand side must be a variable",
                    ));
                };
                let root = segments[0];
                if self.is_variable_in_scope(&root.text) {
                    return Err(Diagnostic::semantic(
                        name.span,
                        format!("cannot assign to member `{}`", name.text),
                    ));
                }
                if root.text == self.class.class_name {
                    if segments.len() == 2 {
                        let field_name = segments[1];
                        let Some(fid) = self.lookup_static_field(&field_name.text) else {
                            return Err(Diagnostic::semantic(
                                field_name.span,
                                format!("cannot find symbol `{}`", field_name.text),
                            ));
                        };
                        self.record_var_resolution(field_name.span, ResolvedVar::StaticField(fid));
                        return Ok(ActiveTarget::StaticField {
                            id: fid,
                            qualified: true,
                        });
                    }
                    return Err(Diagnostic::semantic(
                        name.span,
                        format!("cannot dereference `{}`", segments[1].text),
                    ));
                }
                if segments.len() == 2
                    && root.text == "System"
                    && matches!(segments[1].text.as_str(), "out" | "in" | "err")
                {
                    return Err(Diagnostic::semantic(
                        name.span,
                        format!("cannot assign a value to final variable `{}`", name.text),
                    ));
                }
                Err(Diagnostic::unsupported_semantic(
                    name.span,
                    "external qualified field assignment is unsupported",
                ))
            }
            _ => Err(Diagnostic::semantic(
                span,
                "left-hand side must be a variable",
            )),
        }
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
                self.record_expr_facts(expr, exprs, &ty, DirectAttribution::Leaf);
                Ok((ty, None))
            }
            ExprKind::BoolLit(value) => {
                let ty: Type = PrimitiveType::Boolean.into();
                self.record_expr_facts(expr, exprs, &ty, DirectAttribution::Leaf);
                let bool_state = self.const_bool_flow(*value, self.flow.clone());
                Ok((ty, Some(bool_state)))
            }
            ExprKind::Name(name) => {
                let ty = self.read_name(name)?;
                let (constant, flow) =
                    self.record_expr_facts(expr, exprs, &ty, DirectAttribution::Leaf);
                self.finish_leaf_expr(expr, ty, constant, flow, in_branch_ctx, false)
            }
            ExprKind::Select { name, .. } => {
                self.validate_select(expr, name, span, exprs, in_branch_ctx)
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
                self.record_expr_facts(expr, exprs, &ty, DirectAttribution::Leaf);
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
                let target = ty.clone();
                if !((is_numeric(&source) && is_numeric(&target))
                    || (source.is_boolean() && target.is_boolean()))
                {
                    return Err(Diagnostic::semantic(span, "invalid primitive cast"));
                }
                let attribution = DirectAttribution::Operand(Conversion::new(
                    source.primitive(),
                    target.primitive(),
                ));
                let (constant, flow) = self.record_expr_facts(expr, exprs, &target, attribution);
                self.finish_leaf_expr(expr, target, constant, flow, in_branch_ctx, false)
            }
            ExprKind::Binary { .. } => self.validate_binary_chain(expr, span, exprs, in_branch_ctx),
            ExprKind::Compare { op, left, right } => {
                let left_ty = self.validate_expr_value(*left, span, exprs)?;
                let right_ty = self.validate_expr_value(*right, span, exprs)?;
                let attribution = self.validate_compare(*op, left_ty, right_ty, span)?;
                let ty: Type = PrimitiveType::Boolean.into();
                let (constant, flow) = self.record_expr_facts(expr, exprs, &ty, attribution);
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

    fn validate_select(
        &mut self,
        expr: ExprId,
        name: &Name,
        span: Span,
        exprs: &ExprArena,
        in_branch_ctx: bool,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        let Some(segments) = flatten_select_chain(exprs, expr) else {
            return Err(Diagnostic::unsupported_semantic(
                span,
                "unsupported qualified field access",
            ));
        };
        let root = segments[0];
        if let Some(local) = self.lookup_local(&root.text) {
            if self.locals[local.id.0].ty.is_string_array()
                && segments.len() == 2
                && segments[1].text == "length"
            {
                return Err(Diagnostic::unsupported_semantic(
                    name.span,
                    "array length access is unsupported",
                ));
            }
            return Err(Diagnostic::semantic(
                name.span,
                format!("cannot access member `{}` on `{}`", name.text, root.text),
            ));
        }
        if self.lookup_static_field(&root.text).is_some() {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "cannot access member `{}` on field `{}`",
                    name.text, root.text
                ),
            ));
        }
        if root.text == self.class.class_name {
            if segments.len() == 2 {
                let field_name = segments[1];
                let Some(fid) = self.lookup_static_field(&field_name.text) else {
                    return Err(Diagnostic::semantic(
                        field_name.span,
                        format!("cannot find symbol `{}`", field_name.text),
                    ));
                };
                self.record_var_resolution(field_name.span, ResolvedVar::StaticField(fid));
                let ty = self.class.fields[fid.index()].ty.clone();
                let (constant, flow) =
                    self.record_expr_facts(expr, exprs, &ty, DirectAttribution::Leaf);
                return self.finish_leaf_expr(expr, ty, constant, flow, in_branch_ctx, false);
            }
            return Err(Diagnostic::semantic(
                name.span,
                format!("cannot dereference `{}`", segments[1].text),
            ));
        }
        Err(Diagnostic::unsupported_semantic(
            name.span,
            "external qualified field access is unsupported",
        ))
    }

    fn validate_not(
        &mut self,
        expr: ExprId,
        inner: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<(Type, Option<BoolFlowState>)> {
        let (inner_ty, inner_bool) = self.validate_expr(inner, span, exprs, true)?;
        self.require_boolean(&inner_ty, span, "unary `!`")?;
        let inner_bool = inner_bool.expect("boolean operand must yield BoolFlowState");
        let ty: Type = PrimitiveType::Boolean.into();
        let attribution = DirectAttribution::Operand(Conversion::new(
            PrimitiveType::Boolean,
            PrimitiveType::Boolean,
        ));
        let (_, flow) = self.record_expr_facts(expr, exprs, &ty, attribution);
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
            UnaryOp::Plus => self.require_numeric(&inner_ty, span, "unary `+`")?,
            UnaryOp::Neg => self.require_numeric(&inner_ty, span, "unary `-`")?,
            UnaryOp::BitNot => self.require_integral(&inner_ty, span, "unary `~`")?,
            UnaryOp::Not => unreachable!("handled above"),
        }
        let promoted: Type = unary_promote(inner_ty.primitive()).into();
        let attribution =
            DirectAttribution::Operand(Conversion::new(inner_ty.primitive(), promoted.primitive()));
        self.record_expr_facts(expr, exprs, &promoted, attribution);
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
                            self.record_expr_facts(expr, exprs, &ty, DirectAttribution::Leaf);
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
                                ty.clone(),
                                DirectAttribution::StringConcat,
                                fact.clone(),
                                BooleanFlow::Dynamic,
                            );
                            stack.push((expr, ty, ConcatFact::Fact(fact), None));
                        }
                    } else {
                        debug_assert!(left_attr.is_none() && right_attr.is_none());
                        let (fact, _) = self.record_expr_facts(expr, exprs, &ty, attribution);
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
        self.require_boolean(&left_ty, span, "logical operator")?;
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
        self.require_boolean(&right_ty, span, "logical operator")?;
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
        let (constant, flow) = self.record_expr_facts(expr, exprs, &ty, attribution);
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
        self.require_boolean(&cond_ty, span, "conditional condition")?;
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
                self.record_expr_facts(expr, exprs, &ty, DirectAttribution::Conditional(facts));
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

        if is_numeric(&then_ty) && is_numeric(&else_ty) {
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
            self.record_expr_facts(expr, exprs, &ty, DirectAttribution::Conditional(facts));
            if self.bytecode_reachable && cond_flow == BooleanFlow::Dynamic {
                let after_id = self.materialize_frame_locals();
                self.expr_facts.record_same_frame(expr, after_id);
            }
            return Ok((ty, None));
        }

        if then_ty.is_reference_or_null() && else_ty.is_reference_or_null() {
            let ty = conditional_reference_type(&then_ty, &else_ty);
            self.flow = intersect(then_after, &else_after, Some(&post_cond));
            self.record_expr_facts(expr, exprs, &ty, DirectAttribution::RefConditional);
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
        let conversion = self.require_assignable(&target_ty, &source_ty, value, span)?;
        self.require_target_blank_final_unassigned(var, span)?;
        self.record_blank_final_assign(var, span);
        self.mark_target_assigned(var);
        let (constant, flow) = self.record_expr_facts(
            expr,
            exprs,
            &target_ty,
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
                && (target_ty.is_string() || (target_ty.is_object() && source_ty.is_string()))
            {
                DirectAttribution::StringConcat
            } else {
                return Err(Diagnostic::semantic(
                    span,
                    "invalid compound assignment operands",
                ));
            }
        } else {
            DirectAttribution::Compound(self.require_compound(op, &target_ty, &source_ty, span)?)
        };
        self.require_target_blank_final_unassigned(var, span)?;
        self.record_blank_final_assign(var, span);
        self.mark_target_assigned(var);
        let (constant, flow) = self.record_expr_facts(expr, exprs, &target_ty, attribution);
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
        self.require_numeric(&target_ty, span, "increment/decrement operator")?;
        self.require_target_blank_final_unassigned(var, span)?;
        let target_prim = target_ty.primitive();
        let conversion = Conversion::new(unary_promote(target_prim), target_prim);
        self.record_blank_final_assign(var, span);
        self.mark_target_assigned(var);
        self.record_expr_facts(
            expr,
            exprs,
            &target_ty,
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

    fn resolve_same_class_call(
        &mut self,
        method_name: &Name,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        in_value_context: bool,
    ) -> CompileResult<ResolvedCall> {
        let arity_matches: Vec<&MethodHeader> = self
            .class
            .methods_by_name
            .get(method_name.text.as_str())
            .into_iter()
            .flatten()
            .map(|&id| &self.class.method_headers[id.index()])
            .filter(|h| h.params.len() == args.len())
            .collect();
        if arity_matches.is_empty() {
            return Err(Diagnostic::semantic(
                method_name.span,
                format!(
                    "cannot find method `{}` with {} argument(s)",
                    method_name.text,
                    args.len()
                ),
            ));
        }
        if in_value_context && arity_matches.iter().all(|h| h.return_type.is_void()) {
            return Err(Diagnostic::semantic(
                span,
                "void expression cannot be used as a value",
            ));
        }

        let mut arg_types = Vec::with_capacity(args.len());
        for &arg in args {
            arg_types.push(self.validate_expr_value(arg, span, exprs)?);
        }

        let chosen = match select_strict_overload(&arity_matches, |h| &h.params, &arg_types) {
            Ok(&chosen) => chosen,
            Err(OverloadError::NoneApplicable) => {
                return Err(Diagnostic::semantic(
                    method_name.span,
                    format!("no suitable overload found for `{}`", method_name.text),
                ));
            }
            Err(OverloadError::Ambiguous) => {
                return Err(Diagnostic::semantic(
                    method_name.span,
                    format!("reference to `{}` is ambiguous", method_name.text),
                ));
            }
        };
        let argument_conversions = arg_types
            .iter()
            .zip(&chosen.params)
            .map(|(arg, param)| ValueConversion::from_convertible(arg, param))
            .collect();
        Ok(ResolvedCall::static_method(
            self.class.class_name,
            chosen,
            argument_conversions,
        ))
    }

    fn resolve_call(
        &mut self,
        target: ExprId,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
        in_value_context: bool,
    ) -> CompileResult<ResolvedCall> {
        let Some(segments) = flatten_select_chain(exprs, target) else {
            return Err(Diagnostic::unsupported_semantic(
                span,
                "unsupported method call target",
            ));
        };

        match segments.as_slice() {
            [method_name] => {
                self.resolve_same_class_call(method_name, args, span, exprs, in_value_context)
            }
            [qualifier, method_name] => {
                if let Some(local) = self.lookup_local(&qualifier.text) {
                    let local_ty = &self.locals[local.id.0].ty;
                    if local_ty.is_string_array() {
                        match (method_name.text.as_str(), args.len()) {
                            ("clone" | "getClass" | "hashCode" | "toString", 0) => {
                                return Err(Diagnostic::unsupported_semantic(
                                    method_name.span,
                                    "method calls on String[] are unsupported",
                                ));
                            }
                            ("notify" | "notifyAll", 0) => {
                                if in_value_context {
                                    return Err(Diagnostic::semantic(
                                        span,
                                        "void expression cannot be used as a value",
                                    ));
                                }
                                return Err(Diagnostic::unsupported_semantic(
                                    method_name.span,
                                    "method calls on String[] are unsupported",
                                ));
                            }
                            ("equals", 1) => {
                                let _ = self.validate_expr_value(args[0], span, exprs)?;
                                return Err(Diagnostic::unsupported_semantic(
                                    method_name.span,
                                    "method calls on String[] are unsupported",
                                ));
                            }
                            _ => {
                                return Err(Diagnostic::semantic(
                                    method_name.span,
                                    format!("cannot invoke `{}` on String[]", method_name.text),
                                ));
                            }
                        }
                    }
                    if local_ty.is_reference_or_null() {
                        return Err(Diagnostic::unsupported_semantic(
                            method_name.span,
                            "method calls on reference values are unsupported",
                        ));
                    }
                    return Err(Diagnostic::semantic(
                        method_name.span,
                        format!(
                            "cannot invoke method on primitive variable `{}`",
                            qualifier.text
                        ),
                    ));
                }
                if let Some(fid) = self.lookup_static_field(&qualifier.text) {
                    if self.class.fields[fid.index()].ty.is_reference_or_null() {
                        return Err(Diagnostic::unsupported_semantic(
                            method_name.span,
                            "method calls on reference values are unsupported",
                        ));
                    }
                    return Err(Diagnostic::semantic(
                        method_name.span,
                        format!(
                            "cannot invoke method on primitive field `{}`",
                            qualifier.text
                        ),
                    ));
                }
                if qualifier.text == self.class.class_name {
                    return self.resolve_same_class_call(
                        method_name,
                        args,
                        span,
                        exprs,
                        in_value_context,
                    );
                }
                Err(Diagnostic::unsupported_semantic(
                    method_name.span,
                    "external method calls are unsupported",
                ))
            }
            [root, mid, method_name]
                if root.text == "System"
                    && mid.text == "out"
                    && matches!(method_name.text.as_str(), "println" | "print") =>
            {
                if self.is_variable_in_scope("System") || self.class.class_name == "System" {
                    return Err(Diagnostic::semantic(
                        root.span,
                        "`System` is shadowed and cannot resolve java.lang.System",
                    ));
                }
                let member: &'static str = if method_name.text == "println" {
                    "println"
                } else {
                    "print"
                };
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
                if args.is_empty() {
                    return Ok(ResolvedCall::print_stream("println", None));
                }

                let arg_ty = self.validate_expr_value(args[0], span, exprs)?;
                let candidates = [
                    Type::Primitive(PrimitiveType::Boolean),
                    Type::Primitive(PrimitiveType::Char),
                    Type::Primitive(PrimitiveType::Int),
                    Type::Primitive(PrimitiveType::Long),
                    Type::Primitive(PrimitiveType::Float),
                    Type::Primitive(PrimitiveType::Double),
                    Type::Array(Box::new(Type::Primitive(PrimitiveType::Char))),
                    Type::string(),
                    Type::object(),
                ];
                let chosen = match select_strict_overload(
                    &candidates,
                    std::slice::from_ref,
                    std::slice::from_ref(&arg_ty),
                ) {
                    Ok(chosen) => chosen,
                    Err(OverloadError::NoneApplicable) => {
                        return Err(Diagnostic::semantic(
                            span,
                            format!("no suitable overload found for System.out.{member}"),
                        ));
                    }
                    Err(OverloadError::Ambiguous) => {
                        return Err(Diagnostic::semantic(
                            span,
                            format!("reference to `{member}` is ambiguous"),
                        ));
                    }
                };
                Ok(ResolvedCall::print_stream(
                    member,
                    Some((arg_ty, chosen.clone())),
                ))
            }
            [root, field, method_name]
                if !self.is_variable_in_scope(&root.text)
                    && root.text == self.class.class_name
                    && self.lookup_static_field(&field.text).is_some_and(|fid| {
                        self.class.fields[fid.index()].ty.is_reference_or_null()
                    }) =>
            {
                Err(Diagnostic::unsupported_semantic(
                    method_name.span,
                    "method calls on reference values are unsupported",
                ))
            }
            [root, .., method_name] => {
                if self.is_variable_in_scope(&root.text) || root.text == self.class.class_name {
                    return Err(Diagnostic::semantic(
                        method_name.span,
                        format!("cannot invoke `{}`", method_name.text),
                    ));
                }
                Err(Diagnostic::unsupported_semantic(
                    method_name.span,
                    "only System.out.println/print(...) external calls are supported",
                ))
            }
            [] => unreachable!("flatten_select_chain returns non-empty segments"),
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
            self.require_integral(&left, span, "shift operator")?;
            self.require_integral(&right, span, "shift operator")?;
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
            self.require_integral(&left, span, "bitwise operator")?;
            self.require_integral(&right, span, "bitwise operator")?;
        } else {
            self.require_numeric(&left, span, "arithmetic operator")?;
            self.require_numeric(&right, span, "arithmetic operator")?;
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
                if is_reference_subtype(&left, &right) || is_reference_subtype(&right, &left) {
                    return Ok(DirectAttribution::RefCompare);
                }
                return Err(Diagnostic::semantic(
                    span,
                    format!("incomparable types: {left:?} and {right:?}"),
                ));
            }
            if left.is_boolean() && right.is_boolean() {
                return Ok(DirectAttribution::Binary(BinaryExpressionFacts {
                    left: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    right: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    promoted_type: PrimitiveType::Boolean,
                }));
            }
            if !(is_numeric(&left) && is_numeric(&right)) {
                return Err(Diagnostic::semantic(span, "invalid equality operands"));
            }
        } else {
            self.require_numeric(&left, span, "relational operator")?;
            self.require_numeric(&right, span, "relational operator")?;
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
        target: &Type,
        source: &Type,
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
            format!("cannot assign {source:?} to {target:?}"),
        ))
    }

    pub(super) fn require_compound(
        &self,
        op: BinOp,
        target: &Type,
        source: &Type,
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

    fn require_numeric(&self, ty: &Type, span: Span, context: &str) -> CompileResult<()> {
        if is_numeric(ty) {
            Ok(())
        } else {
            Err(Diagnostic::semantic(
                span,
                format!("{context} requires numeric operands"),
            ))
        }
    }

    fn require_integral(&self, ty: &Type, span: Span, context: &str) -> CompileResult<()> {
        if is_integral(ty) {
            Ok(())
        } else {
            Err(Diagnostic::semantic(
                span,
                format!("{context} requires integral operands"),
            ))
        }
    }

    pub(super) fn require_boolean(
        &self,
        ty: &Type,
        span: Span,
        context: &str,
    ) -> CompileResult<()> {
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
                    .all(|(param, arg)| is_strict_applicable(arg, param))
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
                .all(|(c, o)| is_strict_applicable(c, o))
        })
    });
    match (most_specific.next(), most_specific.next()) {
        (Some(chosen), None) => Ok(chosen),
        _ => Err(OverloadError::Ambiguous),
    }
}

fn flatten_select_chain(exprs: &ExprArena, mut expr: ExprId) -> Option<Vec<&Name>> {
    let mut rev = Vec::new();
    loop {
        match &exprs[expr] {
            ExprKind::Name(name) => {
                rev.push(name);
                rev.reverse();
                return Some(rev);
            }
            ExprKind::Select { qualifier, name } => {
                rev.push(name);
                expr = *qualifier;
            }
            _ => return None,
        }
    }
}
