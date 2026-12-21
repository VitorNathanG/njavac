use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{
    BinOp, CmpOp, CompilationUnit, ExprId, ExprKind, ForInit, LocalDecl, LogOp, Name,
    PrimitiveType, Stmt, StmtKind, SwitchLabel, UnaryOp, UpdateForm, UpdateOp,
};
use crate::sema::LocalId;
use crate::{lexer, parser, sema};

/// Five evaluator primitive variants (`byte`, `short`, and `char` travel inside
/// `Int` after narrowing; `Bool` is kept distinct from `Int` for evaluator checks).
#[derive(Clone, Copy, Debug)]
enum PrimVal {
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Bool(bool),
}

impl PrimVal {
    fn same_bits(self, other: Self) -> bool {
        match (self, other) {
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Long(a), Self::Long(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => {
                (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
            }
            (Self::Double(a), Self::Double(b)) => {
                (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
            }
            (Self::Bool(a), Self::Bool(b)) => a == b,
            _ => false,
        }
    }

    fn zero(ty: PrimitiveType) -> Self {
        match ty {
            PrimitiveType::Byte
            | PrimitiveType::Short
            | PrimitiveType::Char
            | PrimitiveType::Int => Self::Int(0),
            PrimitiveType::Long => Self::Long(0),
            PrimitiveType::Float => Self::Float(0.0),
            PrimitiveType::Double => Self::Double(0.0),
            PrimitiveType::Boolean => Self::Bool(false),
        }
    }

    fn is_zero(self) -> bool {
        match self {
            Self::Int(v) => v == 0,
            Self::Long(v) => v == 0,
            Self::Float(v) => v == 0.0,
            Self::Double(v) => v == 0.0,
            Self::Bool(v) => !v,
        }
    }

    fn cast(self, to: PrimitiveType) -> Result<Self, String> {
        use PrimitiveType::*;
        if to == Boolean {
            return match self {
                Self::Bool(b) => Ok(Self::Bool(b)),
                other => Err(format!("non-boolean cast to boolean: {other:?}")),
            };
        }
        let as_i32 = || match self {
            Self::Int(v) => Ok(v),
            Self::Long(v) => Ok(v as i32),
            Self::Float(v) => Ok(v as i32),
            Self::Double(v) => Ok(v as i32),
            Self::Bool(_) => Err("boolean cast to numeric".to_string()),
        };
        match to {
            Byte => Ok(Self::Int(i32::from(as_i32()? as i8))),
            Short => Ok(Self::Int(i32::from(as_i32()? as i16))),
            Char => Ok(Self::Int(i32::from(as_i32()? as u16))),
            Int => Ok(Self::Int(as_i32()?)),
            Long => Ok(Self::Long(match self {
                Self::Int(v) => i64::from(v),
                Self::Long(v) => v,
                Self::Float(v) => v as i64,
                Self::Double(v) => v as i64,
                Self::Bool(_) => return Err("boolean cast to long".to_string()),
            })),
            Float => Ok(Self::Float(match self {
                Self::Int(v) => v as f32,
                Self::Long(v) => v as f32,
                Self::Float(v) => v,
                Self::Double(v) => v as f32,
                Self::Bool(_) => return Err("boolean cast to float".to_string()),
            })),
            Double => Ok(Self::Double(match self {
                Self::Int(v) => f64::from(v),
                Self::Long(v) => v as f64,
                Self::Float(v) => f64::from(v),
                Self::Double(v) => v,
                Self::Bool(_) => return Err("boolean cast to double".to_string()),
            })),
            Boolean => unreachable!(),
        }
    }
}

fn eval_binop(
    op: BinOp,
    left: PrimVal,
    right: PrimVal,
    promoted: PrimitiveType,
) -> Result<PrimVal, String> {
    use BinOp::*;
    if op.is_shift() {
        let dist = match right {
            PrimVal::Int(n) => n as u32,
            PrimVal::Long(n) => n as u32,
            other => return Err(format!("invalid shift distance {other:?}")),
        };
        return match (promoted, left) {
            (PrimitiveType::Int, PrimVal::Int(a)) => Ok(PrimVal::Int(match op {
                Shl => a.wrapping_shl(dist),
                Shr => a.wrapping_shr(dist),
                UShr => (a as u32).wrapping_shr(dist) as i32,
                _ => unreachable!(),
            })),
            (PrimitiveType::Long, PrimVal::Long(a)) => Ok(PrimVal::Long(match op {
                Shl => a.wrapping_shl(dist),
                Shr => a.wrapping_shr(dist),
                UShr => (a as u64).wrapping_shr(dist) as i64,
                _ => unreachable!(),
            })),
            other => Err(format!("invalid shift operands {op:?} on {other:?}")),
        };
    }

    match (promoted, left, right) {
        (PrimitiveType::Int, PrimVal::Int(a), PrimVal::Int(b)) => Ok(PrimVal::Int(match op {
            Add => a.wrapping_add(b),
            Sub => a.wrapping_sub(b),
            Mul => a.wrapping_mul(b),
            Div => {
                if b == 0 {
                    return Err("integral division by zero".to_string());
                }
                a.wrapping_div(b)
            }
            Rem => {
                if b == 0 {
                    return Err("integral remainder by zero".to_string());
                }
                a.wrapping_rem(b)
            }
            And => a & b,
            Or => a | b,
            Xor => a ^ b,
            Shl | Shr | UShr => unreachable!(),
        })),
        (PrimitiveType::Long, PrimVal::Long(a), PrimVal::Long(b)) => Ok(PrimVal::Long(match op {
            Add => a.wrapping_add(b),
            Sub => a.wrapping_sub(b),
            Mul => a.wrapping_mul(b),
            Div => {
                if b == 0 {
                    return Err("long division by zero".to_string());
                }
                a.wrapping_div(b)
            }
            Rem => {
                if b == 0 {
                    return Err("long remainder by zero".to_string());
                }
                a.wrapping_rem(b)
            }
            And => a & b,
            Or => a | b,
            Xor => a ^ b,
            Shl | Shr | UShr => unreachable!(),
        })),
        (PrimitiveType::Float, PrimVal::Float(a), PrimVal::Float(b)) => {
            Ok(PrimVal::Float(match op {
                Add => a + b,
                Sub => a - b,
                Mul => a * b,
                Div => a / b,
                Rem => a % b,
                _ => return Err(format!("non-arithmetic float binop {op:?}")),
            }))
        }
        (PrimitiveType::Double, PrimVal::Double(a), PrimVal::Double(b)) => {
            Ok(PrimVal::Double(match op {
                Add => a + b,
                Sub => a - b,
                Mul => a * b,
                Div => a / b,
                Rem => a % b,
                _ => return Err(format!("non-arithmetic double binop {op:?}")),
            }))
        }
        (PrimitiveType::Boolean, PrimVal::Bool(a), PrimVal::Bool(b)) => {
            Ok(PrimVal::Bool(match op {
                And => a & b,
                Or => a | b,
                Xor => a ^ b,
                _ => return Err(format!("non-bitwise boolean binop {op:?}")),
            }))
        }
        other => Err(format!("unexpected primitive binop {op:?} on {other:?}")),
    }
}

fn compare_ord<T: PartialOrd>(op: CmpOp, a: T, b: T) -> bool {
    match op {
        CmpOp::Lt => a < b,
        CmpOp::Le => a <= b,
        CmpOp::Gt => a > b,
        CmpOp::Ge => a >= b,
        CmpOp::Eq => a == b,
        CmpOp::Ne => a != b,
    }
}

fn eval_compare(op: CmpOp, left: PrimVal, right: PrimVal) -> Result<bool, String> {
    match (left, right) {
        (PrimVal::Int(a), PrimVal::Int(b)) => Ok(compare_ord(op, a, b)),
        (PrimVal::Long(a), PrimVal::Long(b)) => Ok(compare_ord(op, a, b)),
        (PrimVal::Float(a), PrimVal::Float(b)) => Ok(compare_ord(op, a, b)),
        (PrimVal::Double(a), PrimVal::Double(b)) => Ok(compare_ord(op, a, b)),
        (PrimVal::Bool(a), PrimVal::Bool(b)) => match op {
            CmpOp::Eq => Ok(a == b),
            CmpOp::Ne => Ok(a != b),
            _ => Err(format!("ordering comparison {op:?} on boolean")),
        },
        other => Err(format!("mismatched comparison operands {other:?}")),
    }
}

struct BinOpEval {
    op: BinOp,
    lhs_source: PrimitiveType,
    promoted: PrimitiveType,
    lhs: PrimVal,
    rhs: PrimVal,
    res: PrimVal,
}

fn check_binop_sensitivity(fixture: &str, line: u32, eval: BinOpEval) -> Result<(), String> {
    use BinOp::*;
    let BinOpEval {
        op,
        lhs_source,
        promoted,
        lhs,
        rhs,
        res,
    } = eval;
    match op {
        Div if res.is_zero() => {
            return Err(format!(
                "{fixture}:{line}: zero-truncating division {lhs:?} / {rhs:?} = {res:?}"
            ));
        }
        Rem if res.is_zero() || res.same_bits(lhs) => {
            return Err(format!(
                "{fixture}:{line}: degenerate remainder {lhs:?} % {rhs:?} = {res:?}"
            ));
        }
        Add | Sub => {
            let dual = if op == Add { Sub } else { Add };
            let opposite = eval_binop(dual, lhs, rhs, promoted)?;
            if res.same_bits(opposite) || res.same_bits(lhs) {
                return Err(format!(
                    "{fixture}:{line}: right-operand additive absorption on {lhs:?} {op:?} {rhs:?} = {res:?}"
                ));
            }
            if !lhs.is_zero() {
                let dropped_lhs = eval_binop(op, PrimVal::zero(promoted), rhs, promoted)?;
                if res.same_bits(dropped_lhs) {
                    return Err(format!(
                        "{fixture}:{line}: left-operand additive absorption on {lhs:?} {op:?} {rhs:?} = {res:?}"
                    ));
                }
            }
        }
        And | Or | Xor
            if promoted != PrimitiveType::Boolean
                && (res.is_zero() || res.same_bits(lhs) || res.same_bits(rhs)) =>
        {
            return Err(format!(
                "{fixture}:{line}: degenerate bitwise {lhs:?} {op:?} {rhs:?} = {res:?}"
            ));
        }
        Shl if res.is_zero() || res.same_bits(lhs) => {
            return Err(format!(
                "{fixture}:{line}: degenerate shift {lhs:?} << {rhs:?} = {res:?}"
            ));
        }
        Shr | UShr => {
            if res.is_zero() || res.same_bits(lhs) {
                return Err(format!(
                    "{fixture}:{line}: degenerate shift {lhs:?} {op:?} {rhs:?} = {res:?}"
                ));
            }
            if lhs_source != PrimitiveType::Char {
                let dual = if op == Shr { UShr } else { Shr };
                let other = eval_binop(dual, lhs, rhs, promoted)?;
                if res.same_bits(other) {
                    return Err(format!(
                        "{fixture}:{line}: sign-blind right shift {lhs:?} {op:?} {rhs:?} matches {dual:?}"
                    ));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PolarityKey(u8, u8);

impl PolarityKey {
    fn new(ty: PrimitiveType, op: CmpOp) -> Self {
        let ty_tag = match ty {
            PrimitiveType::Byte => 0,
            PrimitiveType::Short => 1,
            PrimitiveType::Char => 2,
            PrimitiveType::Int => 3,
            PrimitiveType::Long => 4,
            PrimitiveType::Float => 5,
            PrimitiveType::Double => 6,
            PrimitiveType::Boolean => 7,
        };
        let op_tag = match op {
            CmpOp::Lt => 0,
            CmpOp::Le => 1,
            CmpOp::Gt => 2,
            CmpOp::Ge => 3,
            CmpOp::Eq => 4,
            CmpOp::Ne => 5,
        };
        Self(ty_tag, op_tag)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct BranchPolarity {
    saw_true: bool,
    saw_false: bool,
}

impl BranchPolarity {
    const BOTH: Self = Self {
        saw_true: true,
        saw_false: true,
    };
}

struct ValidationSummary {
    allowed_bool_or_noops: usize,
    branch_polarities: BTreeMap<PolarityKey, BranchPolarity>,
}

const MAX_CONTROL_FLOW_STEPS: usize = 10_000;

#[derive(Debug)]
enum Flow<'a> {
    Normal,
    Break(Option<&'a str>),
    Continue(Option<&'a str>),
}

fn matches_loop(target: Option<&str>, loop_label: Option<&str>) -> bool {
    target.is_none() || target == loop_label
}

struct FixtureEval<'a> {
    fixture: &'a str,
    forbid_char_println: bool,
    allow_compound_accumulators: bool,
    unit: &'a CompilationUnit,
    analysis: &'a sema::Analysis,
    method: &'a sema::MethodInfo,
    values: BTreeMap<LocalId, PrimVal>,
    unread_stores: BTreeSet<LocalId>,
    unprinted_compounds: BTreeSet<LocalId>,
    allowed_bool_or_noops: usize,
    branch_polarities: BTreeMap<PolarityKey, BranchPolarity>,
    steps: usize,
}

struct CompoundMutation<'a> {
    line: u32,
    name: &'a Name,
    id: LocalId,
    prev: PrimVal,
    op: BinOp,
    lhs_source: PrimitiveType,
    left_target: PrimitiveType,
    promoted: PrimitiveType,
    target_ty: PrimitiveType,
    rhs: PrimVal,
    rhs_is_constant: bool,
    discarded: bool,
}

impl FixtureEval<'_> {
    fn read_compound_lhs(&mut self, line: u32, name: &Name) -> Result<(LocalId, PrimVal), String> {
        let fixture = self.fixture;
        let id = self.method.local_id(name);
        if self.unprinted_compounds.contains(&id) {
            return Err(format!(
                "{fixture}:{line}: unprinted compound mutation on `{}` overwritten by another compound op",
                name.text
            ));
        }
        self.unread_stores.remove(&id);
        let prev = *self.values.get(&id).ok_or_else(|| {
            format!(
                "{fixture}:{line}: uninitialized compound target `{}`",
                name.text
            )
        })?;
        Ok((id, prev))
    }

    fn eval_compound_mutation(
        &mut self,
        mutation: CompoundMutation<'_>,
    ) -> Result<(PrimVal, PrimVal), String> {
        let CompoundMutation {
            line,
            name,
            id,
            prev,
            op,
            lhs_source,
            left_target,
            promoted,
            target_ty,
            rhs,
            rhs_is_constant,
            discarded,
        } = mutation;
        let fixture = self.fixture;
        let lhs = prev.cast(left_target)?;
        let res = eval_binop(op, lhs, rhs, promoted)?;
        check_binop_sensitivity(
            fixture,
            line,
            BinOpEval {
                op,
                lhs_source,
                promoted,
                lhs,
                rhs,
                res,
            },
        )?;
        let stored = res.cast(target_ty)?;
        if target_ty == PrimitiveType::Int
            && matches!(op, BinOp::Add | BinOp::Sub)
            && matches!(promoted, PrimitiveType::Float | PrimitiveType::Double)
            && rhs_is_constant
        {
            let truncated =
                eval_binop(op, prev, rhs.cast(PrimitiveType::Int)?, PrimitiveType::Int)?;
            if stored.same_bits(truncated) {
                return Err(format!(
                    "{fixture}:{line}: int {op:?}= floating constant `{}` matches int-truncated rhs ({stored:?})",
                    name.text
                ));
            }
        }
        if (op.is_shift() || matches!(op, BinOp::Rem | BinOp::Div)) && stored.is_zero() {
            return Err(format!(
                "{fixture}:{line}: narrowed compound {op:?}= collapsed `{}` to 0",
                name.text
            ));
        }
        if op == BinOp::UShr && target_ty != PrimitiveType::Char {
            let signed_stored = eval_binop(BinOp::Shr, lhs, rhs, promoted)?.cast(target_ty)?;
            if stored.same_bits(signed_stored) {
                return Err(format!(
                    "{fixture}:{line}: narrowed compound >>>= on `{}` matches >>= ({stored:?})",
                    name.text
                ));
            }
        }
        if stored.same_bits(prev) {
            if op == BinOp::Or
                && matches!(prev, PrimVal::Bool(true))
                && matches!(rhs, PrimVal::Bool(true))
            {
                self.allowed_bool_or_noops += 1;
            } else {
                return Err(format!(
                    "{fixture}:{line}: idempotent compound `{}` {op:?}= {rhs:?} (stayed {prev:?})",
                    name.text
                ));
            }
        }
        self.values.insert(id, stored);
        self.unread_stores.insert(id);
        if discarded && !self.allow_compound_accumulators {
            self.unprinted_compounds.insert(id);
        }
        Ok((prev, stored))
    }

    fn mark_names_read(&mut self, expr: ExprId) {
        match &self.unit.exprs[expr] {
            ExprKind::Name(name) => {
                let id = self.method.local_id(name);
                self.unread_stores.remove(&id);
                self.unprinted_compounds.remove(&id);
            }
            ExprKind::Paren(inner)
            | ExprKind::Unary { expr: inner, .. }
            | ExprKind::Cast { expr: inner, .. } => {
                self.mark_names_read(*inner);
            }
            ExprKind::Binary { left, right, .. } | ExprKind::Compare { left, right, .. } => {
                self.mark_names_read(*left);
                self.mark_names_read(*right);
            }
            ExprKind::Logical { op, left, right } => {
                self.mark_names_read(*left);
                let short = matches!(op, LogOp::Or);
                if self.analysis.boolean_flow(*left).code_free() != Some(short) {
                    self.mark_names_read(*right);
                }
            }
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => {
                self.mark_names_read(*cond);
                match self.analysis.boolean_flow(*cond).code_free() {
                    Some(true) => self.mark_names_read(*then_expr),
                    Some(false) => self.mark_names_read(*else_expr),
                    None => {}
                }
            }
            _ => {}
        }
    }

    fn eval_expr(
        &mut self,
        line: u32,
        expr: ExprId,
        discarded: bool,
    ) -> Result<Option<PrimVal>, String> {
        let fixture = self.fixture;
        match &self.unit.exprs[expr] {
            ExprKind::IntLit(v) => Ok(Some(PrimVal::Int(*v))),
            ExprKind::LongLit(v) => Ok(Some(PrimVal::Long(*v))),
            ExprKind::FloatLit(v) => Ok(Some(PrimVal::Float(*v))),
            ExprKind::DoubleLit(v) => Ok(Some(PrimVal::Double(*v))),
            ExprKind::BoolLit(v) => Ok(Some(PrimVal::Bool(*v))),
            ExprKind::CharLit(v) => Ok(Some(PrimVal::Int(i32::from(*v)))),
            ExprKind::StringLit(_) => Ok(None),
            ExprKind::Name(name) => {
                let id = self.method.local_id(name);
                self.unread_stores.remove(&id);
                self.unprinted_compounds.remove(&id);
                self.values.get(&id).copied().map(Some).ok_or_else(|| {
                    format!("{fixture}:{line}: uninitialized read of `{}`", name.text)
                })
            }
            ExprKind::Paren(inner) => self.eval_expr(line, *inner, false),
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Plus => {
                    let conv = self.analysis.operand_conversion(expr);
                    let Some(v) = self.eval_expr(line, *inner, false)? else {
                        return Ok(None);
                    };
                    Ok(Some(v.cast(conv.target())?))
                }
                UnaryOp::Neg => {
                    let conv = self.analysis.operand_conversion(expr);
                    let Some(v) = self.eval_expr(line, *inner, false)? else {
                        return Ok(None);
                    };
                    let v = v.cast(conv.target())?;
                    Ok(Some(match v {
                        PrimVal::Int(n) => PrimVal::Int(n.wrapping_neg()),
                        PrimVal::Long(n) => PrimVal::Long(n.wrapping_neg()),
                        PrimVal::Float(n) => PrimVal::Float(-n),
                        PrimVal::Double(n) => PrimVal::Double(-n),
                        other => return Err(format!("{fixture}:{line}: invalid neg {other:?}")),
                    }))
                }
                UnaryOp::BitNot => {
                    let conv = self.analysis.operand_conversion(expr);
                    let Some(v) = self.eval_expr(line, *inner, false)? else {
                        return Ok(None);
                    };
                    let v = v.cast(conv.target())?;
                    Ok(Some(match v {
                        PrimVal::Int(n) => PrimVal::Int(!n),
                        PrimVal::Long(n) => PrimVal::Long(!n),
                        other => return Err(format!("{fixture}:{line}: invalid bitnot {other:?}")),
                    }))
                }
                UnaryOp::Not => {
                    let Some(PrimVal::Bool(b)) = self.eval_expr(line, *inner, false)? else {
                        return Err(format!("{fixture}:{line}: invalid logical not operand"));
                    };
                    Ok(Some(PrimVal::Bool(!b)))
                }
            },
            ExprKind::Cast { ty, expr: inner } => {
                let Some(v) = self.eval_expr(line, *inner, false)? else {
                    return Ok(None);
                };
                Ok(Some(v.cast(ty.primitive())?))
            }
            ExprKind::Binary { op, left, right } => {
                let facts = self.analysis.binary(expr);
                let lhs = self
                    .eval_expr(line, *left, false)?
                    .ok_or_else(|| format!("{fixture}:{line}: missing binary lhs"))?
                    .cast(facts.left().target())?;
                let rhs = self
                    .eval_expr(line, *right, false)?
                    .ok_or_else(|| format!("{fixture}:{line}: missing binary rhs"))?
                    .cast(facts.right().target())?;
                let res = eval_binop(*op, lhs, rhs, facts.promoted_type())?;
                check_binop_sensitivity(
                    fixture,
                    line,
                    BinOpEval {
                        op: *op,
                        lhs_source: facts.left().source(),
                        promoted: facts.promoted_type(),
                        lhs,
                        rhs,
                        res,
                    },
                )?;
                Ok(Some(res))
            }
            ExprKind::Compare { op, left, right } => {
                let facts = self.analysis.binary(expr);
                let lhs = self
                    .eval_expr(line, *left, false)?
                    .ok_or_else(|| format!("{fixture}:{line}: missing compare lhs"))?
                    .cast(facts.left().target())?;
                let rhs = self
                    .eval_expr(line, *right, false)?
                    .ok_or_else(|| format!("{fixture}:{line}: missing compare rhs"))?
                    .cast(facts.right().target())?;
                Ok(Some(PrimVal::Bool(eval_compare(*op, lhs, rhs)?)))
            }
            ExprKind::Logical { op, left, right } => {
                let Some(PrimVal::Bool(lhs)) = self.eval_expr(line, *left, false)? else {
                    return Err(format!("{fixture}:{line}: non-boolean logical lhs"));
                };
                let short_circuit = match op {
                    LogOp::And => !lhs,
                    LogOp::Or => lhs,
                };
                if short_circuit {
                    Ok(Some(PrimVal::Bool(lhs)))
                } else {
                    let Some(PrimVal::Bool(rhs)) = self.eval_expr(line, *right, false)? else {
                        return Err(format!("{fixture}:{line}: non-boolean logical rhs"));
                    };
                    Ok(Some(PrimVal::Bool(rhs)))
                }
            }
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => {
                let facts = self.analysis.conditional(expr);
                let Some(PrimVal::Bool(taken)) = self.eval_expr(line, *cond, false)? else {
                    return Err(format!("{fixture}:{line}: non-boolean conditional cond"));
                };
                let (arm, conv) = if taken {
                    (*then_expr, facts.then_conv())
                } else {
                    (*else_expr, facts.else_conv())
                };
                let Some(val) = self.eval_expr(line, arm, false)? else {
                    return Ok(None);
                };
                Ok(Some(val.cast(conv.target())?))
            }
            ExprKind::Assign { target, value } => {
                let name =
                    self.unit.exprs.unwrap_name(*target).ok_or_else(|| {
                        format!("{fixture}:{line}: non-variable assignment target")
                    })?;
                let val = self
                    .eval_expr(line, *value, false)?
                    .ok_or_else(|| format!("{fixture}:{line}: non-primitive assignment value"))?
                    .cast(self.method.ty(name))?;
                let id = self.method.local_id(name);
                if self.unread_stores.contains(&id) || self.unprinted_compounds.contains(&id) {
                    return Err(format!(
                        "{fixture}:{line}: unread store on `{}` overwritten before first read",
                        name.text
                    ));
                }
                if let Some(prev) = self.values.insert(id, val)
                    && val.same_bits(prev)
                {
                    return Err(format!(
                        "{fixture}:{line}: idempotent assignment to `{}` ({prev:?})",
                        name.text
                    ));
                }
                self.unread_stores.insert(id);
                Ok(Some(val))
            }
            ExprKind::CompoundAssign { op, target, value } => {
                let name = self
                    .unit
                    .exprs
                    .unwrap_name(*target)
                    .ok_or_else(|| format!("{fixture}:{line}: non-variable compound target"))?;
                let facts = self.analysis.compound(expr);
                let (id, prev) = self.read_compound_lhs(line, name)?;
                let rhs = self
                    .eval_expr(line, *value, false)?
                    .ok_or_else(|| format!("{fixture}:{line}: non-primitive compound rhs"))?
                    .cast(facts.right().target())?;
                let (_, stored) = self.eval_compound_mutation(CompoundMutation {
                    line,
                    name,
                    id,
                    prev,
                    op: *op,
                    lhs_source: facts.left().source(),
                    left_target: facts.left().target(),
                    promoted: facts.promoted_type(),
                    target_ty: facts.result().target(),
                    rhs,
                    rhs_is_constant: self.analysis.expr_constant(*value).is_some(),
                    discarded,
                })?;
                Ok(Some(stored))
            }
            ExprKind::Update { op, form, target } => {
                let name = self
                    .unit
                    .exprs
                    .unwrap_name(*target)
                    .ok_or_else(|| format!("{fixture}:{line}: non-variable update target"))?;
                let narrow = self.analysis.operand_conversion(expr);
                let promoted = narrow.source();
                let target_ty = narrow.target();
                let bin_op = match op {
                    UpdateOp::Inc => BinOp::Add,
                    UpdateOp::Dec => BinOp::Sub,
                };
                let (id, prev) = self.read_compound_lhs(line, name)?;
                let rhs = PrimVal::Int(1).cast(promoted)?;
                let (prev, stored) = self.eval_compound_mutation(CompoundMutation {
                    line,
                    name,
                    id,
                    prev,
                    op: bin_op,
                    lhs_source: target_ty,
                    left_target: promoted,
                    promoted,
                    target_ty,
                    rhs,
                    rhs_is_constant: false,
                    discarded,
                })?;
                Ok(Some(match form {
                    UpdateForm::Prefix => stored,
                    UpdateForm::Postfix => prev,
                }))
            }
            other => Err(format!(
                "{fixture}:{line}: unexpected expression in validator: {other:?}"
            )),
        }
    }

    fn record_branch_polarity(&mut self, cond: ExprId, outcome: bool) {
        if let ExprKind::Compare { op, .. } = &self.unit.exprs[cond] {
            let promoted = self.analysis.binary(cond).promoted_type();
            let entry = self
                .branch_polarities
                .entry(PolarityKey::new(promoted, *op))
                .or_default();
            if outcome {
                entry.saw_true = true;
            } else {
                entry.saw_false = true;
            }
        }
    }

    fn tick(&mut self, line: u32) -> Result<(), String> {
        self.steps += 1;
        if self.steps > MAX_CONTROL_FLOW_STEPS {
            return Err(format!(
                "{}:{line}: control-flow step limit exceeded",
                self.fixture
            ));
        }
        Ok(())
    }

    fn eval_loop_cond(&mut self, line: u32, cond: ExprId) -> Result<bool, String> {
        let fixture = self.fixture;
        let inner = self.unit.exprs.unwrap_parens(cond);
        match (self.analysis.boolean_flow(cond), &self.unit.exprs[inner]) {
            (sema::BooleanFlow::CodeFree(expected), ExprKind::Logical { op, left, right })
                if matches!((expected, op), (false, LogOp::And) | (true, LogOp::Or))
                    && self.analysis.boolean_flow(*left).code_free() == Some(expected) =>
            {
                if let ExprKind::Name(name) =
                    &self.unit.exprs[self.unit.exprs.unwrap_parens(*right)]
                    && matches!(
                        self.values.get(&self.method.local_id(name)),
                        Some(PrimVal::Bool(v)) if *v == expected
                    )
                {
                    return Err(format!(
                        "{fixture}:{line}: CodeFree({expected}) loop condition RHS `{}` already evaluated to {expected}",
                        name.text
                    ));
                }
            }
            (sema::BooleanFlow::Always(expected), ExprKind::Logical { op, left, right })
                if matches!((expected, op), (false, LogOp::And) | (true, LogOp::Or))
                    && self.analysis.boolean_flow(*right).code_free() == Some(expected) =>
            {
                let Some(PrimVal::Bool(lhs)) = self.eval_expr(line, *left, false)? else {
                    return Err(format!(
                        "{fixture}:{line}: non-boolean Always loop condition LHS"
                    ));
                };
                if lhs == expected {
                    return Err(format!(
                        "{fixture}:{line}: Always({expected}) loop condition LHS already evaluated to {lhs}"
                    ));
                }
                self.mark_names_read(*right);
                return Ok(expected);
            }
            _ => {}
        }
        self.eval_cond(line, cond)
    }

    fn eval_cond(&mut self, line: u32, cond: ExprId) -> Result<bool, String> {
        let fixture = self.fixture;
        match self.analysis.boolean_flow(cond) {
            sema::BooleanFlow::CodeFree(value) => {
                self.mark_names_read(cond);
                Ok(value)
            }
            sema::BooleanFlow::Always(expected) => {
                let Some(PrimVal::Bool(actual)) = self.eval_expr(line, cond, false)? else {
                    return Err(format!("{fixture}:{line}: non-boolean Always condition"));
                };
                if actual != expected {
                    return Err(format!(
                        "{fixture}:{line}: Always({expected}) condition evaluated to {actual}"
                    ));
                }
                Ok(expected)
            }
            sema::BooleanFlow::Dynamic => {
                let Some(PrimVal::Bool(actual)) = self.eval_expr(line, cond, false)? else {
                    return Err(format!("{fixture}:{line}: non-boolean condition"));
                };
                self.record_branch_polarity(cond, actual);
                Ok(actual)
            }
        }
    }

    fn eval_stmt_expr(&mut self, line: u32, expr_id: ExprId) -> Result<(), String> {
        let fixture = self.fixture;
        match &self.unit.exprs[expr_id] {
            ExprKind::Call { args, .. } => {
                if self.forbid_char_println
                    && self.analysis.call(expr_id).invocation().descriptor() == "(C)V"
                {
                    return Err(format!(
                        "{fixture}:{line}: PrintStream.println(char) masks missing i2c narrowing"
                    ));
                }
                for arg in args.iter() {
                    let _ = self.eval_expr(line, arg, false)?;
                }
                Ok(())
            }
            ExprKind::Assign { .. } | ExprKind::CompoundAssign { .. } | ExprKind::Update { .. } => {
                let _ = self.eval_expr(line, expr_id, true)?;
                Ok(())
            }
            other => Err(format!(
                "{fixture}:{line}: unexpected statement expression: {other:?}"
            )),
        }
    }

    fn walk_local_decl(&mut self, decl: &LocalDecl) -> Result<(), String> {
        let fixture = self.fixture;
        for item in &decl.declarators {
            let id = self.method.local_id(&item.name);
            if self.unread_stores.contains(&id) || self.unprinted_compounds.contains(&id) {
                return Err(format!(
                    "{fixture}:{}: unread local `{}` overwritten by redeclaration",
                    item.line, item.name.text
                ));
            }
            if let Some(expr) = item.init {
                let val = self
                    .eval_expr(item.line, expr, false)?
                    .ok_or_else(|| {
                        format!("{fixture}:{}: non-primitive local initializer", item.line)
                    })?
                    .cast(self.method.ty(&item.name))?;
                self.values.insert(id, val);
                self.unread_stores.insert(id);
            } else {
                self.values.remove(&id);
            }
        }
        Ok(())
    }

    fn walk_stmt<'a>(
        &mut self,
        stmt: &'a Stmt,
        loop_label: Option<&'a str>,
    ) -> Result<Flow<'a>, String> {
        self.tick(stmt.line)?;
        let fixture = self.fixture;
        match &stmt.kind {
            StmtKind::Empty => Ok(Flow::Normal),
            StmtKind::Block(stmts) => self.walk_stmts(stmts),
            StmtKind::LocalDecl(decl) => {
                self.walk_local_decl(decl)?;
                Ok(Flow::Normal)
            }
            StmtKind::Expr(expr_id) => {
                self.eval_stmt_expr(stmt.line, *expr_id)?;
                Ok(Flow::Normal)
            }
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                if self.eval_cond(stmt.line, *cond)? {
                    self.walk_stmt(then_branch, None)
                } else if let Some(arm) = else_branch {
                    self.walk_stmt(arm, None)
                } else {
                    Ok(Flow::Normal)
                }
            }
            StmtKind::While { cond, body } => loop {
                self.tick(stmt.line)?;
                if !self.eval_loop_cond(stmt.line, *cond)? {
                    return Ok(Flow::Normal);
                }
                match self.walk_stmt(body, None)? {
                    Flow::Normal => {}
                    Flow::Continue(lbl) if matches_loop(lbl, loop_label) => {}
                    Flow::Break(None) => return Ok(Flow::Normal),
                    other => return Ok(other),
                }
            },
            StmtKind::Do {
                body,
                cond,
                cond_line,
            } => loop {
                self.tick(stmt.line)?;
                match self.walk_stmt(body, None)? {
                    Flow::Normal => {}
                    Flow::Continue(lbl) if matches_loop(lbl, loop_label) => {}
                    Flow::Break(None) => return Ok(Flow::Normal),
                    other => return Ok(other),
                }
                if !self.eval_loop_cond(*cond_line, *cond)? {
                    return Ok(Flow::Normal);
                }
            },
            StmtKind::For(for_stmt) => {
                match &for_stmt.init {
                    ForInit::None => {}
                    ForInit::LocalDecl(decl) => self.walk_local_decl(decl)?,
                    ForInit::Exprs(exprs) => {
                        for item in exprs {
                            self.eval_stmt_expr(item.line, item.expr)?;
                        }
                    }
                }
                loop {
                    self.tick(stmt.line)?;
                    if let Some(cond) = &for_stmt.cond
                        && !self.eval_loop_cond(cond.line, cond.expr)?
                    {
                        return Ok(Flow::Normal);
                    }
                    match self.walk_stmt(&for_stmt.body, None)? {
                        Flow::Normal => {}
                        Flow::Continue(lbl) if matches_loop(lbl, loop_label) => {}
                        Flow::Break(None) => return Ok(Flow::Normal),
                        other => return Ok(other),
                    }
                    for upd in &for_stmt.update {
                        self.eval_stmt_expr(upd.line, upd.expr)?;
                    }
                }
            }
            StmtKind::Labeled { label, body } => {
                let direct = body.kind.is_loop().then_some(label.text.as_str());
                match self.walk_stmt(body, direct)? {
                    Flow::Break(Some(target)) if target == label.text => Ok(Flow::Normal),
                    other => Ok(other),
                }
            }
            StmtKind::Break { label } => Ok(Flow::Break(label.as_ref().map(|n| n.text.as_str()))),
            StmtKind::Continue { label } => {
                Ok(Flow::Continue(label.as_ref().map(|n| n.text.as_str())))
            }
            StmtKind::Switch { selector, groups } => {
                let Some(PrimVal::Int(sel)) = self.eval_expr(stmt.line, *selector, false)? else {
                    return Err(format!(
                        "{fixture}:{}: non-integral switch selector",
                        stmt.line
                    ));
                };
                for group in groups {
                    for label in &group.labels {
                        if let SwitchLabel::Case { expr, .. } = label {
                            self.mark_names_read(*expr);
                        }
                    }
                }
                let plan = self.method.switch_plan(stmt.span);
                let start = plan
                    .cases
                    .binary_search_by_key(&sel, |&(k, _)| k)
                    .ok()
                    .map(|idx| plan.cases[idx].1)
                    .or(plan.default_group);
                let Some(start) = start else {
                    return Ok(Flow::Normal);
                };
                for group in &groups[start..] {
                    match self.walk_stmts(&group.stmts)? {
                        Flow::Normal => {}
                        Flow::Break(None) => return Ok(Flow::Normal),
                        other => return Ok(other),
                    }
                }
                Ok(Flow::Normal)
            }
        }
    }

    fn walk_stmts<'a>(&mut self, stmts: &'a [Stmt]) -> Result<Flow<'a>, String> {
        for stmt in stmts {
            match self.walk_stmt(stmt, None)? {
                Flow::Normal => {}
                other => return Ok(other),
            }
        }
        Ok(Flow::Normal)
    }
}

fn validate_fixture(
    fixture: &str,
    source: &str,
    forbid_char_println: bool,
    allow_compound_accumulators: bool,
) -> Result<ValidationSummary, String> {
    let tokens = lexer::lex(source).map_err(|d| d.message)?;
    let unit = parser::parse(tokens).map_err(|d| d.message)?;
    let analysis = sema::analyze(&unit).map_err(|d| d.message)?;
    let mut eval = FixtureEval {
        fixture,
        forbid_char_println,
        allow_compound_accumulators,
        unit: &unit,
        analysis: &analysis,
        method: &analysis.methods[0],
        values: BTreeMap::new(),
        unread_stores: BTreeSet::new(),
        unprinted_compounds: BTreeSet::new(),
        allowed_bool_or_noops: 0,
        branch_polarities: BTreeMap::new(),
        steps: 0,
    };
    match eval.walk_stmts(&unit.class.methods[0].body)? {
        Flow::Normal => {}
        other => {
            return Err(format!(
                "{fixture}: uncaught control transfer at method exit ({other:?})"
            ));
        }
    }
    if !eval.unread_stores.is_empty() || !eval.unprinted_compounds.is_empty() {
        return Err(format!(
            "{fixture}: unread local stores at method exit (stores={:?}, compounds={:?})",
            eval.unread_stores, eval.unprinted_compounds
        ));
    }
    Ok(ValidationSummary {
        allowed_bool_or_noops: eval.allowed_bool_or_noops,
        branch_polarities: eval.branch_polarities,
    })
}

fn assert_dual_branch_polarities(
    fixture: &str,
    summary: &ValidationSummary,
    types: &[PrimitiveType],
) {
    for &ty in types {
        for op in [
            CmpOp::Lt,
            CmpOp::Le,
            CmpOp::Gt,
            CmpOp::Ge,
            CmpOp::Eq,
            CmpOp::Ne,
        ] {
            assert_eq!(
                summary.branch_polarities.get(&PolarityKey::new(ty, op)),
                Some(&BranchPolarity::BOTH),
                "{fixture} missing both branch polarities for ({ty:?}, {op:?})"
            );
        }
    }
}

#[test]
fn matrix_and_hardened_fixtures_are_mutation_sensitive_and_free_of_dead_stores() {
    let fixtures = [
        // All 12 primitive interaction matrices
        ("operators/UnaryLogicalMatrix.java", true, false),
        ("compound-assign/IncDecMatrix.java", true, false),
        ("conversions/AssignConvMatrix.java", false, false),
        ("conversions/CastMatrix.java", true, false),
        ("operators/BinaryAddSubMulMatrix.java", true, false),
        ("operators/BinaryDivRemMatrix.java", true, false),
        ("operators/BinaryBitShiftMatrix.java", true, false),
        ("branches/CompareOrderMatrix.java", true, false),
        ("branches/CompareEqMatrix.java", true, false),
        ("compound-assign/CompoundAddSubMulMatrix.java", true, false),
        ("compound-assign/CompoundDivRemMatrix.java", true, false),
        ("compound-assign/CompoundBitShiftMatrix.java", true, false),
        // Straight-line and branch fixtures (excluding intentional wrap-around equivalences).
        ("compound-assign/RtCmp3.java", true, false),
        ("compound-assign/RtCmp4.java", true, false),
        ("compound-assign/RtCmp5.java", true, false),
        ("compound-assign/RtCmp6.java", true, false),
        ("compound-assign/RtCmp7.java", true, false),
        ("compound-assign/RtCmp8.java", true, false),
        ("compound-assign/RtCmp12.java", true, false),
        ("compound-assign/RtCmp13.java", true, false),
        ("compound-assign/RtCmp15.java", true, false),
        ("operators/RtBit4.java", true, false),
        ("operators/RtBit10.java", true, false),
        ("operators/FloatZeroConst.java", true, false),
        ("operators/IntBit.java", true, false),
        ("operators/LongBit.java", true, false),
        ("conversions/ByteArith.java", true, false),
        ("conversions/ByteToShort.java", true, false),
        ("conversions/ExplicitCasts.java", true, false),
        ("conversions/ImplicitNarrowingOps.java", true, false),
        ("types/WideLocalAllTypes.java", false, false),
        ("scopes/DefiniteTopHoleBothArms.java", true, false),
        ("scopes/DefiniteStaticRuntimeFlow.java", true, false),
        ("branches/AndOrIf.java", true, false),
        ("branches/CmpAllOps.java", true, false),
        ("branches/DeadBranch.java", true, false),
        ("branches/ElseIfChain.java", true, false),
        ("branches/LogicalMatResidual.java", true, false),
        ("branches/NestedThenElse.java", true, false),
        ("branches/WideCompare.java", true, false),
        ("branches/ZeroCompare.java", true, false),
        ("scopes/BlockScopingAndSlots.java", true, false),
        ("scopes/FinalLocalsAndConstants.java", false, false),
        ("operators/ConditionalExpr.java", false, false),
        ("operators/ExprAssignIncUnaryPlus.java", true, false),
        // Normally completing control-flow fixtures (diverging exception fixtures are verified directly).
        ("control-flow/WhileLoops.java", true, true),
        ("control-flow/WhileAtPcZero.java", true, true),
        ("control-flow/ForLoops.java", true, true),
        ("control-flow/DoWhileLoops.java", true, true),
        ("control-flow/LabelsAndBreaks.java", true, true),
        ("control-flow/SwitchIntegral.java", true, true),
    ];

    let mut allowed_bool_or_noops = 0usize;
    for (fixture, forbid_char_println, allow_compound_accumulators) in fixtures {
        let source = crate::tests::read_fixture(fixture);
        let summary = validate_fixture(
            fixture,
            &source,
            forbid_char_println,
            allow_compound_accumulators,
        )
        .unwrap_or_else(|err| panic!("{err}"));
        allowed_bool_or_noops += summary.allowed_bool_or_noops;

        match fixture {
            "branches/WideCompare.java" => assert_dual_branch_polarities(
                fixture,
                &summary,
                &[
                    PrimitiveType::Long,
                    PrimitiveType::Float,
                    PrimitiveType::Double,
                ],
            ),
            "branches/CmpAllOps.java" | "branches/ZeroCompare.java" => {
                assert_dual_branch_polarities(fixture, &summary, &[PrimitiveType::Int]);
            }
            _ => {}
        }
    }
    assert_eq!(
        allowed_bool_or_noops, 1,
        "expected only the single intentional boolean true |= true cell"
    );
}

#[test]
fn fixture_mutation_validator_rejects_degenerate_operands_and_dead_stores() {
    let wrap = |body: &str| {
        format!("public class Probe {{ public static void main(String[] args) {{ {body} }} }}")
    };
    for (label, body, expected, allow_accumulators) in [
        (
            "lhs-ulp-absorption",
            "float f = 1.0f; long l = 3_000_000_007L; System.out.println(f + l);",
            "left-operand additive absorption",
            false,
        ),
        (
            "unused-local-init",
            "int dead = 42;",
            "unread local stores at method exit",
            false,
        ),
        (
            "unprinted-compound-assign",
            "int x = 1; x += 2; x = 3; System.out.println(x);",
            "unread store on `x` overwritten before first read",
            false,
        ),
        (
            "canceling-compound-chain",
            "int x = 1; x++; x--; System.out.println(x);",
            "unprinted compound mutation on `x` overwritten by another compound op",
            false,
        ),
        (
            "sub-unit-rem-truncates-to-zero",
            "int x = 10; float d = 0.3f; x %= d; System.out.println(x);",
            "collapsed `x` to 0",
            false,
        ),
        (
            "zero-truncating-div",
            "byte b = 10; b /= 20; System.out.println(b);",
            "zero-truncating division",
            false,
        ),
        (
            "sign-blind-byte-ushr",
            "byte b = -125; b >>>= 2; System.out.println(b);",
            "narrowed compound >>>= on `b` matches >>=",
            false,
        ),
        (
            "sign-blind-positive-shr",
            "int x = 125; x >>= 4; System.out.println(x);",
            "sign-blind right shift",
            false,
        ),
        (
            "always-condition-sensitivity",
            "int x = 10; int d = 20; if ((x / d == 0) || true) { System.out.println(1); }",
            "zero-truncating division",
            false,
        ),
        (
            "compound-lhs-before-rhs-zero-div",
            "int x = 10; System.out.println(x); int r = (x /= (x = 20)); System.out.println(r + x);",
            "zero-truncating division",
            false,
        ),
        (
            "compound-self-reading-chain",
            "int x = 1; x += 2; x += x; System.out.println(x);",
            "unprinted compound mutation",
            false,
        ),
        (
            "statement-wide-update-chain",
            "int w = 50; w++; ++w; w--; --w; System.out.println(w);",
            "unprinted compound mutation",
            false,
        ),
        (
            "idempotent-bool-and-assign",
            "boolean flag = true; int fx; if (flag &= (fx = 1) > 0) { System.out.println(fx); } System.out.println(flag);",
            "idempotent compound",
            false,
        ),
        (
            "int-float-const-compound-truncation-insensitive",
            "int ix = 1; int rix = 10 + (ix += 2.5f); System.out.println(rix); System.out.println(ix);",
            "matches int-truncated rhs",
            false,
        ),
        (
            "conditional-taken-arm-zero-div",
            "boolean c = true; int x = 10, d = 20; System.out.println(c ? x / d : 1);",
            "zero-truncating division",
            false,
        ),
        (
            "value-postfix-zero-absorption",
            "int x = 0; System.out.println(10 + (x++)); System.out.println(x);",
            "right-operand additive absorption",
            false,
        ),
        (
            "code-free-conditional-untaken-name-stays-unread",
            "final boolean D = true; int x; if (true ? true : D) { x = 7; } System.out.println(x);",
            "unread local stores at method exit",
            false,
        ),
        (
            "diverging-loop-hits-step-limit",
            "while (true) {}",
            "control-flow step limit exceeded",
            true,
        ),
        (
            "for-loop-first-iteration-zero-addition",
            "int s = 0; for (int i = 0; i < 3; i++) { s += i; } System.out.println(s);",
            "right-operand additive absorption",
            true,
        ),
        (
            "do-loop-first-iteration-zero-addition",
            "int s = 0; int i = 0; do { s += i; i++; } while (i < 3); System.out.println(s);",
            "right-operand additive absorption",
            true,
        ),
        (
            "loop-unread-local-redeclaration",
            "for (int i = 0; i < 2; i++) { int dead = i + 1; }",
            "unread local `dead` overwritten by redeclaration",
            true,
        ),
        (
            "switch-dead-store-at-exit",
            "int k = 1; switch (k) { case 1: int dead = 2; break; }",
            "unread local stores at method exit",
            true,
        ),
        (
            "always-false-loop-redundant-false-lhs",
            "int hits = 0; while ((++hits) < 0 && false) { hits += 100; } System.out.println(hits);",
            "Always(false) loop condition LHS already evaluated to false",
            true,
        ),
        (
            "always-true-loop-redundant-true-lhs",
            "int hits = 0; while ((++hits) > 0 || true) { if (hits == 1) break; } System.out.println(hits);",
            "Always(true) loop condition LHS already evaluated to true",
            true,
        ),
        (
            "code-free-false-loop-false-rhs",
            "boolean flag = false; int x = 1; while (false && flag) { x = 2; } System.out.println(x); System.out.println(flag);",
            "CodeFree(false) loop condition RHS `flag` already evaluated to false",
            true,
        ),
        (
            "code-free-true-loop-true-rhs",
            "boolean flag = true; while (true || flag) { break; } System.out.println(flag);",
            "CodeFree(true) loop condition RHS `flag` already evaluated to true",
            true,
        ),
        (
            "for-always-false-loop-redundant-false-lhs",
            "int hits = 0; for (; (++hits) < 0 && false; ) { hits += 100; } System.out.println(hits);",
            "Always(false) loop condition LHS already evaluated to false",
            true,
        ),
        (
            "do-always-false-loop-redundant-false-lhs",
            "int hits = 0; do { hits++; } while ((++hits) < 0 && false); System.out.println(hits);",
            "Always(false) loop condition LHS already evaluated to false",
            true,
        ),
        (
            "for-code-free-true-loop-true-rhs",
            "boolean flag = true; for (; true || flag; ) { break; } System.out.println(flag);",
            "CodeFree(true) loop condition RHS `flag` already evaluated to true",
            true,
        ),
        (
            "do-code-free-true-loop-true-rhs",
            "boolean flag = true; int d = 0; do { d++; if (d == 2) break; } while (true || flag); System.out.println(d); System.out.println(flag);",
            "CodeFree(true) loop condition RHS `flag` already evaluated to true",
            true,
        ),
        (
            "switch-untaken-case-constant-stays-unread",
            "final int DEAD = 9; int k = 1; switch (k) { case true ? 1 : DEAD: System.out.println(1); break; }",
            "unread local stores at method exit",
            true,
        ),
        (
            "switch-fallthrough-reaches-next-group",
            "int v = 1; switch (v) { case 1: v++; default: v += 0; } System.out.println(v);",
            "right-operand additive absorption",
            true,
        ),
        (
            "println-char-masks-narrowing",
            "char c = 'A'; System.out.println(c);",
            "masks missing i2c narrowing",
            false,
        ),
        (
            "plain-idempotent-assignment",
            "int x = 1; System.out.println(x); x = 1; System.out.println(x);",
            "idempotent assignment",
            false,
        ),
    ] {
        let err = validate_fixture(label, &wrap(body), true, allow_accumulators)
            .err()
            .unwrap_or_else(|| panic!("{label} unexpectedly passed"));
        assert!(err.contains(expected), "{label}: got {err}");
    }

    for (label, body, allow_accumulators) in [
        (
            "compound-lhs-before-rhs-valid",
            "byte b = 120; int r = (b += (b = 10)); System.out.println(r + b);",
            false,
        ),
        (
            "value-position-compound-chain",
            "int x = 10; System.out.println(x += 5); System.out.println(x -= 2); System.out.println(x);",
            false,
        ),
        (
            "sibling-scope-same-name-redeclaration",
            "{ int v = 1; System.out.println(+v); } { long v = 2L; System.out.println(v); }",
            false,
        ),
        (
            "code-free-constant-if-read",
            "final boolean F = true; int x; if (F) { x = 7; } System.out.println(x);",
            false,
        ),
        (
            "code-free-conditional-taken-names-read",
            "final boolean F = true, T = true; int x; if (F ? T : false) { x = 7; } System.out.println(x);",
            false,
        ),
        (
            "conditional-untaken-div-zero-and-prefix-update",
            "boolean c = true; int x = 0; System.out.println(c ? 10 + (++x) : 1 / 0); System.out.println(x);",
            false,
        ),
        (
            "switch-continue-propagates-past-switch",
            "for (int i = 0; i < 1; i++) { switch (i) { case 0: continue; } i += 0; }",
            true,
        ),
        (
            "switch-selected-case-constant-and-unmatched-and-default",
            "final int K = 1; int acc = 0; for (int s = 0; s < 3; s++) { switch (s) { case true ? K : 9: acc += 1; break; case 2: acc += 2; break; } } switch (acc) { default: acc += 3; } System.out.println(acc);",
            true,
        ),
        (
            "for-init-forms-omitted-cond-and-uninit-reset",
            "int acc = 0; int n = 0; for (; n < 3; n++) { if (n == 1) continue; acc += n + 1; } int m; for (m = 0; m < 2; m++) { if (m == 1) break; acc += m + 1; } for (int o = 0; ; o++) { acc += o + 1; if (o == 1) break; } for (int r = 0; r < 2; r++) { int u; u = 5; acc += u; } System.out.println(acc); System.out.println(m);",
            true,
        ),
        (
            "nested-labeled-transfers-skip-trapped-tails",
            "int acc = 0; OUTER_B: { INNER_B: { if (acc == 0) break OUTER_B; } acc += 0; } PASS: { acc += 1; } WL: for (int wi = 0; wi < 3; wi++) { int wj = 0; while (true) { wj++; if (wj == 1) continue; if (wi == 0) break; if (wi == 1) continue WL; break WL; } if (wi != 0) acc += 0; acc += wi + 1; } DL: for (int di = 0; di < 2; di++) { int dj = 0; do { dj++; if (dj == 1) continue; if (di == 0) continue DL; break DL; } while (true); } int w = 0; W_LBL: while (w < 2) { w++; if (w == 1) { continue W_LBL; } acc += w; } int dv = 0; D_LBL: do { dv++; if (dv == 1) { continue D_LBL; } acc += dv; } while (dv < 2); System.out.println(acc);",
            true,
        ),
        (
            "always-polarity-while-and-do-valid",
            "final boolean F = false; final boolean T = true; int acc = 0; while ((++acc) > 0 && F) {} int d = 0; do { d++; if (d == 2) break; } while ((++acc) < 0 || T); System.out.println(acc);",
            true,
        ),
    ] {
        validate_fixture(label, &wrap(body), true, allow_accumulators)
            .unwrap_or_else(|err| panic!("{label} unexpectedly failed: {err}"));
    }
}
