use std::collections::VecDeque;

use crate::ast::{BinOp, CmpOp, ExprArena, ExprId, ExprKind, LogOp, UnaryOp};
use crate::java_string::JavaString;
use crate::primitive::PrimitiveType;
use crate::source_type::SourceType;

use super::schubfach;

/// One primitive constant recognized during semantic analysis. Floating values
/// use bits so NaN and signed zero remain stable, comparable facts; `Char`
/// stays distinct from `Int` so constant `String` concatenation formats UTF-16
/// code units instead of decimal integers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PrimitiveConstant {
    Int(i32),
    Char(u16),
    Long(i64),
    Float(u32),
    Double(u64),
    Boolean(bool),
}

impl PrimitiveConstant {
    fn numeric(self) -> Option<NumericConst> {
        Some(match self {
            Self::Int(value) => NumericConst::Int(value),
            Self::Char(value) => NumericConst::Int(i32::from(value)),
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

    pub(crate) fn as_int_value(self) -> Option<i32> {
        match self {
            Self::Int(value) => Some(value),
            Self::Char(value) => Some(i32::from(value)),
            Self::Long(_) | Self::Float(_) | Self::Double(_) | Self::Boolean(_) => None,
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
            (_, PrimitiveType::Char) => {
                // JLS 25 §5.1.3 two-step narrowing: float/double -> saturating int -> low 16 bits.
                let int_val = self
                    .numeric()
                    .expect("numeric constant checked above")
                    .to_i32();
                Self::Char(int_val as u16)
            }
            _ => Self::from_numeric(
                self.numeric()
                    .expect("numeric constant checked above")
                    .cast(ty),
            ),
        }
    }
}

fn append_compile_constant_utf16(constant: &CompileConstant, out: &mut Vec<u16>) {
    match constant {
        CompileConstant::String(value) => out.extend_from_slice(value.units()),
        CompileConstant::Primitive(prim) => match *prim {
            PrimitiveConstant::Boolean(value) => {
                let text = if value { "true" } else { "false" };
                out.extend(text.bytes().map(u16::from));
            }
            PrimitiveConstant::Char(unit) => out.push(unit),
            PrimitiveConstant::Int(value) => {
                out.extend(value.to_string().bytes().map(u16::from));
            }
            PrimitiveConstant::Long(value) => {
                out.extend(value.to_string().bytes().map(u16::from));
            }
            PrimitiveConstant::Float(bits) => {
                out.extend(schubfach::format_f32(bits).bytes().map(u16::from));
            }
            PrimitiveConstant::Double(bits) => {
                out.extend(schubfach::format_f64(bits).bytes().map(u16::from));
            }
        },
    }
}

/// Deferred sequence of compile-time constant concatenation leaves, folded
/// once at the root of a maximal constant `String` `+` subtree so long chains
/// stay O(total UTF-16 units) in time and memory.
#[derive(Clone, Debug)]
pub(super) struct PendingStringConcat {
    parts: VecDeque<CompileConstant>,
}

impl PendingStringConcat {
    fn from_pair(left: CompileConstant, right: CompileConstant) -> Self {
        let mut parts = VecDeque::with_capacity(2);
        parts.push_back(left);
        parts.push_back(right);
        Self { parts }
    }

    fn push_back(&mut self, value: CompileConstant) {
        self.parts.push_back(value);
    }

    fn push_front(&mut self, value: CompileConstant) {
        self.parts.push_front(value);
    }

    fn append(mut self, mut other: Self) -> Self {
        if self.parts.len() >= other.parts.len() {
            self.parts.extend(other.parts);
            self
        } else {
            while let Some(part) = self.parts.pop_back() {
                other.parts.push_front(part);
            }
            other
        }
    }

    fn materialize(self) -> JavaString {
        let mut capacity = 0usize;
        for part in &self.parts {
            let est = match part {
                CompileConstant::String(value) => value.units().len(),
                CompileConstant::Primitive(PrimitiveConstant::Char(_)) => 1,
                CompileConstant::Primitive(_) => 16,
            };
            capacity = capacity.saturating_add(est);
        }
        let mut units = Vec::with_capacity(capacity);
        for part in &self.parts {
            append_compile_constant_utf16(part, &mut units);
        }
        JavaString::from_units(units)
    }
}

/// Closed JLS 25 §15.29 string-concatenation constant fact shared by iterative
/// binary-chain attribution and static-field constant resolution.
#[derive(Clone, Debug)]
pub(super) enum ConcatFact {
    Fact(ConstantFact),
    Pending(PendingStringConcat),
}

impl ConcatFact {
    pub(super) fn is_constant_value(&self) -> bool {
        matches!(self, Self::Pending(_) | Self::Fact(ConstantFact::Value(_)))
    }

    pub(super) fn fold_paren(self) -> Self {
        match self {
            Self::Pending(parts) => Self::Pending(parts),
            Self::Fact(fact) => Self::Fact(fold_paren(&fact)),
        }
    }

    pub(super) fn combine(left: Self, right: Self) -> Self {
        use ConstantFact::{AbruptConstant, NonConstant, Value};
        match (left, right) {
            (Self::Pending(lp), Self::Pending(rp)) => Self::Pending(lp.append(rp)),
            (Self::Pending(mut lp), Self::Fact(Value(rv))) => {
                lp.push_back(rv);
                Self::Pending(lp)
            }
            (Self::Fact(Value(lv)), Self::Pending(mut rp)) => {
                rp.push_front(lv);
                Self::Pending(rp)
            }
            (Self::Fact(Value(lv)), Self::Fact(Value(rv))) => {
                Self::Pending(PendingStringConcat::from_pair(lv, rv))
            }
            (Self::Fact(NonConstant), _) | (_, Self::Fact(NonConstant)) => Self::Fact(NonConstant),
            _ => Self::Fact(AbruptConstant),
        }
    }

    pub(super) fn into_fact(self) -> ConstantFact {
        match self {
            Self::Pending(parts) => {
                ConstantFact::Value(CompileConstant::String(parts.materialize()))
            }
            Self::Fact(fact) => fact,
        }
    }
}

/// Format a compile-time constant into its Java UTF-16 `String` representation
/// for constant `String` concatenation (JLS 25 §15.18.1, §15.29).
pub(crate) fn compile_constant_to_utf16(constant: &CompileConstant) -> JavaString {
    if let CompileConstant::String(value) = constant {
        return value.clone();
    }
    let mut units = Vec::new();
    append_compile_constant_utf16(constant, &mut units);
    JavaString::from_units(units)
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
    ty: SourceType,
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
    result_ty: SourceType,
    child_constant: &impl Fn(ExprId) -> &'a ConstantFact,
    var_constant: &impl Fn(ExprId) -> Option<CompileConstant>,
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
        ExprKind::CharLit(value) => {
            Value(CompileConstant::Primitive(PrimitiveConstant::Char(*value)))
        }
        ExprKind::StringLit(value) => Value(CompileConstant::String(value.clone())),
        ExprKind::Name(_) | ExprKind::Select { .. } => {
            var_constant(expr).map_or(NonConstant, Value)
        }
        ExprKind::Unary { op, expr: inner } => fold_unary(*op, child_constant(*inner)),
        ExprKind::Paren(inner) => fold_paren(child_constant(*inner)),
        ExprKind::Cast { ty, expr } => fold_cast(*ty, child_constant(*expr)),
        ExprKind::ReferenceCast { expr, .. } => {
            fold_reference_cast(result_ty, child_constant(*expr))
        }
        ExprKind::Binary { op, left, right } => {
            // String `+` folds iteratively via `ConcatFact` in binary-chain passes.
            debug_assert!(
                !(*op == BinOp::Add && result_ty == SourceType::string()),
                "String concatenation must fold through ConcatFact"
            );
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
        ExprKind::ClassLiteral(_)
        | ExprKind::This(_)
        | ExprKind::Super(_)
        | ExprKind::NewObject(_)
        | ExprKind::Index { .. }
        | ExprKind::NewArray(_)
        | ExprKind::InstanceOf { .. }
        | ExprKind::Assign { .. }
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
            UnaryOp::Plus => match v.numeric() {
                Some(n) => Value(CompileConstant::Primitive(PrimitiveConstant::from_numeric(
                    n,
                ))),
                None => NonConstant,
            },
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

/// Of the casts to a reference type, only one of a constant to `String` is constant
/// (JLS 25 §15.29).
pub(super) fn fold_reference_cast(target: SourceType, inner: &ConstantFact) -> ConstantFact {
    match inner {
        ConstantFact::Value(value @ CompileConstant::String(_))
            if target == SourceType::string() =>
        {
            ConstantFact::Value(value.clone())
        }
        _ => ConstantFact::NonConstant,
    }
}

pub(super) fn fold_cast(target: PrimitiveType, inner: &ConstantFact) -> ConstantFact {
    use ConstantFact::{AbruptConstant, NonConstant, Value};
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
        Value(CompileConstant::Primitive(value)) if value.numeric().is_some() => {
            Value(CompileConstant::Primitive(value.convert(target)))
        }
        Value(CompileConstant::Primitive(_)) => NonConstant,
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
    result_ty: SourceType,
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
                (Value(CompileConstant::Primitive(value)), SourceType::Primitive(target))
                    if matches!(value, PrimitiveConstant::Boolean(_))
                        == (target == PrimitiveType::Boolean) =>
                {
                    Value(CompileConstant::Primitive(value.convert(target)))
                }
                (Value(CompileConstant::String(value)), ty) if ty == SourceType::string() => {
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

    fn cast(self, ty: PrimitiveType) -> Self {
        match ty {
            PrimitiveType::Int => Self::Int(self.to_i32()),
            PrimitiveType::Long => Self::Long(self.to_i64()),
            PrimitiveType::Float => Self::Float(self.to_f32()),
            PrimitiveType::Double => Self::Double(self.to_f64()),
            PrimitiveType::Byte => Self::Int((self.to_i32() as i8) as i32),
            PrimitiveType::Short => Self::Int((self.to_i32() as i16) as i32),
            PrimitiveType::Char | PrimitiveType::Boolean => {
                unreachable!("char and boolean targets handled before NumericConst::cast")
            }
        }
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
    use crate::span::{Anchor, Span};

    #[test]
    fn constant_evaluation_composes_immediate_child_facts() {
        let mut exprs = ExprArena::default();
        let mut alloc = |kind| exprs.alloc(kind, Anchor::NONE);
        let one = alloc(ExprKind::IntLit(1));
        let two = alloc(ExprKind::IntLit(2));
        let sum = alloc(ExprKind::Binary {
            op: BinOp::Add,
            left: one,
            right: two,
        });
        let three = alloc(ExprKind::IntLit(3));
        let product = alloc(ExprKind::Binary {
            op: BinOp::Mul,
            left: sum,
            right: three,
        });
        let queries = Cell::new(0);

        let three_fact = ConstantFact::Value(CompileConstant::Primitive(PrimitiveConstant::Int(3)));
        let int_ty: SourceType = PrimitiveType::Int.into();
        let value = eval_constant(
            &exprs,
            product,
            int_ty,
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
        let mut alloc = |kind| exprs.alloc(kind, Anchor::NONE);
        let c = alloc(ExprKind::BoolLit(true));
        let l = alloc(ExprKind::IntLit(0));
        let r = alloc(ExprKind::IntLit(0));
        let paren = alloc(ExprKind::Paren(l));
        let plus = alloc(ExprKind::Unary {
            op: UnaryOp::Plus,
            expr: l,
        });
        let neg = alloc(ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: l,
        });
        let bitnot = alloc(ExprKind::Unary {
            op: UnaryOp::BitNot,
            expr: l,
        });
        let not_expr = alloc(ExprKind::Unary {
            op: UnaryOp::Not,
            expr: l,
        });
        let name_const = alloc(ExprKind::Name(Name {
            text: "C".into(),
            span: Span::new(0, 1),
        }));
        let name_dyn = alloc(ExprKind::Name(Name {
            text: "x".into(),
            span: Span::new(2, 3),
        }));
        let cast_bool = alloc(ExprKind::Cast {
            ty: PrimitiveType::Boolean,
            expr: l,
        });
        let cast_int = alloc(ExprKind::Cast {
            ty: PrimitiveType::Int,
            expr: l,
        });
        let add_expr = alloc(ExprKind::Binary {
            op: BinOp::Add,
            left: l,
            right: r,
        });
        let div_expr = alloc(ExprKind::Binary {
            op: BinOp::Div,
            left: l,
            right: r,
        });
        let rem_expr = alloc(ExprKind::Binary {
            op: BinOp::Rem,
            left: l,
            right: r,
        });
        let ushr_expr = alloc(ExprKind::Binary {
            op: BinOp::UShr,
            left: l,
            right: r,
        });
        let eq_expr = alloc(ExprKind::Compare {
            op: CmpOp::Eq,
            left: l,
            right: r,
        });
        let and_expr = alloc(ExprKind::Logical {
            op: LogOp::And,
            left: l,
            right: r,
        });
        let or_expr = alloc(ExprKind::Logical {
            op: LogOp::Or,
            left: l,
            right: r,
        });
        let cond_expr = alloc(ExprKind::Conditional {
            cond: c,
            then_expr: l,
            else_expr: r,
        });

        let int_ty: SourceType = PrimitiveType::Int.into();
        let eval = |expr, lf: &ConstantFact, rf: &ConstantFact| {
            eval_constant(
                &exprs,
                expr,
                int_ty,
                &|child| {
                    if child == l {
                        lf
                    } else if child == r {
                        rf
                    } else {
                        panic!("unexpected child query")
                    }
                },
                &|variable| {
                    (variable == name_const)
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
            |result_ty: SourceType, cf: &ConstantFact, tf: &ConstantFact, ef: &ConstantFact| {
                eval_constant(
                    &exprs,
                    cond_expr,
                    result_ty,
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
                SourceType::string(),
                &p(PrimitiveConstant::Boolean(true)),
                &s("a"),
                &s("b"),
            ),
            s("a")
        );
        assert_eq!(
            eval_cond(SourceType::string(), &AbruptConstant, &s("a"), &s("b"),),
            AbruptConstant
        );
        assert_eq!(
            eval_cond(
                SourceType::string(),
                &p(PrimitiveConstant::Boolean(true)),
                &s("ok"),
                &AbruptConstant,
            ),
            s("ok")
        );
        assert_eq!(
            eval_cond(
                SourceType::string(),
                &p(PrimitiveConstant::Boolean(true)),
                &s("a"),
                &NonConstant,
            ),
            NonConstant
        );
        assert_eq!(
            eval_cond(
                SourceType::object(),
                &p(PrimitiveConstant::Boolean(true)),
                &s("a"),
                &s("b"),
            ),
            NonConstant
        );
        assert_eq!(
            eval_cond(SourceType::object(), &AbruptConstant, &s("a"), &s("b")),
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
                SourceType::Void,
                &p(PrimitiveConstant::Boolean(true)),
                &p(PrimitiveConstant::Int(1)),
                &p(PrimitiveConstant::Int(2)),
            ),
            NonConstant
        );
    }

    #[test]
    fn char_constant_preservation_conversions_and_string_concat_folding() {
        use ConstantFact::{AbruptConstant, NonConstant, Value};

        let p = |v: PrimitiveConstant| Value(CompileConstant::Primitive(v));
        let s = |v: &str| Value(CompileConstant::String(JavaString::from(v)));

        // CharLit preserves Char; UnaryOp::Plus promotes Char to Int.
        let mut exprs = ExprArena::default();
        let mut alloc = |kind| exprs.alloc(kind, Anchor::NONE);
        let ch = alloc(ExprKind::CharLit(b'A' as u16));
        let plus_ch = alloc(ExprKind::Unary {
            op: UnaryOp::Plus,
            expr: ch,
        });
        let char_ty: SourceType = PrimitiveType::Char.into();
        let int_ty: SourceType = PrimitiveType::Int.into();
        let char_fact = eval_constant(&exprs, ch, char_ty, &|_| unreachable!(), &|_| None);
        assert_eq!(char_fact, p(PrimitiveConstant::Char(65)));
        assert_eq!(
            eval_constant(&exprs, plus_ch, int_ty, &|_| &char_fact, &|_| None),
            p(PrimitiveConstant::Int(65))
        );
        assert_eq!(PrimitiveConstant::Char(0x8000).to_i32(), 0x8000);
        assert_eq!(PrimitiveConstant::Char(65).as_int_value(), Some(65));
        assert_eq!(PrimitiveConstant::Long(65).as_int_value(), None);

        // JLS 25 §5.1.3 two-step narrowing to char.
        for (src, expected) in [
            (PrimitiveConstant::Int(-1), 65535u16),
            (PrimitiveConstant::Float(f32::NAN.to_bits()), 0),
            (PrimitiveConstant::Double(f64::NAN.to_bits()), 0),
            (PrimitiveConstant::Double(f64::NEG_INFINITY.to_bits()), 0),
            (PrimitiveConstant::Double(f64::INFINITY.to_bits()), 65535),
            (PrimitiveConstant::Double((-1.0f64).to_bits()), 65535),
            (PrimitiveConstant::Double(70_000.0f64.to_bits()), 4464),
        ] {
            assert_eq!(
                fold_cast(PrimitiveType::Char, &p(src)),
                p(PrimitiveConstant::Char(expected)),
                "cast {src:?} to char"
            );
        }
        // Invalid boolean -> char cast stays panic-free and returns NonConstant.
        assert_eq!(
            fold_cast(PrimitiveType::Char, &p(PrimitiveConstant::Boolean(true))),
            NonConstant
        );

        // Complete 4x4 String concatenation constant lattice through live ConcatFact:
        // NonConstant > AbruptConstant > {Pending, Value}.
        let cf = ConcatFact::Fact;
        let pending_ab = || ConcatFact::combine(cf(s("a")), cf(s("b")));
        let lattice_operands = [
            ("pending", pending_ab(), 0u8),
            ("value", cf(s("v")), 0u8),
            ("abrupt", cf(AbruptConstant), 1u8),
            ("non_const", cf(NonConstant), 2u8),
        ];
        for (l_name, l_fact, l_rank) in &lattice_operands {
            for (r_name, r_fact, r_rank) in &lattice_operands {
                let combined = ConcatFact::combine(l_fact.clone(), r_fact.clone()).into_fact();
                match (*l_rank).max(*r_rank) {
                    2 => assert_eq!(
                        combined, NonConstant,
                        "expected NonConstant for ({l_name}, {r_name})"
                    ),
                    1 => assert_eq!(
                        combined, AbruptConstant,
                        "expected AbruptConstant for ({l_name}, {r_name})"
                    ),
                    _ => assert!(
                        matches!(combined, Value(CompileConstant::String(_))),
                        "expected String Value for ({l_name}, {r_name}), got {combined:?}"
                    ),
                }
            }
        }
        assert_eq!(pending_ab().fold_paren().into_fact(), s("ab"));
        assert_eq!(cf(AbruptConstant).fold_paren().into_fact(), NonConstant);

        // Tree-combining order preservation: left-assoc (push_back), right-assoc (push_front),
        // balanced append (len >= other), and smaller-left append (len < other).
        let left_assoc =
            ConcatFact::combine(ConcatFact::combine(cf(s("a")), cf(s("b"))), cf(s("c")));
        assert_eq!(left_assoc.into_fact(), s("abc"));
        let right_assoc =
            ConcatFact::combine(cf(s("a")), ConcatFact::combine(cf(s("b")), cf(s("c"))));
        assert_eq!(right_assoc.into_fact(), s("abc"));
        let ab = ConcatFact::combine(cf(s("a")), cf(s("b")));
        let cd = ConcatFact::combine(cf(s("c")), cf(s("d")));
        assert_eq!(ConcatFact::combine(ab.clone(), cd).into_fact(), s("abcd"));
        let cde = ConcatFact::combine(ConcatFact::combine(cf(s("c")), cf(s("d"))), cf(s("e")));
        assert_eq!(ConcatFact::combine(ab, cde).into_fact(), s("abcde"));

        // Formatting across all 7 CompileConstant variants, including lone surrogates and NUL.
        assert_eq!(
            compile_constant_to_utf16(&CompileConstant::String(JavaString::from("hi"))),
            JavaString::from("hi")
        );
        assert_eq!(
            compile_constant_to_utf16(&CompileConstant::Primitive(PrimitiveConstant::Char(0xD800))),
            JavaString::from_units(vec![0xD800])
        );
        assert_eq!(
            compile_constant_to_utf16(&CompileConstant::Primitive(PrimitiveConstant::Char(0))),
            JavaString::from_units(vec![0])
        );
        assert_eq!(
            ConcatFact::combine(cf(s("x=")), cf(p(PrimitiveConstant::Boolean(false)))).into_fact(),
            s("x=false")
        );
        assert_eq!(
            ConcatFact::combine(cf(s("n=")), cf(p(PrimitiveConstant::Int(-42)))).into_fact(),
            s("n=-42")
        );
        assert_eq!(
            ConcatFact::combine(cf(s("l=")), cf(p(PrimitiveConstant::Long(i64::MIN)))).into_fact(),
            s("l=-9223372036854775808")
        );
        assert_eq!(
            ConcatFact::combine(
                cf(s("")),
                cf(p(PrimitiveConstant::Float(0.01f32.to_bits())))
            )
            .into_fact(),
            s("0.01")
        );
        assert_eq!(
            ConcatFact::combine(
                cf(s("")),
                cf(p(PrimitiveConstant::Double(1e23f64.to_bits())))
            )
            .into_fact(),
            s("1.0E23")
        );
    }

    #[test]
    fn boolean_flow_composes_code_free_always_and_dynamic_children() {
        let mut exprs = ExprArena::default();
        let mut alloc = |kind| exprs.alloc(kind, Anchor::NONE);
        let cond = alloc(ExprKind::BoolLit(true));
        let left = alloc(ExprKind::BoolLit(false));
        let right = alloc(ExprKind::BoolLit(true));
        let and_expr = alloc(ExprKind::Logical {
            op: LogOp::And,
            left,
            right,
        });
        let or_expr = alloc(ExprKind::Logical {
            op: LogOp::Or,
            left,
            right,
        });
        let not_expr = alloc(ExprKind::Unary {
            op: UnaryOp::Not,
            expr: left,
        });
        let plus_expr = alloc(ExprKind::Unary {
            op: UnaryOp::Plus,
            expr: left,
        });
        let neg_expr = alloc(ExprKind::Unary {
            op: UnaryOp::Neg,
            expr: left,
        });
        let bitnot_expr = alloc(ExprKind::Unary {
            op: UnaryOp::BitNot,
            expr: left,
        });
        let paren_expr = alloc(ExprKind::Paren(left));
        let cond_expr = alloc(ExprKind::Conditional {
            cond,
            then_expr: left,
            else_expr: right,
        });
        let bool_cast = alloc(ExprKind::Cast {
            ty: PrimitiveType::Boolean,
            expr: left,
        });
        let int_cast = alloc(ExprKind::Cast {
            ty: PrimitiveType::Int,
            expr: left,
        });

        let bool_ty: SourceType = PrimitiveType::Boolean.into();
        let int_ty: SourceType = PrimitiveType::Int.into();

        let eval = |expr, ty: SourceType, c, l, r| {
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
                    bool_ty,
                    Some(PrimitiveConstant::Boolean(constant)),
                    &|_| panic!("constant should not query children")
                ),
                BooleanFlow::CodeFree(constant),
            );
            assert_eq!(
                eval_boolean_flow(
                    &exprs,
                    bool_cast,
                    bool_ty,
                    Some(PrimitiveConstant::Boolean(constant)),
                    &|_| panic!("constant cast should not query children")
                ),
                BooleanFlow::CodeFree(constant),
            );
        }
        assert_eq!(
            eval(
                int_cast,
                int_ty,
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
                int_ty,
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
                    bool_ty,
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
                        int_ty,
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
                    bool_ty,
                    BooleanFlow::Dynamic,
                    flow,
                    BooleanFlow::Dynamic
                ),
                flow
            );
            assert_eq!(
                eval(
                    bool_cast,
                    bool_ty,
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
                    eval(and_expr, bool_ty, BooleanFlow::Dynamic, l, r),
                    expected_and,
                    "And({l:?}, {r:?})"
                );

                let expected_or =
                    from_semantics((l_cf && (!l_f || r_cf), l_t || (l_f && r_t), l_f && r_f));
                assert_eq!(
                    eval(or_expr, bool_ty, BooleanFlow::Dynamic, l, r),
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
                        eval(cond_expr, bool_ty, c_flow, t_flow, e_flow),
                        expected,
                        "Cond({c_flow:?}, {t_flow:?}, {e_flow:?})"
                    );
                }
            }
        }
    }
}
