use std::collections::BTreeMap;

use crate::legality::{
    BinaryInput, CellStatus, ComparisonInput, CompoundInput, ConversionInput, IncDecInput,
    IncDecOp, LogicalInput, PrintSource, UnaryInput, UnaryOp, classify_assignment, classify_binary,
    classify_cast, classify_comparison, classify_compound, classify_inc_dec, classify_logical,
    classify_unary, print_catalog,
};
use crate::model::{
    BinOp, BracePlacement, CaseKind, FExpr, FExprKind, FStmt, Indentation, LineEnding,
    MultilineAssignment, PrintArg, Prog, RandomBoundaryFamily, RandomMethodProfile,
    StatementLeadingTrivia, StatementsPerLine, TokenSeparator, Ty, Val,
};
use crate::obligation::{
    AssignmentSite, InteractionCategory, InteractionKey, ObligationRequest, WitnessVariant,
    interaction_keys,
};

macro_rules! features {
    ($($variant:ident => $label:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(usize)]
        pub(super) enum Feature {
            $($variant),+
        }

        impl Feature {
            pub(super) const ALL: [Feature; features!(@count $($variant),+)] = [
                $(Feature::$variant),+
            ];
            pub(super) const COUNT: usize = Self::ALL.len();

            pub(super) fn label(self) -> &'static str {
                match self {
                    $(Feature::$variant => $label),+
                }
            }
        }
    };
    (@count $($variant:ident),+) => {
        <[()]>::len(&[$(features!(@one $variant)),+])
    };
    (@one $variant:ident) => { () };
}

features! {
    MethodEmpty => "method.empty",
    MethodTiny => "method.tiny",
    MethodRegular => "method.regular",
    ArmEmpty => "arm.empty",
    ArmUnbraced => "arm.unbraced",
    ArmElseIf => "arm.else-if",
    DaRuntimeBothArmTopHole => "da.runtime-both-arm-top-hole",
    NarrowAdd => "narrow.add",
    NarrowSub => "narrow.sub",
    NarrowMul => "narrow.mul",
    NarrowDiv => "narrow.div",
    NarrowRem => "narrow.rem",
    NarrowBitAnd => "narrow.bit-and",
    NarrowBitOr => "narrow.bit-or",
    NarrowBitXor => "narrow.bit-xor",
    NarrowShiftLeft => "narrow.shift-left",
    NarrowShiftRight => "narrow.shift-right",
    NarrowUnsignedShiftRight => "narrow.unsigned-shift-right",
    NarrowNeg => "narrow.neg",
    NarrowBitNot => "narrow.bit-not",
    NarrowCast => "narrow.cast",
    NarrowNestedCast => "narrow.nested-cast",
    LiteralIntDecimal => "literal.int.decimal",
    LiteralIntHex => "literal.int.hex",
    LiteralIntOctal => "literal.int.octal",
    LiteralIntBinary => "literal.int.binary",
    LiteralIntUnderscore => "literal.int.underscore",
    LiteralIntUpperPrefix => "literal.int.upper-prefix",
    LiteralIntNegativeBits => "literal.int.negative-bits",
    LiteralLongUpperSuffix => "literal.long.upper-suffix",
    LiteralLongLowerSuffix => "literal.long.lower-suffix",
    LiteralFloatLeadingDot => "literal.float.leading-dot",
    LiteralFloatTrailingDot => "literal.float.trailing-dot",
    LiteralFloatLowerExponent => "literal.float.lower-exponent",
    LiteralFloatUpperExponent => "literal.float.upper-exponent",
    LiteralFloatUnderscore => "literal.float.underscore",
    LiteralFloatCanonicalSpecial => "literal.float.canonical-special",
    LiteralCharSimpleEscape => "literal.char.simple-escape",
    LiteralCharOctalEscape => "literal.char.octal-escape",
    LiteralCharUnicodeEscape => "literal.char.unicode-escape",
    LiteralCharDirect => "literal.char.direct",
    LiteralBooleanTrue => "literal.boolean.true",
    LiteralBooleanFalse => "literal.boolean.false",
    StringEmpty => "string.empty",
    StringPlain => "string.plain",
    StringParenthesized => "string.parenthesized",
    StringEscaped => "string.escaped",
    StringSimpleEscape => "string.simple-escape",
    StringOctalEscape => "string.octal-escape",
    StringUnicodeEscape => "string.unicode-escape",
    StringNul => "string.nul",
    StringQuoteEscape => "string.quote-escape",
    StringBackslashEscape => "string.backslash-escape",
    ClassCanonical => "identifier.class.canonical",
    ClassUnderscore => "identifier.class.underscore",
    ClassDollar => "identifier.class.dollar",
    ClassLeadingUnderscore => "identifier.class.leading-underscore",
    ClassLeadingDollar => "identifier.class.leading-dollar",
    ParameterArgs => "identifier.parameter.args",
    ParameterArgvDollar => "identifier.parameter.argv-dollar",
    ParameterInput => "identifier.parameter.input",
    ParameterP => "identifier.parameter.p",
    ParameterValues => "identifier.parameter.values",
    LocalV => "identifier.local.v",
    LocalUnderscore => "identifier.local.underscore",
    LocalItem => "identifier.local.item",
    LocalDollar => "identifier.local.dollar",
    LocalN => "identifier.local.n",
    LayoutLf => "layout.line-ending.lf",
    LayoutCr => "layout.line-ending.cr",
    LayoutCrLf => "layout.line-ending.crlf",
    LayoutFourSpaces => "layout.indentation.four-spaces",
    LayoutTwoSpaces => "layout.indentation.two-spaces",
    LayoutTabs => "layout.indentation.tabs",
    LayoutBraceSameLine => "layout.brace.same-line",
    LayoutBraceNextLine => "layout.brace.next-line",
    LayoutTriviaNone => "layout.trivia.none",
    LayoutTriviaSpace => "layout.trivia.space",
    LayoutTriviaBlockComment => "layout.trivia.block-comment",
    LayoutTriviaLineComment => "layout.trivia.line-comment",
    LayoutSeparatorSpace => "layout.separator.space",
    LayoutSeparatorBlockComment => "layout.separator.block-comment",
    LayoutAssignmentSingleLine => "layout.assignment.single-line",
    LayoutAssignmentNextLine => "layout.assignment.next-line",
    LayoutPackingOne => "layout.packing.one",
    LayoutPackingTwo => "layout.packing.two",
    LayoutPackingFour => "layout.packing.four",
    BoundaryWideLocal => "boundary.wide-local",
    BoundaryLdcWidth => "boundary.ldc-width",
    BoundaryModifiedUtf8 => "boundary.modified-utf8",
    BoundarySourceLine => "boundary.source-line",
    BoundaryCodeLength => "boundary.code-length",
    WideInt => "boundary.wide-local.int",
    WideLong => "boundary.wide-local.long",
    WideFloat => "boundary.wide-local.float",
    WideDouble => "boundary.wide-local.double",
    WideBoolean => "boundary.wide-local.boolean",
    WideChar => "boundary.wide-local.char",
    WideByte => "boundary.wide-local.byte",
    WideShort => "boundary.wide-local.short",
}

pub(super) const REQUIRED_MINIMUM: u64 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FeatureCounts {
    counts: [u64; Feature::COUNT],
}

impl Default for FeatureCounts {
    fn default() -> Self {
        FeatureCounts {
            counts: [0; Feature::COUNT],
        }
    }
}

impl FeatureCounts {
    pub(super) fn record(&mut self, feature: Feature) {
        self.counts[feature as usize] += 1;
    }

    pub(super) fn count(&self, feature: Feature) -> u64 {
        self.counts[feature as usize]
    }

    pub(super) fn merge(&mut self, other: &FeatureCounts) {
        for (target, source) in self.counts.iter_mut().zip(other.counts) {
            *target += source;
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (Feature, u64)> + '_ {
        Feature::ALL
            .into_iter()
            .map(|feature| (feature, self.count(feature)))
    }

    pub(super) fn missing_requirements(&self) -> Vec<(Feature, u64)> {
        self.iter()
            .filter(|(_, count)| *count < REQUIRED_MINIMUM)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct InteractionRow {
    requested: [u64; 2],
    modeled: [u64; 2],
    reference_accepted: [u64; 2],
    candidate_behavior: [u64; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InteractionCoverage {
    rows: BTreeMap<InteractionKey, InteractionRow>,
    issues: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct InteractionTotals {
    pub(super) keys: usize,
    pub(super) requested: u64,
    pub(super) modeled: u64,
    pub(super) reference_accepted: u64,
    pub(super) candidate_behavior: u64,
    pub(super) passing_rows: usize,
}

impl Default for InteractionCoverage {
    fn default() -> Self {
        InteractionCoverage {
            rows: interaction_keys()
                .into_iter()
                .map(|key| (key, InteractionRow::default()))
                .collect(),
            issues: Vec::new(),
        }
    }
}

impl InteractionCoverage {
    pub(super) fn record_request_and_model(&mut self, request: ObligationRequest, prog: &Prog) {
        let variant = variant_index(request.variant);
        let Some(row) = self.rows.get_mut(&request.key) else {
            self.issues.push(format!(
                "unexpected requested semantic key {}",
                request.key.stable_id()
            ));
            return;
        };
        row.requested[variant] += 1;
        match scan_requested_interaction(prog, request.key) {
            Ok(actual) if actual == request.key => row.modeled[variant] += 1,
            Ok(actual) => self.issues.push(format!(
                "substituted semantic key for {}: modeled {}",
                request.stable_id(),
                actual.stable_id()
            )),
            Err(detail) => self.issues.push(format!(
                "unmodeled semantic key {}: {detail}",
                request.stable_id()
            )),
        }
    }

    pub(super) fn record_outcome(
        &mut self,
        request: ObligationRequest,
        reference_accepted: bool,
        candidate_behavior: bool,
    ) {
        let variant = variant_index(request.variant);
        let Some(row) = self.rows.get_mut(&request.key) else {
            return;
        };
        row.reference_accepted[variant] += u64::from(reference_accepted);
        row.candidate_behavior[variant] += u64::from(candidate_behavior);
    }

    pub(super) fn totals(&self, category: Option<InteractionCategory>) -> InteractionTotals {
        let mut totals = InteractionTotals::default();
        for (key, row) in &self.rows {
            if category.is_some_and(|category| key.category() != category) {
                continue;
            }
            totals.keys += 1;
            totals.requested += row.requested.iter().sum::<u64>();
            totals.modeled += row.modeled.iter().sum::<u64>();
            totals.reference_accepted += row.reference_accepted.iter().sum::<u64>();
            totals.candidate_behavior += row.candidate_behavior.iter().sum::<u64>();
            totals.passing_rows += usize::from(row_passes(row));
        }
        totals
    }

    pub(super) fn failures(&self) -> Vec<String> {
        let mut failures = self.issues.clone();
        for (key, row) in &self.rows {
            for variant in WitnessVariant::ALL {
                let index = variant_index(variant);
                let id = format!("semantic/{}/{}", key.stable_id(), variant.label());
                for (layer, actual) in [
                    ("requested", row.requested[index]),
                    ("independently modeled", row.modeled[index]),
                    ("reference accepted", row.reference_accepted[index]),
                    ("candidate behavior", row.candidate_behavior[index]),
                ] {
                    if actual != 1 {
                        failures.push(format!("{id}: {layer} {actual}, expected 1"));
                    }
                }
            }
        }
        failures
    }

    #[cfg(test)]
    fn request_model_failures(&self) -> Vec<String> {
        let mut failures = self.issues.clone();
        for (key, row) in &self.rows {
            for variant in WitnessVariant::ALL {
                let index = variant_index(variant);
                if row.requested[index] != 1 || row.modeled[index] != 1 {
                    failures.push(format!(
                        "semantic/{}/{}: requested {}, modeled {}, expected 1/1",
                        key.stable_id(),
                        variant.label(),
                        row.requested[index],
                        row.modeled[index]
                    ));
                }
            }
        }
        failures
    }
}

fn row_passes(row: &InteractionRow) -> bool {
    row.requested == [1, 1]
        && row.modeled == [1, 1]
        && row.reference_accepted == [1, 1]
        && row.candidate_behavior == [1, 1]
}

fn variant_index(variant: WitnessVariant) -> usize {
    match variant {
        WitnessVariant::Minimal => 0,
        WitnessVariant::Noisy => 1,
    }
}

/// Derive the manifested key from the typed AST and statement context at the
/// category's designated root site. The request selects a site shape but does
/// not supply any modeled operator or type fact.
pub(super) fn scan_requested_interaction(
    prog: &Prog,
    requested: InteractionKey,
) -> Result<InteractionKey, String> {
    match requested {
        InteractionKey::Binary { .. }
        | InteractionKey::Comparison { .. }
        | InteractionKey::Logical { .. }
        | InteractionKey::Unary { .. }
        | InteractionKey::Cast { .. } => expression_root_key(manifested_declaration(prog)?.1),
        InteractionKey::AssignmentConversion {
            site: AssignmentSite::Declaration,
            ..
        } => {
            let (target, expr) = manifested_declaration(prog)?;
            let input = ConversionInput {
                source: expr.ty(),
                target,
            };
            require_applicable(classify_assignment(input), "declaration conversion")?;
            Ok(InteractionKey::AssignmentConversion {
                site: AssignmentSite::Declaration,
                source: input.source,
                target: input.target,
            })
        }
        InteractionKey::AssignmentConversion {
            site: AssignmentSite::Assignment,
            ..
        } => {
            let [.., FStmt::Assign { local, value }, observed] = prog.body.as_slice() else {
                return Err("manifest site is not a trailing assignment and observation".into());
            };
            let target = *prog
                .locals
                .get(*local)
                .ok_or_else(|| "manifest assignment local is out of range".to_string())?;
            require_observed_local(observed, *local, target)?;
            let input = ConversionInput {
                source: value.ty(),
                target,
            };
            require_applicable(classify_assignment(input), "assignment conversion")?;
            Ok(InteractionKey::AssignmentConversion {
                site: AssignmentSite::Assignment,
                source: input.source,
                target: input.target,
            })
        }
        InteractionKey::Compound { .. } => {
            let [.., FStmt::Compound { local, op, value }, observed] = prog.body.as_slice() else {
                return Err("manifest site is not a trailing compound and observation".into());
            };
            let target = *prog
                .locals
                .get(*local)
                .ok_or_else(|| "manifest compound local is out of range".to_string())?;
            require_observed_local(observed, *local, target)?;
            let input = CompoundInput {
                op: *op,
                target,
                right: value.ty(),
            };
            let facts = require_applicable(classify_compound(input), "compound assignment")?;
            Ok(InteractionKey::Compound {
                op: input.op,
                target: input.target,
                right: input.right,
                result: facts.result,
            })
        }
        InteractionKey::IncDec { .. } => {
            let [.., FStmt::IncDec { local, prefix, inc }, observed] = prog.body.as_slice() else {
                return Err("manifest site is not a trailing inc/dec and observation".into());
            };
            let target = *prog
                .locals
                .get(*local)
                .ok_or_else(|| "manifest inc/dec local is out of range".to_string())?;
            require_observed_local(observed, *local, target)?;
            let op = match (*prefix, *inc) {
                (true, true) => IncDecOp::PrefixIncrement,
                (true, false) => IncDecOp::PrefixDecrement,
                (false, true) => IncDecOp::PostfixIncrement,
                (false, false) => IncDecOp::PostfixDecrement,
            };
            require_applicable(classify_inc_dec(IncDecInput { op, target }), "inc/dec")?;
            Ok(InteractionKey::IncDec { op, target })
        }
        InteractionKey::Print { .. } => {
            let Some(FStmt::Println(arg)) = prog.body.last() else {
                return Err("manifest site is not a trailing println".into());
            };
            let source = match arg {
                PrintArg::Str(_) => PrintSource::String,
                PrintArg::Expr(expr) => PrintSource::Primitive(expr.ty()),
            };
            if !print_catalog()
                .applicable()
                .any(|(candidate, _)| candidate == source)
            {
                return Err(format!("forbidden print source {source:?}"));
            }
            Ok(InteractionKey::Print { source })
        }
    }
}

fn manifested_declaration(prog: &Prog) -> Result<(Ty, &FExpr), String> {
    let [
        ..,
        FStmt::Decl {
            ty,
            local,
            init: Some(expr),
        },
        observed,
    ] = prog.body.as_slice()
    else {
        return Err(
            "manifest site is not a trailing initialized declaration and observation".into(),
        );
    };
    require_observed_local(observed, *local, *ty)?;
    Ok((*ty, expr))
}

fn require_observed_local(
    statement: &FStmt,
    expected_local: usize,
    expected_ty: Ty,
) -> Result<(), String> {
    if matches!(statement, FStmt::Println(PrintArg::Expr(expr))
        if matches!(expr.kind(), FExprKind::Local(local, ty)
            if *local == expected_local && *ty == expected_ty))
    {
        Ok(())
    } else {
        Err("manifest root is not followed by an exact local observation".into())
    }
}

fn expression_root_key(expr: &FExpr) -> Result<InteractionKey, String> {
    match expr.kind() {
        FExprKind::Bin(op, left, right) => {
            let input = BinaryInput {
                op: *op,
                left: left.ty(),
                right: right.ty(),
            };
            let facts = require_applicable(classify_binary(input), "binary root")?;
            Ok(InteractionKey::Binary {
                op: input.op,
                left: input.left,
                right: input.right,
                result: facts.result,
            })
        }
        FExprKind::Cmp(op, left, right) => {
            let input = ComparisonInput {
                op: *op,
                left: left.ty(),
                right: right.ty(),
            };
            let facts = require_applicable(classify_comparison(input), "comparison root")?;
            Ok(InteractionKey::Comparison {
                op: input.op,
                left: input.left,
                right: input.right,
                result: facts.result,
            })
        }
        FExprKind::Logic(op, left, right) => {
            let input = LogicalInput {
                op: *op,
                left: left.ty(),
                right: right.ty(),
            };
            let facts = require_applicable(classify_logical(input), "logical root")?;
            Ok(InteractionKey::Logical {
                op: input.op,
                left: input.left,
                right: input.right,
                result: facts.result,
            })
        }
        FExprKind::Neg(operand) | FExprKind::BitNot(operand) | FExprKind::Not(operand) => {
            let op = match expr.kind() {
                FExprKind::Neg(_) => UnaryOp::NumericNegation,
                FExprKind::BitNot(_) => UnaryOp::IntegralComplement,
                FExprKind::Not(_) => UnaryOp::BooleanNot,
                _ => unreachable!(),
            };
            let input = UnaryInput {
                op,
                operand: operand.ty(),
            };
            let facts = require_applicable(classify_unary(input), "unary root")?;
            Ok(InteractionKey::Unary {
                op: input.op,
                operand: input.operand,
                result: facts.result,
            })
        }
        FExprKind::Cast(target, operand) => {
            let input = ConversionInput {
                source: operand.ty(),
                target: *target,
            };
            require_applicable(classify_cast(input), "cast root")?;
            Ok(InteractionKey::Cast {
                source: input.source,
                target: input.target,
            })
        }
        _ => Err("manifest declaration does not contain the requested root family".into()),
    }
}

fn require_applicable<T>(status: CellStatus<T>, context: &str) -> Result<T, String> {
    match status {
        CellStatus::Applicable(facts) => Ok(facts),
        CellStatus::Forbidden(reason) => Err(format!("{context} is forbidden: {reason:?}")),
    }
}

pub(super) fn scan(prog: &Prog) -> FeatureCounts {
    let mut counts = FeatureCounts::default();
    if prog.kind != CaseKind::Random {
        return counts;
    }

    if let Some(profile) = prog.random_profile {
        counts.record(match profile {
            RandomMethodProfile::Empty => Feature::MethodEmpty,
            RandomMethodProfile::Tiny => Feature::MethodTiny,
            RandomMethodProfile::Regular => Feature::MethodRegular,
        });
        scan_ordinary_metadata(prog, &mut counts);
    }
    if let Some(boundary) = prog.random_boundary {
        scan_boundary(boundary, &mut counts);
    }
    scan_statements(prog, &prog.body, &mut counts);
    counts
}

fn scan_ordinary_metadata(prog: &Prog, counts: &mut FeatureCounts) {
    counts.record(if prog.name.class.starts_with("Fuzz_") {
        Feature::ClassUnderscore
    } else if prog.name.class.starts_with("Fuzz$") {
        Feature::ClassDollar
    } else if prog.name.class.starts_with("_Fuzz") {
        Feature::ClassLeadingUnderscore
    } else if prog.name.class.starts_with("$Fuzz_") {
        Feature::ClassLeadingDollar
    } else {
        Feature::ClassCanonical
    });
    counts.record(match prog.parameter_name.token() {
        "args" => Feature::ParameterArgs,
        "argv$" => Feature::ParameterArgvDollar,
        "_input2" => Feature::ParameterInput,
        "p2_" => Feature::ParameterP,
        "$values" => Feature::ParameterValues,
        token => panic!("unaccounted random parameter identifier {token}"),
    });
    if !prog.locals.is_empty() {
        counts.record(match prog.local_prefix.token() {
            "v" => Feature::LocalV,
            "_local$" => Feature::LocalUnderscore,
            "item_" => Feature::LocalItem,
            "$slot" => Feature::LocalDollar,
            "n2_" => Feature::LocalN,
            token => panic!("unaccounted random local prefix {token}"),
        });
    }
    counts.record(match prog.layout.line_ending {
        LineEnding::Lf => Feature::LayoutLf,
        LineEnding::Cr => Feature::LayoutCr,
        LineEnding::CrLf => Feature::LayoutCrLf,
    });
    counts.record(match prog.layout.indentation {
        Indentation::FourSpaces => Feature::LayoutFourSpaces,
        Indentation::TwoSpaces => Feature::LayoutTwoSpaces,
        Indentation::Tabs => Feature::LayoutTabs,
    });
    counts.record(match prog.layout.brace_placement {
        BracePlacement::SameLine => Feature::LayoutBraceSameLine,
        BracePlacement::NextLine => Feature::LayoutBraceNextLine,
    });
    if !prog.body.is_empty() {
        counts.record(match prog.layout.statement_leading_trivia {
            StatementLeadingTrivia::None => Feature::LayoutTriviaNone,
            StatementLeadingTrivia::Space => Feature::LayoutTriviaSpace,
            StatementLeadingTrivia::BlockComment => Feature::LayoutTriviaBlockComment,
            StatementLeadingTrivia::LineComment => Feature::LayoutTriviaLineComment,
        });
    }
    counts.record(match prog.layout.token_separator {
        TokenSeparator::Space => Feature::LayoutSeparatorSpace,
        TokenSeparator::BlockComment => Feature::LayoutSeparatorBlockComment,
    });
    if contains_assignment(&prog.body) {
        counts.record(match prog.layout.multiline_assignment {
            MultilineAssignment::SingleLine => Feature::LayoutAssignmentSingleLine,
            MultilineAssignment::ValueOnNextLine => Feature::LayoutAssignmentNextLine,
        });
    }
    let packing = match prog.layout.statements_per_line {
        StatementsPerLine::One => Feature::LayoutPackingOne,
        StatementsPerLine::Two => Feature::LayoutPackingTwo,
        StatementsPerLine::Four => Feature::LayoutPackingFour,
        StatementsPerLine::Unlimited => {
            panic!("ordinary generation selected reserved unlimited packing")
        }
    };
    if packing_manifests(&prog.body, prog.layout) {
        counts.record(packing);
    }
}

fn contains_assignment(statements: &[FStmt]) -> bool {
    statements.iter().any(|statement| match statement {
        FStmt::Decl { init: Some(_), .. } | FStmt::Assign { .. } | FStmt::Compound { .. } => true,
        FStmt::If(if_stmt) => [Some(if_stmt.then_arm()), if_stmt.else_arm()]
            .into_iter()
            .flatten()
            .any(|arm| contains_assignment(arm.statements())),
        _ => false,
    })
}

fn packing_manifests(statements: &[FStmt], layout: crate::model::SourceLayout) -> bool {
    let limit = layout.statements_per_line.limit();
    if limit > 1 && layout.statement_leading_trivia == StatementLeadingTrivia::LineComment {
        return false;
    }
    let mut on_line = 0;
    for statement in statements {
        if let FStmt::If(if_stmt) = statement {
            on_line = 0;
            if [Some(if_stmt.then_arm()), if_stmt.else_arm()]
                .into_iter()
                .flatten()
                .any(|arm| packing_manifests(arm.statements(), layout))
            {
                return true;
            }
            continue;
        }
        on_line += 1;
        if on_line >= limit {
            return true;
        }
        if layout.multiline_assignment == MultilineAssignment::ValueOnNextLine
            && matches!(
                statement,
                FStmt::Decl { init: Some(_), .. } | FStmt::Assign { .. } | FStmt::Compound { .. }
            )
        {
            on_line = 0;
        }
    }
    false
}

fn scan_boundary(boundary: RandomBoundaryFamily, counts: &mut FeatureCounts) {
    match boundary {
        RandomBoundaryFamily::WideLocal { target } => {
            counts.record(Feature::BoundaryWideLocal);
            counts.record(match target {
                Ty::Int => Feature::WideInt,
                Ty::Long => Feature::WideLong,
                Ty::Float => Feature::WideFloat,
                Ty::Double => Feature::WideDouble,
                Ty::Boolean => Feature::WideBoolean,
                Ty::Char => Feature::WideChar,
                Ty::Byte => Feature::WideByte,
                Ty::Short => Feature::WideShort,
            });
        }
        RandomBoundaryFamily::LdcWidth => counts.record(Feature::BoundaryLdcWidth),
        RandomBoundaryFamily::ModifiedUtf8 { .. } => counts.record(Feature::BoundaryModifiedUtf8),
        RandomBoundaryFamily::SourceLine { .. } => counts.record(Feature::BoundarySourceLine),
        RandomBoundaryFamily::CodeLength { .. } => counts.record(Feature::BoundaryCodeLength),
    }
}

fn scan_statements(prog: &Prog, statements: &[FStmt], counts: &mut FeatureCounts) {
    scan_da_top_holes(statements, counts);
    for statement in statements {
        match statement {
            FStmt::Decl { ty, init, .. } => {
                if let Some(expr) = init {
                    scan_narrowing(*ty, expr, counts);
                    scan_expr(expr, counts);
                }
            }
            FStmt::Assign { local, value } => {
                scan_narrowing(prog.locals[*local], value, counts);
                scan_expr(value, counts);
            }
            FStmt::Compound { value, .. } => scan_expr(value, counts),
            FStmt::IncDec { .. } => {}
            FStmt::Println(PrintArg::Expr(expr)) => scan_expr(expr, counts),
            FStmt::Println(PrintArg::Str(string)) => scan_string(string, counts),
            FStmt::If(if_stmt) => {
                scan_expr(if_stmt.cond(), counts);
                for arm in [Some(if_stmt.then_arm()), if_stmt.else_arm()]
                    .into_iter()
                    .flatten()
                {
                    if let Some(body) = arm.block_body() {
                        if body.is_empty() {
                            counts.record(Feature::ArmEmpty);
                        }
                        scan_statements(prog, body, counts);
                    } else if let Some(statement) = arm.unbraced_stmt() {
                        counts.record(Feature::ArmUnbraced);
                        if matches!(statement, FStmt::If(_)) {
                            counts.record(Feature::ArmElseIf);
                        }
                        scan_statements(prog, std::slice::from_ref(statement), counts);
                    }
                }
            }
        }
    }
}

fn scan_da_top_holes(statements: &[FStmt], counts: &mut FeatureCounts) {
    for window in statements.windows(5) {
        let [
            FStmt::Decl {
                local: target,
                init: None,
                ..
            },
            FStmt::Decl {
                local: trailing,
                init: Some(_),
                ..
            },
            FStmt::If(if_stmt),
            FStmt::Println(PrintArg::Expr(target_print)),
            FStmt::Println(PrintArg::Expr(trailing_print)),
        ] = window
        else {
            continue;
        };
        let assigns_target = |arm: &crate::model::IfArm| {
            matches!(
                arm.statements(),
                [FStmt::Assign { local, .. }] if local == target
            )
        };
        if *trailing == *target + 1
            && matches!(target_print.kind(), FExprKind::Local(local, _) if local == target)
            && matches!(trailing_print.kind(), FExprKind::Local(local, _) if local == trailing)
            && assigns_target(if_stmt.then_arm())
            && if_stmt.else_arm().is_some_and(assigns_target)
        {
            counts.record(Feature::DaRuntimeBothArmTopHole);
        }
    }
}

fn scan_narrowing(target: Ty, expr: &FExpr, counts: &mut FeatureCounts) {
    if !matches!(target, Ty::Byte | Ty::Short | Ty::Char)
        || matches!(expr.kind(), FExprKind::Cast(..))
        || eval_int_constant(expr).is_none()
    {
        return;
    }
    scan_narrowing_expr(expr, 0, counts);
}

fn scan_narrowing_expr(expr: &FExpr, cast_depth: usize, counts: &mut FeatureCounts) {
    match expr.kind() {
        FExprKind::Bin(op, left, right) => {
            counts.record(match op {
                BinOp::Add => Feature::NarrowAdd,
                BinOp::Sub => Feature::NarrowSub,
                BinOp::Mul => Feature::NarrowMul,
                BinOp::Div => Feature::NarrowDiv,
                BinOp::Rem => Feature::NarrowRem,
                BinOp::BAnd => Feature::NarrowBitAnd,
                BinOp::BOr => Feature::NarrowBitOr,
                BinOp::BXor => Feature::NarrowBitXor,
                BinOp::Shl => Feature::NarrowShiftLeft,
                BinOp::Shr => Feature::NarrowShiftRight,
                BinOp::Ushr => Feature::NarrowUnsignedShiftRight,
            });
            scan_narrowing_expr(left, cast_depth, counts);
            scan_narrowing_expr(right, cast_depth, counts);
        }
        FExprKind::Neg(inner) => {
            counts.record(Feature::NarrowNeg);
            scan_narrowing_expr(inner, cast_depth, counts);
        }
        FExprKind::BitNot(inner) => {
            counts.record(Feature::NarrowBitNot);
            scan_narrowing_expr(inner, cast_depth, counts);
        }
        FExprKind::Cast(_, inner) => {
            counts.record(Feature::NarrowCast);
            if cast_depth > 0 {
                counts.record(Feature::NarrowNestedCast);
            }
            scan_narrowing_expr(inner, cast_depth + 1, counts);
        }
        FExprKind::Paren(inner) => scan_narrowing_expr(inner, cast_depth, counts),
        FExprKind::Lit(_) => {}
        _ => {}
    }
}

pub(super) fn eval_int_constant(expr: &FExpr) -> Option<i32> {
    match expr.kind() {
        FExprKind::Lit(Val::I(value) | Val::SpelledI { value, .. }) => Some(*value),
        FExprKind::Lit(Val::C(value) | Val::SpelledC { value, .. }) => Some(i32::from(*value)),
        FExprKind::Neg(inner) => Some(eval_int_constant(inner)?.wrapping_neg()),
        FExprKind::BitNot(inner) => Some(!eval_int_constant(inner)?),
        FExprKind::Paren(inner) => eval_int_constant(inner),
        FExprKind::Cast(ty @ (Ty::Byte | Ty::Short | Ty::Char | Ty::Int), inner) => {
            let value = eval_int_constant(inner)?;
            Some(match ty {
                Ty::Byte => i32::from(value as i8),
                Ty::Short => i32::from(value as i16),
                Ty::Char => i32::from(value as u16),
                Ty::Int => value,
                _ => unreachable!(),
            })
        }
        FExprKind::Bin(op, left, right) => {
            let left = eval_int_constant(left)?;
            let right = eval_int_constant(right)?;
            if matches!(op, BinOp::Div | BinOp::Rem) && right == 0 {
                return None;
            }
            Some(match op {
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
            })
        }
        _ => None,
    }
}

fn scan_expr(expr: &FExpr, counts: &mut FeatureCounts) {
    match expr.kind() {
        FExprKind::Lit(value) => scan_literal(value, counts),
        FExprKind::Local(..) => {}
        FExprKind::Neg(inner)
        | FExprKind::BitNot(inner)
        | FExprKind::Not(inner)
        | FExprKind::Paren(inner)
        | FExprKind::Cast(_, inner) => scan_expr(inner, counts),
        FExprKind::Bin(_, left, right)
        | FExprKind::Cmp(_, left, right)
        | FExprKind::Logic(_, left, right) => {
            scan_expr(left, counts);
            scan_expr(right, counts);
        }
    }
}

fn scan_literal(value: &Val, counts: &mut FeatureCounts) {
    match value {
        Val::I(_) => counts.record(Feature::LiteralIntDecimal),
        Val::L(_) => {
            counts.record(Feature::LiteralIntDecimal);
            counts.record(Feature::LiteralLongUpperSuffix);
        }
        Val::SpelledI { token, value } => scan_integral_token(token, *value < 0, counts),
        Val::SpelledL { token, value } => {
            counts.record(if token.ends_with('L') {
                Feature::LiteralLongUpperSuffix
            } else {
                Feature::LiteralLongLowerSuffix
            });
            scan_integral_token(&token[..token.len() - 1], *value < 0, counts);
        }
        Val::SpelledF { token, .. } | Val::SpelledD { token, .. } => {
            let unsigned = token.strip_prefix('-').unwrap_or(token);
            if unsigned.starts_with('.') {
                counts.record(Feature::LiteralFloatLeadingDot);
            }
            if unsigned
                .trim_end_matches(['f', 'F', 'd', 'D'])
                .ends_with('.')
            {
                counts.record(Feature::LiteralFloatTrailingDot);
            }
            if token.contains('e') {
                counts.record(Feature::LiteralFloatLowerExponent);
            }
            if token.contains('E') {
                counts.record(Feature::LiteralFloatUpperExponent);
            }
            if token.contains('_') {
                counts.record(Feature::LiteralFloatUnderscore);
            }
        }
        Val::F(bits) if !f32::from_bits(*bits).is_finite() => {
            counts.record(Feature::LiteralFloatCanonicalSpecial)
        }
        Val::D(bits) if !f64::from_bits(*bits).is_finite() => {
            counts.record(Feature::LiteralFloatCanonicalSpecial)
        }
        Val::SpelledC { token, .. } => {
            counts.record(if token.starts_with("'\\u") {
                Feature::LiteralCharUnicodeEscape
            } else if token
                .as_bytes()
                .get(2)
                .is_some_and(|ch| matches!(ch, b'0'..=b'7'))
            {
                Feature::LiteralCharOctalEscape
            } else if token.starts_with("'\\") {
                Feature::LiteralCharSimpleEscape
            } else {
                Feature::LiteralCharDirect
            });
        }
        Val::C(value) => {
            counts.record(if matches!(value, 0 | 8 | 9 | 10 | 12 | 13 | 39 | 92) {
                Feature::LiteralCharSimpleEscape
            } else if (0x20..=0x7e).contains(value) {
                Feature::LiteralCharDirect
            } else {
                Feature::LiteralCharUnicodeEscape
            });
        }
        Val::Bool(true) | Val::SpelledBool { value: true, .. } => {
            counts.record(Feature::LiteralBooleanTrue)
        }
        Val::Bool(false) | Val::SpelledBool { value: false, .. } => {
            counts.record(Feature::LiteralBooleanFalse)
        }
        _ => {}
    }
}

fn scan_integral_token(token: &str, negative_value: bool, counts: &mut FeatureCounts) {
    let unsigned = token.strip_prefix('-').unwrap_or(token);
    counts.record(
        if unsigned.starts_with("0x") || unsigned.starts_with("0X") {
            Feature::LiteralIntHex
        } else if unsigned.starts_with("0b") || unsigned.starts_with("0B") {
            Feature::LiteralIntBinary
        } else if unsigned.len() > 1 && unsigned.starts_with('0') {
            Feature::LiteralIntOctal
        } else {
            Feature::LiteralIntDecimal
        },
    );
    if token.contains('_') {
        counts.record(Feature::LiteralIntUnderscore);
    }
    if unsigned.starts_with("0X") || unsigned.starts_with("0B") {
        counts.record(Feature::LiteralIntUpperPrefix);
    }
    if negative_value && !token.starts_with('-') {
        counts.record(Feature::LiteralIntNegativeBits);
    }
}

fn scan_string(string: &crate::model::StringPrintArg, counts: &mut FeatureCounts) {
    let token = string.literal.token();
    let decoded = string.literal.decoded();
    if decoded.is_empty() {
        counts.record(Feature::StringEmpty);
    } else if !token.contains('\\') && decoded.is_ascii() {
        counts.record(Feature::StringPlain);
    }
    if string.parens > 0 {
        counts.record(Feature::StringParenthesized);
    }
    if token.contains('\\') {
        counts.record(Feature::StringEscaped);
    }
    if ["\\t", "\\n", "\\r", "\\b", "\\f", "\\s"]
        .iter()
        .any(|escape| token.contains(escape))
    {
        counts.record(Feature::StringSimpleEscape);
    }
    if token
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'\\' && matches!(pair[1], b'0'..=b'7'))
    {
        counts.record(Feature::StringOctalEscape);
    }
    if token.contains("\\u") {
        counts.record(Feature::StringUnicodeEscape);
    }
    if decoded.contains('\0') {
        counts.record(Feature::StringNul);
    }
    if token.contains("\\\"") {
        counts.record(Feature::StringQuoteEscape);
    }
    if token.contains("\\\\") {
        counts.record(Feature::StringBackslashEscape);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::obligation::schedule;
    use crate::generate::{Gen, Rng};

    #[test]
    fn feature_order_and_merging_are_stable() {
        let labels: Vec<_> = Feature::ALL.into_iter().map(Feature::label).collect();
        assert!(labels.windows(2).all(|pair| pair[0] != pair[1]));
        let mut left = FeatureCounts::default();
        left.record(Feature::MethodEmpty);
        let mut right = FeatureCounts::default();
        right.record(Feature::MethodEmpty);
        right.record(Feature::WideShort);
        left.merge(&right);
        assert_eq!(left.count(Feature::MethodEmpty), 2);
        assert_eq!(left.count(Feature::WideShort), 1);
        assert_eq!(left.iter().next().unwrap().0, Feature::MethodEmpty);
        assert_eq!(left.iter().last().unwrap().0, Feature::WideShort);
    }

    #[test]
    fn scheduled_replacement_does_not_count_invisible_random_features() {
        let mut generator = Gen {
            rng: Rng::new(0x6A09_E667_F3BC_C909),
        };
        for index in 0..10 {
            assert!(
                scan(&generator.gen_prog(index))
                    .iter()
                    .all(|(_, count)| count == 0)
            );
        }
        assert!(
            scan(&generator.gen_prog(10))
                .iter()
                .any(|(_, count)| count > 0)
        );
    }

    #[test]
    fn coverage_counts_only_manifest_layout_choices() {
        let mut empty = Prog::new(
            crate::model::Ident::from_class_token("Fuzz0000001"),
            CaseKind::Random,
            Vec::new(),
            Vec::new(),
        );
        empty.random_profile = Some(RandomMethodProfile::Empty);
        empty.layout.statement_leading_trivia = StatementLeadingTrivia::BlockComment;
        empty.layout.multiline_assignment = MultilineAssignment::ValueOnNextLine;
        empty.layout.statements_per_line = StatementsPerLine::Four;
        let counts = scan(&empty);
        for feature in [
            Feature::LocalV,
            Feature::LayoutTriviaBlockComment,
            Feature::LayoutAssignmentNextLine,
            Feature::LayoutPackingFour,
        ] {
            assert_eq!(
                counts.count(feature),
                0,
                "{} was not rendered",
                feature.label()
            );
        }

        empty.body = (0..4)
            .map(|_| FStmt::Println(PrintArg::Expr(FExpr::Lit(Val::I(1)))))
            .collect();
        let counts = scan(&empty);
        assert_eq!(counts.count(Feature::LayoutTriviaBlockComment), 1);
        assert_eq!(counts.count(Feature::LayoutPackingFour), 1);

        empty.layout.statement_leading_trivia = StatementLeadingTrivia::LineComment;
        assert_eq!(scan(&empty).count(Feature::LayoutPackingFour), 0);
    }

    #[test]
    fn unicode_string_coverage_requires_unicode_escape_syntax() {
        let mut counts = FeatureCounts::default();
        scan_string(
            &crate::model::StringPrintArg::spelled("\"\\377\"", "ÿ", 0),
            &mut counts,
        );
        assert_eq!(counts.count(Feature::StringOctalEscape), 1);
        assert_eq!(counts.count(Feature::StringUnicodeEscape), 0);

        let mut counts = FeatureCounts::default();
        scan_string(
            &crate::model::StringPrintArg::spelled("\"\\u00ff\"", "ÿ", 0),
            &mut counts,
        );
        assert_eq!(counts.count(Feature::StringUnicodeEscape), 1);
    }

    #[test]
    fn fixed_generator_gate_corpus_reaches_every_requirement() {
        const FIXED_GATE_SEED: u64 = 9741;
        const FIXED_GATE_COUNT: u64 = 25_000;
        let mut generator = Gen {
            rng: Rng::new(FIXED_GATE_SEED),
        };
        let mut counts = FeatureCounts::default();
        let mut expression_nodes = 0;
        let mut expression_depth = 0;
        for index in 0..FIXED_GATE_COUNT {
            let prog = generator.gen_prog(index);
            crate::validate::validate(&prog).unwrap();
            let (nodes, depth) = crate::validate::expression_high_water(&prog);
            expression_nodes = expression_nodes.max(nodes);
            expression_depth = expression_depth.max(depth);
            counts.merge(&scan(&prog));
        }
        assert_eq!(counts.missing_requirements(), []);
        assert!(expression_nodes < crate::validate::MAX_EXPRESSION_NODES);
        assert!(expression_depth < crate::validate::MAX_EXPRESSION_DEPTH);
    }

    #[test]
    fn interaction_coverage_reports_every_filtered_key_exactly() {
        let schedule = schedule();
        for missing in crate::obligation::interaction_keys() {
            let mut coverage = InteractionCoverage::default();
            for witness in schedule
                .iter()
                .filter(|witness| witness.request.key != missing)
            {
                coverage.record_request_and_model(witness.request, &witness.prog);
            }
            let failures = coverage.request_model_failures();
            let matching: Vec<_> = failures
                .iter()
                .filter(|failure| failure.contains(&missing.stable_id()))
                .collect();
            assert_eq!(
                matching.len(),
                2,
                "wrong missing report for {}",
                missing.stable_id()
            );
            assert_eq!(
                failures.len(),
                2,
                "unexpected failures for {}",
                missing.stable_id()
            );
        }
    }

    #[test]
    fn interaction_coverage_rejects_duplicates_and_substitutions() {
        let schedule = schedule();
        let first = &schedule[0];
        let mut duplicate = InteractionCoverage::default();
        for witness in &schedule {
            duplicate.record_request_and_model(witness.request, &witness.prog);
        }
        duplicate.record_request_and_model(first.request, &first.prog);
        assert!(
            duplicate
                .request_model_failures()
                .iter()
                .any(|failure| failure.contains(&first.request.stable_id()))
        );

        let mut substituted = InteractionCoverage::default();
        substituted.record_request_and_model(schedule[0].request, &schedule[2].prog);
        let failures = substituted.request_model_failures();
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains("substituted semantic key"))
        );
        assert!(
            failures
                .iter()
                .any(|failure| failure.contains(&schedule[0].request.stable_id()))
        );
    }
}
