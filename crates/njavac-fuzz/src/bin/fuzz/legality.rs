//! Exhaustive primitive legality owned by the fuzzer's typed model.
//!
//! Typed-expression construction, completed-program validation, and the exhaustive
//! catalogs all consume the same classifiers. Applicable and forbidden views are
//! projections of those cells rather than parallel legality tables.

#![allow(dead_code)]

use crate::model::{BinOp, CmpOp, LogOp, Ty, Val};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum CellStatus<T> {
    Applicable(T),
    Forbidden(IllegalReason),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum IllegalReason {
    NumericOperandsRequired,
    IntegralOperandsRequired,
    BooleanOperandsRequired,
    NumericOrBooleanOperandsRequired,
    NumericOperandRequired,
    IntegralOperandRequired,
    BooleanOperandRequired,
    IdentityOrPrimitiveWideningRequired,
    ConstantNarrowingPairRequired,
    BooleanNumericCastForbidden,
    NumericVariableRequired,
}

impl IllegalReason {
    pub(super) const ALL: [IllegalReason; 11] = [
        IllegalReason::NumericOperandsRequired,
        IllegalReason::IntegralOperandsRequired,
        IllegalReason::BooleanOperandsRequired,
        IllegalReason::NumericOrBooleanOperandsRequired,
        IllegalReason::NumericOperandRequired,
        IllegalReason::IntegralOperandRequired,
        IllegalReason::BooleanOperandRequired,
        IllegalReason::IdentityOrPrimitiveWideningRequired,
        IllegalReason::ConstantNarrowingPairRequired,
        IllegalReason::BooleanNumericCastForbidden,
        IllegalReason::NumericVariableRequired,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct CatalogCell<I, F> {
    pub(super) input: I,
    pub(super) status: CellStatus<F>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Catalog<I, F> {
    cells: Vec<CatalogCell<I, F>>,
}

impl<I: Copy, F: Copy> Catalog<I, F> {
    pub(super) fn cells(&self) -> &[CatalogCell<I, F>] {
        &self.cells
    }

    pub(super) fn applicable(&self) -> impl Iterator<Item = (I, F)> + '_ {
        self.cells.iter().filter_map(|cell| match cell.status {
            CellStatus::Applicable(facts) => Some((cell.input, facts)),
            CellStatus::Forbidden(_) => None,
        })
    }

    pub(super) fn forbidden(&self) -> impl Iterator<Item = (I, IllegalReason)> + '_ {
        self.cells.iter().filter_map(|cell| match cell.status {
            CellStatus::Applicable(_) => None,
            CellStatus::Forbidden(reason) => Some((cell.input, reason)),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct BinaryInput {
    pub(super) op: BinOp,
    pub(super) left: Ty,
    pub(super) right: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct BinaryFacts {
    pub(super) result: Ty,
    pub(super) left_promoted: Ty,
    pub(super) right_promoted: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct ComparisonInput {
    pub(super) op: CmpOp,
    pub(super) left: Ty,
    pub(super) right: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct ComparisonFacts {
    pub(super) result: Ty,
    pub(super) promoted_operand: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct LogicalInput {
    pub(super) op: LogOp,
    pub(super) left: Ty,
    pub(super) right: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct LogicalFacts {
    pub(super) result: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum UnaryOp {
    NumericNegation,
    IntegralComplement,
    BooleanNot,
}

impl UnaryOp {
    pub(super) const ALL: [UnaryOp; 3] = [
        UnaryOp::NumericNegation,
        UnaryOp::IntegralComplement,
        UnaryOp::BooleanNot,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct UnaryInput {
    pub(super) op: UnaryOp,
    pub(super) operand: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct UnaryFacts {
    pub(super) result: Ty,
    pub(super) promoted_operand: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct ConversionInput {
    pub(super) source: Ty,
    pub(super) target: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum AssignmentConversion {
    Identity,
    PrimitiveWidening,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct AssignmentFacts {
    pub(super) result: Ty,
    pub(super) conversion: AssignmentConversion,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct ConstantNarrowingFacts {
    pub(super) result: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct CastFacts {
    pub(super) result: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct CompoundInput {
    pub(super) op: BinOp,
    pub(super) target: Ty,
    pub(super) right: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct CompoundFacts {
    pub(super) result: Ty,
    pub(super) promoted_operation: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum IncDecOp {
    PrefixIncrement,
    PrefixDecrement,
    PostfixIncrement,
    PostfixDecrement,
}

impl IncDecOp {
    pub(super) const ALL: [IncDecOp; 4] = [
        IncDecOp::PrefixIncrement,
        IncDecOp::PrefixDecrement,
        IncDecOp::PostfixIncrement,
        IncDecOp::PostfixDecrement,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct IncDecInput {
    pub(super) op: IncDecOp,
    pub(super) target: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct IncDecFacts {
    pub(super) result: Ty,
    pub(super) promoted_operation: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum PrintSource {
    Primitive(Ty),
    String,
}

impl PrintSource {
    pub(super) const ALL: [PrintSource; 9] = [
        PrintSource::Primitive(Ty::Int),
        PrintSource::Primitive(Ty::Long),
        PrintSource::Primitive(Ty::Float),
        PrintSource::Primitive(Ty::Double),
        PrintSource::Primitive(Ty::Boolean),
        PrintSource::Primitive(Ty::Char),
        PrintSource::Primitive(Ty::Byte),
        PrintSource::Primitive(Ty::Short),
        PrintSource::String,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) enum PrintDescriptor {
    Int,
    Long,
    Float,
    Double,
    Boolean,
    Char,
    String,
}

impl PrintDescriptor {
    pub(super) fn descriptor(self) -> &'static str {
        match self {
            PrintDescriptor::Int => "(I)V",
            PrintDescriptor::Long => "(J)V",
            PrintDescriptor::Float => "(F)V",
            PrintDescriptor::Double => "(D)V",
            PrintDescriptor::Boolean => "(Z)V",
            PrintDescriptor::Char => "(C)V",
            PrintDescriptor::String => "(Ljava/lang/String;)V",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct PrintFacts {
    pub(super) source: PrintSource,
    pub(super) descriptor: PrintDescriptor,
}

pub(super) fn binary_catalog() -> Catalog<BinaryInput, BinaryFacts> {
    let mut cells = Vec::with_capacity(BinOp::ALL.len() * Ty::ALL.len() * Ty::ALL.len());
    for op in BinOp::ALL {
        for left in Ty::ALL {
            for right in Ty::ALL {
                let input = BinaryInput { op, left, right };
                cells.push(CatalogCell {
                    input,
                    status: classify_binary(input),
                });
            }
        }
    }
    Catalog { cells }
}

pub(super) fn comparison_catalog() -> Catalog<ComparisonInput, ComparisonFacts> {
    let mut cells = Vec::with_capacity(CmpOp::ALL.len() * Ty::ALL.len() * Ty::ALL.len());
    for op in CmpOp::ALL {
        for left in Ty::ALL {
            for right in Ty::ALL {
                let input = ComparisonInput { op, left, right };
                cells.push(CatalogCell {
                    input,
                    status: classify_comparison(input),
                });
            }
        }
    }
    Catalog { cells }
}

pub(super) fn logical_catalog() -> Catalog<LogicalInput, LogicalFacts> {
    let mut cells = Vec::with_capacity(LogOp::ALL.len() * Ty::ALL.len() * Ty::ALL.len());
    for op in LogOp::ALL {
        for left in Ty::ALL {
            for right in Ty::ALL {
                let input = LogicalInput { op, left, right };
                cells.push(CatalogCell {
                    input,
                    status: classify_logical(input),
                });
            }
        }
    }
    Catalog { cells }
}

pub(super) fn unary_catalog() -> Catalog<UnaryInput, UnaryFacts> {
    let mut cells = Vec::with_capacity(UnaryOp::ALL.len() * Ty::ALL.len());
    for op in UnaryOp::ALL {
        for operand in Ty::ALL {
            let input = UnaryInput { op, operand };
            cells.push(CatalogCell {
                input,
                status: classify_unary(input),
            });
        }
    }
    Catalog { cells }
}

pub(super) fn assignment_catalog() -> Catalog<ConversionInput, AssignmentFacts> {
    conversion_catalog(classify_assignment)
}

pub(super) fn constant_narrowing_catalog() -> Catalog<ConversionInput, ConstantNarrowingFacts> {
    conversion_catalog(classify_constant_narrowing)
}

pub(super) fn cast_catalog() -> Catalog<ConversionInput, CastFacts> {
    conversion_catalog(classify_cast)
}

pub(super) fn compound_catalog() -> Catalog<CompoundInput, CompoundFacts> {
    let mut cells = Vec::with_capacity(BinOp::ALL.len() * Ty::ALL.len() * Ty::ALL.len());
    for op in BinOp::ALL {
        for target in Ty::ALL {
            for right in Ty::ALL {
                let input = CompoundInput { op, target, right };
                cells.push(CatalogCell {
                    input,
                    status: classify_compound(input),
                });
            }
        }
    }
    Catalog { cells }
}

pub(super) fn inc_dec_catalog() -> Catalog<IncDecInput, IncDecFacts> {
    let mut cells = Vec::with_capacity(IncDecOp::ALL.len() * Ty::ALL.len());
    for op in IncDecOp::ALL {
        for target in Ty::ALL {
            let input = IncDecInput { op, target };
            cells.push(CatalogCell {
                input,
                status: classify_inc_dec(input),
            });
        }
    }
    Catalog { cells }
}

pub(super) fn print_catalog() -> Catalog<PrintSource, PrintFacts> {
    Catalog {
        cells: PrintSource::ALL
            .into_iter()
            .map(|source| CatalogCell {
                input: source,
                status: CellStatus::Applicable(PrintFacts {
                    source,
                    descriptor: print_descriptor(source),
                }),
            })
            .collect(),
    }
}

fn conversion_catalog<F, Facts>(classify: F) -> Catalog<ConversionInput, Facts>
where
    F: Fn(ConversionInput) -> CellStatus<Facts>,
{
    let mut cells = Vec::with_capacity(Ty::ALL.len() * Ty::ALL.len());
    for source in Ty::ALL {
        for target in Ty::ALL {
            let input = ConversionInput { source, target };
            cells.push(CatalogCell {
                input,
                status: classify(input),
            });
        }
    }
    Catalog { cells }
}

pub(super) fn classify_binary(input: BinaryInput) -> CellStatus<BinaryFacts> {
    let BinaryInput { op, left, right } = input;
    if op.is_shift() {
        if !left.is_integral() || !right.is_integral() {
            return CellStatus::Forbidden(IllegalReason::IntegralOperandsRequired);
        }
        let left_promoted = unary_numeric_promotion(left);
        return CellStatus::Applicable(BinaryFacts {
            result: left_promoted,
            left_promoted,
            right_promoted: unary_numeric_promotion(right),
        });
    }
    if op.is_bitwise() {
        if left == Ty::Boolean && right == Ty::Boolean {
            return CellStatus::Applicable(BinaryFacts {
                result: Ty::Boolean,
                left_promoted: Ty::Boolean,
                right_promoted: Ty::Boolean,
            });
        }
        if !left.is_integral() || !right.is_integral() {
            return CellStatus::Forbidden(IllegalReason::NumericOrBooleanOperandsRequired);
        }
    } else if !left.is_numeric() || !right.is_numeric() {
        return CellStatus::Forbidden(IllegalReason::NumericOperandsRequired);
    }

    let promoted = binary_numeric_promotion(left, right);
    CellStatus::Applicable(BinaryFacts {
        result: promoted,
        left_promoted: promoted,
        right_promoted: promoted,
    })
}

pub(super) fn classify_comparison(input: ComparisonInput) -> CellStatus<ComparisonFacts> {
    let ComparisonInput { op, left, right } = input;
    if op.is_order() {
        if !left.is_numeric() || !right.is_numeric() {
            return CellStatus::Forbidden(IllegalReason::NumericOperandsRequired);
        }
    } else if left == Ty::Boolean && right == Ty::Boolean {
        return CellStatus::Applicable(ComparisonFacts {
            result: Ty::Boolean,
            promoted_operand: Ty::Boolean,
        });
    } else if !left.is_numeric() || !right.is_numeric() {
        return CellStatus::Forbidden(IllegalReason::NumericOrBooleanOperandsRequired);
    }

    CellStatus::Applicable(ComparisonFacts {
        result: Ty::Boolean,
        promoted_operand: binary_numeric_promotion(left, right),
    })
}

pub(super) fn classify_logical(input: LogicalInput) -> CellStatus<LogicalFacts> {
    if input.left == Ty::Boolean && input.right == Ty::Boolean {
        CellStatus::Applicable(LogicalFacts {
            result: Ty::Boolean,
        })
    } else {
        CellStatus::Forbidden(IllegalReason::BooleanOperandsRequired)
    }
}

pub(super) fn classify_unary(input: UnaryInput) -> CellStatus<UnaryFacts> {
    let UnaryInput { op, operand } = input;
    match op {
        UnaryOp::NumericNegation if operand.is_numeric() => {
            let promoted = unary_numeric_promotion(operand);
            CellStatus::Applicable(UnaryFacts {
                result: promoted,
                promoted_operand: promoted,
            })
        }
        UnaryOp::NumericNegation => CellStatus::Forbidden(IllegalReason::NumericOperandRequired),
        UnaryOp::IntegralComplement if operand.is_integral() => {
            let promoted = unary_numeric_promotion(operand);
            CellStatus::Applicable(UnaryFacts {
                result: promoted,
                promoted_operand: promoted,
            })
        }
        UnaryOp::IntegralComplement => {
            CellStatus::Forbidden(IllegalReason::IntegralOperandRequired)
        }
        UnaryOp::BooleanNot if operand == Ty::Boolean => CellStatus::Applicable(UnaryFacts {
            result: Ty::Boolean,
            promoted_operand: Ty::Boolean,
        }),
        UnaryOp::BooleanNot => CellStatus::Forbidden(IllegalReason::BooleanOperandRequired),
    }
}

pub(super) fn classify_assignment(input: ConversionInput) -> CellStatus<AssignmentFacts> {
    let conversion = if input.source == input.target {
        AssignmentConversion::Identity
    } else if is_primitive_widening(input.source, input.target) {
        AssignmentConversion::PrimitiveWidening
    } else {
        return CellStatus::Forbidden(IllegalReason::IdentityOrPrimitiveWideningRequired);
    };
    CellStatus::Applicable(AssignmentFacts {
        result: input.target,
        conversion,
    })
}

pub(super) fn classify_constant_narrowing(
    input: ConversionInput,
) -> CellStatus<ConstantNarrowingFacts> {
    if is_constant_narrowing_pair(input.source, input.target) {
        CellStatus::Applicable(ConstantNarrowingFacts {
            result: input.target,
        })
    } else {
        CellStatus::Forbidden(IllegalReason::ConstantNarrowingPairRequired)
    }
}

pub(super) fn classify_cast(input: ConversionInput) -> CellStatus<CastFacts> {
    if (input.source.is_numeric() && input.target.is_numeric())
        || (input.source == Ty::Boolean && input.target == Ty::Boolean)
    {
        CellStatus::Applicable(CastFacts {
            result: input.target,
        })
    } else {
        CellStatus::Forbidden(IllegalReason::BooleanNumericCastForbidden)
    }
}

pub(super) fn classify_compound(input: CompoundInput) -> CellStatus<CompoundFacts> {
    let status = classify_binary(BinaryInput {
        op: input.op,
        left: input.target,
        right: input.right,
    });
    match status {
        CellStatus::Applicable(facts) => CellStatus::Applicable(CompoundFacts {
            result: input.target,
            promoted_operation: facts.result,
        }),
        CellStatus::Forbidden(reason) => CellStatus::Forbidden(reason),
    }
}

pub(super) fn classify_inc_dec(input: IncDecInput) -> CellStatus<IncDecFacts> {
    if !input.target.is_numeric() {
        return CellStatus::Forbidden(IllegalReason::NumericVariableRequired);
    }
    CellStatus::Applicable(IncDecFacts {
        result: input.target,
        promoted_operation: unary_numeric_promotion(input.target),
    })
}

fn unary_numeric_promotion(ty: Ty) -> Ty {
    match ty {
        Ty::Byte | Ty::Short | Ty::Char => Ty::Int,
        Ty::Int | Ty::Long | Ty::Float | Ty::Double => ty,
        Ty::Boolean => panic!("boolean has no unary numeric promotion"),
    }
}

fn binary_numeric_promotion(left: Ty, right: Ty) -> Ty {
    assert!(left.is_numeric() && right.is_numeric());
    if left == Ty::Double || right == Ty::Double {
        Ty::Double
    } else if left == Ty::Float || right == Ty::Float {
        Ty::Float
    } else if left == Ty::Long || right == Ty::Long {
        Ty::Long
    } else {
        Ty::Int
    }
}

fn is_primitive_widening(source: Ty, target: Ty) -> bool {
    match source {
        Ty::Byte => matches!(
            target,
            Ty::Short | Ty::Int | Ty::Long | Ty::Float | Ty::Double
        ),
        Ty::Short | Ty::Char => matches!(target, Ty::Int | Ty::Long | Ty::Float | Ty::Double),
        Ty::Int => matches!(target, Ty::Long | Ty::Float | Ty::Double),
        Ty::Long => matches!(target, Ty::Float | Ty::Double),
        Ty::Float => target == Ty::Double,
        Ty::Double | Ty::Boolean => false,
    }
}

fn is_constant_narrowing_pair(source: Ty, target: Ty) -> bool {
    matches!(
        (source, target),
        (Ty::Byte, Ty::Char)
            | (Ty::Short, Ty::Byte | Ty::Char)
            | (Ty::Char, Ty::Byte | Ty::Short)
            | (Ty::Int, Ty::Byte | Ty::Short | Ty::Char)
    )
}

fn print_descriptor(source: PrintSource) -> PrintDescriptor {
    match source {
        PrintSource::Primitive(Ty::Byte | Ty::Short | Ty::Int) => PrintDescriptor::Int,
        PrintSource::Primitive(Ty::Long) => PrintDescriptor::Long,
        PrintSource::Primitive(Ty::Float) => PrintDescriptor::Float,
        PrintSource::Primitive(Ty::Double) => PrintDescriptor::Double,
        PrintSource::Primitive(Ty::Boolean) => PrintDescriptor::Boolean,
        PrintSource::Primitive(Ty::Char) => PrintDescriptor::Char,
        PrintSource::String => PrintDescriptor::String,
    }
}

pub(super) fn literal_result(value: &Val) -> Ty {
    match value {
        Val::I(_) | Val::SpelledI { .. } => Ty::Int,
        Val::L(_) | Val::SpelledL { .. } => Ty::Long,
        Val::F(_) | Val::SpelledF { .. } => Ty::Float,
        Val::D(_) | Val::SpelledD { .. } => Ty::Double,
        Val::Bool(_) | Val::SpelledBool { .. } => Ty::Boolean,
        Val::C(_) | Val::SpelledC { .. } => Ty::Char,
    }
}

pub(super) fn local_result(declared: Ty) -> Ty {
    declared
}

pub(super) fn paren_result(operand: Ty) -> Ty {
    operand
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn inputs<I: Copy, F: Copy>(catalog: &Catalog<I, F>) -> Vec<I> {
        catalog.cells().iter().map(|cell| cell.input).collect()
    }

    fn assert_partition<I, F>(
        catalog: &Catalog<I, F>,
        expected_order: Vec<I>,
        expected_applicable: BTreeSet<I>,
        applicable_count: usize,
    ) where
        I: Copy + Ord + std::fmt::Debug,
        F: Copy + std::fmt::Debug,
    {
        assert_eq!(inputs(catalog), expected_order);
        let all: BTreeSet<_> = inputs(catalog).into_iter().collect();
        assert_eq!(all.len(), catalog.cells().len(), "duplicate catalog input");

        let applicable: BTreeSet<_> = catalog.applicable().map(|(input, _)| input).collect();
        let forbidden: BTreeSet<_> = catalog.forbidden().map(|(input, _)| input).collect();
        assert_eq!(applicable, expected_applicable);
        assert_eq!(applicable.len(), applicable_count);
        assert_eq!(forbidden, all.difference(&applicable).copied().collect());
        assert_eq!(applicable.len() + forbidden.len(), catalog.cells().len());
        assert!(
            catalog
                .forbidden()
                .all(|(_, reason)| IllegalReason::ALL.contains(&reason))
        );
    }

    fn binary_order() -> Vec<BinaryInput> {
        BinOp::ALL
            .into_iter()
            .flat_map(|op| {
                Ty::ALL.into_iter().flat_map(move |left| {
                    Ty::ALL
                        .into_iter()
                        .map(move |right| BinaryInput { op, left, right })
                })
            })
            .collect()
    }

    fn comparison_order() -> Vec<ComparisonInput> {
        CmpOp::ALL
            .into_iter()
            .flat_map(|op| {
                Ty::ALL.into_iter().flat_map(move |left| {
                    Ty::ALL
                        .into_iter()
                        .map(move |right| ComparisonInput { op, left, right })
                })
            })
            .collect()
    }

    fn logical_order() -> Vec<LogicalInput> {
        LogOp::ALL
            .into_iter()
            .flat_map(|op| {
                Ty::ALL.into_iter().flat_map(move |left| {
                    Ty::ALL
                        .into_iter()
                        .map(move |right| LogicalInput { op, left, right })
                })
            })
            .collect()
    }

    fn conversion_order() -> Vec<ConversionInput> {
        Ty::ALL
            .into_iter()
            .flat_map(|source| {
                Ty::ALL
                    .into_iter()
                    .map(move |target| ConversionInput { source, target })
            })
            .collect()
    }

    fn expected_numeric_promotion(left: Ty, right: Ty) -> Ty {
        match (left, right) {
            (Ty::Double, _) | (_, Ty::Double) => Ty::Double,
            (Ty::Float, _) | (_, Ty::Float) => Ty::Float,
            (Ty::Long, _) | (_, Ty::Long) => Ty::Long,
            _ => Ty::Int,
        }
    }

    fn expected_unary_promotion(ty: Ty) -> Ty {
        match ty {
            Ty::Byte | Ty::Short | Ty::Char => Ty::Int,
            Ty::Int | Ty::Long | Ty::Float | Ty::Double => ty,
            Ty::Boolean => panic!("boolean has no expected numeric promotion"),
        }
    }

    #[test]
    fn primitive_and_operator_orders_are_stable_and_unique() {
        assert_eq!(
            Ty::ALL,
            [
                Ty::Int,
                Ty::Long,
                Ty::Float,
                Ty::Double,
                Ty::Boolean,
                Ty::Char,
                Ty::Byte,
                Ty::Short,
            ]
        );
        assert_eq!(
            BinOp::ALL,
            [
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
            ]
        );
        assert_eq!(
            CmpOp::ALL,
            [
                CmpOp::Lt,
                CmpOp::Le,
                CmpOp::Gt,
                CmpOp::Ge,
                CmpOp::Eq,
                CmpOp::Ne
            ]
        );
        assert_eq!(LogOp::ALL, [LogOp::And, LogOp::Or]);
        assert_eq!(
            UnaryOp::ALL,
            [
                UnaryOp::NumericNegation,
                UnaryOp::IntegralComplement,
                UnaryOp::BooleanNot,
            ]
        );
        assert_eq!(
            IncDecOp::ALL,
            [
                IncDecOp::PrefixIncrement,
                IncDecOp::PrefixDecrement,
                IncDecOp::PostfixIncrement,
                IncDecOp::PostfixDecrement,
            ]
        );
        assert_eq!(
            PrintSource::ALL,
            [
                PrintSource::Primitive(Ty::Int),
                PrintSource::Primitive(Ty::Long),
                PrintSource::Primitive(Ty::Float),
                PrintSource::Primitive(Ty::Double),
                PrintSource::Primitive(Ty::Boolean),
                PrintSource::Primitive(Ty::Char),
                PrintSource::Primitive(Ty::Byte),
                PrintSource::Primitive(Ty::Short),
                PrintSource::String,
            ]
        );
        assert_eq!(
            IllegalReason::ALL,
            [
                IllegalReason::NumericOperandsRequired,
                IllegalReason::IntegralOperandsRequired,
                IllegalReason::BooleanOperandsRequired,
                IllegalReason::NumericOrBooleanOperandsRequired,
                IllegalReason::NumericOperandRequired,
                IllegalReason::IntegralOperandRequired,
                IllegalReason::BooleanOperandRequired,
                IllegalReason::IdentityOrPrimitiveWideningRequired,
                IllegalReason::ConstantNarrowingPairRequired,
                IllegalReason::BooleanNumericCastForbidden,
                IllegalReason::NumericVariableRequired,
            ]
        );

        assert_eq!(Ty::ALL.into_iter().collect::<BTreeSet<_>>().len(), 8);
        assert_eq!(BinOp::ALL.into_iter().collect::<BTreeSet<_>>().len(), 11);
        assert_eq!(CmpOp::ALL.into_iter().collect::<BTreeSet<_>>().len(), 6);
        assert_eq!(LogOp::ALL.into_iter().collect::<BTreeSet<_>>().len(), 2);
        assert_eq!(UnaryOp::ALL.into_iter().collect::<BTreeSet<_>>().len(), 3);
        assert_eq!(IncDecOp::ALL.into_iter().collect::<BTreeSet<_>>().len(), 4);
        assert_eq!(
            PrintSource::ALL.into_iter().collect::<BTreeSet<_>>().len(),
            9
        );
        assert_eq!(
            IllegalReason::ALL
                .into_iter()
                .collect::<BTreeSet<_>>()
                .len(),
            11
        );
    }

    #[test]
    fn binary_catalog_is_the_exact_398_of_704_product() {
        let expected: BTreeSet<_> = binary_order()
            .into_iter()
            .filter(|input| {
                if input.op.is_shift() {
                    input.left.is_integral() && input.right.is_integral()
                } else if input.op.is_bitwise() {
                    (input.left.is_integral() && input.right.is_integral())
                        || (input.left == Ty::Boolean && input.right == Ty::Boolean)
                } else {
                    input.left.is_numeric() && input.right.is_numeric()
                }
            })
            .collect();
        let catalog = binary_catalog();
        assert_eq!(catalog.cells().len(), 11 * 8 * 8);
        assert_partition(&catalog, binary_order(), expected, 398);
    }

    #[test]
    fn comparison_and_logical_catalogs_are_exact_products() {
        let expected_comparisons: BTreeSet<_> = comparison_order()
            .into_iter()
            .filter(|input| {
                (input.left.is_numeric() && input.right.is_numeric())
                    || (!input.op.is_order()
                        && input.left == Ty::Boolean
                        && input.right == Ty::Boolean)
            })
            .collect();
        let comparisons = comparison_catalog();
        assert_eq!(comparisons.cells().len(), 6 * 8 * 8);
        assert_partition(&comparisons, comparison_order(), expected_comparisons, 296);

        let expected_logical: BTreeSet<_> = logical_order()
            .into_iter()
            .filter(|input| input.left == Ty::Boolean && input.right == Ty::Boolean)
            .collect();
        let logical = logical_catalog();
        assert_eq!(logical.cells().len(), 2 * 8 * 8);
        assert_partition(&logical, logical_order(), expected_logical, 2);
    }

    #[test]
    fn unary_catalog_is_the_exact_13_of_24_product() {
        let order: Vec<_> = UnaryOp::ALL
            .into_iter()
            .flat_map(|op| {
                Ty::ALL
                    .into_iter()
                    .map(move |operand| UnaryInput { op, operand })
            })
            .collect();
        let expected: BTreeSet<_> = order
            .iter()
            .copied()
            .filter(|input| match input.op {
                UnaryOp::NumericNegation => input.operand.is_numeric(),
                UnaryOp::IntegralComplement => input.operand.is_integral(),
                UnaryOp::BooleanNot => input.operand == Ty::Boolean,
            })
            .collect();
        let catalog = unary_catalog();
        assert_eq!(catalog.cells().len(), 3 * 8);
        assert_partition(&catalog, order, expected, 13);
    }

    #[test]
    fn conversion_catalogs_are_exact_and_constant_narrowing_is_separate() {
        let order = conversion_order();
        let expected_assignments: BTreeSet<_> = order
            .iter()
            .copied()
            .filter(|input| match input.source {
                Ty::Byte => matches!(
                    input.target,
                    Ty::Byte | Ty::Short | Ty::Int | Ty::Long | Ty::Float | Ty::Double
                ),
                Ty::Short => matches!(
                    input.target,
                    Ty::Short | Ty::Int | Ty::Long | Ty::Float | Ty::Double
                ),
                Ty::Char => matches!(
                    input.target,
                    Ty::Char | Ty::Int | Ty::Long | Ty::Float | Ty::Double
                ),
                Ty::Int => matches!(input.target, Ty::Int | Ty::Long | Ty::Float | Ty::Double),
                Ty::Long => matches!(input.target, Ty::Long | Ty::Float | Ty::Double),
                Ty::Float => matches!(input.target, Ty::Float | Ty::Double),
                Ty::Double => input.target == Ty::Double,
                Ty::Boolean => input.target == Ty::Boolean,
            })
            .collect();
        let assignments = assignment_catalog();
        assert_partition(&assignments, order.clone(), expected_assignments, 27);

        let expected_narrowing: BTreeSet<_> = [
            (Ty::Byte, Ty::Char),
            (Ty::Short, Ty::Byte),
            (Ty::Short, Ty::Char),
            (Ty::Char, Ty::Byte),
            (Ty::Char, Ty::Short),
            (Ty::Int, Ty::Byte),
            (Ty::Int, Ty::Short),
            (Ty::Int, Ty::Char),
        ]
        .into_iter()
        .map(|(source, target)| ConversionInput { source, target })
        .collect();
        let narrowing = constant_narrowing_catalog();
        assert_partition(&narrowing, order.clone(), expected_narrowing, 8);

        let expected_casts: BTreeSet<_> = order
            .iter()
            .copied()
            .filter(|input| {
                (input.source.is_numeric() && input.target.is_numeric())
                    || (input.source == Ty::Boolean && input.target == Ty::Boolean)
            })
            .collect();
        let casts = cast_catalog();
        assert_partition(&casts, order, expected_casts, 50);
    }

    #[test]
    fn compound_catalog_is_the_exact_398_of_704_product() {
        let order: Vec<_> = BinOp::ALL
            .into_iter()
            .flat_map(|op| {
                Ty::ALL.into_iter().flat_map(move |target| {
                    Ty::ALL
                        .into_iter()
                        .map(move |right| CompoundInput { op, target, right })
                })
            })
            .collect();
        let expected: BTreeSet<_> = order
            .iter()
            .copied()
            .filter(|input| {
                if input.op.is_shift() {
                    input.target.is_integral() && input.right.is_integral()
                } else if input.op.is_bitwise() {
                    (input.target.is_integral() && input.right.is_integral())
                        || (input.target == Ty::Boolean && input.right == Ty::Boolean)
                } else {
                    input.target.is_numeric() && input.right.is_numeric()
                }
            })
            .collect();
        let catalog = compound_catalog();
        assert_eq!(catalog.cells().len(), 11 * 8 * 8);
        assert_partition(&catalog, order, expected, 398);
    }

    #[test]
    fn inc_dec_catalog_is_the_exact_28_of_32_product() {
        let order: Vec<_> = IncDecOp::ALL
            .into_iter()
            .flat_map(|op| {
                Ty::ALL
                    .into_iter()
                    .map(move |target| IncDecInput { op, target })
            })
            .collect();
        let expected: BTreeSet<_> = order
            .iter()
            .copied()
            .filter(|input| input.target.is_numeric())
            .collect();
        let catalog = inc_dec_catalog();
        assert_eq!(catalog.cells().len(), 4 * 8);
        assert_partition(&catalog, order, expected, 28);
    }

    #[test]
    fn applicable_cells_retain_all_result_and_promotion_facts() {
        for (input, facts) in binary_catalog().applicable() {
            if input.op.is_shift() {
                assert_eq!(facts.result, expected_unary_promotion(input.left));
                assert_eq!(facts.left_promoted, expected_unary_promotion(input.left));
                assert_eq!(facts.right_promoted, expected_unary_promotion(input.right));
            } else if input.left == Ty::Boolean {
                assert_eq!(
                    facts,
                    BinaryFacts {
                        result: Ty::Boolean,
                        left_promoted: Ty::Boolean,
                        right_promoted: Ty::Boolean,
                    }
                );
            } else {
                let promoted = expected_numeric_promotion(input.left, input.right);
                assert_eq!(facts.result, promoted);
                assert_eq!(facts.left_promoted, promoted);
                assert_eq!(facts.right_promoted, promoted);
            }
        }
        for (input, facts) in comparison_catalog().applicable() {
            assert_eq!(facts.result, Ty::Boolean);
            let promoted = if input.left == Ty::Boolean {
                Ty::Boolean
            } else {
                expected_numeric_promotion(input.left, input.right)
            };
            assert_eq!(facts.promoted_operand, promoted);
        }
        assert!(
            logical_catalog()
                .applicable()
                .all(|(_, facts)| facts.result == Ty::Boolean)
        );
        for (input, facts) in unary_catalog().applicable() {
            let promoted = if input.operand == Ty::Boolean {
                Ty::Boolean
            } else {
                expected_unary_promotion(input.operand)
            };
            assert_eq!(facts.result, promoted);
            assert_eq!(facts.promoted_operand, promoted);
        }
        for (input, facts) in compound_catalog().applicable() {
            let promoted = if input.target == Ty::Boolean {
                Ty::Boolean
            } else if input.op.is_shift() {
                expected_unary_promotion(input.target)
            } else {
                expected_numeric_promotion(input.target, input.right)
            };
            assert_eq!(facts.result, input.target);
            assert_eq!(facts.promoted_operation, promoted);
        }
        for (input, facts) in inc_dec_catalog().applicable() {
            assert_eq!(facts.result, input.target);
            assert_eq!(
                facts.promoted_operation,
                expected_unary_promotion(input.target)
            );
        }

        for (input, facts) in assignment_catalog().applicable() {
            assert_eq!(facts.result, input.target);
            let expected = if input.source == input.target {
                AssignmentConversion::Identity
            } else {
                AssignmentConversion::PrimitiveWidening
            };
            assert_eq!(facts.conversion, expected);
        }
        assert!(
            constant_narrowing_catalog()
                .applicable()
                .all(|(input, facts)| facts.result == input.target)
        );
        assert!(
            cast_catalog()
                .applicable()
                .all(|(input, facts)| facts.result == input.target)
        );
    }

    #[test]
    fn print_catalog_preserves_source_kind_and_descriptor() {
        let catalog = print_catalog();
        assert_eq!(
            inputs(&catalog),
            [
                PrintSource::Primitive(Ty::Int),
                PrintSource::Primitive(Ty::Long),
                PrintSource::Primitive(Ty::Float),
                PrintSource::Primitive(Ty::Double),
                PrintSource::Primitive(Ty::Boolean),
                PrintSource::Primitive(Ty::Char),
                PrintSource::Primitive(Ty::Byte),
                PrintSource::Primitive(Ty::Short),
                PrintSource::String,
            ]
        );
        assert_eq!(catalog.cells().len(), 9);
        assert_eq!(catalog.applicable().count(), 9);
        assert_eq!(catalog.forbidden().count(), 0);

        let applicable: Vec<_> = catalog.applicable().collect();
        assert!(
            applicable
                .iter()
                .all(|(source, facts)| *source == facts.source)
        );
        assert_eq!(
            applicable
                .iter()
                .filter(|(_, facts)| facts.descriptor == PrintDescriptor::Int)
                .map(|(source, _)| *source)
                .collect::<Vec<_>>(),
            [
                PrintSource::Primitive(Ty::Int),
                PrintSource::Primitive(Ty::Byte),
                PrintSource::Primitive(Ty::Short),
            ]
        );
        assert_eq!(PrintDescriptor::Int.descriptor(), "(I)V");
        assert_eq!(PrintDescriptor::Long.descriptor(), "(J)V");
        assert_eq!(PrintDescriptor::Float.descriptor(), "(F)V");
        assert_eq!(PrintDescriptor::Double.descriptor(), "(D)V");
        assert_eq!(PrintDescriptor::Boolean.descriptor(), "(Z)V");
        assert_eq!(PrintDescriptor::Char.descriptor(), "(C)V");
        assert_eq!(
            PrintDescriptor::String.descriptor(),
            "(Ljava/lang/String;)V"
        );
        assert_eq!(
            applicable
                .iter()
                .map(|(source, facts)| (*source, facts.descriptor))
                .collect::<Vec<_>>(),
            [
                (PrintSource::Primitive(Ty::Int), PrintDescriptor::Int),
                (PrintSource::Primitive(Ty::Long), PrintDescriptor::Long),
                (PrintSource::Primitive(Ty::Float), PrintDescriptor::Float),
                (PrintSource::Primitive(Ty::Double), PrintDescriptor::Double,),
                (
                    PrintSource::Primitive(Ty::Boolean),
                    PrintDescriptor::Boolean,
                ),
                (PrintSource::Primitive(Ty::Char), PrintDescriptor::Char),
                (PrintSource::Primitive(Ty::Byte), PrintDescriptor::Int),
                (PrintSource::Primitive(Ty::Short), PrintDescriptor::Int),
                (PrintSource::String, PrintDescriptor::String),
            ]
        );
    }
}
