use crate::ast::{BinOp, CmpOp, ExprArena, ExprId, ExprKind, LogOp, PrimitiveType};

/// One primitive constant recognized during semantic analysis. Floating values
/// use bits so NaN and signed zero remain stable, comparable facts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PrimitiveConstant {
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

    pub(crate) fn to_i32(self) -> i32 {
        self.numeric().expect("expected numeric constant").to_i32()
    }

    pub(crate) fn convert(self, ty: PrimitiveType) -> Self {
        match (self, ty) {
            (Self::Boolean(value), PrimitiveType::Boolean) => Self::Boolean(value),
            (Self::Boolean(_), _) | (_, PrimitiveType::Boolean) => {
                panic!("invalid constant conversion between boolean and numeric types")
            }
            _ => Self::from_numeric(
                self.numeric()
                    .expect("numeric constant checked above")
                    .cast(ty)
                    .expect("numeric target checked above"),
            ),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ConstantFact {
    Missing,
    NonConstant,
    Value(PrimitiveConstant),
}

/// Static boolean outcome and code-free classification for one expression.
/// `CodeFree(v)` guarantees the expression yields `v` with zero runtime
/// instructions and zero exceptions; `Always(v)` guarantees outcome `v` after
/// evaluating runtime subexpressions; `Dynamic` can yield either outcome.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BooleanFlow {
    Dynamic,
    Always(bool),
    CodeFree(bool),
}

impl BooleanFlow {
    pub(crate) fn when_true(self) -> bool {
        !matches!(self, Self::Always(false) | Self::CodeFree(false))
    }

    pub(crate) fn when_false(self) -> bool {
        !matches!(self, Self::Always(true) | Self::CodeFree(true))
    }

    pub(crate) fn code_free(self) -> Option<bool> {
        match self {
            Self::CodeFree(value) => Some(value),
            Self::Dynamic | Self::Always(_) => None,
        }
    }

    fn negate(self) -> Self {
        match self {
            Self::Dynamic => Self::Dynamic,
            Self::Always(value) => Self::Always(!value),
            Self::CodeFree(value) => Self::CodeFree(!value),
        }
    }
}

/// Compute boolean outcome reachability and code-free status from the
/// expression's own constant fact and its immediate children's attributed flows.
/// `&&` and `||` propagate impossible outcomes structurally while keeping
/// runtime prefixes such as `(1 / 0 == 0) && false` non-code-free (`Always`).
pub(super) fn eval_boolean_flow(
    exprs: &ExprArena,
    expr: ExprId,
    constant: Option<PrimitiveConstant>,
    child_flow: &impl Fn(ExprId) -> BooleanFlow,
) -> BooleanFlow {
    if let Some(PrimitiveConstant::Boolean(value)) = constant {
        return BooleanFlow::CodeFree(value);
    }
    match &exprs[expr] {
        ExprKind::Not(inner) => child_flow(*inner).negate(),
        ExprKind::Paren(inner) => child_flow(*inner),
        ExprKind::Cast { ty, expr } if ty.is_boolean() => child_flow(*expr),
        ExprKind::Logical { op, left, right } => {
            let short = matches!(op, LogOp::Or);
            match (child_flow(*left), child_flow(*right)) {
                (BooleanFlow::CodeFree(v), _) if v == short => BooleanFlow::CodeFree(short),
                (BooleanFlow::CodeFree(_), right) => right,
                (BooleanFlow::Always(v), _) if v == short => BooleanFlow::Always(short),
                (BooleanFlow::Always(_), BooleanFlow::CodeFree(v) | BooleanFlow::Always(v)) => {
                    BooleanFlow::Always(v)
                }
                (BooleanFlow::Dynamic, BooleanFlow::CodeFree(v) | BooleanFlow::Always(v))
                    if v == short =>
                {
                    BooleanFlow::Always(short)
                }
                (BooleanFlow::Always(_) | BooleanFlow::Dynamic, _) => BooleanFlow::Dynamic,
            }
        }
        _ => BooleanFlow::Dynamic,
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

/// Numeric constant evaluation shared by semantic attribution and codegen
/// constant folding. Integral division or remainder by zero is unavailable
/// rather than evaluated because it completes abruptly at runtime.
#[derive(Clone, Copy)]
enum NumericConst {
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
        // Unsigned right shift of a `long` by a `long` distance stays non-constant.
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

    #[test]
    fn boolean_flow_composes_code_free_always_and_dynamic_children() {
        use crate::ast::Type;

        let mut exprs = ExprArena::default();
        let left = exprs.alloc(ExprKind::BoolLit(false));
        let right = exprs.alloc(ExprKind::BoolLit(true));
        let and_expr = exprs.alloc(ExprKind::Logical {
            op: LogOp::And,
            left,
            right,
        });
        let or_expr = exprs.alloc(ExprKind::Logical {
            op: LogOp::Or,
            left,
            right,
        });
        let not_expr = exprs.alloc(ExprKind::Not(left));
        let paren_expr = exprs.alloc(ExprKind::Paren(left));
        let bool_cast = exprs.alloc(ExprKind::Cast {
            ty: Type::Primitive(PrimitiveType::Boolean),
            expr: left,
        });
        let int_cast = exprs.alloc(ExprKind::Cast {
            ty: Type::Primitive(PrimitiveType::Int),
            expr: left,
        });

        let eval = |expr, l, r| {
            eval_boolean_flow(&exprs, expr, None, &|child| {
                if child == left {
                    l
                } else if child == right {
                    r
                } else {
                    panic!("unexpected child query")
                }
            })
        };

        for constant in [false, true] {
            assert_eq!(
                eval_boolean_flow(
                    &exprs,
                    and_expr,
                    Some(PrimitiveConstant::Boolean(constant)),
                    &|_| panic!("constant should not query children")
                ),
                BooleanFlow::CodeFree(constant),
            );
        }
        assert_eq!(
            eval(int_cast, BooleanFlow::CodeFree(true), BooleanFlow::Dynamic),
            BooleanFlow::Dynamic,
        );

        let all = [
            BooleanFlow::CodeFree(false),
            BooleanFlow::CodeFree(true),
            BooleanFlow::Always(false),
            BooleanFlow::Always(true),
            BooleanFlow::Dynamic,
        ];
        let semantics = |flow: BooleanFlow| -> (bool, bool, bool) {
            match flow {
                BooleanFlow::CodeFree(false) => (true, false, true),
                BooleanFlow::CodeFree(true) => (true, true, false),
                BooleanFlow::Always(false) => (false, false, true),
                BooleanFlow::Always(true) => (false, true, false),
                BooleanFlow::Dynamic => (false, true, true),
            }
        };
        let from_semantics =
            |(code_free, can_true, can_false): (bool, bool, bool)| match (can_true, can_false) {
                (true, true) => {
                    assert!(!code_free);
                    BooleanFlow::Dynamic
                }
                (true, false) if code_free => BooleanFlow::CodeFree(true),
                (false, true) if code_free => BooleanFlow::CodeFree(false),
                (true, false) => BooleanFlow::Always(true),
                (false, true) => BooleanFlow::Always(false),
                (false, false) => unreachable!("impossible boolean flow"),
            };

        for flow in all {
            let (cf, ct, cfal) = semantics(flow);
            let expected_code_free = cf.then_some(ct);
            assert_eq!(flow.code_free(), expected_code_free);
            assert_eq!(flow.when_true(), ct);
            assert_eq!(flow.when_false(), cfal);
            assert_eq!(
                eval(not_expr, flow, BooleanFlow::Dynamic),
                from_semantics((cf, cfal, ct))
            );
            assert_eq!(eval(paren_expr, flow, BooleanFlow::Dynamic), flow);
            assert_eq!(eval(bool_cast, flow, BooleanFlow::Dynamic), flow);
        }

        for l in all {
            let (l_cf, l_t, l_f) = semantics(l);
            for r in all {
                let (r_cf, r_t, r_f) = semantics(r);
                let expected_and =
                    from_semantics((l_cf && (!l_t || r_cf), l_t && r_t, l_f || (l_t && r_f)));
                assert_eq!(eval(and_expr, l, r), expected_and, "And({l:?}, {r:?})");

                let expected_or =
                    from_semantics((l_cf && (!l_f || r_cf), l_t || (l_f && r_t), l_f && r_f));
                assert_eq!(eval(or_expr, l, r), expected_or, "Or({l:?}, {r:?})");
            }
        }
    }
}
