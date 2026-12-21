use crate::ast::{
    BinOp, CallArgs, CmpOp, ExprArena, ExprId, ExprKind, LogOp, PrimitiveType, Type, UnaryOp,
};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::span::Span;

use super::super::constants::{
    BooleanFlow, ConstantFact, PrimitiveConstant, eval_boolean_flow, eval_constant,
};
use super::super::{
    BinaryExpressionFacts, CompoundAssignmentFacts, ConditionalFacts, Conversion,
    DirectAttribution, ResolvedCall, binary_promote, fits_integral_target, unary_promote,
};
use super::{BoolFlowState, DaDuState, MethodAnalyzer, ResolvedLocal, intersect};

fn is_numeric(ty: &Type) -> bool {
    ty.as_primitive().is_some_and(PrimitiveType::is_numeric)
}

fn is_integral(ty: &Type) -> bool {
    ty.as_primitive().is_some_and(PrimitiveType::is_integral)
}

fn is_assignment_convertible(target: &Type, source: &Type) -> bool {
    use PrimitiveType::*;
    let (Some(target), Some(source)) = (target.as_primitive(), source.as_primitive()) else {
        return target == source;
    };
    target == source
        || matches!(
            (source, target),
            (Byte, Short | Int | Long | Float | Double)
                | (Short, Int | Long | Float | Double)
                | (Char, Int | Long | Float | Double)
                | (Int, Long | Float | Double)
                | (Long, Float | Double)
                | (Float, Double)
        )
}

/// Accept Java's implicit constant narrowing only when attribution can evaluate
/// an int-family constant and its value fits the target. Explicit casts and
/// compound assignments use separate rules.
fn is_implicit_constant_narrowing(
    target: &Type,
    source: &Type,
    constant: Option<PrimitiveConstant>,
) -> bool {
    let Some(target) = target.as_primitive() else {
        return false;
    };
    if !matches!(
        source.as_primitive(),
        Some(PrimitiveType::Int | PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char)
    ) {
        return false;
    }
    let Some(PrimitiveConstant::Int(value)) = constant else {
        return false;
    };
    matches!(
        target,
        PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
    ) && fits_integral_target(target, value)
}

impl MethodAnalyzer<'_, '_> {
    fn eval_expr_facts(
        &self,
        exprs: &ExprArena,
        expr: ExprId,
        ty: &Type,
    ) -> (ConstantFact, BooleanFlow) {
        let constant = eval_constant(
            exprs,
            expr,
            ty.as_primitive(),
            &|child| self.expr_facts.constant_fact(child),
            &|name| {
                self.resolutions
                    .get(&name.span)
                    .and_then(|id| self.locals[id.0].constant)
            },
        );
        let flow = eval_boolean_flow(exprs, expr, ty, constant.value(), &|child| {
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
            .record_expr(expr, ty.clone(), attribution, constant, flow);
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
        args: &CallArgs,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<Type> {
        let call = self.resolve_call(target, args, span, exprs)?;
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
    ) -> CompileResult<ResolvedLocal> {
        let Some(name) = exprs.unwrap_name(target) else {
            return Err(Diagnostic::semantic(
                span,
                "left-hand side must be a variable",
            ));
        };
        self.resolve(name)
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
            | ExprKind::CharLit(_)
            | ExprKind::StringLit(_) => {
                let ty = match &exprs[expr] {
                    ExprKind::IntLit(_) => PrimitiveType::Int.into(),
                    ExprKind::LongLit(_) => PrimitiveType::Long.into(),
                    ExprKind::FloatLit(_) => PrimitiveType::Float.into(),
                    ExprKind::DoubleLit(_) => PrimitiveType::Double.into(),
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
                let (_, ty) = self.read_local(name)?;
                if ty.as_primitive().is_none() {
                    return Err(Diagnostic::unsupported_semantic(
                        name.span,
                        "using the String[] parameter as a value is unsupported",
                    ));
                }
                let (constant, flow) =
                    self.record_expr_facts(expr, exprs, &ty, DirectAttribution::Leaf);
                self.finish_leaf_expr(expr, ty, constant, flow, in_branch_ctx, false)
            }
            ExprKind::Select { .. } => Err(Diagnostic::semantic(
                span,
                "a qualified name is only supported as a method-call target",
            )),
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr: inner,
            } => {
                let (inner_ty, inner_bool) = self.validate_expr(*inner, span, exprs, true)?;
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
            ExprKind::Unary { op, expr: inner } => {
                let inner_ty = self.validate_expr_value(*inner, span, exprs)?;
                match op {
                    UnaryOp::Plus => self.require_numeric(&inner_ty, span, "unary `+`")?,
                    UnaryOp::Neg => self.require_numeric(&inner_ty, span, "unary `-`")?,
                    UnaryOp::BitNot => self.require_integral(&inner_ty, span, "unary `~`")?,
                    UnaryOp::Not => unreachable!("handled above"),
                }
                let promoted: Type = unary_promote(inner_ty.primitive()).into();
                let attribution = DirectAttribution::Operand(Conversion::new(
                    inner_ty.primitive(),
                    promoted.primitive(),
                ));
                self.record_expr_facts(expr, exprs, &promoted, attribution);
                Ok((promoted, None))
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
            ExprKind::Binary { op, left, right } => {
                let left_ty = self.validate_expr_value(*left, span, exprs)?;
                let right_ty = self.validate_expr_value(*right, span, exprs)?;
                let (ty, facts) = self.validate_binary(*op, left_ty, right_ty, span)?;
                let (constant, flow) =
                    self.record_expr_facts(expr, exprs, &ty, DirectAttribution::Binary(facts));
                self.finish_leaf_expr(expr, ty, constant, flow, in_branch_ctx, false)
            }
            ExprKind::Compare { op, left, right } => {
                let left_ty = self.validate_expr_value(*left, span, exprs)?;
                let right_ty = self.validate_expr_value(*right, span, exprs)?;
                let facts = self.validate_compare(*op, left_ty, right_ty, span)?;
                let ty: Type = PrimitiveType::Boolean.into();
                let (constant, flow) =
                    self.record_expr_facts(expr, exprs, &ty, DirectAttribution::Binary(facts));
                self.finish_leaf_expr(expr, ty, constant, flow, in_branch_ctx, true)
            }
            ExprKind::Logical { op, left, right } => {
                let incoming_reachable = self.bytecode_reachable;
                let (left_ty, left_bool) = self.validate_expr(*left, span, exprs, true)?;
                self.require_boolean(&left_ty, span, "logical operator")?;
                let left_bool = left_bool.expect("boolean left operand must yield BoolFlowState");
                let left_flow = self.expr_facts.boolean_flow(*left);
                let post_left = self.flow.clone();
                let right_in_branch =
                    in_branch_ctx || left_flow.code_free() != Some(*op == LogOp::And);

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
                let right_res = self.validate_expr(*right, span, exprs, right_in_branch);
                self.bytecode_reachable = incoming_reachable;
                let (right_ty, right_bool) = right_res?;
                self.require_boolean(&right_ty, span, "logical operator")?;
                let right_bool =
                    right_bool.expect("boolean right operand must yield BoolFlowState");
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
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => {
                let incoming_reachable = self.bytecode_reachable;
                let (cond_ty, cond_bool) = self.validate_expr(*cond, span, exprs, true)?;
                self.require_boolean(&cond_ty, span, "conditional condition")?;
                let cond_bool = cond_bool.expect("boolean condition must yield BoolFlowState");
                let cond_flow = self.expr_facts.boolean_flow(*cond);
                let post_cond = self.flow.clone();

                self.flow = cond_bool.when_true;
                self.bytecode_reachable = incoming_reachable && cond_flow.when_true();
                let then_res = self.validate_expr(*then_expr, span, exprs, in_branch_ctx);
                self.bytecode_reachable = incoming_reachable;
                let (then_ty, then_bool) = then_res?;
                let then_after = std::mem::replace(&mut self.flow, cond_bool.when_false);

                self.bytecode_reachable = incoming_reachable && cond_flow.when_false();
                let else_res = self.validate_expr(*else_expr, span, exprs, in_branch_ctx);
                self.bytecode_reachable = incoming_reachable;
                let (else_ty, else_bool) = else_res?;
                let else_after = std::mem::replace(&mut self.flow, DaDuState::entry());

                if then_ty.is_boolean() && else_ty.is_boolean() {
                    let then_bool = then_bool.expect("boolean then arm must yield BoolFlowState");
                    let else_bool = else_bool.expect("boolean else arm must yield BoolFlowState");
                    let when_true =
                        intersect(then_bool.when_true, &else_bool.when_true, Some(&post_cond));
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
                    let (constant, flow) = self.record_expr_facts(
                        expr,
                        exprs,
                        &ty,
                        DirectAttribution::Conditional(facts),
                    );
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
                    let result_prim = if t == e {
                        t
                    } else if matches!(
                        (t, e),
                        (PrimitiveType::Byte, PrimitiveType::Short)
                            | (PrimitiveType::Short, PrimitiveType::Byte)
                    ) {
                        PrimitiveType::Short
                    } else if matches!(
                        t,
                        PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
                    ) && e == PrimitiveType::Int
                        && is_implicit_constant_narrowing(
                            &then_ty,
                            &else_ty,
                            self.expr_facts.expr_constant(*else_expr),
                        )
                    {
                        t
                    } else if matches!(
                        e,
                        PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
                    ) && t == PrimitiveType::Int
                        && is_implicit_constant_narrowing(
                            &else_ty,
                            &then_ty,
                            self.expr_facts.expr_constant(*then_expr),
                        )
                    {
                        e
                    } else {
                        binary_promote(t, e)
                    };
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

                Err(Diagnostic::unsupported_semantic(
                    span,
                    "conditional expression requires matching boolean or numeric arms",
                ))
            }
            ExprKind::Assign { target, value } => {
                let local = self.resolve_target(*target, span, exprs)?;
                self.require_not_nonblank_final(local, span)?;
                let target_ty = self.local_type(local.id);
                let source_ty = self.validate_expr_value(*value, span, exprs)?;
                let conversion = self.require_assignable(&target_ty, &source_ty, *value, span)?;
                self.require_blank_final_unassigned(local, span)?;
                self.record_blank_final_assign(local, span);
                self.mark_assigned(local);
                let (constant, flow) = self.record_expr_facts(
                    expr,
                    exprs,
                    &target_ty,
                    DirectAttribution::Operand(conversion),
                );
                self.finish_leaf_expr(expr, target_ty, constant, flow, in_branch_ctx, false)
            }
            ExprKind::CompoundAssign { op, target, value } => {
                let local = self.resolve_target(*target, span, exprs)?;
                self.require_not_nonblank_final(local, span)?;
                self.require_assigned(local, span)?;
                let target_ty = self.local_type(local.id);
                if target_ty.as_primitive().is_none() {
                    return Err(Diagnostic::semantic(
                        span,
                        "invalid compound assignment operands",
                    ));
                }
                let source_ty = self.validate_expr_value(*value, span, exprs)?;
                let facts = self.require_compound(*op, &target_ty, &source_ty, span)?;
                self.require_blank_final_unassigned(local, span)?;
                self.record_blank_final_assign(local, span);
                self.mark_assigned(local);
                let (constant, flow) = self.record_expr_facts(
                    expr,
                    exprs,
                    &target_ty,
                    DirectAttribution::Compound(facts),
                );
                self.finish_leaf_expr(expr, target_ty, constant, flow, in_branch_ctx, false)
            }
            ExprKind::Update { target, .. } => {
                let local = self.resolve_target(*target, span, exprs)?;
                self.require_not_nonblank_final(local, span)?;
                self.require_assigned(local, span)?;
                let target_ty = self.local_type(local.id);
                self.require_numeric(&target_ty, span, "increment/decrement operator")?;
                self.require_blank_final_unassigned(local, span)?;
                let target_prim = target_ty.primitive();
                let conversion = Conversion::new(unary_promote(target_prim), target_prim);
                self.record_blank_final_assign(local, span);
                self.mark_assigned(local);
                self.record_expr_facts(
                    expr,
                    exprs,
                    &target_ty,
                    DirectAttribution::Operand(conversion),
                );
                Ok((target_ty, None))
            }
            ExprKind::Call { target, args } => {
                let return_type = self.validate_call(expr, *target, args, span, exprs)?;
                if return_type.is_void() {
                    return Err(Diagnostic::semantic(
                        span,
                        "void expression cannot be used as a value",
                    ));
                }
                Ok((return_type, None))
            }
        }
    }

    fn finalize_bool_flow(
        &mut self,
        incoming: super::DaDuState,
        constant: ConstantFact,
        structural: BoolFlowState,
    ) -> BoolFlowState {
        if let ConstantFact::Value(PrimitiveConstant::Boolean(v)) = constant {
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
        if let ConstantFact::Value(PrimitiveConstant::Boolean(v)) = constant {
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

    /// Resolve the current subset's library call after parsing has preserved it as
    /// an ordinary dotted invocation. The selected parameter type records overload
    /// resolution (`byte`/`short` use `println(int)`).
    fn resolve_call(
        &mut self,
        target: ExprId,
        args: &CallArgs,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<ResolvedCall> {
        if !qualified_name_is(exprs, target, &["System", "out", "println"]) {
            return Err(Diagnostic::unsupported_semantic(
                qualified_name_span(exprs, target).unwrap_or(span),
                "only System.out.println(...) calls are supported",
            ));
        }
        if args.len() != 1 {
            return Err(Diagnostic::unsupported_semantic(
                span,
                "System.out.println requires exactly one argument in the supported subset",
            ));
        }

        let argument_expr = args.first.expect("one call argument checked above");
        let argument = self.validate_expr_value(argument_expr, span, exprs)?;
        if argument.is_string() && !is_string_value(exprs, argument_expr) {
            return Err(Diagnostic::unsupported_semantic(
                span,
                "only string literals are supported as String values",
            ));
        }
        let parameter = match argument.as_primitive() {
            Some(PrimitiveType::Byte | PrimitiveType::Short) => PrimitiveType::Int.into(),
            Some(_) => argument.clone(),
            None if argument.is_string() => argument.clone(),
            None => {
                return Err(Diagnostic::unsupported_semantic(
                    span,
                    "unsupported println argument type",
                ));
            }
        };
        Ok(ResolvedCall::println(argument, parameter))
    }

    fn validate_binary(
        &self,
        op: BinOp,
        left: Type,
        right: Type,
        span: Span,
    ) -> CompileResult<(Type, BinaryExpressionFacts)> {
        if op == BinOp::Add && (left.is_string() || right.is_string()) {
            return Err(Diagnostic::unsupported_semantic(
                span,
                "String concatenation is unsupported",
            ));
        }
        if matches!(op, BinOp::And | BinOp::Or | BinOp::Xor)
            && left.is_boolean()
            && right.is_boolean()
        {
            return Ok((
                PrimitiveType::Boolean.into(),
                BinaryExpressionFacts {
                    left: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    right: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    promoted_type: PrimitiveType::Boolean,
                },
            ));
        }
        if op.is_shift() {
            self.require_integral(&left, span, "shift operator")?;
            self.require_integral(&right, span, "shift operator")?;
            let promoted = unary_promote(left.primitive());
            let right_promoted = unary_promote(right.primitive());
            return Ok((
                promoted.into(),
                BinaryExpressionFacts {
                    left: Conversion::new(left.primitive(), promoted),
                    right: Conversion::new(right.primitive(), right_promoted),
                    promoted_type: promoted,
                },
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
            BinaryExpressionFacts {
                left: Conversion::new(left.primitive(), result),
                right: Conversion::new(right.primitive(), result),
                promoted_type: result,
            },
        ))
    }

    fn validate_compare(
        &self,
        op: CmpOp,
        left: Type,
        right: Type,
        span: Span,
    ) -> CompileResult<BinaryExpressionFacts> {
        if matches!(op, CmpOp::Eq | CmpOp::Ne) {
            if left.is_string() && right.is_string() {
                return Err(Diagnostic::unsupported_semantic(
                    span,
                    "reference comparison is unsupported",
                ));
            }
            if left.is_boolean() && right.is_boolean() {
                return Ok(BinaryExpressionFacts {
                    left: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    right: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                    promoted_type: PrimitiveType::Boolean,
                });
            }
            if !(is_numeric(&left) && is_numeric(&right)) {
                return Err(Diagnostic::semantic(span, "invalid equality operands"));
            }
        } else {
            self.require_numeric(&left, span, "relational operator")?;
            self.require_numeric(&right, span, "relational operator")?;
        }
        let promoted = binary_promote(left.primitive(), right.primitive());
        Ok(BinaryExpressionFacts {
            left: Conversion::new(left.primitive(), promoted),
            right: Conversion::new(right.primitive(), promoted),
            promoted_type: promoted,
        })
    }

    pub(super) fn require_assignable(
        &self,
        target: &Type,
        source: &Type,
        expr: ExprId,
        span: Span,
    ) -> CompileResult<Conversion> {
        if target.as_primitive().is_none() {
            return Err(Diagnostic::semantic(
                span,
                "cannot assign a value to the String[] parameter",
            ));
        }
        if is_assignment_convertible(target, source)
            || is_implicit_constant_narrowing(target, source, self.expr_facts.expr_constant(expr))
        {
            return Ok(Conversion::new(source.primitive(), target.primitive()));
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

fn is_string_value(exprs: &ExprArena, expr: ExprId) -> bool {
    matches!(exprs[exprs.unwrap_parens(expr)], ExprKind::StringLit(_))
}

fn qualified_name_is(exprs: &ExprArena, expr: ExprId, parts: &[&str]) -> bool {
    match (&exprs[expr], parts) {
        (ExprKind::Name(name), [part]) => name.text == *part,
        (ExprKind::Select { qualifier, name }, [prefix @ .., part]) => {
            name.text == *part && qualified_name_is(exprs, *qualifier, prefix)
        }
        _ => false,
    }
}

fn qualified_name_span(exprs: &ExprArena, expr: ExprId) -> Option<Span> {
    match &exprs[expr] {
        ExprKind::Name(name) | ExprKind::Select { name, .. } => Some(name.span),
        _ => None,
    }
}
