use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{
    BinOp, CmpOp, CompilationUnit, ExprId, ExprKind, LogOp, PrimitiveType, Stmt, StmtKind,
};
use crate::{lexer, parser, sema};

/// Five JVM computational primitive categories; `byte`, `short`, and `char`
/// travel inside `Int` after narrowing, matching JVM local and stack storage.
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

struct FixtureEval<'a> {
    fixture: &'a str,
    forbid_char_println: bool,
    unit: &'a CompilationUnit,
    analysis: &'a sema::Analysis,
    method: &'a sema::MethodInfo,
    values: BTreeMap<u16, PrimVal>,
    unread_stores: BTreeSet<u16>,
    unprinted_compounds: BTreeSet<u16>,
    allowed_bool_or_noops: usize,
    branch_polarities: BTreeMap<PolarityKey, BranchPolarity>,
}

impl FixtureEval<'_> {
    fn eval_expr(&mut self, line: u32, expr: ExprId) -> Result<Option<PrimVal>, String> {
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
                let slot = self.method.slot(name);
                self.unread_stores.remove(&slot);
                self.unprinted_compounds.remove(&slot);
                self.values.get(&slot).copied().map(Some).ok_or_else(|| {
                    format!("{fixture}:{line}: uninitialized read of `{}`", name.text)
                })
            }
            ExprKind::Paren(inner) => self.eval_expr(line, *inner),
            ExprKind::Neg(inner) => {
                let conv = self.analysis.operand_conversion(expr);
                let Some(v) = self.eval_expr(line, *inner)? else {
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
            ExprKind::BitNot(inner) => {
                let conv = self.analysis.operand_conversion(expr);
                let Some(v) = self.eval_expr(line, *inner)? else {
                    return Ok(None);
                };
                let v = v.cast(conv.target())?;
                Ok(Some(match v {
                    PrimVal::Int(n) => PrimVal::Int(!n),
                    PrimVal::Long(n) => PrimVal::Long(!n),
                    other => return Err(format!("{fixture}:{line}: invalid bitnot {other:?}")),
                }))
            }
            ExprKind::Not(inner) => {
                let Some(PrimVal::Bool(b)) = self.eval_expr(line, *inner)? else {
                    return Err(format!("{fixture}:{line}: invalid logical not operand"));
                };
                Ok(Some(PrimVal::Bool(!b)))
            }
            ExprKind::Cast { ty, expr: inner } => {
                let Some(v) = self.eval_expr(line, *inner)? else {
                    return Ok(None);
                };
                Ok(Some(v.cast(ty.primitive())?))
            }
            ExprKind::Binary { op, left, right } => {
                let facts = self.analysis.binary(expr);
                let lhs = self
                    .eval_expr(line, *left)?
                    .ok_or_else(|| format!("{fixture}:{line}: missing binary lhs"))?
                    .cast(facts.left().target())?;
                let rhs = self
                    .eval_expr(line, *right)?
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
                    .eval_expr(line, *left)?
                    .ok_or_else(|| format!("{fixture}:{line}: missing compare lhs"))?
                    .cast(facts.left().target())?;
                let rhs = self
                    .eval_expr(line, *right)?
                    .ok_or_else(|| format!("{fixture}:{line}: missing compare rhs"))?
                    .cast(facts.right().target())?;
                Ok(Some(PrimVal::Bool(eval_compare(*op, lhs, rhs)?)))
            }
            ExprKind::Logical { op, left, right } => {
                let Some(PrimVal::Bool(lhs)) = self.eval_expr(line, *left)? else {
                    return Err(format!("{fixture}:{line}: non-boolean logical lhs"));
                };
                let short_circuit = match op {
                    LogOp::And => !lhs,
                    LogOp::Or => lhs,
                };
                if short_circuit {
                    Ok(Some(PrimVal::Bool(lhs)))
                } else {
                    let Some(PrimVal::Bool(rhs)) = self.eval_expr(line, *right)? else {
                        return Err(format!("{fixture}:{line}: non-boolean logical rhs"));
                    };
                    Ok(Some(PrimVal::Bool(rhs)))
                }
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

    fn walk_stmts(&mut self, stmts: &[Stmt]) -> Result<(), String> {
        let fixture = self.fixture;
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::LocalDecl { name, init, .. } => {
                    if let Some(expr) = *init {
                        let val = self
                            .eval_expr(stmt.line, expr)?
                            .ok_or_else(|| {
                                format!("{fixture}:{}: non-primitive local initializer", stmt.line)
                            })?
                            .cast(self.method.ty(name))?;
                        let slot = self.method.slot(name);
                        self.values.insert(slot, val);
                        self.unread_stores.insert(slot);
                    }
                }
                StmtKind::Assign { name, value } => {
                    let val = self
                        .eval_expr(stmt.line, *value)?
                        .ok_or_else(|| {
                            format!("{fixture}:{}: non-primitive assignment value", stmt.line)
                        })?
                        .cast(self.method.ty(name))?;
                    let slot = self.method.slot(name);
                    if self.unread_stores.contains(&slot)
                        || self.unprinted_compounds.contains(&slot)
                    {
                        return Err(format!(
                            "{fixture}:{}: unread store on `{}` overwritten before first read",
                            stmt.line, name.text
                        ));
                    }
                    if let Some(prev) = self.values.insert(slot, val)
                        && val.same_bits(prev)
                    {
                        return Err(format!(
                            "{fixture}:{}: idempotent assignment to `{}` ({prev:?})",
                            stmt.line, name.text
                        ));
                    }
                    self.unread_stores.insert(slot);
                }
                StmtKind::CompoundAssign { name, op, value } => {
                    let slot = self.method.slot(name);
                    if self.unprinted_compounds.contains(&slot) {
                        return Err(format!(
                            "{fixture}:{}: unprinted compound mutation on `{}` overwritten by another compound op",
                            stmt.line, name.text
                        ));
                    }
                    self.unread_stores.remove(&slot);
                    let prev = *self.values.get(&slot).ok_or_else(|| {
                        format!(
                            "{fixture}:{}: uninitialized compound target `{}`",
                            stmt.line, name.text
                        )
                    })?;
                    let facts = self.method.compound_assignment(stmt.span);
                    let lhs = prev.cast(facts.left().target())?;
                    let rhs = self
                        .eval_expr(stmt.line, *value)?
                        .ok_or_else(|| {
                            format!("{fixture}:{}: non-primitive compound rhs", stmt.line)
                        })?
                        .cast(facts.right().target())?;
                    let res = eval_binop(*op, lhs, rhs, facts.promoted_type())?;
                    check_binop_sensitivity(
                        fixture,
                        stmt.line,
                        BinOpEval {
                            op: *op,
                            lhs_source: facts.left().source(),
                            promoted: facts.promoted_type(),
                            lhs,
                            rhs,
                            res,
                        },
                    )?;
                    let target_ty = facts.result().target();
                    let stored = res.cast(target_ty)?;
                    if (op.is_shift() || matches!(*op, BinOp::Rem | BinOp::Div)) && stored.is_zero()
                    {
                        return Err(format!(
                            "{fixture}:{}: narrowed compound {op:?}= collapsed `{}` to 0",
                            stmt.line, name.text
                        ));
                    }
                    if *op == BinOp::UShr && target_ty != PrimitiveType::Char {
                        let signed_stored =
                            eval_binop(BinOp::Shr, lhs, rhs, facts.promoted_type())?
                                .cast(target_ty)?;
                        if stored.same_bits(signed_stored) {
                            return Err(format!(
                                "{fixture}:{}: narrowed compound >>>= on `{}` matches >>= ({stored:?})",
                                stmt.line, name.text
                            ));
                        }
                    }
                    if stored.same_bits(prev) {
                        if *op == BinOp::Or
                            && matches!(prev, PrimVal::Bool(true))
                            && matches!(rhs, PrimVal::Bool(true))
                        {
                            self.allowed_bool_or_noops += 1;
                        } else {
                            return Err(format!(
                                "{fixture}:{}: idempotent compound `{}` {op:?}= {rhs:?} (stayed {prev:?})",
                                stmt.line, name.text
                            ));
                        }
                    }
                    self.values.insert(slot, stored);
                    self.unread_stores.insert(slot);
                    self.unprinted_compounds.insert(slot);
                }
                StmtKind::Expr(call_id) => {
                    if self.forbid_char_println
                        && self.analysis.call(*call_id).invocation().descriptor() == "(C)V"
                    {
                        return Err(format!(
                            "{fixture}:{}: PrintStream.println(char) masks missing i2c narrowing",
                            stmt.line
                        ));
                    }
                    let ExprKind::Call { args, .. } = &self.unit.exprs[*call_id] else {
                        return Err(format!(
                            "{fixture}:{}: non-call statement expression",
                            stmt.line
                        ));
                    };
                    for arg in args.iter() {
                        let _ = self.eval_expr(stmt.line, arg)?;
                    }
                }
                StmtKind::If {
                    cond,
                    then_branch,
                    else_branch,
                } => {
                    let take_then = match self.analysis.boolean_flow(*cond) {
                        sema::BooleanFlow::CodeFree(value) => value,
                        sema::BooleanFlow::Always(expected) => {
                            let Some(PrimVal::Bool(actual)) = self.eval_expr(stmt.line, *cond)?
                            else {
                                return Err(format!(
                                    "{fixture}:{}: non-boolean Always condition",
                                    stmt.line
                                ));
                            };
                            if actual != expected {
                                return Err(format!(
                                    "{fixture}:{}: Always({expected}) condition evaluated to {actual}",
                                    stmt.line
                                ));
                            }
                            expected
                        }
                        sema::BooleanFlow::Dynamic => {
                            let Some(PrimVal::Bool(actual)) = self.eval_expr(stmt.line, *cond)?
                            else {
                                return Err(format!(
                                    "{fixture}:{}: non-boolean if condition",
                                    stmt.line
                                ));
                            };
                            self.record_branch_polarity(*cond, actual);
                            actual
                        }
                    };
                    if take_then {
                        self.walk_stmts(&then_branch.stmts)?;
                    } else if let Some(arm) = else_branch {
                        self.walk_stmts(&arm.stmts)?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn validate_fixture(
    fixture: &str,
    source: &str,
    forbid_char_println: bool,
) -> Result<ValidationSummary, String> {
    let tokens = lexer::lex(source).map_err(|d| d.message)?;
    let unit = parser::parse(tokens).map_err(|d| d.message)?;
    let analysis = sema::analyze(&unit).map_err(|d| d.message)?;
    let mut eval = FixtureEval {
        fixture,
        forbid_char_println,
        unit: &unit,
        analysis: &analysis,
        method: &analysis.methods[0],
        values: BTreeMap::new(),
        unread_stores: BTreeSet::new(),
        unprinted_compounds: BTreeSet::new(),
        allowed_bool_or_noops: 0,
        branch_polarities: BTreeMap::new(),
    };
    eval.walk_stmts(&unit.class.methods[0].body)?;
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
        ("operators/UnaryLogicalMatrix.java", true),
        ("compound-assign/IncDecMatrix.java", true),
        ("conversions/AssignConvMatrix.java", false),
        ("conversions/CastMatrix.java", true),
        ("operators/BinaryAddSubMulMatrix.java", true),
        ("operators/BinaryDivRemMatrix.java", true),
        ("operators/BinaryBitShiftMatrix.java", true),
        ("branches/CompareOrderMatrix.java", true),
        ("branches/CompareEqMatrix.java", true),
        ("compound-assign/CompoundAddSubMulMatrix.java", true),
        ("compound-assign/CompoundDivRemMatrix.java", true),
        ("compound-assign/CompoundBitShiftMatrix.java", true),
        // Straight-line and branch fixtures
        ("compound-assign/RtCmp3.java", true),
        ("compound-assign/RtCmp4.java", true),
        ("compound-assign/RtCmp5.java", true),
        ("compound-assign/RtCmp6.java", true),
        ("compound-assign/RtCmp7.java", true),
        ("compound-assign/RtCmp8.java", true),
        ("compound-assign/RtCmp12.java", true),
        ("compound-assign/RtCmp13.java", true),
        ("compound-assign/RtCmp15.java", true),
        ("operators/RtBit4.java", true),
        ("operators/RtBit10.java", true),
        ("operators/FloatZeroConst.java", true),
        ("operators/IntBit.java", true),
        ("operators/LongBit.java", true),
        ("conversions/ByteArith.java", true),
        ("conversions/ByteToShort.java", true),
        ("conversions/ExplicitCasts.java", true),
        ("conversions/ImplicitNarrowingOps.java", true),
        ("types/WideLocalAllTypes.java", false),
        ("scopes/DefiniteTopHoleBothArms.java", true),
        ("scopes/DefiniteStaticRuntimeFlow.java", true),
        ("branches/AndOrIf.java", true),
        ("branches/CmpAllOps.java", true),
        ("branches/DeadBranch.java", true),
        ("branches/ElseIfChain.java", true),
        ("branches/LogicalMatResidual.java", true),
        ("branches/NestedThenElse.java", true),
        ("branches/WideCompare.java", true),
        ("branches/ZeroCompare.java", true),
    ];

    let mut allowed_bool_or_noops = 0usize;
    for (fixture, forbid_char_println) in fixtures {
        let source = crate::tests::read_fixture(fixture);
        let summary = validate_fixture(fixture, &source, forbid_char_println)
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
    for (label, body, expected) in [
        (
            "lhs-ulp-absorption",
            "float f = 1.0f; long l = 3_000_000_007L; System.out.println(f + l);",
            "left-operand additive absorption",
        ),
        (
            "unused-local-init",
            "int dead = 42;",
            "unread local stores at method exit",
        ),
        (
            "unprinted-compound-assign",
            "int x = 1; x += 2; x = 3; System.out.println(x);",
            "unread store on `x` overwritten before first read",
        ),
        (
            "canceling-compound-chain",
            "int x = 1; x++; x--; System.out.println(x);",
            "unprinted compound mutation on `x` overwritten by another compound op",
        ),
        (
            "sub-unit-rem-truncates-to-zero",
            "int x = 10; float d = 0.3f; x %= d; System.out.println(x);",
            "collapsed `x` to 0",
        ),
        (
            "zero-truncating-div",
            "byte b = 10; b /= 20; System.out.println(b);",
            "zero-truncating division",
        ),
        (
            "sign-blind-byte-ushr",
            "byte b = -125; b >>>= 2; System.out.println(b);",
            "narrowed compound >>>= on `b` matches >>=",
        ),
        (
            "sign-blind-positive-shr",
            "int x = 125; x >>= 4; System.out.println(x);",
            "sign-blind right shift",
        ),
        (
            "always-condition-sensitivity",
            "int x = 10; int d = 20; if ((x / d == 0) || true) { System.out.println(1); }",
            "zero-truncating division",
        ),
    ] {
        let err = validate_fixture(label, &wrap(body), true)
            .err()
            .unwrap_or_else(|| panic!("{label} unexpectedly passed"));
        assert!(err.contains(expected), "{label}: got {err}");
    }
}
