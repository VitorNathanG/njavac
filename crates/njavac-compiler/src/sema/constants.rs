use crate::ast::{BinOp, CmpOp, ExprArena, ExprId, ExprKind, LogOp, PrimitiveType, Type, UnaryOp};
use crate::java_string::JavaString;
use crate::span::Span;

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

/// One compile-time constant value (primitive or `String`, JLS 25 §15.29).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum CompileConstant {
    Primitive(PrimitiveConstant),
    String(JavaString),
}

impl CompileConstant {
    pub(crate) fn as_primitive(&self) -> Option<PrimitiveConstant> {
        match self {
            Self::Primitive(value) => Some(*value),
            Self::String(_) => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum ConstantFact {
    NonConstant,
    AbruptConstant,
    Value(CompileConstant),
}

impl ConstantFact {
    pub(super) fn value(&self) -> Option<&CompileConstant> {
        match self {
            Self::Value(value) => Some(value),
            Self::NonConstant | Self::AbruptConstant => None,
        }
    }

    pub(super) fn primitive(&self) -> Option<PrimitiveConstant> {
        self.value().and_then(CompileConstant::as_primitive)
    }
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

    fn with_side_effects(self) -> Self {
        match self {
            Self::CodeFree(value) | Self::Always(value) => Self::Always(value),
            Self::Dynamic => Self::Dynamic,
        }
    }
}

/// Compute boolean outcome reachability and code-free status from the
/// expression's own constant fact and its immediate children's attributed flows.
/// `&&`, `||`, and boolean `?:` propagate impossible outcomes structurally while
/// keeping runtime prefixes such as `(1 / 0 == 0) && false` non-code-free (`Always`).
pub(super) fn eval_boolean_flow(
    exprs: &ExprArena,
    expr: ExprId,
    ty: &Type,
    constant: Option<PrimitiveConstant>,
    child_flow: &impl Fn(ExprId) -> BooleanFlow,
) -> BooleanFlow {
    if let Some(PrimitiveConstant::Boolean(value)) = constant {
        return BooleanFlow::CodeFree(value);
    }
    match &exprs[expr] {
        ExprKind::Unary {
            op: UnaryOp::Not,
            expr: inner,
        } => child_flow(*inner).negate(),
        ExprKind::Paren(inner) => child_flow(*inner),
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
        ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } if ty.is_boolean() => match child_flow(*cond) {
            BooleanFlow::CodeFree(true) => child_flow(*then_expr),
            BooleanFlow::CodeFree(false) => child_flow(*else_expr),
            BooleanFlow::Always(true) => child_flow(*then_expr).with_side_effects(),
            BooleanFlow::Always(false) => child_flow(*else_expr).with_side_effects(),
            BooleanFlow::Dynamic => match (child_flow(*then_expr), child_flow(*else_expr)) {
                (
                    BooleanFlow::CodeFree(t) | BooleanFlow::Always(t),
                    BooleanFlow::CodeFree(e) | BooleanFlow::Always(e),
                ) if t == e => BooleanFlow::Always(t),
                _ => BooleanFlow::Dynamic,
            },
        },
        _ => BooleanFlow::Dynamic,
    }
}

/// Evaluate one expression from constant facts already attributed for its
/// immediate children. `validate_expr` records children before parents, so the
/// full method remains a single linear pass rather than reevaluating subtrees.
pub(super) fn eval_constant<'a>(
    exprs: &ExprArena,
    expr: ExprId,
    result_ty: &Type,
    child_constant: &impl Fn(ExprId) -> &'a ConstantFact,
    var_constant: &impl Fn(Span) -> Option<CompileConstant>,
) -> ConstantFact {
    use ConstantFact::{NonConstant, Value};

    match &exprs[expr] {
        ExprKind::IntLit(value) => {
            Value(CompileConstant::Primitive(PrimitiveConstant::Int(*value)))
        }
        ExprKind::LongLit(value) => {
            Value(CompileConstant::Primitive(PrimitiveConstant::Long(*value)))
        }
        ExprKind::FloatLit(value) => Value(CompileConstant::Primitive(PrimitiveConstant::Float(
            value.to_bits(),
        ))),
        ExprKind::DoubleLit(value) => Value(CompileConstant::Primitive(PrimitiveConstant::Double(
            value.to_bits(),
        ))),
        ExprKind::BoolLit(value) => Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(
            *value,
        ))),
        ExprKind::NullLit => NonConstant,
        ExprKind::CharLit(value) => Value(CompileConstant::Primitive(PrimitiveConstant::Int(
            *value as i32,
        ))),
        ExprKind::StringLit(value) => Value(CompileConstant::String(value.clone())),
        ExprKind::Name(name) | ExprKind::Select { name, .. } => {
            var_constant(name.span).map_or(NonConstant, Value)
        }
        ExprKind::Unary { op, expr: inner } => fold_unary(*op, child_constant(*inner)),
        ExprKind::Paren(inner) => fold_paren(child_constant(*inner)),
        ExprKind::Cast { ty, expr } => fold_cast(ty.as_primitive(), child_constant(*expr)),
        ExprKind::Binary { op, left, right } => {
            fold_binary(*op, child_constant(*left), child_constant(*right))
        }
        ExprKind::Compare { op, left, right } => {
            fold_compare(*op, child_constant(*left), child_constant(*right))
        }
        ExprKind::Logical { op, left, right } => {
            fold_logical(*op, child_constant(*left), child_constant(*right))
        }
        ExprKind::Conditional {
            cond,
            then_expr,
            else_expr,
        } => fold_conditional(
            result_ty,
            child_constant(*cond),
            child_constant(*then_expr),
            child_constant(*else_expr),
        ),
        ExprKind::Assign { .. }
        | ExprKind::CompoundAssign { .. }
        | ExprKind::Update { .. }
        | ExprKind::Call { .. } => NonConstant,
    }
}

pub(super) fn fold_paren(inner: &ConstantFact) -> ConstantFact {
    match inner {
        ConstantFact::Value(value) => ConstantFact::Value(value.clone()),
        ConstantFact::NonConstant | ConstantFact::AbruptConstant => ConstantFact::NonConstant,
    }
}

pub(super) fn fold_unary(op: UnaryOp, inner: &ConstantFact) -> ConstantFact {
    use ConstantFact::{AbruptConstant, NonConstant, Value};
    match inner {
        NonConstant => NonConstant,
        AbruptConstant => AbruptConstant,
        Value(CompileConstant::String(_)) => NonConstant,
        Value(CompileConstant::Primitive(v)) => match op {
            UnaryOp::Plus => {
                if v.numeric().is_some() {
                    Value(CompileConstant::Primitive(*v))
                } else {
                    NonConstant
                }
            }
            UnaryOp::Neg => match v.numeric() {
                Some(NumericConst::Int(n)) => Value(CompileConstant::Primitive(
                    PrimitiveConstant::Int(n.wrapping_neg()),
                )),
                Some(NumericConst::Long(n)) => Value(CompileConstant::Primitive(
                    PrimitiveConstant::Long(n.wrapping_neg()),
                )),
                Some(NumericConst::Float(n)) => Value(CompileConstant::Primitive(
                    PrimitiveConstant::Float((-n).to_bits()),
                )),
                Some(NumericConst::Double(n)) => Value(CompileConstant::Primitive(
                    PrimitiveConstant::Double((-n).to_bits()),
                )),
                None => NonConstant,
            },
            UnaryOp::BitNot => match v.numeric() {
                Some(NumericConst::Int(n)) => {
                    Value(CompileConstant::Primitive(PrimitiveConstant::Int(!n)))
                }
                Some(NumericConst::Long(n)) => {
                    Value(CompileConstant::Primitive(PrimitiveConstant::Long(!n)))
                }
                Some(NumericConst::Float(_) | NumericConst::Double(_)) | None => NonConstant,
            },
            UnaryOp::Not => match *v {
                PrimitiveConstant::Boolean(value) => Value(CompileConstant::Primitive(
                    PrimitiveConstant::Boolean(!value),
                )),
                _ => NonConstant,
            },
        },
    }
}

pub(super) fn fold_cast(target: Option<PrimitiveType>, inner: &ConstantFact) -> ConstantFact {
    use ConstantFact::{AbruptConstant, NonConstant, Value};
    let Some(target) = target else {
        return NonConstant;
    };
    match inner {
        NonConstant => NonConstant,
        AbruptConstant => AbruptConstant,
        Value(CompileConstant::String(_)) => NonConstant,
        Value(CompileConstant::Primitive(value)) if target == PrimitiveType::Boolean => {
            match *value {
                PrimitiveConstant::Boolean(b) => {
                    Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(b)))
                }
                _ => NonConstant,
            }
        }
        Value(CompileConstant::Primitive(value)) => value
            .numeric()
            .and_then(|n| n.cast(target))
            .map_or(NonConstant, |n| {
                Value(CompileConstant::Primitive(PrimitiveConstant::from_numeric(
                    n,
                )))
            }),
    }
}

pub(super) fn fold_binary(op: BinOp, left: &ConstantFact, right: &ConstantFact) -> ConstantFact {
    use ConstantFact::{AbruptConstant, NonConstant, Value};
    match (left, right) {
        (NonConstant, _) | (_, NonConstant) => NonConstant,
        (AbruptConstant, _) | (_, AbruptConstant) => AbruptConstant,
        (
            Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(left))),
            Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(right))),
        ) => match op {
            BinOp::And => Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(
                left & right,
            ))),
            BinOp::Or => Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(
                left | right,
            ))),
            BinOp::Xor => Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(
                left ^ right,
            ))),
            _ => NonConstant,
        },
        (Value(CompileConstant::Primitive(left)), Value(CompileConstant::Primitive(right))) => {
            let (Some(left), Some(right)) = (left.numeric(), right.numeric()) else {
                return NonConstant;
            };
            eval_numeric_binary(op, left, right)
        }
        _ => NonConstant,
    }
}

pub(super) fn fold_compare(op: CmpOp, left: &ConstantFact, right: &ConstantFact) -> ConstantFact {
    use ConstantFact::{AbruptConstant, NonConstant, Value};
    match (left, right) {
        (NonConstant, _) | (_, NonConstant) => NonConstant,
        (AbruptConstant, _) | (_, AbruptConstant) => AbruptConstant,
        (Value(CompileConstant::String(left)), Value(CompileConstant::String(right))) => match op {
            CmpOp::Eq => Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(
                left == right,
            ))),
            CmpOp::Ne => Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(
                left != right,
            ))),
            _ => NonConstant,
        },
        (Value(CompileConstant::Primitive(left)), Value(CompileConstant::Primitive(right))) => {
            if let (Some(left), Some(right)) = (left.numeric(), right.numeric()) {
                Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(
                    compare_numeric(op, left, right),
                )))
            } else {
                match (*left, *right, op) {
                    (
                        PrimitiveConstant::Boolean(left),
                        PrimitiveConstant::Boolean(right),
                        CmpOp::Eq,
                    ) => Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(
                        left == right,
                    ))),
                    (
                        PrimitiveConstant::Boolean(left),
                        PrimitiveConstant::Boolean(right),
                        CmpOp::Ne,
                    ) => Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(
                        left != right,
                    ))),
                    _ => NonConstant,
                }
            }
        }
        _ => NonConstant,
    }
}

pub(super) fn fold_logical(op: LogOp, left: &ConstantFact, right: &ConstantFact) -> ConstantFact {
    use ConstantFact::{AbruptConstant, NonConstant, Value};
    let short = matches!(op, LogOp::Or);
    match (left, right) {
        (NonConstant, _) | (_, NonConstant) => NonConstant,
        (
            AbruptConstant,
            Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(_))) | AbruptConstant,
        ) => AbruptConstant,
        (Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(l))), AbruptConstant) => {
            if *l == short {
                Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(
                    short,
                )))
            } else {
                AbruptConstant
            }
        }
        (
            Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(left))),
            Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(right))),
        ) => Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(
            match op {
                LogOp::And => *left && *right,
                LogOp::Or => *left || *right,
            },
        ))),
        _ => NonConstant,
    }
}

pub(super) fn fold_conditional(
    result_ty: &Type,
    cond_fact: &ConstantFact,
    then_fact: &ConstantFact,
    else_fact: &ConstantFact,
) -> ConstantFact {
    use ConstantFact::{AbruptConstant, NonConstant, Value};
    if !result_ty.is_primitive_or_string()
        || matches!(cond_fact, NonConstant)
        || matches!(then_fact, NonConstant)
        || matches!(else_fact, NonConstant)
    {
        return NonConstant;
    }
    match cond_fact {
        AbruptConstant => AbruptConstant,
        Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(b))) => {
            let selected = if *b { then_fact } else { else_fact };
            match (selected, result_ty) {
                (AbruptConstant, _) => AbruptConstant,
                (NonConstant, _) => unreachable!("filtered above"),
                (Value(CompileConstant::Primitive(value)), Type::Primitive(target))
                    if matches!(value, PrimitiveConstant::Boolean(_))
                        == (*target == PrimitiveType::Boolean) =>
                {
                    Value(CompileConstant::Primitive(value.convert(*target)))
                }
                (Value(CompileConstant::String(value)), ty) if ty.is_string() => {
                    Value(CompileConstant::String(value.clone()))
                }
                _ => NonConstant,
            }
        }
        _ => NonConstant,
    }
}

/// Numeric constant evaluation for semantic constant folding. Integral division
/// or remainder by zero produces `ConstantFact::AbruptConstant` rather than a
/// folded value because it completes abruptly when evaluated.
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

fn eval_numeric_binary(op: BinOp, left: NumericConst, right: NumericConst) -> ConstantFact {
    use ConstantFact::{AbruptConstant, NonConstant, Value};

    if op.is_shift() {
        if !matches!(right, NumericConst::Int(_) | NumericConst::Long(_)) {
            return NonConstant;
        }
        return match left {
            NumericConst::Long(value) => {
                let distance = (right.to_i32() & 63) as u32;
                let res = match op {
                    BinOp::Shl => value.wrapping_shl(distance),
                    BinOp::Shr => value.wrapping_shr(distance),
                    BinOp::UShr => ((value as u64).wrapping_shr(distance)) as i64,
                    _ => unreachable!(),
                };
                Value(CompileConstant::Primitive(PrimitiveConstant::Long(res)))
            }
            NumericConst::Int(value) => {
                let distance = (right.to_i32() & 31) as u32;
                let res = match op {
                    BinOp::Shl => value.wrapping_shl(distance),
                    BinOp::Shr => value.wrapping_shr(distance),
                    BinOp::UShr => ((value as u32).wrapping_shr(distance)) as i32,
                    _ => unreachable!(),
                };
                Value(CompileConstant::Primitive(PrimitiveConstant::Int(res)))
            }
            NumericConst::Float(_) | NumericConst::Double(_) => NonConstant,
        };
    }

    match left.rank().max(right.rank()) {
        0 => {
            let (left, right) = (left.to_i32(), right.to_i32());
            match op {
                BinOp::Add => Value(CompileConstant::Primitive(PrimitiveConstant::Int(
                    left.wrapping_add(right),
                ))),
                BinOp::Sub => Value(CompileConstant::Primitive(PrimitiveConstant::Int(
                    left.wrapping_sub(right),
                ))),
                BinOp::Mul => Value(CompileConstant::Primitive(PrimitiveConstant::Int(
                    left.wrapping_mul(right),
                ))),
                BinOp::Div if right == 0 => AbruptConstant,
                BinOp::Div => Value(CompileConstant::Primitive(PrimitiveConstant::Int(
                    left.wrapping_div(right),
                ))),
                BinOp::Rem if right == 0 => AbruptConstant,
                BinOp::Rem => Value(CompileConstant::Primitive(PrimitiveConstant::Int(
                    left.wrapping_rem(right),
                ))),
                BinOp::And => Value(CompileConstant::Primitive(PrimitiveConstant::Int(
                    left & right,
                ))),
                BinOp::Or => Value(CompileConstant::Primitive(PrimitiveConstant::Int(
                    left | right,
                ))),
                BinOp::Xor => Value(CompileConstant::Primitive(PrimitiveConstant::Int(
                    left ^ right,
                ))),
                BinOp::Shl | BinOp::Shr | BinOp::UShr => unreachable!(),
            }
        }
        1 => {
            let (left, right) = (left.to_i64(), right.to_i64());
            match op {
                BinOp::Add => Value(CompileConstant::Primitive(PrimitiveConstant::Long(
                    left.wrapping_add(right),
                ))),
                BinOp::Sub => Value(CompileConstant::Primitive(PrimitiveConstant::Long(
                    left.wrapping_sub(right),
                ))),
                BinOp::Mul => Value(CompileConstant::Primitive(PrimitiveConstant::Long(
                    left.wrapping_mul(right),
                ))),
                BinOp::Div if right == 0 => AbruptConstant,
                BinOp::Div => Value(CompileConstant::Primitive(PrimitiveConstant::Long(
                    left.wrapping_div(right),
                ))),
                BinOp::Rem if right == 0 => AbruptConstant,
                BinOp::Rem => Value(CompileConstant::Primitive(PrimitiveConstant::Long(
                    left.wrapping_rem(right),
                ))),
                BinOp::And => Value(CompileConstant::Primitive(PrimitiveConstant::Long(
                    left & right,
                ))),
                BinOp::Or => Value(CompileConstant::Primitive(PrimitiveConstant::Long(
                    left | right,
                ))),
                BinOp::Xor => Value(CompileConstant::Primitive(PrimitiveConstant::Long(
                    left ^ right,
                ))),
                BinOp::Shl | BinOp::Shr | BinOp::UShr => unreachable!(),
            }
        }
        2 => {
            let (left, right) = (left.to_f32(), right.to_f32());
            match op {
                BinOp::Add => Value(CompileConstant::Primitive(PrimitiveConstant::Float(
                    (left + right).to_bits(),
                ))),
                BinOp::Sub => Value(CompileConstant::Primitive(PrimitiveConstant::Float(
                    (left - right).to_bits(),
                ))),
                BinOp::Mul => Value(CompileConstant::Primitive(PrimitiveConstant::Float(
                    (left * right).to_bits(),
                ))),
                BinOp::Div => Value(CompileConstant::Primitive(PrimitiveConstant::Float(
                    (left / right).to_bits(),
                ))),
                BinOp::Rem => Value(CompileConstant::Primitive(PrimitiveConstant::Float(
                    (left % right).to_bits(),
                ))),
                _ => NonConstant,
            }
        }
        _ => {
            let (left, right) = (left.to_f64(), right.to_f64());
            match op {
                BinOp::Add => Value(CompileConstant::Primitive(PrimitiveConstant::Double(
                    (left + right).to_bits(),
                ))),
                BinOp::Sub => Value(CompileConstant::Primitive(PrimitiveConstant::Double(
                    (left - right).to_bits(),
                ))),
                BinOp::Mul => Value(CompileConstant::Primitive(PrimitiveConstant::Double(
                    (left * right).to_bits(),
                ))),
                BinOp::Div => Value(CompileConstant::Primitive(PrimitiveConstant::Double(
                    (left / right).to_bits(),
                ))),
                BinOp::Rem => Value(CompileConstant::Primitive(PrimitiveConstant::Double(
                    (left % right).to_bits(),
                ))),
                _ => NonConstant,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::ast::Name;
    use crate::span::Span;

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

        let three_fact = ConstantFact::Value(CompileConstant::Primitive(PrimitiveConstant::Int(3)));
        let int_ty: Type = PrimitiveType::Int.into();
        let value = eval_constant(
            &exprs,
            product,
            &int_ty,
            &|expr| {
                queries.set(queries.get() + 1);
                match expr {
                    id if id == sum || id == three => &three_fact,
                    _ => panic!("constant evaluation queried a non-child expression"),
                }
            },
            &|_| None,
        );

        assert_eq!(
            value,
            ConstantFact::Value(CompileConstant::Primitive(PrimitiveConstant::Int(9)))
        );
        assert_eq!(queries.get(), 2);
    }

    #[test]
    fn constant_fact_lattice_and_long_ushr_rules() {
        use ConstantFact::{AbruptConstant, NonConstant, Value};
        let p = |v: PrimitiveConstant| Value(CompileConstant::Primitive(v));
        let s = |v: &str| Value(CompileConstant::String(JavaString::from(v)));

        let mut exprs = ExprArena::default();
        let c = exprs.alloc(ExprKind::BoolLit(true));
        let l = exprs.alloc(ExprKind::IntLit(0));
        let r = exprs.alloc(ExprKind::IntLit(0));
        let paren = exprs.alloc(ExprKind::Paren(l));
        let plus = exprs.alloc(ExprKind::Unary {
            op: UnaryOp::Plus,
            expr: l,
        });
        let neg = exprs.alloc(ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: l,
        });
        let bitnot = exprs.alloc(ExprKind::Unary {
            op: UnaryOp::BitNot,
            expr: l,
        });
        let not_expr = exprs.alloc(ExprKind::Unary {
            op: UnaryOp::Not,
            expr: l,
        });
        let name_const = exprs.alloc(ExprKind::Name(Name {
            text: "C".into(),
            span: Span::new(0, 1),
        }));
        let name_dyn = exprs.alloc(ExprKind::Name(Name {
            text: "x".into(),
            span: Span::new(2, 3),
        }));
        let cast_bool = exprs.alloc(ExprKind::Cast {
            ty: Type::Primitive(PrimitiveType::Boolean),
            expr: l,
        });
        let cast_int = exprs.alloc(ExprKind::Cast {
            ty: Type::Primitive(PrimitiveType::Int),
            expr: l,
        });
        let cast_string = exprs.alloc(ExprKind::Cast {
            ty: Type::string(),
            expr: l,
        });
        let add_expr = exprs.alloc(ExprKind::Binary {
            op: BinOp::Add,
            left: l,
            right: r,
        });
        let div_expr = exprs.alloc(ExprKind::Binary {
            op: BinOp::Div,
            left: l,
            right: r,
        });
        let rem_expr = exprs.alloc(ExprKind::Binary {
            op: BinOp::Rem,
            left: l,
            right: r,
        });
        let ushr_expr = exprs.alloc(ExprKind::Binary {
            op: BinOp::UShr,
            left: l,
            right: r,
        });
        let eq_expr = exprs.alloc(ExprKind::Compare {
            op: CmpOp::Eq,
            left: l,
            right: r,
        });
        let and_expr = exprs.alloc(ExprKind::Logical {
            op: LogOp::And,
            left: l,
            right: r,
        });
        let or_expr = exprs.alloc(ExprKind::Logical {
            op: LogOp::Or,
            left: l,
            right: r,
        });
        let cond_expr = exprs.alloc(ExprKind::Conditional {
            cond: c,
            then_expr: l,
            else_expr: r,
        });

        let int_ty: Type = PrimitiveType::Int.into();
        let eval = |expr, lf: &ConstantFact, rf: &ConstantFact| {
            eval_constant(
                &exprs,
                expr,
                &int_ty,
                &|child| {
                    if child == l {
                        lf
                    } else if child == r {
                        rf
                    } else {
                        panic!("unexpected child query")
                    }
                },
                &|span| {
                    (span == Span::new(0, 1))
                        .then_some(CompileConstant::Primitive(PrimitiveConstant::Long(42)))
                },
            )
        };

        // Constant variable lookup resolves final constants and keeps mutable names NonConstant.
        assert_eq!(
            eval(name_const, &NonConstant, &NonConstant),
            p(PrimitiveConstant::Long(42))
        );
        assert_eq!(eval(name_dyn, &NonConstant, &NonConstant), NonConstant);

        // Paren preserves Value and downgrades AbruptConstant to NonConstant.
        assert_eq!(
            eval(paren, &p(PrimitiveConstant::Int(7)), &NonConstant),
            p(PrimitiveConstant::Int(7))
        );
        assert_eq!(eval(paren, &AbruptConstant, &NonConstant), NonConstant);
        assert_eq!(eval(paren, &NonConstant, &NonConstant), NonConstant);

        // Unary operators and primitive casts propagate NonConstant and AbruptConstant.
        for unary in [plus, neg, bitnot, not_expr, cast_bool, cast_int] {
            assert_eq!(eval(unary, &NonConstant, &NonConstant), NonConstant);
            assert_eq!(eval(unary, &AbruptConstant, &NonConstant), AbruptConstant);
        }
        // Unary::Plus preserves numeric constants and stays panic-free on boolean inputs.
        assert_eq!(
            eval(plus, &p(PrimitiveConstant::Int(7)), &NonConstant),
            p(PrimitiveConstant::Int(7))
        );
        assert_eq!(
            eval(
                plus,
                &p(PrimitiveConstant::Double((-0.0f64).to_bits())),
                &NonConstant
            ),
            p(PrimitiveConstant::Double((-0.0f64).to_bits()))
        );
        assert_eq!(
            eval(plus, &p(PrimitiveConstant::Boolean(true)), &NonConstant),
            NonConstant
        );
        // Non-primitive cast returns NonConstant without panicking.
        for child in [NonConstant, AbruptConstant, p(PrimitiveConstant::Int(1))] {
            assert_eq!(eval(cast_string, &child, &NonConstant), NonConstant);
        }

        // NonConstant strictly dominates AbruptConstant in Binary and Compare on both sides.
        for bin in [add_expr, eq_expr] {
            assert_eq!(eval(bin, &NonConstant, &AbruptConstant), NonConstant);
            assert_eq!(eval(bin, &AbruptConstant, &NonConstant), NonConstant);
            assert_eq!(
                eval(bin, &AbruptConstant, &p(PrimitiveConstant::Int(1))),
                AbruptConstant
            );
            assert_eq!(
                eval(bin, &p(PrimitiveConstant::Int(1)), &AbruptConstant),
                AbruptConstant
            );
            assert_eq!(eval(bin, &AbruptConstant, &AbruptConstant), AbruptConstant);
        }

        // Integral / 0 and % 0 produce AbruptConstant; MIN_VALUE / -1 and % -1 fold normally.
        assert_eq!(
            eval(
                div_expr,
                &p(PrimitiveConstant::Int(1)),
                &p(PrimitiveConstant::Int(0))
            ),
            AbruptConstant
        );
        assert_eq!(
            eval(
                rem_expr,
                &p(PrimitiveConstant::Int(1)),
                &p(PrimitiveConstant::Int(0))
            ),
            AbruptConstant
        );
        assert_eq!(
            eval(
                div_expr,
                &p(PrimitiveConstant::Long(1)),
                &p(PrimitiveConstant::Long(0))
            ),
            AbruptConstant
        );
        assert_eq!(
            eval(
                rem_expr,
                &p(PrimitiveConstant::Long(1)),
                &p(PrimitiveConstant::Long(0))
            ),
            AbruptConstant
        );
        assert_eq!(
            eval(
                div_expr,
                &p(PrimitiveConstant::Int(i32::MIN)),
                &p(PrimitiveConstant::Int(-1))
            ),
            p(PrimitiveConstant::Int(i32::MIN))
        );
        assert_eq!(
            eval(
                rem_expr,
                &p(PrimitiveConstant::Int(i32::MIN)),
                &p(PrimitiveConstant::Int(-1))
            ),
            p(PrimitiveConstant::Int(0))
        );
        assert_eq!(
            eval(
                div_expr,
                &p(PrimitiveConstant::Long(i64::MIN)),
                &p(PrimitiveConstant::Long(-1))
            ),
            p(PrimitiveConstant::Long(i64::MIN))
        );
        assert_eq!(
            eval(
                rem_expr,
                &p(PrimitiveConstant::Long(i64::MIN)),
                &p(PrimitiveConstant::Long(-1))
            ),
            p(PrimitiveConstant::Long(0))
        );

        // Floating-point / 0.0, / -0.0, and % 0.0 fold to Infinity/-Infinity/NaN.
        assert_eq!(
            eval(
                div_expr,
                &p(PrimitiveConstant::Float(1.0f32.to_bits())),
                &p(PrimitiveConstant::Float(0.0f32.to_bits()))
            ),
            p(PrimitiveConstant::Float(f32::INFINITY.to_bits()))
        );
        assert_eq!(
            eval(
                div_expr,
                &p(PrimitiveConstant::Float(1.0f32.to_bits())),
                &p(PrimitiveConstant::Float((-0.0f32).to_bits()))
            ),
            p(PrimitiveConstant::Float(f32::NEG_INFINITY.to_bits()))
        );
        assert_eq!(
            eval(
                div_expr,
                &p(PrimitiveConstant::Double(1.0f64.to_bits())),
                &p(PrimitiveConstant::Double((-0.0f64).to_bits()))
            ),
            p(PrimitiveConstant::Double(f64::NEG_INFINITY.to_bits()))
        );
        match eval(
            div_expr,
            &p(PrimitiveConstant::Float(0.0f32.to_bits())),
            &p(PrimitiveConstant::Float(0.0f32.to_bits())),
        ) {
            Value(CompileConstant::Primitive(PrimitiveConstant::Float(bits))) => {
                assert!(f32::from_bits(bits).is_nan())
            }
            other => panic!("expected Float NaN, got {other:?}"),
        }
        match eval(
            rem_expr,
            &p(PrimitiveConstant::Float(1.0f32.to_bits())),
            &p(PrimitiveConstant::Float(0.0f32.to_bits())),
        ) {
            Value(CompileConstant::Primitive(PrimitiveConstant::Float(bits))) => {
                assert!(f32::from_bits(bits).is_nan())
            }
            other => panic!("expected Float NaN, got {other:?}"),
        }
        match eval(
            rem_expr,
            &p(PrimitiveConstant::Double(1.0f64.to_bits())),
            &p(PrimitiveConstant::Double(0.0f64.to_bits())),
        ) {
            Value(CompileConstant::Primitive(PrimitiveConstant::Double(bits))) => {
                assert!(f64::from_bits(bits).is_nan())
            }
            other => panic!("expected Double NaN, got {other:?}"),
        }

        // long >>> long constant folding and low-6-bit distance masking.
        for (lhs, rhs, expected) in [
            (1i64, 1i64, 0i64),
            (-1, 1, i64::MAX),
            (i64::MIN, 63, 1),
            (-1, 57, 127),
            (-1, 122, 63),
            (-1, -5, 31),
            (-1, -1, 1),
            (1, 64, 1),
            (-1, 4_294_967_356, 15),
        ] {
            assert_eq!(
                eval(
                    ushr_expr,
                    &p(PrimitiveConstant::Long(lhs)),
                    &p(PrimitiveConstant::Long(rhs)),
                ),
                p(PrimitiveConstant::Long(expected)),
                "{lhs}L >>> {rhs}L"
            );
        }
        // Unreachable float shift distance returns NonConstant.
        assert_eq!(
            eval(
                ushr_expr,
                &p(PrimitiveConstant::Long(1)),
                &p(PrimitiveConstant::Float(1.0f32.to_bits())),
            ),
            NonConstant
        );

        // Exhaustive 4x4 Logical matrix for both && and || (32 cells).
        let states = [
            NonConstant,
            AbruptConstant,
            p(PrimitiveConstant::Boolean(false)),
            p(PrimitiveConstant::Boolean(true)),
        ];
        for lf in &states {
            for rf in &states {
                let expected_and = match (lf, rf) {
                    (NonConstant, _) | (_, NonConstant) => NonConstant,
                    (AbruptConstant, _) => AbruptConstant,
                    (
                        Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(false))),
                        AbruptConstant,
                    ) => p(PrimitiveConstant::Boolean(false)),
                    (
                        Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(true))),
                        AbruptConstant,
                    ) => AbruptConstant,
                    (
                        Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(a))),
                        Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(b))),
                    ) => p(PrimitiveConstant::Boolean(*a && *b)),
                    _ => unreachable!(),
                };
                assert_eq!(eval(and_expr, lf, rf), expected_and, "And({lf:?}, {rf:?})");

                let expected_or = match (lf, rf) {
                    (NonConstant, _) | (_, NonConstant) => NonConstant,
                    (AbruptConstant, _) => AbruptConstant,
                    (
                        Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(true))),
                        AbruptConstant,
                    ) => p(PrimitiveConstant::Boolean(true)),
                    (
                        Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(false))),
                        AbruptConstant,
                    ) => AbruptConstant,
                    (
                        Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(a))),
                        Value(CompileConstant::Primitive(PrimitiveConstant::Boolean(b))),
                    ) => p(PrimitiveConstant::Boolean(*a || *b)),
                    _ => unreachable!(),
                };
                assert_eq!(eval(or_expr, lf, rf), expected_or, "Or({lf:?}, {rf:?})");
            }
        }

        // Unreachable non-boolean Value mismatch on either Logical operand returns NonConstant.
        for op_expr in [and_expr, or_expr] {
            for other in [
                AbruptConstant,
                p(PrimitiveConstant::Boolean(true)),
                p(PrimitiveConstant::Boolean(false)),
            ] {
                assert_eq!(
                    eval(op_expr, &p(PrimitiveConstant::Int(1)), &other),
                    NonConstant
                );
                assert_eq!(
                    eval(op_expr, &other, &p(PrimitiveConstant::Int(1))),
                    NonConstant
                );
            }
        }

        // Conditional constant folding: result_ty conversion, String folding, unevaluated abrupt arms, and panic-free guards.
        let eval_cond =
            |result_ty: Type, cf: &ConstantFact, tf: &ConstantFact, ef: &ConstantFact| {
                eval_constant(
                    &exprs,
                    cond_expr,
                    &result_ty,
                    &|child| {
                        if child == c {
                            cf
                        } else if child == l {
                            tf
                        } else if child == r {
                            ef
                        } else {
                            panic!("unexpected child query")
                        }
                    },
                    &|_| None,
                )
            };
        assert_eq!(
            eval_cond(
                PrimitiveType::Long.into(),
                &p(PrimitiveConstant::Boolean(true)),
                &p(PrimitiveConstant::Int(1)),
                &p(PrimitiveConstant::Long(2)),
            ),
            p(PrimitiveConstant::Long(1))
        );
        assert_eq!(
            eval_cond(
                PrimitiveType::Double.into(),
                &p(PrimitiveConstant::Boolean(true)),
                &p(PrimitiveConstant::Int(1)),
                &p(PrimitiveConstant::Double(2.0f64.to_bits())),
            ),
            p(PrimitiveConstant::Double(1.0f64.to_bits()))
        );
        assert_eq!(
            eval_cond(
                PrimitiveType::Int.into(),
                &p(PrimitiveConstant::Boolean(true)),
                &p(PrimitiveConstant::Int(1)),
                &AbruptConstant,
            ),
            p(PrimitiveConstant::Int(1))
        );
        assert_eq!(
            eval_cond(
                PrimitiveType::Int.into(),
                &p(PrimitiveConstant::Boolean(true)),
                &AbruptConstant,
                &p(PrimitiveConstant::Int(2)),
            ),
            AbruptConstant
        );
        assert_eq!(
            eval_cond(
                PrimitiveType::Long.into(),
                &p(PrimitiveConstant::Boolean(false)),
                &p(PrimitiveConstant::Long(1)),
                &p(PrimitiveConstant::Int(2)),
            ),
            p(PrimitiveConstant::Long(2))
        );
        assert_eq!(
            eval_cond(
                PrimitiveType::Int.into(),
                &p(PrimitiveConstant::Boolean(false)),
                &AbruptConstant,
                &p(PrimitiveConstant::Int(2)),
            ),
            p(PrimitiveConstant::Int(2))
        );
        assert_eq!(
            eval_cond(
                PrimitiveType::Int.into(),
                &p(PrimitiveConstant::Boolean(false)),
                &p(PrimitiveConstant::Int(1)),
                &AbruptConstant,
            ),
            AbruptConstant
        );
        assert_eq!(
            eval_cond(
                PrimitiveType::Int.into(),
                &AbruptConstant,
                &p(PrimitiveConstant::Int(1)),
                &p(PrimitiveConstant::Int(2)),
            ),
            AbruptConstant
        );
        assert_eq!(
            eval_cond(
                PrimitiveType::Int.into(),
                &p(PrimitiveConstant::Boolean(true)),
                &p(PrimitiveConstant::Int(1)),
                &NonConstant,
            ),
            NonConstant
        );
        assert_eq!(
            eval_cond(
                PrimitiveType::Int.into(),
                &AbruptConstant,
                &NonConstant,
                &p(PrimitiveConstant::Int(2)),
            ),
            NonConstant
        );
        // String conditional folding (including AbruptConstant condition propagation).
        assert_eq!(
            eval_cond(
                Type::string(),
                &p(PrimitiveConstant::Boolean(true)),
                &s("a"),
                &s("b"),
            ),
            s("a")
        );
        assert_eq!(
            eval_cond(Type::string(), &AbruptConstant, &s("a"), &s("b"),),
            AbruptConstant
        );
        assert_eq!(
            eval_cond(
                Type::string(),
                &p(PrimitiveConstant::Boolean(true)),
                &s("ok"),
                &AbruptConstant,
            ),
            s("ok")
        );
        assert_eq!(
            eval_cond(
                Type::string(),
                &p(PrimitiveConstant::Boolean(true)),
                &s("a"),
                &NonConstant,
            ),
            NonConstant
        );
        assert_eq!(
            eval_cond(
                Type::object(),
                &p(PrimitiveConstant::Boolean(true)),
                &s("a"),
                &s("b"),
            ),
            NonConstant
        );
        assert_eq!(
            eval_cond(Type::object(), &AbruptConstant, &s("a"), &s("b")),
            NonConstant
        );
        assert_eq!(
            fold_compare(CmpOp::Ne, &s("a"), &AbruptConstant),
            AbruptConstant
        );
        // Synthetic non-boolean cond or mismatched result_ty stays panic-free.
        assert_eq!(
            eval_cond(
                PrimitiveType::Int.into(),
                &p(PrimitiveConstant::Int(1)),
                &p(PrimitiveConstant::Int(2)),
                &p(PrimitiveConstant::Int(3)),
            ),
            NonConstant
        );
        assert_eq!(
            eval_cond(
                PrimitiveType::Boolean.into(),
                &p(PrimitiveConstant::Boolean(true)),
                &p(PrimitiveConstant::Int(1)),
                &p(PrimitiveConstant::Int(2)),
            ),
            NonConstant
        );
        assert_eq!(
            eval_cond(
                Type::Void,
                &p(PrimitiveConstant::Boolean(true)),
                &p(PrimitiveConstant::Int(1)),
                &p(PrimitiveConstant::Int(2)),
            ),
            NonConstant
        );
    }

    #[test]
    fn boolean_flow_composes_code_free_always_and_dynamic_children() {
        let mut exprs = ExprArena::default();
        let cond = exprs.alloc(ExprKind::BoolLit(true));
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
        let not_expr = exprs.alloc(ExprKind::Unary {
            op: UnaryOp::Not,
            expr: left,
        });
        let plus_expr = exprs.alloc(ExprKind::Unary {
            op: UnaryOp::Plus,
            expr: left,
        });
        let neg_expr = exprs.alloc(ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: left,
        });
        let bitnot_expr = exprs.alloc(ExprKind::Unary {
            op: UnaryOp::BitNot,
            expr: left,
        });
        let paren_expr = exprs.alloc(ExprKind::Paren(left));
        let cond_expr = exprs.alloc(ExprKind::Conditional {
            cond,
            then_expr: left,
            else_expr: right,
        });
        let bool_cast = exprs.alloc(ExprKind::Cast {
            ty: Type::Primitive(PrimitiveType::Boolean),
            expr: left,
        });
        let int_cast = exprs.alloc(ExprKind::Cast {
            ty: Type::Primitive(PrimitiveType::Int),
            expr: left,
        });

        let bool_ty: Type = PrimitiveType::Boolean.into();
        let int_ty: Type = PrimitiveType::Int.into();

        let eval = |expr, ty: &Type, c, l, r| {
            eval_boolean_flow(&exprs, expr, ty, None, &|child| {
                if child == cond {
                    c
                } else if child == left {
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
                    &bool_ty,
                    Some(PrimitiveConstant::Boolean(constant)),
                    &|_| panic!("constant should not query children")
                ),
                BooleanFlow::CodeFree(constant),
            );
            assert_eq!(
                eval_boolean_flow(
                    &exprs,
                    bool_cast,
                    &bool_ty,
                    Some(PrimitiveConstant::Boolean(constant)),
                    &|_| panic!("constant cast should not query children")
                ),
                BooleanFlow::CodeFree(constant),
            );
        }
        assert_eq!(
            eval(
                int_cast,
                &int_ty,
                BooleanFlow::Dynamic,
                BooleanFlow::CodeFree(true),
                BooleanFlow::Dynamic
            ),
            BooleanFlow::Dynamic,
        );
        // Non-boolean Conditional always returns Dynamic even when arms carry CodeFree flows.
        assert_eq!(
            eval(
                cond_expr,
                &int_ty,
                BooleanFlow::CodeFree(true),
                BooleanFlow::CodeFree(true),
                BooleanFlow::CodeFree(true),
            ),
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
                eval(
                    not_expr,
                    &bool_ty,
                    BooleanFlow::Dynamic,
                    flow,
                    BooleanFlow::Dynamic
                ),
                from_semantics((cf, cfal, ct))
            );
            for non_not in [plus_expr, neg_expr, bitnot_expr] {
                assert_eq!(
                    eval(
                        non_not,
                        &int_ty,
                        BooleanFlow::Dynamic,
                        flow,
                        BooleanFlow::Dynamic
                    ),
                    BooleanFlow::Dynamic
                );
            }
            assert_eq!(
                eval(
                    paren_expr,
                    &bool_ty,
                    BooleanFlow::Dynamic,
                    flow,
                    BooleanFlow::Dynamic
                ),
                flow
            );
            assert_eq!(
                eval(
                    bool_cast,
                    &bool_ty,
                    BooleanFlow::Dynamic,
                    flow,
                    BooleanFlow::Dynamic
                ),
                BooleanFlow::Dynamic
            );
        }

        for l in all {
            let (l_cf, l_t, l_f) = semantics(l);
            for r in all {
                let (r_cf, r_t, r_f) = semantics(r);
                let expected_and =
                    from_semantics((l_cf && (!l_t || r_cf), l_t && r_t, l_f || (l_t && r_f)));
                assert_eq!(
                    eval(and_expr, &bool_ty, BooleanFlow::Dynamic, l, r),
                    expected_and,
                    "And({l:?}, {r:?})"
                );

                let expected_or =
                    from_semantics((l_cf && (!l_f || r_cf), l_t || (l_f && r_t), l_f && r_f));
                assert_eq!(
                    eval(or_expr, &bool_ty, BooleanFlow::Dynamic, l, r),
                    expected_or,
                    "Or({l:?}, {r:?})"
                );
            }
        }

        // Exhaustive 5x5x5 boolean Conditional matrix.
        for c_flow in all {
            let (c_cf, c_t, c_f) = semantics(c_flow);
            for t_flow in all {
                let (t_cf, t_t, t_f) = semantics(t_flow);
                for e_flow in all {
                    let (e_cf, e_t, e_f) = semantics(e_flow);
                    let can_t = (c_t && t_t) || (c_f && e_t);
                    let can_f = (c_t && t_f) || (c_f && e_f);
                    let code_free = c_cf && (!c_t || t_cf) && (!c_f || e_cf);
                    let expected = from_semantics((code_free, can_t, can_f));
                    assert_eq!(
                        eval(cond_expr, &bool_ty, c_flow, t_flow, e_flow),
                        expected,
                        "Cond({c_flow:?}, {t_flow:?}, {e_flow:?})"
                    );
                }
            }
        }
    }
}
