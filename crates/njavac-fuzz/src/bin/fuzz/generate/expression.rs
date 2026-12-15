use super::{BoolMode, CAPS, Gen};
use crate::model::{BinOp, CmpOp, FExpr, FExprKind, LogOp, Ty, Val};
use Ty::*;

pub(super) const NUMERIC: [Ty; 7] = [Int, Long, Float, Double, Byte, Short, Char];
pub(super) const INTEGRAL: [Ty; 5] = [Int, Long, Byte, Short, Char];
const INT_FAMILY: [Ty; 4] = [Int, Byte, Short, Char];
const INT_EDGES: [i32; 30] = [
    -1,
    0,
    1,
    2,
    3,
    4,
    5,
    6,
    -2,
    10,
    -10,
    100,
    7,
    127,
    128,
    129,
    -128,
    -129,
    255,
    256,
    32767,
    32768,
    -32768,
    -32769,
    65535,
    65536,
    i32::MAX,
    i32::MIN,
    i32::MAX - 1,
    i32::MIN + 1,
];
const LONG_EDGES: [i64; 20] = [
    -1,
    0,
    1,
    2,
    3,
    -2,
    10,
    100,
    127,
    128,
    255,
    256,
    i32::MAX as i64,
    i32::MAX as i64 + 1,
    i32::MIN as i64,
    i32::MIN as i64 - 1,
    i64::MAX,
    i64::MIN,
    i64::MAX - 1,
    i64::MIN + 1,
];
const FLOAT_POOL: [f32; 14] = [
    0.0,
    1.0,
    2.0,
    3.0,
    0.5,
    0.25,
    10.0,
    100.0,
    -1.0,
    -1.5,
    f32::NAN,
    f32::INFINITY,
    f32::NEG_INFINITY,
    -0.0,
];
const DOUBLE_POOL: [f64; 14] = [
    0.0,
    1.0,
    2.0,
    3.0,
    0.5,
    0.25,
    10.0,
    100.0,
    -1.0,
    -1.5,
    f64::NAN,
    f64::INFINITY,
    f64::NEG_INFINITY,
    -0.0,
];
const CHAR_POOL: [u16; 16] = [
    0, 1, 32, 48, 65, 97, 126, 127, 128, 255, 256, 1000, 32767, 32768, 65534, 65535,
];
const BYTE_LIT: [i32; 11] = [-128, -127, -1, 0, 1, 2, 63, 64, 100, 126, 127];
const SHORT_LIT: [i32; 12] = [
    -32768, -129, -128, -1, 0, 1, 127, 128, 255, 256, 32766, 32767,
];

const SPELLED_FLOATS: [(&str, f32); 9] = [
    ("0.0f", 0.0),
    ("-0.0F", -0.0),
    ("1.f", 1.0),
    (".5F", 0.5),
    ("1_2.5f", 12.5),
    ("1.25e+2F", 125.0),
    ("1_0.0E-1f", 1.0),
    ("3.25e0F", 3.25),
    ("6_4E+1f", 640.0),
];

const SPELLED_DOUBLES: [(&str, f64); 10] = [
    ("0.0", 0.0),
    ("-0.0D", -0.0),
    ("1.", 1.0),
    (".5d", 0.5),
    ("1_2.5D", 12.5),
    ("1.25e+2", 125.0),
    ("1_0.0E-1d", 1.0),
    ("3.25e0D", 3.25),
    ("6_4E+1", 640.0),
    ("2.5e-1d", 0.25),
];

const SIMPLE_CHARS: [(&str, u16); 10] = [
    ("'\\t'", 0x09),
    ("'\\n'", 0x0a),
    ("'\\r'", 0x0d),
    ("'\\\"'", 0x22),
    ("'\\\''", 0x27),
    ("'\\\\'", 0x5c),
    ("'\\b'", 0x08),
    ("'\\f'", 0x0c),
    ("'\\s'", 0x20),
    ("'\\0'", 0x00),
];

const OCTAL_CHARS: [(&str, u16); 6] = [
    ("'\\1'", 1),
    ("'\\7'", 7),
    ("'\\40'", 32),
    ("'\\101'", 65),
    ("'\\141'", 97),
    ("'\\377'", 255),
];

const UNICODE_CHARS: [(&str, u16); 6] = [
    ("'\\uuuu0041'", 0x0041),
    ("'\\uu007e'", 0x007e),
    ("'\\uuu00a9'", 0x00a9),
    ("'\\u03a9'", 0x03a9),
    ("'\\uu20ac'", 0x20ac),
    ("'\\uuuffff'", 0xffff),
];

const DIRECT_CHARS: [(&str, u16); 6] = [
    ("'A'", 65),
    ("'z'", 122),
    ("'7'", 55),
    ("' '", 32),
    ("'$'", 36),
    ("'~'", 126),
];

impl Gen {
    pub(super) fn implicit_narrowing_expr(&mut self, target: Ty) -> Option<FExpr> {
        let values: &[i32] = match target {
            Byte => &[-128, -1, 0, 1, 127],
            Short => &[-32768, -129, -128, 0, 127, 128, 32767],
            Char => &[0, 1, 127, 128, 255, 256, 32768, 65535],
            Int | Long | Float | Double | Boolean => return None,
        };
        if !self.rng.ratio(1, 5) {
            return None;
        }

        let wanted = *self.rng.pick(values);
        let depth = 2 + self.rng.below(4);
        let (inner, value) = self.int_constant_expr(depth);
        let expr = FExpr::Bin(
            BinOp::BXor,
            Box::new(inner),
            Box::new(FExpr::Lit(Val::I(value ^ wanted))),
        );
        let modeled = eval_int_constant(&expr).expect("generated legal int constant expression");
        assert_eq!(modeled, wanted, "implicit-narrowing model drifted");
        assert!(target_range(target).contains(&modeled));
        Some(expr)
    }

    fn int_constant_expr(&mut self, depth: usize) -> (FExpr, i32) {
        if depth == 0 || self.rng.ratio(1, 5) {
            let value = *self.rng.pick(&INT_EDGES);
            return (FExpr::Lit(Val::I(value)), value);
        }

        match self.rng.below(14) {
            0..=8 => {
                let op = *self.rng.pick(&[
                    BinOp::Add,
                    BinOp::Sub,
                    BinOp::Mul,
                    BinOp::Div,
                    BinOp::Rem,
                    BinOp::BAnd,
                    BinOp::BOr,
                    BinOp::BXor,
                    BinOp::Shl,
                    BinOp::Shr,
                    BinOp::Ushr,
                ]);
                let (left, left_value) = self.int_constant_expr(depth - 1);
                let (mut right, mut right_value) = self.int_constant_expr(depth - 1);
                if matches!(op, BinOp::Div | BinOp::Rem) && right_value == 0 {
                    right_value = 1;
                    right = FExpr::Lit(Val::I(1));
                }
                let expr = FExpr::Bin(op, Box::new(left), Box::new(right));
                let value = eval_int_bin(op, left_value, right_value);
                (expr, value)
            }
            9 => {
                let (inner, value) = self.int_constant_expr(depth - 1);
                (FExpr::Neg(Box::new(inner)), value.wrapping_neg())
            }
            10 => {
                let (inner, value) = self.int_constant_expr(depth - 1);
                (FExpr::BitNot(Box::new(inner)), !value)
            }
            11 | 12 => {
                let (inner, value) = self.int_constant_expr(depth - 1);
                let ty = *self.rng.pick(&[Byte, Short, Char, Int]);
                let value = cast_int_constant(ty, value);
                (FExpr::Cast(ty, Box::new(inner)), value)
            }
            _ => {
                let (inner, value) = self.int_constant_expr(depth - 1);
                (FExpr::Paren(Box::new(inner)), value)
            }
        }
    }

    pub(super) fn assignment_source(&mut self, target: Ty) -> Ty {
        let widening_sources: &[Ty] = match target {
            Short => &[Byte],
            Int => &[Byte, Short, Char],
            Long => &[Byte, Short, Char, Int],
            Float => &[Byte, Short, Char, Int, Long],
            Double => &[Byte, Short, Char, Int, Long, Float],
            Boolean | Byte | Char => &[],
        };
        if widening_sources.is_empty() || !self.rng.ratio(1, 3) {
            target
        } else {
            *self.rng.pick(widening_sources)
        }
    }

    fn numeric_upto(&mut self, r: u8) -> Ty {
        let opts: Vec<Ty> = NUMERIC.iter().copied().filter(|t| t.prank() <= r).collect();
        *self.rng.pick(&opts)
    }

    pub(super) fn local_of(&mut self, env: &[Ty], pred: impl Fn(Ty) -> bool) -> Option<usize> {
        let ids: Vec<usize> = env
            .iter()
            .enumerate()
            .filter(|(_, t)| pred(**t))
            .map(|(i, _)| i)
            .collect();
        if ids.is_empty() {
            None
        } else {
            Some(*self.rng.pick(&ids))
        }
    }

    pub(super) fn expr(
        &mut self,
        env: &[Ty],
        target: Ty,
        mode: BoolMode,
        budget: &mut i32,
    ) -> FExpr {
        *budget -= 1;
        if target == Boolean {
            return self.bool_expr(env, mode, budget);
        }
        // Early-leaf probability, not the budget, is what bounds tree depth: a
        // per-node bail chance of `p` caps expected depth near `1/p` however large
        // the budget is. Keep it low enough that a large budget is actually spent
        // on depth, since promotion, folding, and narrowing interact only once
        // several operators nest.
        if *budget <= 0 || self.rng.ratio(1, 5) {
            return self.leaf(env, target);
        }
        match target {
            Byte | Short | Char => {
                let src = *self.rng.pick(&NUMERIC);
                FExpr::Cast(
                    target,
                    Box::new(self.expr(env, src, BoolMode::Value, budget)),
                )
            }
            Int | Long | Float | Double => self.numeric_compound(env, target, budget),
            Boolean => unreachable!(),
        }
    }

    fn numeric_compound(&mut self, env: &[Ty], target: Ty, budget: &mut i32) -> FExpr {
        let integral = target.is_integral();
        enum Form {
            Arith(BinOp),
            DivRem(BinOp),
            Shift(BinOp),
            Neg,
            BitNot,
            Cast,
        }
        let mut forms = vec![
            Form::Arith(BinOp::Add),
            Form::Arith(BinOp::Sub),
            Form::Arith(BinOp::Mul),
            Form::DivRem(BinOp::Div),
            Form::DivRem(BinOp::Rem),
            Form::Neg,
            Form::Cast,
        ];
        if integral {
            forms.push(Form::Arith(BinOp::BAnd));
            forms.push(Form::Arith(BinOp::BOr));
            forms.push(Form::Arith(BinOp::BXor));
            forms.push(Form::Shift(BinOp::Shl));
            forms.push(Form::Shift(BinOp::Shr));
            forms.push(Form::Shift(BinOp::Ushr));
            forms.push(Form::BitNot);
        }
        let idx = self.rng.below(forms.len());
        match &forms[idx] {
            Form::Arith(op) => {
                let (left, right) = if target == Int {
                    (*self.rng.pick(&INT_FAMILY), *self.rng.pick(&INT_FAMILY))
                } else {
                    (target, self.numeric_upto(target.prank()))
                };
                let (a, b) = if self.rng.boolean() {
                    (
                        self.expr(env, left, BoolMode::Value, budget),
                        self.expr(env, right, BoolMode::Value, budget),
                    )
                } else {
                    (
                        self.expr(env, right, BoolMode::Value, budget),
                        self.expr(env, left, BoolMode::Value, budget),
                    )
                };
                FExpr::Bin(*op, Box::new(a), Box::new(b))
            }
            Form::DivRem(op) => {
                let left = if target == Int {
                    *self.rng.pick(&INT_FAMILY)
                } else {
                    target
                };
                let a = self.expr(env, left, BoolMode::Value, budget);
                let b = if integral {
                    self.divisor(env, target)
                } else {
                    let other = self.numeric_upto(target.prank());
                    self.expr(env, other, BoolMode::Value, budget)
                };
                FExpr::Bin(*op, Box::new(a), Box::new(b))
            }
            Form::Shift(op) => {
                let left = if target == Int {
                    *self.rng.pick(&INT_FAMILY)
                } else {
                    target
                };
                let a = self.expr(env, left, BoolMode::Value, budget);
                let amt_ty = *self.rng.pick(&INTEGRAL);
                let b = self.expr(env, amt_ty, BoolMode::Value, budget);
                FExpr::Bin(*op, Box::new(a), Box::new(b))
            }
            Form::Neg => {
                let operand = if target == Int {
                    *self.rng.pick(&INT_FAMILY)
                } else {
                    target
                };
                FExpr::Neg(Box::new(self.expr(env, operand, BoolMode::Value, budget)))
            }
            Form::BitNot => {
                let operand = if target == Int {
                    *self.rng.pick(&INT_FAMILY)
                } else {
                    target
                };
                FExpr::BitNot(Box::new(self.expr(env, operand, BoolMode::Value, budget)))
            }
            Form::Cast => {
                let src = *self.rng.pick(&NUMERIC);
                FExpr::Cast(
                    target,
                    Box::new(self.expr(env, src, BoolMode::Value, budget)),
                )
            }
        }
    }

    fn divisor(&mut self, env: &[Ty], target: Ty) -> FExpr {
        let r = target.prank();
        if self.rng.ratio(2, 3)
            && let Some(idx) = self.local_of(env, |t| t.is_integral() && t.prank() <= r)
        {
            return FExpr::Local(idx, env[idx]);
        }
        let nz: Vec<i32> = INT_EDGES.iter().copied().filter(|&v| v != 0).collect();
        FExpr::Lit(Val::I(*self.rng.pick(&nz)))
    }

    fn bool_expr(&mut self, env: &[Ty], mode: BoolMode, budget: &mut i32) -> FExpr {
        let value_leaf = |g: &mut Gen| -> FExpr {
            if let Some(idx) = g.local_of(env, |t| t == Boolean) {
                if g.rng.boolean() {
                    return FExpr::Local(idx, Boolean);
                }
            }
            FExpr::Lit(Val::Bool(g.rng.boolean()))
        };
        if *budget <= 0 {
            return value_leaf(self);
        }
        if mode == BoolMode::Value {
            if self.rng.ratio(2, 5) {
                let op = *self.rng.pick(&[BinOp::BAnd, BinOp::BOr, BinOp::BXor]);
                let a = self.bool_expr(env, BoolMode::Value, budget);
                let b = self.bool_expr(env, BoolMode::Value, budget);
                return FExpr::Bin(op, Box::new(a), Box::new(b));
            }
            return value_leaf(self);
        }
        match self.rng.below(if CAPS.boolean_boundaries { 8 } else { 6 }) {
            0 | 1 => self.cmp_expr(env, budget),
            2 => {
                let op = *self.rng.pick(&[LogOp::And, LogOp::Or]);
                let a = self.bool_expr(env, BoolMode::Branch, budget);
                let b = self.bool_expr(env, BoolMode::Branch, budget);
                FExpr::Logic(op, Box::new(a), Box::new(b))
            }
            3 => FExpr::Not(Box::new(self.bool_expr(env, BoolMode::Branch, budget))),
            4 => {
                let op = *self.rng.pick(&[BinOp::BAnd, BinOp::BOr, BinOp::BXor]);
                let left_mode = if self.rng.ratio(1, 3) {
                    BoolMode::Branch
                } else {
                    BoolMode::Value
                };
                let a = self.bool_expr(env, left_mode, budget);
                let b = self.bool_expr(env, BoolMode::Value, budget);
                FExpr::Bin(op, Box::new(a), Box::new(b))
            }
            5 if CAPS.boolean_boundaries => FExpr::Cast(
                Boolean,
                Box::new(self.bool_expr(env, BoolMode::Branch, budget)),
            ),
            6 if CAPS.boolean_boundaries => {
                FExpr::Paren(Box::new(self.bool_expr(env, BoolMode::Branch, budget)))
            }
            _ => value_leaf(self),
        }
    }

    fn cmp_expr(&mut self, env: &[Ty], budget: &mut i32) -> FExpr {
        let op = *self.rng.pick(&[
            CmpOp::Lt,
            CmpOp::Le,
            CmpOp::Gt,
            CmpOp::Ge,
            CmpOp::Eq,
            CmpOp::Ne,
        ]);
        if !op.is_order() && self.rng.ratio(1, 3) {
            let left_mode = if self.rng.ratio(1, 3) {
                BoolMode::Branch
            } else {
                BoolMode::Value
            };
            let a = self.bool_expr(env, left_mode, budget);
            let b = self.bool_expr(env, BoolMode::Value, budget);
            return FExpr::Cmp(op, Box::new(a), Box::new(b));
        }
        let ct = *self.rng.pick(&NUMERIC);
        let other = self.numeric_upto(ct.prank());
        let (left, right) = if self.rng.boolean() {
            (ct, other)
        } else {
            (other, ct)
        };
        let a = self.expr(env, left, BoolMode::Value, budget);
        let b = self.expr(env, right, BoolMode::Value, budget);
        FExpr::Cmp(op, Box::new(a), Box::new(b))
    }

    fn leaf(&mut self, env: &[Ty], target: Ty) -> FExpr {
        if let Some(idx) = self.local_of(env, |t| t == target) {
            if self.rng.boolean() {
                return FExpr::Local(idx, target);
            }
        }
        match target {
            Int => FExpr::Lit(self.int_literal()),
            Long => FExpr::Lit(self.long_literal()),
            Float => FExpr::Lit(self.float_literal()),
            Double => FExpr::Lit(self.double_literal()),
            Boolean => FExpr::Lit(Val::Bool(self.rng.boolean())),
            Char => FExpr::Lit(self.char_literal()),
            Byte => {
                let value = *self.rng.pick(&BYTE_LIT);
                FExpr::Cast(Byte, Box::new(FExpr::Lit(self.spelled_int(value))))
            }
            Short => {
                let value = *self.rng.pick(&SHORT_LIT);
                FExpr::Cast(Short, Box::new(FExpr::Lit(self.spelled_int(value))))
            }
        }
    }

    fn int_literal(&mut self) -> Val {
        let value = *self.rng.pick(&INT_EDGES);
        if self.rng.ratio(1, 5) {
            Val::I(value)
        } else {
            self.spelled_int(value)
        }
    }

    fn spelled_int(&mut self, value: i32) -> Val {
        let token = match self.rng.below(4) {
            0 => self.signed_decimal(value),
            1 => self.radix_token(u64::from(value as u32), 16),
            2 => self.radix_token(u64::from(value as u32), 8),
            _ => self.radix_token(u64::from(value as u32), 2),
        };
        Val::SpelledI { token, value }
    }

    fn long_literal(&mut self) -> Val {
        let value = *self.rng.pick(&LONG_EDGES);
        if self.rng.ratio(1, 5) {
            return Val::L(value);
        }
        let suffix = if self.rng.boolean() { 'L' } else { 'l' };
        let mut token = match self.rng.below(4) {
            0 => self.signed_decimal(value),
            1 => self.radix_token(value as u64, 16),
            2 => self.radix_token(value as u64, 8),
            _ => self.radix_token(value as u64, 2),
        };
        token.push(suffix);
        Val::SpelledL { token, value }
    }

    fn signed_decimal(&mut self, value: impl Into<i128>) -> String {
        let value = value.into();
        let negative = value < 0;
        let digits = value.unsigned_abs().to_string();
        let digits = self.maybe_underscore(&digits);
        if negative {
            format!("-{digits}")
        } else {
            digits
        }
    }

    fn radix_token(&mut self, bits: u64, radix: u32) -> String {
        let mut digits = match radix {
            16 if self.rng.boolean() => format!("{bits:X}"),
            16 => format!("{bits:x}"),
            8 => format!("{bits:o}"),
            2 => format!("{bits:b}"),
            _ => unreachable!(),
        };
        digits = self.maybe_underscore(&digits);
        match radix {
            16 => format!("0{}{digits}", if self.rng.boolean() { 'X' } else { 'x' }),
            8 => format!("0{digits}"),
            2 => format!("0{}{digits}", if self.rng.boolean() { 'B' } else { 'b' }),
            _ => unreachable!(),
        }
    }

    fn maybe_underscore(&mut self, digits: &str) -> String {
        if digits.len() < 2 || !self.rng.boolean() {
            return digits.to_string();
        }
        let group = 2 + self.rng.below(3);
        let mut out = String::with_capacity(digits.len() + digits.len() / group);
        for (index, ch) in digits.chars().enumerate() {
            if index != 0 && (digits.len() - index) % group == 0 {
                out.push('_');
            }
            out.push(ch);
        }
        out
    }

    fn float_literal(&mut self) -> Val {
        if self.rng.ratio(3, 4) {
            let &(token, value) = self.rng.pick(&SPELLED_FLOATS);
            Val::SpelledF {
                token: token.to_string(),
                bits: value.to_bits(),
            }
        } else {
            Val::F(self.rng.pick(&FLOAT_POOL).to_bits())
        }
    }

    fn double_literal(&mut self) -> Val {
        if self.rng.ratio(3, 4) {
            let &(token, value) = self.rng.pick(&SPELLED_DOUBLES);
            Val::SpelledD {
                token: token.to_string(),
                bits: value.to_bits(),
            }
        } else {
            Val::D(self.rng.pick(&DOUBLE_POOL).to_bits())
        }
    }

    fn char_literal(&mut self) -> Val {
        if self.rng.ratio(1, 5) {
            return Val::C(*self.rng.pick(&CHAR_POOL));
        }
        let &(token, value) = match self.rng.below(4) {
            0 => self.rng.pick(&SIMPLE_CHARS),
            1 => self.rng.pick(&OCTAL_CHARS),
            2 => self.rng.pick(&UNICODE_CHARS),
            _ => self.rng.pick(&DIRECT_CHARS),
        };
        Val::SpelledC {
            token: token.to_string(),
            value,
        }
    }

    /// Node allowance for one generated expression tree. The distribution is
    /// deliberately bimodal: most trees stay small enough to keep programs
    /// readable and the run fast, while a minority are large enough to stack
    /// several promotions, casts, and folds in one expression. A single uniform
    /// range cannot do both, because widening it enough to reach deep trees also
    /// removes the cheap cases that make a run cover many programs.
    pub(super) fn fresh_budget(&mut self) -> i32 {
        if self.rng.ratio(1, 6) {
            18 + self.rng.below(19) as i32
        } else {
            6 + self.rng.below(12) as i32
        }
    }
}

fn target_range(target: Ty) -> std::ops::RangeInclusive<i32> {
    match target {
        Byte => i32::from(i8::MIN)..=i32::from(i8::MAX),
        Short => i32::from(i16::MIN)..=i32::from(i16::MAX),
        Char => 0..=i32::from(u16::MAX),
        _ => unreachable!("only sub-int targets narrow implicitly"),
    }
}

fn cast_int_constant(ty: Ty, value: i32) -> i32 {
    match ty {
        Byte => i32::from(value as i8),
        Short => i32::from(value as i16),
        Char => i32::from(value as u16),
        Int => value,
        _ => unreachable!("non-int-family cast in int constant generator"),
    }
}

fn eval_int_bin(op: BinOp, left: i32, right: i32) -> i32 {
    match op {
        BinOp::Add => left.wrapping_add(right),
        BinOp::Sub => left.wrapping_sub(right),
        BinOp::Mul => left.wrapping_mul(right),
        BinOp::Div => left.wrapping_div(right),
        BinOp::Rem => left.wrapping_rem(right),
        BinOp::BAnd => left & right,
        BinOp::BOr => left | right,
        BinOp::BXor => left ^ right,
        BinOp::Shl => left.wrapping_shl((right & 0x1f) as u32),
        BinOp::Shr => left.wrapping_shr((right & 0x1f) as u32),
        BinOp::Ushr => ((left as u32) >> (right & 0x1f)) as i32,
    }
}

fn eval_int_constant(expr: &FExpr) -> Option<i32> {
    match expr.kind() {
        FExprKind::Lit(Val::I(value) | Val::SpelledI { value, .. }) => Some(*value),
        FExprKind::Neg(inner) => Some(eval_int_constant(inner)?.wrapping_neg()),
        FExprKind::BitNot(inner) => Some(!eval_int_constant(inner)?),
        FExprKind::Paren(inner) => eval_int_constant(inner),
        FExprKind::Cast(ty @ (Byte | Short | Char | Int), inner) => {
            Some(cast_int_constant(*ty, eval_int_constant(inner)?))
        }
        FExprKind::Bin(op, left, right) => {
            let left = eval_int_constant(left)?;
            let right = eval_int_constant(right)?;
            if matches!(op, BinOp::Div | BinOp::Rem) && right == 0 {
                None
            } else {
                Some(eval_int_bin(*op, left, right))
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::Rng;

    #[test]
    fn assignment_sources_cover_only_java_widening_pairs() {
        let cases: &[(Ty, &[Ty])] = &[
            (Boolean, &[Boolean]),
            (Byte, &[Byte]),
            (Short, &[Short, Byte]),
            (Char, &[Char]),
            (Int, &[Int, Byte, Short, Char]),
            (Long, &[Long, Byte, Short, Char, Int]),
            (Float, &[Float, Byte, Short, Char, Int, Long]),
            (Double, &[Double, Byte, Short, Char, Int, Long, Float]),
        ];
        let mut generator = Gen {
            rng: Rng::new(0x243F_6A88_85A3_08D3),
        };

        for (target, expected) in cases {
            let mut seen = Vec::new();
            for _ in 0..4096 {
                let source = generator.assignment_source(*target);
                assert!(
                    expected.contains(&source),
                    "{source:?} must not widen to {target:?}"
                );
                if !seen.contains(&source) {
                    seen.push(source);
                }
            }
            assert_eq!(seen.len(), expected.len(), "missing source for {target:?}");
        }
    }

    #[test]
    fn implicit_narrowing_stays_inside_target_ranges() {
        let mut generator = Gen {
            rng: Rng::new(0x1319_8A2E_0370_7344),
        };
        let mut seen_targets = [false; 3];
        let mut seen_binary = [false; 11];
        let mut seen_neg = false;
        let mut seen_complement = false;
        let mut seen_cast = false;
        let mut seen_nested_cast = false;
        for _ in 0..4096 {
            for (index, target) in [Byte, Short, Char].into_iter().enumerate() {
                let Some(expr) = generator.implicit_narrowing_expr(target) else {
                    continue;
                };
                seen_targets[index] = true;
                let value =
                    eval_int_constant(&expr).expect("generated expression must be constant");
                assert!(
                    target_range(target).contains(&value),
                    "{value} does not narrow implicitly to {target:?}"
                );
                inspect_constant_forms(
                    &expr,
                    false,
                    &mut seen_binary,
                    &mut seen_neg,
                    &mut seen_complement,
                    &mut seen_cast,
                    &mut seen_nested_cast,
                );
            }
        }
        assert_eq!(seen_targets, [true; 3]);
        assert_eq!(seen_binary, [true; 11]);
        assert!(seen_neg);
        assert!(seen_complement);
        assert!(seen_cast);
        assert!(seen_nested_cast);
        assert!(generator.implicit_narrowing_expr(Boolean).is_none());
        assert!(generator.implicit_narrowing_expr(Int).is_none());
        assert!(generator.implicit_narrowing_expr(Long).is_none());
        assert!(generator.implicit_narrowing_expr(Float).is_none());
        assert!(generator.implicit_narrowing_expr(Double).is_none());
    }

    fn inspect_constant_forms(
        expr: &FExpr,
        parent_is_cast: bool,
        binary: &mut [bool; 11],
        neg: &mut bool,
        complement: &mut bool,
        cast: &mut bool,
        nested_cast: &mut bool,
    ) {
        match expr.kind() {
            FExprKind::Bin(op, left, right) => {
                let index = match op {
                    BinOp::Add => 0,
                    BinOp::Sub => 1,
                    BinOp::Mul => 2,
                    BinOp::Div => 3,
                    BinOp::Rem => 4,
                    BinOp::BAnd => 5,
                    BinOp::BOr => 6,
                    BinOp::BXor => 7,
                    BinOp::Shl => 8,
                    BinOp::Shr => 9,
                    BinOp::Ushr => 10,
                };
                binary[index] = true;
                inspect_constant_forms(left, false, binary, neg, complement, cast, nested_cast);
                inspect_constant_forms(right, false, binary, neg, complement, cast, nested_cast);
            }
            FExprKind::Neg(inner) => {
                *neg = true;
                inspect_constant_forms(inner, false, binary, neg, complement, cast, nested_cast);
            }
            FExprKind::BitNot(inner) => {
                *complement = true;
                inspect_constant_forms(inner, false, binary, neg, complement, cast, nested_cast);
            }
            FExprKind::Cast(_, inner) => {
                *cast = true;
                *nested_cast |= parent_is_cast || matches!(inner.kind(), FExprKind::Cast(..));
                inspect_constant_forms(inner, true, binary, neg, complement, cast, nested_cast);
            }
            FExprKind::Paren(inner) => {
                inspect_constant_forms(
                    inner,
                    parent_is_cast,
                    binary,
                    neg,
                    complement,
                    cast,
                    nested_cast,
                );
            }
            FExprKind::Lit(_) => {}
            _ => panic!("implicit narrowing stopped producing a legal int constant expression"),
        }
    }

    #[test]
    fn random_primitive_spellings_cover_the_audited_families() {
        let mut generator = Gen {
            rng: Rng::new(0x082E_FA98_EC4E_6C89),
        };
        let mut int_radices = [false; 4];
        let mut int_underscore = false;
        let mut int_upper_prefix = false;
        let mut int_negative_bits = false;
        let mut long_suffixes = [false; 2];
        let mut float_forms = [false; 5];
        let mut char_forms = [false; 4];
        let mut canonical_float_special = false;

        for _ in 0..8192 {
            if let Val::SpelledI { token, value } = generator.int_literal() {
                assert_eq!(parse_spelled_int(&token), i64::from(value));
                mark_integer_token(
                    &token,
                    &mut int_radices,
                    &mut int_underscore,
                    &mut int_upper_prefix,
                );
                int_negative_bits |= value < 0 && !token.starts_with('-');
            }
            if let Val::SpelledL { token, value } = generator.long_literal() {
                assert_eq!(parse_spelled_long(&token), i128::from(value));
                long_suffixes[usize::from(token.ends_with('l'))] = true;
            }
            match generator.float_literal() {
                Val::SpelledF { token, bits } => {
                    let expected = SPELLED_FLOATS
                        .iter()
                        .find(|(candidate, _)| *candidate == token)
                        .unwrap()
                        .1;
                    assert_eq!(bits, expected.to_bits());
                    mark_float_token(&token, &mut float_forms);
                }
                Val::F(bits) => {
                    canonical_float_special |= !f32::from_bits(bits).is_finite();
                }
                _ => unreachable!(),
            }
            if let Val::SpelledD { token, bits } = generator.double_literal() {
                let expected = SPELLED_DOUBLES
                    .iter()
                    .find(|(candidate, _)| *candidate == token)
                    .unwrap()
                    .1;
                assert_eq!(bits, expected.to_bits());
                mark_float_token(&token, &mut float_forms);
            }
            if let Val::SpelledC { token, value } = generator.char_literal() {
                let category = if SIMPLE_CHARS
                    .iter()
                    .any(|pair| pair == &(token.as_str(), value))
                {
                    0
                } else if OCTAL_CHARS
                    .iter()
                    .any(|pair| pair == &(token.as_str(), value))
                {
                    1
                } else if UNICODE_CHARS
                    .iter()
                    .any(|pair| pair == &(token.as_str(), value))
                {
                    2
                } else if DIRECT_CHARS
                    .iter()
                    .any(|pair| pair == &(token.as_str(), value))
                {
                    3
                } else {
                    panic!("unaudited character token/value pair: {token} {value}");
                };
                char_forms[category] = true;
            }
        }

        assert_eq!(int_radices, [true; 4]);
        assert!(int_underscore);
        assert!(int_upper_prefix);
        assert!(int_negative_bits);
        assert_eq!(long_suffixes, [true; 2]);
        assert_eq!(float_forms, [true; 5]);
        assert_eq!(char_forms, [true; 4]);
        assert!(canonical_float_special);
    }

    fn mark_integer_token(
        token: &str,
        radices: &mut [bool; 4],
        underscore: &mut bool,
        upper_prefix: &mut bool,
    ) {
        let unsigned = token.strip_prefix('-').unwrap_or(token);
        let radix = if unsigned.starts_with("0x") || unsigned.starts_with("0X") {
            1
        } else if unsigned.starts_with("0b") || unsigned.starts_with("0B") {
            3
        } else if unsigned.len() > 1 && unsigned.starts_with('0') {
            2
        } else {
            0
        };
        radices[radix] = true;
        *underscore |= token.contains('_');
        *upper_prefix |= unsigned.starts_with("0X") || unsigned.starts_with("0B");
    }

    fn mark_float_token(token: &str, forms: &mut [bool; 5]) {
        forms[0] |= token.starts_with('.') || token.starts_with("-.");
        forms[1] |= token.trim_end_matches(['f', 'F', 'd', 'D']).ends_with('.');
        forms[2] |= token.contains('e');
        forms[3] |= token.contains('E');
        forms[4] |= token.contains('_');
    }

    fn parse_spelled_int(token: &str) -> i64 {
        i64::from(parse_integral_magnitude(token) as u32 as i32)
    }

    fn parse_spelled_long(token: &str) -> i128 {
        let token = token.strip_suffix(['L', 'l']).unwrap();
        if token.starts_with('-') || !token.starts_with('0') || token == "0" {
            return token.replace('_', "").parse::<i64>().unwrap().into();
        }
        i128::from(parse_integral_magnitude(token) as i64)
    }

    fn parse_integral_magnitude(token: &str) -> u64 {
        if token.starts_with('-') {
            return token.replace('_', "").parse::<i64>().unwrap() as u64;
        }
        let clean = token.replace('_', "");
        let (digits, radix) = if let Some(digits) = clean
            .strip_prefix("0x")
            .or_else(|| clean.strip_prefix("0X"))
        {
            (digits, 16)
        } else if let Some(digits) = clean
            .strip_prefix("0b")
            .or_else(|| clean.strip_prefix("0B"))
        {
            (digits, 2)
        } else if clean.len() > 1 && clean.starts_with('0') {
            (&clean[1..], 8)
        } else {
            (clean.as_str(), 10)
        };
        u64::from_str_radix(digits, radix).unwrap()
    }

    fn is_branch_value(expr: &FExpr) -> bool {
        match expr.kind() {
            FExprKind::Cmp(..) | FExprKind::Logic(..) | FExprKind::Not(_) => true,
            FExprKind::Paren(inner) | FExprKind::Cast(Boolean, inner) => is_branch_value(inner),
            _ => false,
        }
    }

    #[derive(Default)]
    struct MaterializationSites {
        safe_first_operand: bool,
        unsafe_live_stack: bool,
    }

    fn inspect_operands(
        left: &FExpr,
        right: &FExpr,
        base_live: bool,
        sites: &mut MaterializationSites,
    ) {
        if !base_live && is_branch_value(left) {
            sites.safe_first_operand = true;
        }
        inspect_value(left, base_live, sites);
        inspect_value(right, true, sites);
    }

    fn inspect_value(expr: &FExpr, base_live: bool, sites: &mut MaterializationSites) {
        if is_branch_value(expr) {
            if base_live {
                sites.unsafe_live_stack = true;
            } else {
                inspect_branch(expr, false, sites);
            }
            return;
        }
        match expr.kind() {
            FExprKind::Bin(_, left, right) | FExprKind::Cmp(_, left, right) => {
                inspect_operands(left, right, base_live, sites);
            }
            FExprKind::Neg(inner)
            | FExprKind::BitNot(inner)
            | FExprKind::Paren(inner)
            | FExprKind::Cast(_, inner) => inspect_value(inner, base_live, sites),
            FExprKind::Not(_) | FExprKind::Logic(_, _, _) => {
                unreachable!("branch value handled before value traversal")
            }
            FExprKind::Lit(_) | FExprKind::Local(..) => {}
        }
    }

    fn inspect_branch(expr: &FExpr, base_live: bool, sites: &mut MaterializationSites) {
        match expr.kind() {
            FExprKind::Not(inner) | FExprKind::Paren(inner) => {
                inspect_branch(inner, base_live, sites)
            }
            FExprKind::Cast(Boolean, inner) => inspect_value(inner, base_live, sites),
            FExprKind::Cmp(_, left, right) => {
                inspect_operands(left, right, base_live, sites);
            }
            FExprKind::Logic(_, left, right) => {
                inspect_branch(left, base_live, sites);
                inspect_branch(right, base_live, sites);
            }
            _ => inspect_value(expr, base_live, sites),
        }
    }

    #[test]
    fn branch_mode_reaches_safe_first_operand_materialization() {
        let mut generator = Gen {
            rng: Rng::new(0xA409_3822_299F_31D0),
        };
        let env = [Int, Int, Boolean];
        let mut sites = MaterializationSites::default();
        for _ in 0..4096 {
            let mut budget = generator.fresh_budget();
            let expr = generator.expr(&env, Boolean, BoolMode::Branch, &mut budget);
            inspect_branch(&expr, false, &mut sites);
        }
        assert!(
            sites.safe_first_operand,
            "sample lost safe nested boolean materialization"
        );
        assert!(
            !sites.unsafe_live_stack,
            "sample generated unsupported live-stack boolean materialization"
        );

        let unsafe_right = FExpr::Bin(
            BinOp::BAnd,
            Box::new(FExpr::Lit(Val::Bool(true))),
            Box::new(FExpr::Cmp(
                CmpOp::Eq,
                Box::new(FExpr::Local(0, Int)),
                Box::new(FExpr::Lit(Val::I(0))),
            )),
        );
        let mut unsafe_sites = MaterializationSites::default();
        inspect_branch(&unsafe_right, false, &mut unsafe_sites);
        assert!(
            unsafe_sites.unsafe_live_stack,
            "test model missed a branch-valued right operand"
        );
    }
}
