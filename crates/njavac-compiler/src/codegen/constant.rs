use super::stack::StackTy;
use crate::ast::{BinOp, CmpOp, ExprArena, ExprId, ExprKind, LogOp, PrimitiveType};
use crate::sema::MethodInfo;

/// A compile-time constant value in one of the four JVM computational types.
/// `boolean`/`char` fold into `Int` (their code-point / 0-1 value).
#[derive(Clone, Copy)]
pub(super) enum Const {
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
}

// ---- constant folding ----

/// Evaluate a maximal constant subtree to a single typed value, or `None` if any
/// leaf is a local. Uses wrapping integer arithmetic and exact IEEE-754 float
/// arithmetic with JLS shift masking, so a folded constant is bit-identical to
/// what the unfolded bytecode would compute. Integral `/` and `%` by zero are
/// deliberately unavailable: pinned javac emits a runtime operation for ordinary
/// expressions instead of folding them. `IntegralZeroLiteral.java` and
/// `IntegralZeroLocal.java` pin literal and non-literal left operands.
pub(super) fn fold(info: &MethodInfo, exprs: &ExprArena, expr: ExprId) -> Option<Const> {
    fold_impl(info, exprs, expr, false)
}

/// Return a value only when the complete subtree is available to current lowering
/// as an immediate. Unlike `fold`, a deciding logical left operand does not hide
/// an unavailable right operand. This keeps non-strict shortcuts structural while
/// preserving the pinned output's observed `long >>> long` non-folding case.
pub(super) fn lowering_const(info: &MethodInfo, exprs: &ExprArena, expr: ExprId) -> Option<Const> {
    fold_impl(info, exprs, expr, true)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CodeFreeOrigin {
    Ordinary,
    Shortcut,
    NegatedShortcut,
}

#[derive(Clone, Copy)]
struct CodeFreeCond {
    value: bool,
    origin: CodeFreeOrigin,
    diamond_required: bool,
}

/// Return the static verdict state when condition lowering emits no instructions.
/// Unlike `lowering_const`, a deciding logical left operand may hide an
/// unavailable right operand. Unlike `fold`, an enclosing value operation does
/// not disappear merely because one of its operands has a static verdict.
fn code_free_cond(info: &MethodInfo, exprs: &ExprArena, expr: ExprId) -> Option<CodeFreeCond> {
    if let Some(value) = lowering_const(info, exprs, expr) {
        return Some(CodeFreeCond {
            value: to_i32(value) != 0,
            origin: CodeFreeOrigin::Ordinary,
            diamond_required: false,
        });
    }
    match &exprs[expr] {
        ExprKind::Not(inner) => {
            let mut state = code_free_cond(info, exprs, *inner)?;
            state.value = !state.value;
            if state.origin != CodeFreeOrigin::Ordinary {
                state.origin = CodeFreeOrigin::NegatedShortcut;
            }
            Some(state)
        }
        ExprKind::Paren(inner) => {
            let mut state = code_free_cond(info, exprs, *inner)?;
            state.diamond_required |= state.origin == CodeFreeOrigin::NegatedShortcut;
            Some(state)
        }
        ExprKind::Logical { op, left, right } => {
            let mut left = code_free_cond(info, exprs, *left)?;
            match op {
                LogOp::And if !left.value => {
                    left.origin = CodeFreeOrigin::Shortcut;
                    Some(left)
                }
                LogOp::Or if left.value => {
                    left.origin = CodeFreeOrigin::Shortcut;
                    Some(left)
                }
                LogOp::And | LogOp::Or => {
                    let mut right = code_free_cond(info, exprs, *right)?;
                    right.diamond_required |= left.diamond_required;
                    Some(right)
                }
            }
        }
        _ => None,
    }
}

/// Whether boolean value lowering can run over a live base stack without
/// emitting a branch, target, or frame. This includes a code-free verdict and a
/// final reusable linear 0/1 value reached through code-free logical prefixes.
pub(super) fn branchless_bool_value(info: &MethodInfo, exprs: &ExprArena, expr: ExprId) -> bool {
    if code_free_cond(info, exprs, expr).is_some() {
        return true;
    }
    match &exprs[expr] {
        ExprKind::Paren(inner) => branchless_bool_value(info, exprs, *inner),
        ExprKind::Cast { ty, expr } if ty.is_boolean() => branchless_bool_value(info, exprs, *expr),
        ExprKind::Logical { op, left, right } => {
            let Some(left) = code_free_cond(info, exprs, *left) else {
                return false;
            };
            let left_decides = match op {
                LogOp::And => !left.value,
                LogOp::Or => left.value,
            };
            left_decides
                || code_free_cond(info, exprs, *right).is_some()
                || (!left.diamond_required && branchless_bool_value(info, exprs, *right))
        }
        ExprKind::Compare { .. } | ExprKind::Not(_) => false,
        _ => branchless_value(info, exprs, expr),
    }
}

fn branchless_value(info: &MethodInfo, exprs: &ExprArena, expr: ExprId) -> bool {
    if lowering_const(info, exprs, expr).is_some() {
        return true;
    }
    match &exprs[expr] {
        ExprKind::StringLit(_)
        | ExprKind::Name(_)
        | ExprKind::IntLit(_)
        | ExprKind::LongLit(_)
        | ExprKind::FloatLit(_)
        | ExprKind::DoubleLit(_)
        | ExprKind::BoolLit(_)
        | ExprKind::CharLit(_) => true,
        ExprKind::Neg(inner)
        | ExprKind::BitNot(inner)
        | ExprKind::Paren(inner)
        | ExprKind::Cast { expr: inner, .. } => branchless_value(info, exprs, *inner),
        ExprKind::Binary { left, right, .. } => {
            branchless_value(info, exprs, *left) && branchless_value(info, exprs, *right)
        }
        ExprKind::Compare { .. } | ExprKind::Not(_) | ExprKind::Logical { .. } => {
            branchless_bool_value(info, exprs, expr)
        }
        ExprKind::Select { .. } | ExprKind::Call { .. } => false,
    }
}

fn fold_impl(
    info: &MethodInfo,
    exprs: &ExprArena,
    expr: ExprId,
    strict_logical: bool,
) -> Option<Const> {
    Some(match &exprs[expr] {
        ExprKind::IntLit(v) => Const::Int(*v),
        ExprKind::LongLit(v) => Const::Long(*v),
        ExprKind::FloatLit(v) => Const::Float(*v),
        ExprKind::DoubleLit(v) => Const::Double(*v),
        ExprKind::BoolLit(b) => Const::Int(*b as i32),
        ExprKind::CharLit(v) => Const::Int(*v as i32),
        ExprKind::StringLit(_)
        | ExprKind::Name(_)
        | ExprKind::Select { .. }
        | ExprKind::Call { .. } => return None,
        ExprKind::Neg(e) => neg_const(fold_impl(info, exprs, *e, strict_logical)?),
        ExprKind::BitNot(e) => bitnot_const(fold_impl(info, exprs, *e, strict_logical)?),
        ExprKind::Not(e) => {
            Const::Int((to_i32(fold_impl(info, exprs, *e, strict_logical)?) == 0) as i32)
        }
        ExprKind::Paren(e) => fold_impl(info, exprs, *e, strict_logical)?,
        ExprKind::Cast { expr: inner, .. } => {
            let target = info.operand_conversion(expr).target();
            const_convert(fold_impl(info, exprs, *inner, strict_logical)?, target)
        }
        ExprKind::Binary { op, left, right } => {
            let (l, r) = (
                fold_impl(info, exprs, *left, strict_logical)?,
                fold_impl(info, exprs, *right, strict_logical)?,
            );
            let facts = info.binary(expr);
            // Pinned black-box output leaves constant `long >>> long` unfolded,
            // while the probed sibling shift forms fold. Returning None forces the
            // runtime `lushr`, with the distance narrowed by
            // `gen_shift_distance`, to match those observations.
            if *op == BinOp::UShr
                && facts.promoted_type() == PrimitiveType::Long
                && facts.right().target() == PrimitiveType::Long
            {
                return None;
            }
            eval_binary(*op, l, r, facts.promoted_type().stack())?
        }
        ExprKind::Compare { op, left, right } => {
            let promoted = info.binary(expr).promoted_type().stack();
            Const::Int(eval_compare(
                *op,
                fold_impl(info, exprs, *left, strict_logical)?,
                fold_impl(info, exprs, *right, strict_logical)?,
                promoted,
            ) as i32)
        }
        // `&&`/`||` are constant only via short-circuit from the LEFT. A non-constant
        // left means the whole is NOT a compile-time constant even when the tree is
        // statically decided (`q && false`) — the left must still be evaluated, so we
        // return `None` and let `gen_cond` emit it. When the left decides, return its
        // verdict WITHOUT folding the right; otherwise the tree reduces to the right.
        ExprKind::Logical { op, left, right } => {
            let lb = to_i32(fold_impl(info, exprs, *left, strict_logical)?) != 0;
            if strict_logical {
                let rb = to_i32(fold_impl(info, exprs, *right, true)?) != 0;
                return Some(Const::Int(match op {
                    LogOp::And => (lb && rb) as i32,
                    LogOp::Or => (lb || rb) as i32,
                }));
            }
            match op {
                LogOp::And if !lb => Const::Int(0), // false && _ -> false
                LogOp::Or if lb => Const::Int(1),   // true  || _ -> true
                _ => Const::Int((to_i32(fold_impl(info, exprs, *right, false)?) != 0) as i32),
            }
        }
    })
}

/// Evaluate a constant comparison, with binary numeric promotion. Float/double
/// use IEEE ordering (a `NaN` operand makes every ordering and `==` false),
/// matching the `fcmp`/`dcmp` a non-folded comparison would run.
fn eval_compare(op: CmpOp, l: Const, r: Const, promoted: StackTy) -> bool {
    match promoted {
        StackTy::Int => compare_vals(op, to_i32(l), to_i32(r)),
        StackTy::Long => compare_vals(op, to_i64(l), to_i64(r)),
        StackTy::Float => compare_vals(op, to_f32(l), to_f32(r)),
        StackTy::Double => compare_vals(op, to_f64(l), to_f64(r)),
    }
}

fn compare_vals<T: PartialOrd>(op: CmpOp, a: T, b: T) -> bool {
    match op {
        CmpOp::Lt => a < b,
        CmpOp::Le => a <= b,
        CmpOp::Gt => a > b,
        CmpOp::Ge => a >= b,
        CmpOp::Eq => a == b,
        CmpOp::Ne => a != b,
    }
}

fn neg_const(c: Const) -> Const {
    match c {
        Const::Int(v) => Const::Int(v.wrapping_neg()),
        Const::Long(v) => Const::Long(v.wrapping_neg()),
        Const::Float(v) => Const::Float(-v),
        Const::Double(v) => Const::Double(-v),
    }
}

fn bitnot_const(c: Const) -> Const {
    match c {
        Const::Int(v) => Const::Int(!v),
        Const::Long(v) => Const::Long(!v),
        _ => panic!("~ on a non-integral constant"),
    }
}

fn eval_binary(op: BinOp, l: Const, r: Const, promoted: StackTy) -> Option<Const> {
    if op.is_shift() {
        // Shift distance masked with the JLS width; left operand keeps its type.
        return Some(match promoted {
            StackTy::Long => {
                let v = to_i64(l);
                let s = (to_i32(r) & 63) as u32;
                Const::Long(match op {
                    BinOp::Shl => v.wrapping_shl(s),
                    BinOp::Shr => v.wrapping_shr(s),
                    BinOp::UShr => ((v as u64).wrapping_shr(s)) as i64,
                    _ => unreachable!(),
                })
            }
            StackTy::Int => {
                let v = to_i32(l);
                let s = (to_i32(r) & 31) as u32;
                Const::Int(match op {
                    BinOp::Shl => v.wrapping_shl(s),
                    BinOp::Shr => v.wrapping_shr(s),
                    BinOp::UShr => ((v as u32).wrapping_shr(s)) as i32,
                    _ => unreachable!(),
                })
            }
            StackTy::Float | StackTy::Double => panic!("shift promoted to floating point"),
        });
    }
    if matches!(op, BinOp::Div | BinOp::Rem)
        && match promoted {
            StackTy::Int => to_i32(r) == 0,
            StackTy::Long => to_i64(r) == 0,
            StackTy::Float | StackTy::Double => false,
        }
    {
        return None;
    }
    Some(match promoted {
        StackTy::Int => Const::Int(int_op(op, to_i32(l), to_i32(r))),
        StackTy::Long => Const::Long(long_op(op, to_i64(l), to_i64(r))),
        StackTy::Float => Const::Float(float_op(op, to_f32(l), to_f32(r))),
        StackTy::Double => Const::Double(double_op(op, to_f64(l), to_f64(r))),
    })
}

fn int_op(op: BinOp, a: i32, b: i32) -> i32 {
    match op {
        BinOp::Add => a.wrapping_add(b),
        BinOp::Sub => a.wrapping_sub(b),
        BinOp::Mul => a.wrapping_mul(b),
        BinOp::Div => a.wrapping_div(b),
        BinOp::Rem => a.wrapping_rem(b),
        BinOp::And => a & b,
        BinOp::Or => a | b,
        BinOp::Xor => a ^ b,
        _ => unreachable!("shift handled separately"),
    }
}

fn long_op(op: BinOp, a: i64, b: i64) -> i64 {
    match op {
        BinOp::Add => a.wrapping_add(b),
        BinOp::Sub => a.wrapping_sub(b),
        BinOp::Mul => a.wrapping_mul(b),
        BinOp::Div => a.wrapping_div(b),
        BinOp::Rem => a.wrapping_rem(b),
        BinOp::And => a & b,
        BinOp::Or => a | b,
        BinOp::Xor => a ^ b,
        _ => unreachable!("shift handled separately"),
    }
}

fn float_op(op: BinOp, a: f32, b: f32) -> f32 {
    match op {
        BinOp::Add => a + b,
        BinOp::Sub => a - b,
        BinOp::Mul => a * b,
        BinOp::Div => a / b,
        BinOp::Rem => a % b,
        _ => panic!("invalid float op {op:?}"),
    }
}

fn double_op(op: BinOp, a: f64, b: f64) -> f64 {
    match op {
        BinOp::Add => a + b,
        BinOp::Sub => a - b,
        BinOp::Mul => a * b,
        BinOp::Div => a / b,
        BinOp::Rem => a % b,
        _ => panic!("invalid double op {op:?}"),
    }
}

/// Convert a constant to the value it becomes when cast/assigned to `to`, using
/// Java's narrowing/widening semantics (Rust `as` matches JVM `d2i`/`l2i`/etc.).
pub(super) fn const_convert(c: Const, to: PrimitiveType) -> Const {
    match to {
        PrimitiveType::Int | PrimitiveType::Boolean => Const::Int(to_i32(c)),
        PrimitiveType::Long => Const::Long(to_i64(c)),
        PrimitiveType::Float => Const::Float(to_f32(c)),
        PrimitiveType::Double => Const::Double(to_f64(c)),
        PrimitiveType::Byte => Const::Int((to_i32(c) as i8) as i32),
        PrimitiveType::Short => Const::Int((to_i32(c) as i16) as i32),
        PrimitiveType::Char => Const::Int((to_i32(c) as u16) as i32),
    }
}

/// The signed increment of an int-family additive compound-assign with a *constant*
/// RHS (`+= k` → `k`, `-= k` → `-k`), or `None` when the observed magnitude normalization
/// does not apply: a non-int-family promoted type (`long`/`float`/`double` keep the
/// raw `lsub`/…), a non-additive op, or a non-constant RHS.
pub(super) fn int_additive_const_delta(
    info: &MethodInfo,
    exprs: &ExprArena,
    op: BinOp,
    p: PrimitiveType,
    value: ExprId,
) -> Option<i32> {
    if p.stack() != StackTy::Int || !matches!(op, BinOp::Add | BinOp::Sub) {
        return None;
    }
    let k = to_i32(fold(info, exprs, value)?);
    Some(if op == BinOp::Add {
        k
    } else {
        k.wrapping_neg()
    })
}

/// Pinned probes load an int increment as a non-negative magnitude and select the
/// operator by sign: `(|delta|, is_add)` uses `iadd` for `delta >= 0` and `isub`
/// for the probed negative cases, including `i32::MIN`. Its magnitude is
/// unrepresentable, so `wrapping_neg` returns `i32::MIN` itself, pushed as
/// `-2147483648` with `isub`; modulo arithmetic makes `x + MIN == x - MIN`.
pub(super) fn int_delta_magnitude(delta: i32) -> (i32, bool) {
    if delta >= 0 {
        (delta, true)
    } else {
        (delta.wrapping_neg(), false)
    }
}

pub(super) fn to_i32(c: Const) -> i32 {
    match c {
        Const::Int(v) => v,
        Const::Long(v) => v as i32,
        Const::Float(v) => v as i32,
        Const::Double(v) => v as i32,
    }
}
pub(super) fn to_i64(c: Const) -> i64 {
    match c {
        Const::Int(v) => v as i64,
        Const::Long(v) => v,
        Const::Float(v) => v as i64,
        Const::Double(v) => v as i64,
    }
}
pub(super) fn to_f32(c: Const) -> f32 {
    match c {
        Const::Int(v) => v as f32,
        Const::Long(v) => v as f32,
        Const::Float(v) => v,
        Const::Double(v) => v as f32,
    }
}
pub(super) fn to_f64(c: Const) -> f64 {
    match c {
        Const::Int(v) => v as f64,
        Const::Long(v) => v as f64,
        Const::Float(v) => v as f64,
        Const::Double(v) => v,
    }
}
