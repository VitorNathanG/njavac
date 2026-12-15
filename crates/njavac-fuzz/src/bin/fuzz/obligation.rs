use sha2::{Digest, Sha256};

use crate::legality::{
    IncDecOp, PrintSource, UnaryOp, assignment_catalog, binary_catalog, cast_catalog,
    comparison_catalog, compound_catalog, inc_dec_catalog, logical_catalog, print_catalog,
    unary_catalog,
};
use crate::model::{BinOp, CmpOp, LogOp, Ty};

pub(super) const EXPECTED_SCHEDULE_FINGERPRINT: &str =
    "f6a9f50ac885845dada88b780abce54ae69cf71c64045681a8f142b55ff6fc94";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum AssignmentSite {
    Declaration,
    Assignment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum InteractionKey {
    Binary {
        op: BinOp,
        left: Ty,
        right: Ty,
        result: Ty,
    },
    Comparison {
        op: CmpOp,
        left: Ty,
        right: Ty,
        result: Ty,
    },
    Logical {
        op: LogOp,
        left: Ty,
        right: Ty,
        result: Ty,
    },
    Unary {
        op: UnaryOp,
        operand: Ty,
        result: Ty,
    },
    AssignmentConversion {
        site: AssignmentSite,
        source: Ty,
        target: Ty,
    },
    Cast {
        source: Ty,
        target: Ty,
    },
    Compound {
        op: BinOp,
        target: Ty,
        right: Ty,
        result: Ty,
    },
    IncDec {
        op: IncDecOp,
        target: Ty,
    },
    Print {
        source: PrintSource,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum WitnessVariant {
    Minimal,
    Noisy,
}

impl WitnessVariant {
    pub(super) const ALL: [WitnessVariant; 2] = [WitnessVariant::Minimal, WitnessVariant::Noisy];

    pub(super) fn label(self) -> &'static str {
        match self {
            WitnessVariant::Minimal => "minimal",
            WitnessVariant::Noisy => "noisy",
        }
    }

    pub(super) fn class_suffix(self) -> char {
        match self {
            WitnessVariant::Minimal => 'M',
            WitnessVariant::Noisy => 'N',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct ObligationRequest {
    pub(super) key: InteractionKey,
    pub(super) variant: WitnessVariant,
}

impl ObligationRequest {
    pub(super) fn stable_id(self) -> String {
        format!("semantic/{}/{}", self.key.stable_id(), self.variant.label())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum InteractionCategory {
    Binary,
    Comparison,
    Logical,
    Unary,
    AssignmentConversion,
    Cast,
    Compound,
    IncDec,
    Print,
}

impl InteractionCategory {
    pub(super) const ALL: [InteractionCategory; 9] = [
        InteractionCategory::Binary,
        InteractionCategory::Comparison,
        InteractionCategory::Logical,
        InteractionCategory::Unary,
        InteractionCategory::AssignmentConversion,
        InteractionCategory::Cast,
        InteractionCategory::Compound,
        InteractionCategory::IncDec,
        InteractionCategory::Print,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            InteractionCategory::Binary => "binary",
            InteractionCategory::Comparison => "comparison",
            InteractionCategory::Logical => "logical",
            InteractionCategory::Unary => "unary",
            InteractionCategory::AssignmentConversion => "assignment-conversion",
            InteractionCategory::Cast => "cast",
            InteractionCategory::Compound => "compound",
            InteractionCategory::IncDec => "inc-dec",
            InteractionCategory::Print => "print",
        }
    }
}

impl InteractionKey {
    pub(super) fn category(self) -> InteractionCategory {
        match self {
            InteractionKey::Binary { .. } => InteractionCategory::Binary,
            InteractionKey::Comparison { .. } => InteractionCategory::Comparison,
            InteractionKey::Logical { .. } => InteractionCategory::Logical,
            InteractionKey::Unary { .. } => InteractionCategory::Unary,
            InteractionKey::AssignmentConversion { .. } => {
                InteractionCategory::AssignmentConversion
            }
            InteractionKey::Cast { .. } => InteractionCategory::Cast,
            InteractionKey::Compound { .. } => InteractionCategory::Compound,
            InteractionKey::IncDec { .. } => InteractionCategory::IncDec,
            InteractionKey::Print { .. } => InteractionCategory::Print,
        }
    }

    pub(super) fn stable_id(self) -> String {
        match self {
            InteractionKey::Binary {
                op,
                left,
                right,
                result,
            } => format!(
                "binary.{}.{}.{}.{}",
                bin_label(op),
                ty_label(left),
                ty_label(right),
                ty_label(result)
            ),
            InteractionKey::Comparison {
                op,
                left,
                right,
                result,
            } => format!(
                "comparison.{}.{}.{}.{}",
                cmp_label(op),
                ty_label(left),
                ty_label(right),
                ty_label(result)
            ),
            InteractionKey::Logical {
                op,
                left,
                right,
                result,
            } => format!(
                "logical.{}.{}.{}.{}",
                log_label(op),
                ty_label(left),
                ty_label(right),
                ty_label(result)
            ),
            InteractionKey::Unary {
                op,
                operand,
                result,
            } => format!(
                "unary.{}.{}.{}",
                unary_label(op),
                ty_label(operand),
                ty_label(result)
            ),
            InteractionKey::AssignmentConversion {
                site,
                source,
                target,
            } => format!(
                "assignment-conversion.{}.{}.{}",
                assignment_site_label(site),
                ty_label(source),
                ty_label(target)
            ),
            InteractionKey::Cast { source, target } => {
                format!("cast.{}.{}", ty_label(source), ty_label(target))
            }
            InteractionKey::Compound {
                op,
                target,
                right,
                result,
            } => format!(
                "compound.{}.{}.{}.{}",
                bin_label(op),
                ty_label(target),
                ty_label(right),
                ty_label(result)
            ),
            InteractionKey::IncDec { op, target } => {
                format!("inc-dec.{}.{}", inc_dec_label(op), ty_label(target))
            }
            InteractionKey::Print { source } => match source {
                PrintSource::Primitive(ty) => format!("print.{}", ty_label(ty)),
                PrintSource::String => "print.string".to_string(),
            },
        }
    }
}

/// The Stage 5 key order is a projection of the legality catalogs. No accepted
/// interaction cell is maintained in a second table.
pub(super) fn interaction_keys() -> Vec<InteractionKey> {
    let mut keys = Vec::new();
    keys.extend(
        binary_catalog()
            .applicable()
            .map(|(input, facts)| InteractionKey::Binary {
                op: input.op,
                left: input.left,
                right: input.right,
                result: facts.result,
            }),
    );
    keys.extend(comparison_catalog().applicable().map(|(input, facts)| {
        InteractionKey::Comparison {
            op: input.op,
            left: input.left,
            right: input.right,
            result: facts.result,
        }
    }));
    keys.extend(
        logical_catalog()
            .applicable()
            .map(|(input, facts)| InteractionKey::Logical {
                op: input.op,
                left: input.left,
                right: input.right,
                result: facts.result,
            }),
    );
    keys.extend(
        unary_catalog()
            .applicable()
            .map(|(input, facts)| InteractionKey::Unary {
                op: input.op,
                operand: input.operand,
                result: facts.result,
            }),
    );
    for site in [AssignmentSite::Declaration, AssignmentSite::Assignment] {
        keys.extend(assignment_catalog().applicable().map(|(input, _)| {
            InteractionKey::AssignmentConversion {
                site,
                source: input.source,
                target: input.target,
            }
        }));
    }
    keys.extend(
        cast_catalog()
            .applicable()
            .map(|(input, _)| InteractionKey::Cast {
                source: input.source,
                target: input.target,
            }),
    );
    keys.extend(
        compound_catalog()
            .applicable()
            .map(|(input, facts)| InteractionKey::Compound {
                op: input.op,
                target: input.target,
                right: input.right,
                result: facts.result,
            }),
    );
    keys.extend(
        inc_dec_catalog()
            .applicable()
            .map(|(input, _)| InteractionKey::IncDec {
                op: input.op,
                target: input.target,
            }),
    );
    keys.extend(
        print_catalog()
            .applicable()
            .map(|(source, _)| InteractionKey::Print { source }),
    );
    keys
}

pub(super) fn schedule_fingerprint(keys: &[InteractionKey]) -> String {
    let mut digest = Sha256::new();
    for key in keys {
        digest.update(key.stable_id().as_bytes());
        digest.update(b"\n");
    }
    format!("{:x}", digest.finalize())
}

fn ty_label(ty: Ty) -> &'static str {
    ty.kw()
}

fn bin_label(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "add",
        BinOp::Sub => "sub",
        BinOp::Mul => "mul",
        BinOp::Div => "div",
        BinOp::Rem => "rem",
        BinOp::BAnd => "bit-and",
        BinOp::BOr => "bit-or",
        BinOp::BXor => "bit-xor",
        BinOp::Shl => "shift-left",
        BinOp::Shr => "shift-right",
        BinOp::Ushr => "unsigned-shift-right",
    }
}

fn cmp_label(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Lt => "less-than",
        CmpOp::Le => "less-equal",
        CmpOp::Gt => "greater-than",
        CmpOp::Ge => "greater-equal",
        CmpOp::Eq => "equal",
        CmpOp::Ne => "not-equal",
    }
}

fn log_label(op: LogOp) -> &'static str {
    match op {
        LogOp::And => "and",
        LogOp::Or => "or",
    }
}

fn unary_label(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::NumericNegation => "negate",
        UnaryOp::IntegralComplement => "complement",
        UnaryOp::BooleanNot => "not",
    }
}

fn assignment_site_label(site: AssignmentSite) -> &'static str {
    match site {
        AssignmentSite::Declaration => "declaration",
        AssignmentSite::Assignment => "assignment",
    }
}

fn inc_dec_label(op: IncDecOp) -> &'static str {
    match op {
        IncDecOp::PrefixIncrement => "prefix-increment",
        IncDecOp::PrefixDecrement => "prefix-decrement",
        IncDecOp::PostfixIncrement => "postfix-increment",
        IncDecOp::PostfixDecrement => "postfix-decrement",
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use crate::legality::{
        CellStatus, assignment_catalog, binary_catalog, cast_catalog, comparison_catalog,
        compound_catalog, inc_dec_catalog, logical_catalog, print_catalog, unary_catalog,
    };

    use super::*;

    #[test]
    fn keys_are_the_exact_ordered_applicable_catalog_projection() {
        let keys = interaction_keys();
        assert_eq!(keys.len(), 1_248);
        assert_eq!(keys.iter().copied().collect::<BTreeSet<_>>().len(), 1_248);

        let counts: Vec<_> = InteractionCategory::ALL
            .into_iter()
            .map(|category| keys.iter().filter(|key| key.category() == category).count())
            .collect();
        assert_eq!(counts, [398, 296, 2, 13, 54, 50, 398, 28, 9]);

        let mut expected = Vec::new();
        expected.extend(binary_catalog().applicable().map(|(input, facts)| {
            InteractionKey::Binary {
                op: input.op,
                left: input.left,
                right: input.right,
                result: facts.result,
            }
        }));
        expected.extend(comparison_catalog().applicable().map(|(input, facts)| {
            InteractionKey::Comparison {
                op: input.op,
                left: input.left,
                right: input.right,
                result: facts.result,
            }
        }));
        expected.extend(logical_catalog().applicable().map(|(input, facts)| {
            InteractionKey::Logical {
                op: input.op,
                left: input.left,
                right: input.right,
                result: facts.result,
            }
        }));
        expected.extend(
            unary_catalog()
                .applicable()
                .map(|(input, facts)| InteractionKey::Unary {
                    op: input.op,
                    operand: input.operand,
                    result: facts.result,
                }),
        );
        for site in [AssignmentSite::Declaration, AssignmentSite::Assignment] {
            expected.extend(assignment_catalog().applicable().map(|(input, _)| {
                InteractionKey::AssignmentConversion {
                    site,
                    source: input.source,
                    target: input.target,
                }
            }));
        }
        expected.extend(
            cast_catalog()
                .applicable()
                .map(|(input, _)| InteractionKey::Cast {
                    source: input.source,
                    target: input.target,
                }),
        );
        expected.extend(compound_catalog().applicable().map(|(input, facts)| {
            InteractionKey::Compound {
                op: input.op,
                target: input.target,
                right: input.right,
                result: facts.result,
            }
        }));
        expected.extend(
            inc_dec_catalog()
                .applicable()
                .map(|(input, _)| InteractionKey::IncDec {
                    op: input.op,
                    target: input.target,
                }),
        );
        expected.extend(
            print_catalog()
                .applicable()
                .map(|(source, _)| InteractionKey::Print { source }),
        );
        assert_eq!(keys, expected);
        assert_eq!(schedule_fingerprint(&keys), EXPECTED_SCHEDULE_FINGERPRINT);
    }

    #[test]
    fn no_key_projects_a_forbidden_catalog_cell() {
        for key in interaction_keys() {
            let status_is_applicable = match key {
                InteractionKey::Binary {
                    op, left, right, ..
                } => binary_catalog().cells().iter().any(|cell| {
                    cell.input.op == op
                        && cell.input.left == left
                        && cell.input.right == right
                        && matches!(cell.status, CellStatus::Applicable(_))
                }),
                InteractionKey::Comparison {
                    op, left, right, ..
                } => comparison_catalog().cells().iter().any(|cell| {
                    cell.input.op == op
                        && cell.input.left == left
                        && cell.input.right == right
                        && matches!(cell.status, CellStatus::Applicable(_))
                }),
                InteractionKey::Logical {
                    op, left, right, ..
                } => logical_catalog().cells().iter().any(|cell| {
                    cell.input.op == op
                        && cell.input.left == left
                        && cell.input.right == right
                        && matches!(cell.status, CellStatus::Applicable(_))
                }),
                InteractionKey::Unary { op, operand, .. } => {
                    unary_catalog().cells().iter().any(|cell| {
                        cell.input.op == op
                            && cell.input.operand == operand
                            && matches!(cell.status, CellStatus::Applicable(_))
                    })
                }
                InteractionKey::AssignmentConversion { source, target, .. } => {
                    assignment_catalog().cells().iter().any(|cell| {
                        cell.input.source == source
                            && cell.input.target == target
                            && matches!(cell.status, CellStatus::Applicable(_))
                    })
                }
                InteractionKey::Cast { source, target } => {
                    cast_catalog().cells().iter().any(|cell| {
                        cell.input.source == source
                            && cell.input.target == target
                            && matches!(cell.status, CellStatus::Applicable(_))
                    })
                }
                InteractionKey::Compound {
                    op, target, right, ..
                } => compound_catalog().cells().iter().any(|cell| {
                    cell.input.op == op
                        && cell.input.target == target
                        && cell.input.right == right
                        && matches!(cell.status, CellStatus::Applicable(_))
                }),
                InteractionKey::IncDec { op, target } => {
                    inc_dec_catalog().cells().iter().any(|cell| {
                        cell.input.op == op
                            && cell.input.target == target
                            && matches!(cell.status, CellStatus::Applicable(_))
                    })
                }
                InteractionKey::Print { source } => print_catalog().cells().iter().any(|cell| {
                    cell.input == source && matches!(cell.status, CellStatus::Applicable(_))
                }),
            };
            assert!(status_is_applicable, "forbidden key {}", key.stable_id());
        }
    }
}
