use std::ops::Range;

use njavac::diagnostic::DiagnosticCode;

use crate::legality::{
    BinaryInput, CellStatus, ComparisonInput, ConversionInput, IllegalReason, LogicalInput,
    UnaryInput, UnaryOp, classify_binary, classify_cast, classify_comparison, classify_logical,
    classify_unary, literal_result, local_result, paren_result,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum Ty {
    Int,
    Long,
    Float,
    Double,
    Boolean,
    Char,
    Byte,
    Short,
}

impl Ty {
    pub(super) const ALL: [Ty; 8] = [
        Ty::Int,
        Ty::Long,
        Ty::Float,
        Ty::Double,
        Ty::Boolean,
        Ty::Char,
        Ty::Byte,
        Ty::Short,
    ];

    pub(super) fn kw(self) -> &'static str {
        match self {
            Ty::Int => "int",
            Ty::Long => "long",
            Ty::Float => "float",
            Ty::Double => "double",
            Ty::Boolean => "boolean",
            Ty::Char => "char",
            Ty::Byte => "byte",
            Ty::Short => "short",
        }
    }

    /// Binary-numeric-promotion rank: the wider wins. Sub-int types all rank as
    /// `int` (0). `boolean` is not numeric (255).
    pub(super) fn prank(self) -> u8 {
        match self {
            Ty::Long => 1,
            Ty::Float => 2,
            Ty::Double => 3,
            Ty::Boolean => 255,
            _ => 0,
        }
    }

    pub(super) fn is_numeric(self) -> bool {
        self != Ty::Boolean
    }

    /// Integral in the Java sense (participates in shift / `~` / integral `%`).
    pub(super) fn is_integral(self) -> bool {
        matches!(self, Ty::Int | Ty::Long | Ty::Byte | Ty::Short | Ty::Char)
    }

    pub(super) fn slot_width(self) -> u16 {
        if matches!(self, Ty::Long | Ty::Double) {
            2
        } else {
            1
        }
    }
}

/// A literal value; its Java type is implied by the variant. Float and double
/// bits preserve generated values such as signed zero and distinct NaN payloads;
/// class-file pooling separately canonicalizes NaNs.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub(super) enum Val {
    I(i32),
    L(i64),
    F(u32),
    D(u64),
    Bool(bool),
    C(u16),
    SpelledI { token: String, value: i32 },
    SpelledL { token: String, value: i64 },
    SpelledF { token: String, bits: u32 },
    SpelledD { token: String, bits: u64 },
    SpelledBool { token: String, value: bool },
    SpelledC { token: String, value: u16 },
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BAnd,
    BOr,
    BXor,
    Shl,
    Shr,
    Ushr,
}

impl BinOp {
    pub(super) const ALL: [BinOp; 11] = [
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
    ];

    pub(super) fn sym(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::BAnd => "&",
            BinOp::BOr => "|",
            BinOp::BXor => "^",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
            BinOp::Ushr => ">>>",
        }
    }

    pub(super) fn is_shift(self) -> bool {
        matches!(self, BinOp::Shl | BinOp::Shr | BinOp::Ushr)
    }

    pub(super) fn is_bitwise(self) -> bool {
        matches!(self, BinOp::BAnd | BinOp::BOr | BinOp::BXor)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum CmpOp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

impl CmpOp {
    pub(super) const ALL: [CmpOp; 6] = [
        CmpOp::Lt,
        CmpOp::Le,
        CmpOp::Gt,
        CmpOp::Ge,
        CmpOp::Eq,
        CmpOp::Ne,
    ];

    pub(super) fn sym(self) -> &'static str {
        match self {
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
            CmpOp::Gt => ">",
            CmpOp::Ge => ">=",
            CmpOp::Eq => "==",
            CmpOp::Ne => "!=",
        }
    }

    pub(super) fn is_order(self) -> bool {
        matches!(self, CmpOp::Lt | CmpOp::Le | CmpOp::Gt | CmpOp::Ge)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum LogOp {
    And,
    Or,
}

impl LogOp {
    pub(super) const ALL: [LogOp; 2] = [LogOp::And, LogOp::Or];
}

#[derive(Clone, Debug)]
pub(super) struct FExpr {
    ty: Ty,
    kind: FExprKind,
}

#[derive(Clone, Debug)]
pub(super) enum FExprKind {
    Lit(Val),
    Local(usize, Ty),
    Neg(Box<FExpr>),
    BitNot(Box<FExpr>),
    Not(Box<FExpr>),
    Paren(Box<FExpr>),
    Cast(Ty, Box<FExpr>),
    Bin(BinOp, Box<FExpr>, Box<FExpr>),
    Cmp(CmpOp, Box<FExpr>, Box<FExpr>),
    Logic(LogOp, Box<FExpr>, Box<FExpr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ExprBuildError {
    pub(super) operation: &'static str,
    pub(super) reason: IllegalReason,
}

impl FExpr {
    pub(super) fn ty(&self) -> Ty {
        self.ty
    }

    pub(super) fn kind(&self) -> &FExprKind {
        &self.kind
    }

    #[allow(non_snake_case)]
    pub(super) fn Lit(value: Val) -> Self {
        let ty = literal_result(&value);
        FExpr {
            ty,
            kind: FExprKind::Lit(value),
        }
    }

    #[allow(non_snake_case)]
    pub(super) fn Local(local: usize, declared_ty: Ty) -> Self {
        FExpr {
            ty: local_result(declared_ty),
            kind: FExprKind::Local(local, declared_ty),
        }
    }

    pub(super) fn try_neg(operand: FExpr) -> Result<Self, ExprBuildError> {
        Self::try_unary(
            "negation",
            UnaryOp::NumericNegation,
            FExprKind::Neg,
            operand,
        )
    }

    #[allow(non_snake_case)]
    pub(super) fn Neg(operand: Box<FExpr>) -> Self {
        Self::try_neg(*operand).expect("illegal fuzzer negation")
    }

    pub(super) fn try_bit_not(operand: FExpr) -> Result<Self, ExprBuildError> {
        Self::try_unary(
            "complement",
            UnaryOp::IntegralComplement,
            FExprKind::BitNot,
            operand,
        )
    }

    #[allow(non_snake_case)]
    pub(super) fn BitNot(operand: Box<FExpr>) -> Self {
        Self::try_bit_not(*operand).expect("illegal fuzzer complement")
    }

    pub(super) fn try_not(operand: FExpr) -> Result<Self, ExprBuildError> {
        Self::try_unary("not", UnaryOp::BooleanNot, FExprKind::Not, operand)
    }

    #[allow(non_snake_case)]
    pub(super) fn Not(operand: Box<FExpr>) -> Self {
        Self::try_not(*operand).expect("illegal fuzzer boolean not")
    }

    fn try_unary(
        operation: &'static str,
        op: UnaryOp,
        kind: fn(Box<FExpr>) -> FExprKind,
        operand: FExpr,
    ) -> Result<Self, ExprBuildError> {
        match classify_unary(UnaryInput {
            op,
            operand: operand.ty(),
        }) {
            CellStatus::Applicable(facts) => Ok(FExpr {
                ty: facts.result,
                kind: kind(Box::new(operand)),
            }),
            CellStatus::Forbidden(reason) => Err(ExprBuildError { operation, reason }),
        }
    }

    #[allow(non_snake_case)]
    pub(super) fn Paren(operand: Box<FExpr>) -> Self {
        FExpr {
            ty: paren_result(operand.ty()),
            kind: FExprKind::Paren(operand),
        }
    }

    pub(super) fn try_cast(target: Ty, operand: FExpr) -> Result<Self, ExprBuildError> {
        match classify_cast(ConversionInput {
            source: operand.ty(),
            target,
        }) {
            CellStatus::Applicable(facts) => Ok(FExpr {
                ty: facts.result,
                kind: FExprKind::Cast(target, Box::new(operand)),
            }),
            CellStatus::Forbidden(reason) => Err(ExprBuildError {
                operation: "cast",
                reason,
            }),
        }
    }

    #[allow(non_snake_case)]
    pub(super) fn Cast(target: Ty, operand: Box<FExpr>) -> Self {
        Self::try_cast(target, *operand).expect("illegal fuzzer cast")
    }

    pub(super) fn try_bin(op: BinOp, left: FExpr, right: FExpr) -> Result<Self, ExprBuildError> {
        match classify_binary(BinaryInput {
            op,
            left: left.ty(),
            right: right.ty(),
        }) {
            CellStatus::Applicable(facts) => Ok(FExpr {
                ty: facts.result,
                kind: FExprKind::Bin(op, Box::new(left), Box::new(right)),
            }),
            CellStatus::Forbidden(reason) => Err(ExprBuildError {
                operation: "binary",
                reason,
            }),
        }
    }

    #[allow(non_snake_case)]
    pub(super) fn Bin(op: BinOp, left: Box<FExpr>, right: Box<FExpr>) -> Self {
        Self::try_bin(op, *left, *right).expect("illegal fuzzer binary expression")
    }

    pub(super) fn try_cmp(op: CmpOp, left: FExpr, right: FExpr) -> Result<Self, ExprBuildError> {
        match classify_comparison(ComparisonInput {
            op,
            left: left.ty(),
            right: right.ty(),
        }) {
            CellStatus::Applicable(facts) => Ok(FExpr {
                ty: facts.result,
                kind: FExprKind::Cmp(op, Box::new(left), Box::new(right)),
            }),
            CellStatus::Forbidden(reason) => Err(ExprBuildError {
                operation: "comparison",
                reason,
            }),
        }
    }

    #[allow(non_snake_case)]
    pub(super) fn Cmp(op: CmpOp, left: Box<FExpr>, right: Box<FExpr>) -> Self {
        Self::try_cmp(op, *left, *right).expect("illegal fuzzer comparison")
    }

    pub(super) fn try_logic(op: LogOp, left: FExpr, right: FExpr) -> Result<Self, ExprBuildError> {
        match classify_logical(LogicalInput {
            op,
            left: left.ty(),
            right: right.ty(),
        }) {
            CellStatus::Applicable(facts) => Ok(FExpr {
                ty: facts.result,
                kind: FExprKind::Logic(op, Box::new(left), Box::new(right)),
            }),
            CellStatus::Forbidden(reason) => Err(ExprBuildError {
                operation: "logical",
                reason,
            }),
        }
    }

    #[allow(non_snake_case)]
    pub(super) fn Logic(op: LogOp, left: Box<FExpr>, right: Box<FExpr>) -> Self {
        Self::try_logic(op, *left, *right).expect("illegal fuzzer logical expression")
    }

    #[cfg(test)]
    pub(super) fn with_stored_ty_for_test(mut self, ty: Ty) -> Self {
        self.ty = ty;
        self
    }

    #[cfg(test)]
    pub(super) fn with_kind_for_test(mut self, kind: FExprKind) -> Self {
        self.kind = kind;
        self
    }
}

#[derive(Clone, Debug)]
pub(super) enum PrintArg {
    Str(StringPrintArg),
    Expr(FExpr),
}

impl PrintArg {
    pub(super) fn string(decoded: impl Into<String>) -> Self {
        PrintArg::Str(StringPrintArg::canonical(decoded))
    }
}

/// A print-only string argument. `literal.token` is retained exactly while
/// `literal.decoded` records the value used by later generation and observation.
#[derive(Clone, Debug)]
pub(super) struct StringPrintArg {
    pub(super) literal: JavaStringLiteral,
    pub(super) parens: usize,
}

impl StringPrintArg {
    pub(super) fn canonical(decoded: impl Into<String>) -> Self {
        let decoded = decoded.into();
        let token = canonical_string_token(&decoded);
        StringPrintArg {
            literal: JavaStringLiteral::new(token, decoded),
            parens: 0,
        }
    }

    #[allow(dead_code)]
    pub(super) fn spelled(
        token: impl Into<String>,
        decoded: impl Into<String>,
        parens: usize,
    ) -> Self {
        StringPrintArg {
            literal: JavaStringLiteral::new(token, decoded),
            parens,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct JavaStringLiteral {
    token: String,
    #[allow(dead_code)]
    decoded: String,
}

impl JavaStringLiteral {
    fn new(token: impl Into<String>, decoded: impl Into<String>) -> Self {
        let token = token.into();
        let decoded = decoded.into();
        assert_eq!(
            decode_string_token(&token),
            Some(decoded.clone()),
            "Java string token does not decode to its modeled value"
        );
        JavaStringLiteral { token, decoded }
    }

    pub(super) fn token(&self) -> &str {
        &self.token
    }

    #[allow(dead_code)]
    pub(super) fn decoded(&self) -> &str {
        &self.decoded
    }
}

fn canonical_string_token(decoded: &str) -> String {
    let mut token = String::from("\"");
    for ch in decoded.chars() {
        match ch {
            '\t' => token.push_str("\\t"),
            '\n' => token.push_str("\\n"),
            '\r' => token.push_str("\\r"),
            '\u{0008}' => token.push_str("\\b"),
            '\u{000c}' => token.push_str("\\f"),
            '"' => token.push_str("\\\""),
            '\'' => token.push_str("\\'"),
            '\\' => token.push_str("\\\\"),
            '\u{0020}'..='\u{007e}' => token.push(ch),
            '\0' => token.push_str("\\0"),
            ch if (ch as u32) <= u16::MAX as u32 => {
                token.push_str(&format!("\\u{:04x}", ch as u32));
            }
            _ => panic!("string value is outside the modeled BMP subset"),
        }
    }
    token.push('"');
    token
}

fn decode_string_token(token: &str) -> Option<String> {
    let inner = token.strip_prefix('"')?.strip_suffix('"')?;
    let bytes = inner.as_bytes();
    let mut decoded = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'"' || byte == b'\n' || byte == b'\r' || !byte.is_ascii() {
            return None;
        }
        if byte != b'\\' {
            decoded.push(byte as char);
            i += 1;
            continue;
        }

        i += 1;
        let escaped = *bytes.get(i)?;
        match escaped {
            b'b' => decoded.push('\u{0008}'),
            b't' => decoded.push('\t'),
            b'n' => decoded.push('\n'),
            b'f' => decoded.push('\u{000c}'),
            b'r' => decoded.push('\r'),
            b'"' => decoded.push('"'),
            b'\'' => decoded.push('\''),
            b'\\' => decoded.push('\\'),
            b's' => decoded.push(' '),
            b'u' => {
                while bytes.get(i) == Some(&b'u') {
                    i += 1;
                }
                let digits = bytes.get(i..i + 4)?;
                if !digits.iter().all(u8::is_ascii_hexdigit) {
                    return None;
                }
                let digits = std::str::from_utf8(digits).ok()?;
                let value = u16::from_str_radix(digits, 16).ok()?;
                let ch = char::from_u32(u32::from(value))?;
                if matches!(ch, '"' | '\\' | '\n' | '\r') {
                    return None;
                }
                decoded.push(ch);
                i += 3;
            }
            b'0'..=b'7' => {
                let max_digits = if escaped <= b'3' { 3 } else { 2 };
                let mut value = u16::from(escaped - b'0');
                let mut digits = 1;
                while digits < max_digits
                    && bytes
                        .get(i + 1)
                        .is_some_and(|next| matches!(next, b'0'..=b'7'))
                {
                    i += 1;
                    value = value * 8 + u16::from(bytes[i] - b'0');
                    digits += 1;
                }
                decoded.push(char::from_u32(u32::from(value))?);
            }
            _ => return None,
        }
        i += 1;
    }
    Some(decoded)
}

#[derive(Clone, Debug)]
pub(super) enum FStmt {
    Decl {
        ty: Ty,
        local: usize,
        init: Option<FExpr>,
    },
    Assign {
        local: usize,
        value: FExpr,
    },
    Compound {
        local: usize,
        op: BinOp,
        value: FExpr,
    },
    IncDec {
        local: usize,
        prefix: bool,
        inc: bool,
    },
    Println(PrintArg),
    If(IfStmt),
}

impl FStmt {
    pub(super) fn braced_if(
        cond: FExpr,
        then_body: Vec<FStmt>,
        else_body: Option<Vec<FStmt>>,
    ) -> Self {
        FStmt::If(IfStmt::new(
            cond,
            IfArm::block(then_body),
            else_body.map(IfArm::block),
        ))
    }
}

#[derive(Clone, Debug)]
pub(super) struct IfArm(IfArmKind);

#[derive(Clone, Debug)]
enum IfArmKind {
    Block(Vec<FStmt>),
    Unbraced(Box<FStmt>),
}

impl IfArm {
    pub(super) fn block(body: Vec<FStmt>) -> Self {
        IfArm(IfArmKind::Block(body))
    }

    pub(super) fn unbraced(stmt: FStmt) -> Self {
        assert!(
            !matches!(stmt, FStmt::Decl { .. }),
            "a declaration cannot be an unbraced if arm"
        );
        IfArm(IfArmKind::Unbraced(Box::new(stmt)))
    }

    #[allow(dead_code)]
    pub(super) fn statements(&self) -> &[FStmt] {
        match &self.0 {
            IfArmKind::Block(body) => body,
            IfArmKind::Unbraced(stmt) => std::slice::from_ref(stmt),
        }
    }

    pub(super) fn block_body(&self) -> Option<&[FStmt]> {
        match &self.0 {
            IfArmKind::Block(body) => Some(body),
            IfArmKind::Unbraced(_) => None,
        }
    }

    pub(super) fn unbraced_stmt(&self) -> Option<&FStmt> {
        match &self.0 {
            IfArmKind::Block(_) => None,
            IfArmKind::Unbraced(stmt) => Some(stmt),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct IfStmt {
    cond: FExpr,
    then_arm: IfArm,
    else_arm: Option<IfArm>,
}

impl IfStmt {
    pub(super) fn new(cond: FExpr, then_arm: IfArm, else_arm: Option<IfArm>) -> Self {
        if else_arm.is_some()
            && matches!(
                then_arm.unbraced_stmt(),
                Some(FStmt::If(inner)) if inner.else_arm.is_none()
            )
        {
            panic!("an outer else would bind to the unbraced nested if");
        }
        IfStmt {
            cond,
            then_arm,
            else_arm,
        }
    }

    pub(super) fn cond(&self) -> &FExpr {
        &self.cond
    }

    pub(super) fn then_arm(&self) -> &IfArm {
        &self.then_arm
    }

    pub(super) fn else_arm(&self) -> Option<&IfArm> {
        self.else_arm.as_ref()
    }
}

/// Whether a program is random input or a guaranteed compiler-peculiarity case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CaseKind {
    Random,
    LongConditionalBoundary,
    LongConditionalFat,
    LongGotoFat,
    MixedLineTerminators,
    IntegralZeroLiteral,
    IntegralZeroLocal,
    ImplicitNarrowingRange,
    UnsupportedWhile,
    UnsupportedBranchLocalDeclaration,
    UnsupportedLiveStackBoolean,
    SemanticObligation,
}

/// The complete executable contract for one generated case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CasePolicy {
    CurrentAcceptance,
    ExpectedUnsupported { code: DiagnosticCode },
    ReferenceNegative { code: DiagnosticCode },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RandomBoundaryFamily {
    WideLocal { target: Ty },
    LdcWidth,
    ModifiedUtf8 { payload_len: u16 },
    SourceLine { executable_line: u16 },
    CodeLength { predicted_len: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RandomMethodProfile {
    Empty,
    Tiny,
    Regular,
}

impl RandomBoundaryFamily {
    pub(super) fn label(self) -> &'static str {
        match self {
            RandomBoundaryFamily::WideLocal { .. } => "wide-local",
            RandomBoundaryFamily::LdcWidth => "ldc-width",
            RandomBoundaryFamily::ModifiedUtf8 { .. } => "modified-utf8-limit",
            RandomBoundaryFamily::SourceLine { .. } => "source-line-limit",
            RandomBoundaryFamily::CodeLength { .. } => "code-length-limit",
        }
    }

    pub(super) fn index(self) -> usize {
        match self {
            RandomBoundaryFamily::WideLocal { .. } => 0,
            RandomBoundaryFamily::LdcWidth => 1,
            RandomBoundaryFamily::ModifiedUtf8 { .. } => 2,
            RandomBoundaryFamily::SourceLine { .. } => 3,
            RandomBoundaryFamily::CodeLength { .. } => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct JavacTaskCase {
    pub(super) policy: CasePolicy,
    pub(super) isolate: bool,
}

pub(super) fn javac_task_ranges(
    cases: impl IntoIterator<Item = JavacTaskCase>,
) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut batch_start = None;
    let mut count = 0;

    for (index, case) in cases.into_iter().enumerate() {
        count = index + 1;
        match case.policy {
            CasePolicy::CurrentAcceptance | CasePolicy::ExpectedUnsupported { .. }
                if !case.isolate =>
            {
                batch_start.get_or_insert(index);
            }
            CasePolicy::CurrentAcceptance
            | CasePolicy::ExpectedUnsupported { .. }
            | CasePolicy::ReferenceNegative { .. } => {
                if let Some(start) = batch_start.take() {
                    ranges.push(start..index);
                }
                ranges.push(index..index + 1);
            }
        }
    }
    if let Some(start) = batch_start {
        ranges.push(start..count);
    }
    ranges
}

impl CaseKind {
    pub(super) fn is_scheduled(self) -> bool {
        !matches!(self, CaseKind::Random | CaseKind::SemanticObligation)
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            CaseKind::Random => "random",
            CaseKind::LongConditionalBoundary => "long-conditional-32767",
            CaseKind::LongConditionalFat => "long-conditional-32768",
            CaseKind::LongGotoFat => "long-goto-32768",
            CaseKind::MixedLineTerminators => "mixed-line-terminators",
            CaseKind::IntegralZeroLiteral => "integral-zero-literal",
            CaseKind::IntegralZeroLocal => "integral-zero-local",
            CaseKind::ImplicitNarrowingRange => "implicit-narrowing-range",
            CaseKind::UnsupportedWhile => "unsupported-while",
            CaseKind::UnsupportedBranchLocalDeclaration => "unsupported-branch-local-declaration",
            CaseKind::UnsupportedLiveStackBoolean => "unsupported-live-stack-boolean",
            CaseKind::SemanticObligation => "semantic-obligation",
        }
    }

    pub(super) fn policy(self) -> CasePolicy {
        match self {
            CaseKind::Random
            | CaseKind::LongConditionalBoundary
            | CaseKind::LongConditionalFat
            | CaseKind::LongGotoFat
            | CaseKind::MixedLineTerminators
            | CaseKind::IntegralZeroLiteral
            | CaseKind::IntegralZeroLocal
            | CaseKind::SemanticObligation => CasePolicy::CurrentAcceptance,
            CaseKind::ImplicitNarrowingRange => CasePolicy::ReferenceNegative {
                code: DiagnosticCode::SemanticError,
            },
            CaseKind::UnsupportedWhile => CasePolicy::ExpectedUnsupported {
                code: DiagnosticCode::UnsupportedSyntax,
            },
            CaseKind::UnsupportedBranchLocalDeclaration => CasePolicy::ExpectedUnsupported {
                code: DiagnosticCode::UnsupportedSemantic,
            },
            CaseKind::UnsupportedLiveStackBoolean => CasePolicy::ExpectedUnsupported {
                code: DiagnosticCode::UnsupportedCodegen,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum LineEnding {
    Lf,
    Cr,
    CrLf,
}

impl LineEnding {
    pub(super) fn token(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::Cr => "\r",
            LineEnding::CrLf => "\r\n",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Indentation {
    FourSpaces,
    TwoSpaces,
    Tabs,
}

impl Indentation {
    pub(super) fn unit(self) -> &'static str {
        match self {
            Indentation::FourSpaces => "    ",
            Indentation::TwoSpaces => "  ",
            Indentation::Tabs => "\t",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum BracePlacement {
    SameLine,
    NextLine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum StatementLeadingTrivia {
    None,
    Space,
    BlockComment,
    LineComment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum TokenSeparator {
    Space,
    BlockComment,
}

impl TokenSeparator {
    pub(super) fn token(self) -> &'static str {
        match self {
            TokenSeparator::Space => " ",
            TokenSeparator::BlockComment => "/**/",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum MultilineAssignment {
    SingleLine,
    ValueOnNextLine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum StatementsPerLine {
    One,
    Two,
    Four,
    Unlimited,
}

impl StatementsPerLine {
    pub(super) fn limit(self) -> usize {
        match self {
            StatementsPerLine::One => 1,
            StatementsPerLine::Two => 2,
            StatementsPerLine::Four => 4,
            StatementsPerLine::Unlimited => usize::MAX,
        }
    }
}

/// Reserved deterministic shapes for source-size boundary scenarios. Generation
/// does not select these until their boundary families are added deliberately.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SpecialLayout {
    Ordinary,
    NearLineLimit { executable_line: u16 },
    PackedCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SourceLayout {
    pub(super) line_ending: LineEnding,
    pub(super) indentation: Indentation,
    pub(super) brace_placement: BracePlacement,
    pub(super) statement_leading_trivia: StatementLeadingTrivia,
    pub(super) token_separator: TokenSeparator,
    pub(super) multiline_assignment: MultilineAssignment,
    pub(super) statements_per_line: StatementsPerLine,
    pub(super) special: SpecialLayout,
}

impl Default for SourceLayout {
    fn default() -> Self {
        SourceLayout {
            line_ending: LineEnding::Lf,
            indentation: Indentation::FourSpaces,
            brace_placement: BracePlacement::SameLine,
            statement_leading_trivia: StatementLeadingTrivia::None,
            token_separator: TokenSeparator::Space,
            multiline_assignment: MultilineAssignment::SingleLine,
            statements_per_line: StatementsPerLine::One,
            special: SpecialLayout::Ordinary,
        }
    }
}

/// A whole program: the class/source identity, safe source names, deterministic
/// layout, flat local-type env, and `main` body. `Local(usize)` indexes `locals`.
#[derive(Clone, Debug)]
pub(super) struct Prog {
    pub(super) name: Ident,
    pub(super) kind: CaseKind,
    pub(super) random_boundary: Option<RandomBoundaryFamily>,
    pub(super) random_profile: Option<RandomMethodProfile>,
    pub(super) parameter_name: JavaIdent,
    pub(super) local_prefix: JavaIdent,
    pub(super) layout: SourceLayout,
    /// The flat local-type env in declaration/slot order. Not read after
    /// construction today (render derives everything from `Decl`/`Local`), but the
    /// scope-agnostic flat env is what makes block scope (loops) an env-only change.
    #[allow(dead_code)]
    pub(super) locals: Vec<Ty>,
    pub(super) body: Vec<FStmt>,
}

impl Prog {
    pub(super) fn new(name: Ident, kind: CaseKind, locals: Vec<Ty>, body: Vec<FStmt>) -> Self {
        Prog {
            name,
            kind,
            random_boundary: None,
            random_profile: None,
            parameter_name: JavaIdent::new("args"),
            local_prefix: JavaIdent::new("v"),
            layout: SourceLayout::default(),
            locals,
            body,
        }
    }

    pub(super) fn policy(&self) -> CasePolicy {
        self.kind.policy()
    }

    pub(super) fn javac_task_case(&self) -> JavacTaskCase {
        JavacTaskCase {
            policy: self.policy(),
            isolate: self.random_boundary.is_some(),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct JavaIdent(String);

impl JavaIdent {
    pub(super) fn new(token: impl Into<String>) -> Self {
        let token = token.into();
        assert!(
            is_safe_java_ident(&token),
            "unsafe Java identifier: {token}"
        );
        JavaIdent(token)
    }

    pub(super) fn token(&self) -> &str {
        &self.0
    }
}

pub(super) fn is_safe_java_ident(token: &str) -> bool {
    let mut chars = token.bytes();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() && !matches!(first, b'_' | b'$') {
        return false;
    }
    if !chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'$')) {
        return false;
    }
    !matches!(
        token,
        "_" | "abstract"
            | "assert"
            | "boolean"
            | "break"
            | "byte"
            | "case"
            | "catch"
            | "char"
            | "class"
            | "const"
            | "continue"
            | "default"
            | "do"
            | "double"
            | "else"
            | "enum"
            | "extends"
            | "final"
            | "finally"
            | "float"
            | "for"
            | "goto"
            | "if"
            | "implements"
            | "import"
            | "instanceof"
            | "int"
            | "interface"
            | "long"
            | "native"
            | "new"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "return"
            | "short"
            | "static"
            | "strictfp"
            | "super"
            | "switch"
            | "synchronized"
            | "this"
            | "throw"
            | "throws"
            | "transient"
            | "try"
            | "void"
            | "volatile"
            | "while"
            | "true"
            | "false"
            | "null"
            | "var"
            | "yield"
            | "record"
            | "sealed"
            | "permits"
    )
}

/// THE naming chokepoint. Class name, source filename, and the `source_file`
/// argument to `njavac::compile` are the SAME token.
#[derive(Clone, Debug)]
pub(super) struct Ident {
    pub(super) class: String,
    pub(super) java_file: String,
    pub(super) source_arg: String,
}

impl Ident {
    pub(super) fn from_class_token(class: impl Into<String>) -> Self {
        let class = class.into();
        JavaIdent::new(class.clone());
        let java_file = format!("{class}.java");
        Ident {
            source_arg: java_file.clone(),
            java_file,
            class,
        }
    }
}

pub(super) fn ident(n: u64) -> Ident {
    Ident::from_class_token(format!("Fuzz{n:07}"))
}

#[cfg(test)]
mod tests {
    use njavac::diagnostic::DiagnosticCode;

    use crate::legality::{
        CellStatus, binary_catalog, cast_catalog, comparison_catalog, logical_catalog,
        unary_catalog,
    };

    use super::{
        CasePolicy, FExpr, FStmt, IfArm, IfStmt, JavacTaskCase, PrintArg, Ty, Val,
        javac_task_ranges,
    };

    fn expression(ty: Ty) -> FExpr {
        match ty {
            Ty::Int => FExpr::Lit(Val::I(0)),
            Ty::Long => FExpr::Lit(Val::L(0)),
            Ty::Float => FExpr::Lit(Val::F(0.0f32.to_bits())),
            Ty::Double => FExpr::Lit(Val::D(0.0f64.to_bits())),
            Ty::Boolean => FExpr::Lit(Val::Bool(false)),
            Ty::Char => FExpr::Lit(Val::C(0)),
            Ty::Byte | Ty::Short => FExpr::Cast(ty, Box::new(FExpr::Lit(Val::I(0)))),
        }
    }

    const A: JavacTaskCase = JavacTaskCase {
        policy: CasePolicy::CurrentAcceptance,
        isolate: false,
    };
    const I: JavacTaskCase = JavacTaskCase {
        policy: CasePolicy::CurrentAcceptance,
        isolate: true,
    };
    const U: JavacTaskCase = JavacTaskCase {
        policy: CasePolicy::ExpectedUnsupported {
            code: DiagnosticCode::UnsupportedSyntax,
        },
        isolate: false,
    };
    const N: JavacTaskCase = JavacTaskCase {
        policy: CasePolicy::ReferenceNegative {
            code: DiagnosticCode::SemanticError,
        },
        isolate: false,
    };

    #[test]
    fn javac_tasks_partition_policies_in_order() {
        assert_eq!(javac_task_ranges([]), []);
        assert_eq!(javac_task_ranges([A]), [0..1]);
        assert_eq!(javac_task_ranges([N]), [0..1]);
        assert_eq!(javac_task_ranges([A, A, A]), [0..3]);
        assert_eq!(javac_task_ranges([A, U, A]), [0..3]);
        assert_eq!(javac_task_ranges([N, N, N]), [0..1, 1..2, 2..3]);
        assert_eq!(javac_task_ranges([A, N, A]), [0..1, 1..2, 2..3]);
        assert_eq!(
            javac_task_ranges([A, U, N, N, U, A]),
            [0..2, 2..3, 3..4, 4..6]
        );
        assert_eq!(javac_task_ranges([N, A, U, N]), [0..1, 1..3, 3..4]);
        assert_eq!(
            javac_task_ranges([A, U, I, A, I, N, A]),
            [0..2, 2..3, 3..4, 4..5, 5..6, 6..7]
        );
    }

    #[test]
    #[should_panic(expected = "outer else would bind")]
    fn rejects_ambiguous_dangling_else_shape() {
        let inner = FStmt::If(IfStmt::new(
            FExpr::Lit(Val::Bool(true)),
            IfArm::unbraced(FStmt::Println(PrintArg::string("inner"))),
            None,
        ));
        IfStmt::new(
            FExpr::Lit(Val::Bool(true)),
            IfArm::unbraced(inner),
            Some(IfArm::block(Vec::new())),
        );
    }

    #[test]
    fn typed_constructors_match_every_legality_catalog_cell() {
        for cell in unary_catalog().cells() {
            let result = match cell.input.op {
                crate::legality::UnaryOp::NumericNegation => {
                    FExpr::try_neg(expression(cell.input.operand))
                }
                crate::legality::UnaryOp::IntegralComplement => {
                    FExpr::try_bit_not(expression(cell.input.operand))
                }
                crate::legality::UnaryOp::BooleanNot => {
                    FExpr::try_not(expression(cell.input.operand))
                }
            };
            assert_constructor_cell(cell.status, result, |facts| facts.result);
        }
        for cell in cast_catalog().cells() {
            assert_constructor_cell(
                cell.status,
                FExpr::try_cast(cell.input.target, expression(cell.input.source)),
                |facts| facts.result,
            );
        }
        for cell in binary_catalog().cells() {
            assert_constructor_cell(
                cell.status,
                FExpr::try_bin(
                    cell.input.op,
                    expression(cell.input.left),
                    expression(cell.input.right),
                ),
                |facts| facts.result,
            );
        }
        for cell in comparison_catalog().cells() {
            assert_constructor_cell(
                cell.status,
                FExpr::try_cmp(
                    cell.input.op,
                    expression(cell.input.left),
                    expression(cell.input.right),
                ),
                |facts| facts.result,
            );
        }
        for cell in logical_catalog().cells() {
            assert_constructor_cell(
                cell.status,
                FExpr::try_logic(
                    cell.input.op,
                    expression(cell.input.left),
                    expression(cell.input.right),
                ),
                |facts| facts.result,
            );
        }
    }

    fn assert_constructor_cell<F: Copy + std::fmt::Debug>(
        expected: CellStatus<F>,
        actual: Result<FExpr, super::ExprBuildError>,
        result_type: impl FnOnce(F) -> Ty,
    ) {
        match (expected, actual) {
            (CellStatus::Applicable(facts), Ok(expr)) => {
                assert_eq!(expr.ty(), result_type(facts));
            }
            (CellStatus::Forbidden(reason), Err(error)) => assert_eq!(error.reason, reason),
            (expected, actual) => panic!("constructor/catalog mismatch: {expected:?} {actual:?}"),
        }
    }

    #[test]
    fn literal_local_and_parenthesis_types_are_explicit() {
        for ty in Ty::ALL {
            let local = FExpr::Local(17, ty);
            assert_eq!(local.ty(), ty);
            assert_eq!(FExpr::Paren(Box::new(local)).ty(), ty);
        }
        assert_eq!(FExpr::Lit(Val::I(1)).ty(), Ty::Int);
        assert_eq!(FExpr::Lit(Val::L(1)).ty(), Ty::Long);
        assert_eq!(FExpr::Lit(Val::F(0)).ty(), Ty::Float);
        assert_eq!(FExpr::Lit(Val::D(0)).ty(), Ty::Double);
        assert_eq!(FExpr::Lit(Val::Bool(true)).ty(), Ty::Boolean);
        assert_eq!(FExpr::Lit(Val::C(1)).ty(), Ty::Char);
    }
}
