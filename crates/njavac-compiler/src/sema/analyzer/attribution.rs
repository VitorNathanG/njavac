use crate::ast::{BinOp, CallArgs, CmpOp, ExprArena, ExprId, ExprKind, LogOp, PrimitiveType, Type};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::span::Span;

use super::super::constants::{ConstantFact, PrimitiveConstant, eval_boolean_flow, eval_constant};
use super::super::{
    BinaryExpressionFacts, CompoundAssignmentFacts, Conversion, ExpressionAttribution,
    ResolvedCall, binary_promote, unary_promote,
};
use super::MethodAnalyzer;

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
    match target {
        PrimitiveType::Byte => i8::try_from(value).is_ok(),
        PrimitiveType::Short => i16::try_from(value).is_ok(),
        PrimitiveType::Char => u16::try_from(value).is_ok(),
        PrimitiveType::Boolean
        | PrimitiveType::Int
        | PrimitiveType::Long
        | PrimitiveType::Float
        | PrimitiveType::Double => false,
    }
}

impl MethodAnalyzer {
    pub(super) fn validate_expr(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> CompileResult<Type> {
        let mut resolved_call = None;
        let (ty, attribution) = match &exprs[expr] {
            ExprKind::IntLit(_) => (PrimitiveType::Int.into(), ExpressionAttribution::Leaf),
            ExprKind::LongLit(_) => (PrimitiveType::Long.into(), ExpressionAttribution::Leaf),
            ExprKind::FloatLit(_) => (PrimitiveType::Float.into(), ExpressionAttribution::Leaf),
            ExprKind::DoubleLit(_) => (PrimitiveType::Double.into(), ExpressionAttribution::Leaf),
            ExprKind::BoolLit(_) => (PrimitiveType::Boolean.into(), ExpressionAttribution::Leaf),
            ExprKind::CharLit(_) => (PrimitiveType::Char.into(), ExpressionAttribution::Leaf),
            ExprKind::StringLit(_) => (Type::string(), ExpressionAttribution::Leaf),
            ExprKind::Name(name) => {
                let (_, ty) = self.read_local(name)?;
                if ty.as_primitive().is_none() {
                    return Err(Diagnostic::unsupported_semantic(
                        name.span,
                        "using the String[] parameter as a value is unsupported",
                    ));
                }
                (ty, ExpressionAttribution::Leaf)
            }
            ExprKind::Select { .. } => {
                return Err(Diagnostic::semantic(
                    span,
                    "a qualified name is only supported as a method-call target",
                ));
            }
            ExprKind::Neg(inner) => {
                let ty = self.validate_expr(*inner, span, exprs)?;
                self.require_numeric(&ty, span, "unary `-`")?;
                let promoted: Type = unary_promote(ty.primitive()).into();
                (
                    promoted.clone(),
                    ExpressionAttribution::Operand(Conversion::new(
                        ty.primitive(),
                        promoted.primitive(),
                    )),
                )
            }
            ExprKind::BitNot(inner) => {
                let ty = self.validate_expr(*inner, span, exprs)?;
                self.require_integral(&ty, span, "unary `~`")?;
                let promoted: Type = unary_promote(ty.primitive()).into();
                (
                    promoted.clone(),
                    ExpressionAttribution::Operand(Conversion::new(
                        ty.primitive(),
                        promoted.primitive(),
                    )),
                )
            }
            ExprKind::Not(inner) => {
                let ty = self.validate_expr(*inner, span, exprs)?;
                self.require_boolean(&ty, span, "unary `!`")?;
                (
                    PrimitiveType::Boolean.into(),
                    ExpressionAttribution::Operand(Conversion::new(
                        PrimitiveType::Boolean,
                        PrimitiveType::Boolean,
                    )),
                )
            }
            ExprKind::Paren(inner) => {
                let ty = self.validate_expr(*inner, span, exprs)?;
                (ty, ExpressionAttribution::Leaf)
            }
            ExprKind::Cast { ty, expr } => {
                let source = self.validate_expr(*expr, span, exprs)?;
                let target = ty.clone();
                if !((is_numeric(&source) && is_numeric(&target))
                    || (source.is_boolean() && target.is_boolean()))
                {
                    return Err(Diagnostic::semantic(span, "invalid primitive cast"));
                }
                (
                    target.clone(),
                    ExpressionAttribution::Operand(Conversion::new(
                        source.primitive(),
                        target.primitive(),
                    )),
                )
            }
            ExprKind::Binary { op, left, right } => {
                let left_ty = self.validate_expr(*left, span, exprs)?;
                let right_ty = self.validate_expr(*right, span, exprs)?;
                let (ty, facts) = self.validate_binary(*op, left_ty, right_ty, span)?;
                (ty, ExpressionAttribution::Binary(facts))
            }
            ExprKind::Compare { op, left, right } => {
                let left_ty = self.validate_expr(*left, span, exprs)?;
                let right_ty = self.validate_expr(*right, span, exprs)?;
                let facts = self.validate_compare(*op, left_ty, right_ty, span)?;
                (
                    PrimitiveType::Boolean.into(),
                    ExpressionAttribution::Binary(facts),
                )
            }
            ExprKind::Logical { op, left, right } => {
                let left_ty = self.validate_expr(*left, span, exprs)?;
                let left_flow = self.attributed_boolean_flow(*left);
                let incoming_reachable = self.reachable;
                self.reachable = incoming_reachable
                    && match op {
                        LogOp::And => left_flow.when_true(),
                        LogOp::Or => left_flow.when_false(),
                    };
                let right_ty = self.validate_expr(*right, span, exprs);
                self.reachable = incoming_reachable;
                let right_ty = right_ty?;
                self.require_boolean(&left_ty, span, "logical operator")?;
                self.require_boolean(&right_ty, span, "logical operator")?;
                (
                    PrimitiveType::Boolean.into(),
                    ExpressionAttribution::Binary(BinaryExpressionFacts {
                        left: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                        right: Conversion::new(PrimitiveType::Boolean, PrimitiveType::Boolean),
                        promoted_type: PrimitiveType::Boolean,
                    }),
                )
            }
            ExprKind::Call { target, args } => {
                let call = self.resolve_call(*target, args, span, exprs)?;
                let return_type = call.invocation().return_type().clone();
                resolved_call = Some(call);
                (return_type, ExpressionAttribution::Leaf)
            }
        };
        let base = *self.expr_facts_base.get_or_insert(expr.index());
        let index = expr
            .index()
            .checked_sub(base)
            .expect("expression validation order crossed method boundaries");
        if self.expr_types.len() <= index {
            self.expr_types.resize_with(index + 1, || None);
            self.expr_attributions
                .resize(index + 1, ExpressionAttribution::Missing);
            self.expr_constants.resize(index + 1, ConstantFact::Missing);
            self.expr_boolean_flows.resize(index + 1, None);
        }
        match &self.expr_types[index] {
            Some(previous) => assert_eq!(previous, &ty, "expression type changed between visits"),
            None => self.expr_types[index] = Some(ty.clone()),
        }
        match self.expr_attributions[index] {
            ExpressionAttribution::Missing => self.expr_attributions[index] = attribution,
            previous => assert_eq!(
                previous, attribution,
                "expression attribution changed between visits"
            ),
        }
        let constant_value = eval_constant(exprs, expr, &|expr| self.attributed_constant(expr));
        let constant = constant_value.map_or(ConstantFact::NonConstant, ConstantFact::Value);
        match self.expr_constants[index] {
            ConstantFact::Missing => self.expr_constants[index] = constant,
            previous => assert_eq!(
                previous, constant,
                "expression constant changed between visits"
            ),
        }
        let flow = eval_boolean_flow(exprs, expr, constant_value, &|child| {
            self.attributed_boolean_flow(child)
        });
        match self.expr_boolean_flows[index] {
            None => self.expr_boolean_flows[index] = Some(flow),
            Some(previous) => assert_eq!(
                previous, flow,
                "expression boolean flow changed between visits"
            ),
        }
        if let Some(call) = resolved_call {
            if let Some((_, previous)) = self.calls.iter().find(|(id, _)| *id == expr) {
                assert_eq!(previous, &call, "call resolution changed between visits");
            } else {
                self.calls.push((expr, call));
            }
        }
        Ok(ty)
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
        let argument = self.validate_expr(argument_expr, span, exprs)?;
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
            || is_implicit_constant_narrowing(target, source, self.attributed_constant(expr))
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

    fn require_boolean(&self, ty: &Type, span: Span, context: &str) -> CompileResult<()> {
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
    match &exprs[expr] {
        ExprKind::StringLit(_) => true,
        ExprKind::Paren(inner) => is_string_value(exprs, *inner),
        _ => false,
    }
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
