use crate::ast::{BinOp, CmpOp, ExprArena, ExprId, ExprKind, LogOp, PrimitiveType};

/// One primitive constant recognized by the pinned compiler's semantic behavior.
/// Floating values use bits so NaN and signed zero remain stable, comparable facts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum PrimitiveConstant {
    Int(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    Boolean(bool),
}

impl PrimitiveConstant {
    fn numeric(self) -> Option<NumericConst> {
        Some(match self {
            Self::Int(value) => NumericConst::Int(value),
            Self::Long(value) => NumericConst::Long(value),
            Self::Float(bits) => NumericConst::Float(f32::from_bits(bits)),
            Self::Double(bits) => NumericConst::Double(f64::from_bits(bits)),
            Self::Boolean(_) => return None,
        })
    }

    fn from_numeric(value: NumericConst) -> Self {
        match value {
            NumericConst::Int(value) => Self::Int(value),
            NumericConst::Long(value) => Self::Long(value),
            NumericConst::Float(value) => Self::Float(value.to_bits()),
            NumericConst::Double(value) => Self::Double(value.to_bits()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ConstantFact {
    Missing,
    NonConstant,
    Value(PrimitiveConstant),
}

#[derive(Clone, Copy)]
pub(super) struct BooleanFlow {
    pub when_true: bool,
    pub when_false: bool,
}

impl BooleanFlow {
    const BOTH: Self = Self {
        when_true: true,
        when_false: true,
    };

    fn exact(value: bool) -> Self {
        Self {
            when_true: value,
            when_false: !value,
        }
    }

    fn negate(self) -> Self {
        Self {
            when_true: self.when_false,
            when_false: self.when_true,
        }
    }
}

/// Compute the outcomes that semantic definite-assignment flow must consider.
/// `&&` and `||` propagate impossible outcomes structurally, while ordinary
/// boolean `&`/`|`/`^` affect flow only when the complete expression is constant.
/// `DefiniteShortCircuitPaths.java` pins the short-circuit cells; the negative
/// semantic controls pin that javac does not infer an impossible outcome from
/// `false & runtime` or `true | runtime`.
pub(super) fn boolean_flow(
    exprs: &ExprArena,
    expr: ExprId,
    constant: &impl Fn(ExprId) -> Option<PrimitiveConstant>,
) -> BooleanFlow {
    if let Some(PrimitiveConstant::Boolean(value)) = constant(expr) {
        return BooleanFlow::exact(value);
    }
    match &exprs[expr] {
        ExprKind::Not(inner) => boolean_flow(exprs, *inner, constant).negate(),
        ExprKind::Paren(inner) => boolean_flow(exprs, *inner, constant),
        ExprKind::Cast { ty, expr } if ty.is_boolean() => boolean_flow(exprs, *expr, constant),
        ExprKind::Logical { op, left, right } => {
            let left = boolean_flow(exprs, *left, constant);
            let right = boolean_flow(exprs, *right, constant);
            match op {
                LogOp::And => BooleanFlow {
                    when_true: left.when_true && right.when_true,
                    when_false: left.when_false || (left.when_true && right.when_false),
                },
                LogOp::Or => BooleanFlow {
                    when_true: left.when_true || (left.when_false && right.when_true),
                    when_false: left.when_false && right.when_false,
                },
            }
        }
        _ => BooleanFlow::BOTH,
    }
}

/// Evaluate one expression from constants already attributed for its children.
/// `validate_expr` records children before parents, so the full method remains a
/// single linear pass rather than reevaluating each nested subtree.
pub(super) fn eval_constant(
    exprs: &ExprArena,
    expr: ExprId,
    constant: &impl Fn(ExprId) -> Option<PrimitiveConstant>,
) -> Option<PrimitiveConstant> {
    Some(match &exprs[expr] {
        ExprKind::IntLit(value) => PrimitiveConstant::Int(*value),
        ExprKind::LongLit(value) => PrimitiveConstant::Long(*value),
        ExprKind::FloatLit(value) => PrimitiveConstant::Float(value.to_bits()),
        ExprKind::DoubleLit(value) => PrimitiveConstant::Double(value.to_bits()),
        ExprKind::BoolLit(value) => PrimitiveConstant::Boolean(*value),
        ExprKind::CharLit(value) => PrimitiveConstant::Int(*value as i32),
        ExprKind::Neg(inner) => {
            PrimitiveConstant::from_numeric(match constant(*inner)?.numeric()? {
                NumericConst::Int(value) => NumericConst::Int(value.wrapping_neg()),
                NumericConst::Long(value) => NumericConst::Long(value.wrapping_neg()),
                NumericConst::Float(value) => NumericConst::Float(-value),
                NumericConst::Double(value) => NumericConst::Double(-value),
            })
        }
        ExprKind::BitNot(inner) => {
            PrimitiveConstant::from_numeric(match constant(*inner)?.numeric()? {
                NumericConst::Int(value) => NumericConst::Int(!value),
                NumericConst::Long(value) => NumericConst::Long(!value),
                NumericConst::Float(_) | NumericConst::Double(_) => return None,
            })
        }
        ExprKind::Not(inner) => match constant(*inner)? {
            PrimitiveConstant::Boolean(value) => PrimitiveConstant::Boolean(!value),
            _ => return None,
        },
        ExprKind::Paren(inner) => constant(*inner)?,
        ExprKind::Cast { ty, expr } if ty.is_boolean() => match constant(*expr)? {
            PrimitiveConstant::Boolean(value) => PrimitiveConstant::Boolean(value),
            _ => return None,
        },
        ExprKind::Cast { ty, expr } => {
            PrimitiveConstant::from_numeric(constant(*expr)?.numeric()?.cast(ty.primitive())?)
        }
        ExprKind::Binary { op, left, right } => {
            let left = constant(*left)?;
            let right = constant(*right)?;
            if let (PrimitiveConstant::Boolean(left), PrimitiveConstant::Boolean(right)) =
                (left, right)
            {
                PrimitiveConstant::Boolean(match op {
                    BinOp::And => left & right,
                    BinOp::Or => left | right,
                    BinOp::Xor => left ^ right,
                    _ => return None,
                })
            } else {
                PrimitiveConstant::from_numeric(eval_numeric_binary(
                    *op,
                    left.numeric()?,
                    right.numeric()?,
                )?)
            }
        }
        ExprKind::Compare { op, left, right } => {
            let left = constant(*left)?;
            let right = constant(*right)?;
            let value = if let (Some(left), Some(right)) = (left.numeric(), right.numeric()) {
                compare_numeric(*op, left, right)
            } else {
                match (left, right, op) {
                    (PrimitiveConstant::Boolean(left), PrimitiveConstant::Boolean(right), op) => {
                        match op {
                            CmpOp::Eq => left == right,
                            CmpOp::Ne => left != right,
                            _ => return None,
                        }
                    }
                    _ => return None,
                }
            };
            PrimitiveConstant::Boolean(value)
        }
        ExprKind::Logical { op, left, right } => {
            let PrimitiveConstant::Boolean(left) = constant(*left)? else {
                return None;
            };
            let PrimitiveConstant::Boolean(right) = constant(*right)? else {
                return None;
            };
            PrimitiveConstant::Boolean(match op {
                LogOp::And => left && right,
                LogOp::Or => left || right,
            })
        }
        ExprKind::StringLit(_)
        | ExprKind::Name(_)
        | ExprKind::Select { .. }
        | ExprKind::Call { .. } => return None,
    })
}

/// Numeric constant evaluation used by attribution-time constant comparisons and
/// boolean outcome flow. Integral division or remainder by zero is unavailable
/// rather than evaluated because it completes abruptly at runtime.
#[derive(Clone, Copy)]
pub(super) enum NumericConst {
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
}

impl NumericConst {
    fn rank(self) -> u8 {
        match self {
            Self::Int(_) => 0,
            Self::Long(_) => 1,
            Self::Float(_) => 2,
            Self::Double(_) => 3,
        }
    }

    fn to_i32(self) -> i32 {
        match self {
            Self::Int(value) => value,
            Self::Long(value) => value as i32,
            Self::Float(value) => value as i32,
            Self::Double(value) => value as i32,
        }
    }

    fn to_i64(self) -> i64 {
        match self {
            Self::Int(value) => value as i64,
            Self::Long(value) => value,
            Self::Float(value) => value as i64,
            Self::Double(value) => value as i64,
        }
    }

    fn to_f32(self) -> f32 {
        match self {
            Self::Int(value) => value as f32,
            Self::Long(value) => value as f32,
            Self::Float(value) => value,
            Self::Double(value) => value as f32,
        }
    }

    fn to_f64(self) -> f64 {
        match self {
            Self::Int(value) => value as f64,
            Self::Long(value) => value as f64,
            Self::Float(value) => value as f64,
            Self::Double(value) => value,
        }
    }

    fn cast(self, ty: PrimitiveType) -> Option<Self> {
        Some(match ty {
            PrimitiveType::Int => Self::Int(self.to_i32()),
            PrimitiveType::Long => Self::Long(self.to_i64()),
            PrimitiveType::Float => Self::Float(self.to_f32()),
            PrimitiveType::Double => Self::Double(self.to_f64()),
            PrimitiveType::Byte => Self::Int((self.to_i32() as i8) as i32),
            PrimitiveType::Short => Self::Int((self.to_i32() as i16) as i32),
            PrimitiveType::Char => Self::Int((self.to_i32() as u16) as i32),
            PrimitiveType::Boolean => return None,
        })
    }
}

fn compare_numeric(op: CmpOp, left: NumericConst, right: NumericConst) -> bool {
    match left.rank().max(right.rank()) {
        0 => compare_values(op, left.to_i32(), right.to_i32()),
        1 => compare_values(op, left.to_i64(), right.to_i64()),
        2 => compare_values(op, left.to_f32(), right.to_f32()),
        _ => compare_values(op, left.to_f64(), right.to_f64()),
    }
}

fn compare_values<T: PartialOrd>(op: CmpOp, left: T, right: T) -> bool {
    match op {
        CmpOp::Lt => left < right,
        CmpOp::Le => left <= right,
        CmpOp::Gt => left > right,
        CmpOp::Ge => left >= right,
        CmpOp::Eq => left == right,
        CmpOp::Ne => left != right,
    }
}

fn eval_numeric_binary(op: BinOp, left: NumericConst, right: NumericConst) -> Option<NumericConst> {
    if op.is_shift() {
        // Pinned javac neither folds this form nor treats it as constant for
        // assignment narrowing or definite-assignment flow. The int-distance
        // control remains constant. Compiler semantic regressions pin both.
        if op == BinOp::UShr
            && matches!(left, NumericConst::Long(_))
            && matches!(right, NumericConst::Long(_))
        {
            return None;
        }
        return Some(match left {
            NumericConst::Long(value) => {
                let distance = (right.to_i32() & 63) as u32;
                NumericConst::Long(match op {
                    BinOp::Shl => value.wrapping_shl(distance),
                    BinOp::Shr => value.wrapping_shr(distance),
                    BinOp::UShr => ((value as u64).wrapping_shr(distance)) as i64,
                    _ => unreachable!(),
                })
            }
            NumericConst::Int(value) => {
                let distance = (right.to_i32() & 31) as u32;
                NumericConst::Int(match op {
                    BinOp::Shl => value.wrapping_shl(distance),
                    BinOp::Shr => value.wrapping_shr(distance),
                    BinOp::UShr => ((value as u32).wrapping_shr(distance)) as i32,
                    _ => unreachable!(),
                })
            }
            NumericConst::Float(_) | NumericConst::Double(_) => return None,
        });
    }

    Some(match left.rank().max(right.rank()) {
        0 => {
            let (left, right) = (left.to_i32(), right.to_i32());
            NumericConst::Int(match op {
                BinOp::Add => left.wrapping_add(right),
                BinOp::Sub => left.wrapping_sub(right),
                BinOp::Mul => left.wrapping_mul(right),
                BinOp::Div if right != 0 => left.wrapping_div(right),
                BinOp::Rem if right != 0 => left.wrapping_rem(right),
                BinOp::And => left & right,
                BinOp::Or => left | right,
                BinOp::Xor => left ^ right,
                _ => return None,
            })
        }
        1 => {
            let (left, right) = (left.to_i64(), right.to_i64());
            NumericConst::Long(match op {
                BinOp::Add => left.wrapping_add(right),
                BinOp::Sub => left.wrapping_sub(right),
                BinOp::Mul => left.wrapping_mul(right),
                BinOp::Div if right != 0 => left.wrapping_div(right),
                BinOp::Rem if right != 0 => left.wrapping_rem(right),
                BinOp::And => left & right,
                BinOp::Or => left | right,
                BinOp::Xor => left ^ right,
                _ => return None,
            })
        }
        2 => {
            let (left, right) = (left.to_f32(), right.to_f32());
            NumericConst::Float(match op {
                BinOp::Add => left + right,
                BinOp::Sub => left - right,
                BinOp::Mul => left * right,
                BinOp::Div => left / right,
                BinOp::Rem => left % right,
                _ => return None,
            })
        }
        _ => {
            let (left, right) = (left.to_f64(), right.to_f64());
            NumericConst::Double(match op {
                BinOp::Add => left + right,
                BinOp::Sub => left - right,
                BinOp::Mul => left * right,
                BinOp::Div => left / right,
                BinOp::Rem => left % right,
                _ => return None,
            })
        }
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn constant_evaluation_composes_immediate_child_facts() {
        let mut exprs = ExprArena::default();
        let one = exprs.alloc(ExprKind::IntLit(1));
        let two = exprs.alloc(ExprKind::IntLit(2));
        let sum = exprs.alloc(ExprKind::Binary {
            op: BinOp::Add,
            left: one,
            right: two,
        });
        let three = exprs.alloc(ExprKind::IntLit(3));
        let product = exprs.alloc(ExprKind::Binary {
            op: BinOp::Mul,
            left: sum,
            right: three,
        });
        let queries = Cell::new(0);

        let value = eval_constant(&exprs, product, &|expr| {
            queries.set(queries.get() + 1);
            match expr {
                id if id == sum => Some(PrimitiveConstant::Int(3)),
                id if id == three => Some(PrimitiveConstant::Int(3)),
                _ => panic!("constant evaluation queried a non-child expression"),
            }
        });

        assert_eq!(value, Some(PrimitiveConstant::Int(9)));
        assert_eq!(queries.get(), 2);
    }
}
