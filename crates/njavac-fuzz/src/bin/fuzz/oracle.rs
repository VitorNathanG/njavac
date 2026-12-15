use std::any::Any;

use njavac::diagnostic::{CompileResult, Diagnostic, DiagnosticCode, ErrorKind};
use njavac::span::Span;

use crate::model::CasePolicy;

/// The complete result of invoking njavac on one generated source.
pub(super) enum NjavacOutcome {
    Accepted(Vec<u8>),
    Unsupported(Diagnostic),
    SyntaxError(Diagnostic),
    InternalPanic(String),
}

impl NjavacOutcome {
    /// Consumers such as the minimizer only operate on accepted class bytes.
    pub(super) fn accepted_bytes(self) -> Option<Vec<u8>> {
        match self {
            Self::Accepted(bytes) => Some(bytes),
            Self::Unsupported(_) | Self::SyntaxError(_) | Self::InternalPanic(_) => None,
        }
    }
}

/// Compile `src` in-process and preserve every candidate outcome. The
/// `source_arg` must match the class and filename token.
pub(super) fn njavac_compile(src: &str, source_arg: &str) -> NjavacOutcome {
    capture_outcome(|| njavac::compile(src, source_arg))
}

fn capture_outcome<F>(compile: F) -> NjavacOutcome
where
    F: FnOnce() -> CompileResult<Vec<u8>>,
{
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(compile)) {
        Ok(Ok(bytes)) => NjavacOutcome::Accepted(bytes),
        Ok(Err(diagnostic)) => match diagnostic.kind() {
            ErrorKind::Unsupported => NjavacOutcome::Unsupported(diagnostic),
            ErrorKind::SyntaxError => NjavacOutcome::SyntaxError(diagnostic),
        },
        Err(payload) => NjavacOutcome::InternalPanic(panic_payload(&payload)),
    }
}

fn panic_payload(payload: &Box<dyn Any + Send>) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic payload".to_string())
}

/// Deterministically prove that returned diagnostics and invariant panics remain
/// distinct without depending on malformed input to trigger compiler internals.
pub(super) fn selftest_outcome_capture() -> Result<(), String> {
    let unsupported = capture_outcome(|| {
        Err(Diagnostic::unsupported_syntax(
            Span::empty(0),
            "selftest unsupported",
        ))
    });
    if !matches!(
        classify(CasePolicy::CurrentAcceptance, Some(&[]), unsupported),
        Outcome::CurrentUnsupported(_)
    ) {
        return Err("unsupported diagnostic was misclassified".to_string());
    }

    let syntax = capture_outcome(|| Err(Diagnostic::parse(Span::empty(0), "selftest syntax")));
    if !matches!(
        classify(CasePolicy::CurrentAcceptance, Some(&[]), syntax),
        Outcome::NjavacSyntaxError(_)
    ) {
        return Err("syntax diagnostic was not classified as an invalid rejection".to_string());
    }

    let panic = capture_outcome(|| panic!("selftest injected invariant panic"));
    match classify(CasePolicy::CurrentAcceptance, Some(&[]), panic) {
        Outcome::NjavacInternalPanic(detail) if detail == "selftest injected invariant panic" => {}
        Outcome::NjavacInternalPanic(detail) => {
            return Err(format!("panic payload was not preserved: {detail}"));
        }
        _ => return Err("injected panic was not classified as an internal failure".to_string()),
    }
    Ok(())
}

/// Reference/candidate classification after applying javac-first oracle precedence.
/// Accepted classes are compared by the execution observer, never by byte equality.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome<'a> {
    CurrentReferenceRejected,
    CurrentUnsupported(Diagnostic),
    NjavacSyntaxError(Diagnostic),
    NjavacInternalPanic(String),
    Accepted {
        reference: &'a [u8],
        candidate: Vec<u8>,
    },
    ExpectedUnsupported(ExpectedUnsupportedOutcome),
    ReferenceNegative(ReferenceNegativeOutcome),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ExpectedUnsupportedOutcome {
    Pass,
    Failure(ExpectedUnsupportedFailure),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ExpectedUnsupportedFailure {
    ReferenceRejected {
        expected: DiagnosticCode,
    },
    NjavacAccepted {
        expected: DiagnosticCode,
        byte_len: usize,
    },
    DiagnosticMismatch {
        expected: DiagnosticCode,
        actual: Diagnostic,
    },
    InternalPanic {
        expected: DiagnosticCode,
        detail: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ReferenceNegativeOutcome {
    Pass,
    Failure(ReferenceNegativeFailure),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ReferenceNegativeFailure {
    JavacAccepted {
        expected: DiagnosticCode,
    },
    NjavacAccepted {
        expected: DiagnosticCode,
        byte_len: usize,
    },
    DiagnosticMismatch {
        expected: DiagnosticCode,
        actual: Diagnostic,
    },
    InternalPanic {
        expected: DiagnosticCode,
        detail: String,
    },
}

/// Apply the case's complete reference/candidate policy. Class presence is the
/// reference acceptance signal after task-level infrastructure failures have
/// already been removed by the caller; accepted pairs proceed to observation.
pub(super) fn classify<'a>(
    policy: CasePolicy,
    javac: Option<&'a [u8]>,
    njavac: NjavacOutcome,
) -> Outcome<'a> {
    match policy {
        CasePolicy::CurrentAcceptance => {
            let Some(javac) = javac else {
                return Outcome::CurrentReferenceRejected;
            };
            match njavac {
                NjavacOutcome::Unsupported(diagnostic) => Outcome::CurrentUnsupported(diagnostic),
                NjavacOutcome::SyntaxError(diagnostic) => Outcome::NjavacSyntaxError(diagnostic),
                NjavacOutcome::InternalPanic(detail) => Outcome::NjavacInternalPanic(detail),
                NjavacOutcome::Accepted(candidate) => Outcome::Accepted {
                    reference: javac,
                    candidate,
                },
            }
        }
        CasePolicy::ExpectedUnsupported { code: expected } => {
            debug_assert_eq!(expected.kind(), ErrorKind::Unsupported);
            if javac.is_none() {
                return Outcome::ExpectedUnsupported(ExpectedUnsupportedOutcome::Failure(
                    ExpectedUnsupportedFailure::ReferenceRejected { expected },
                ));
            }
            let outcome =
                match njavac {
                    NjavacOutcome::Unsupported(diagnostic) if diagnostic.code == expected => {
                        ExpectedUnsupportedOutcome::Pass
                    }
                    NjavacOutcome::Unsupported(actual) | NjavacOutcome::SyntaxError(actual) => {
                        ExpectedUnsupportedOutcome::Failure(
                            ExpectedUnsupportedFailure::DiagnosticMismatch { expected, actual },
                        )
                    }
                    NjavacOutcome::Accepted(bytes) => ExpectedUnsupportedOutcome::Failure(
                        ExpectedUnsupportedFailure::NjavacAccepted {
                            expected,
                            byte_len: bytes.len(),
                        },
                    ),
                    NjavacOutcome::InternalPanic(detail) => ExpectedUnsupportedOutcome::Failure(
                        ExpectedUnsupportedFailure::InternalPanic { expected, detail },
                    ),
                };
            Outcome::ExpectedUnsupported(outcome)
        }
        CasePolicy::ReferenceNegative { code: expected } => {
            if javac.is_some() {
                return Outcome::ReferenceNegative(ReferenceNegativeOutcome::Failure(
                    ReferenceNegativeFailure::JavacAccepted { expected },
                ));
            }
            let outcome = match njavac {
                NjavacOutcome::Unsupported(diagnostic) | NjavacOutcome::SyntaxError(diagnostic)
                    if diagnostic.code == expected =>
                {
                    ReferenceNegativeOutcome::Pass
                }
                NjavacOutcome::Unsupported(actual) | NjavacOutcome::SyntaxError(actual) => {
                    ReferenceNegativeOutcome::Failure(
                        ReferenceNegativeFailure::DiagnosticMismatch { expected, actual },
                    )
                }
                NjavacOutcome::Accepted(bytes) => {
                    ReferenceNegativeOutcome::Failure(ReferenceNegativeFailure::NjavacAccepted {
                        expected,
                        byte_len: bytes.len(),
                    })
                }
                NjavacOutcome::InternalPanic(detail) => {
                    ReferenceNegativeOutcome::Failure(ReferenceNegativeFailure::InternalPanic {
                        expected,
                        detail,
                    })
                }
            };
            Outcome::ReferenceNegative(outcome)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diagnostic(code: DiagnosticCode) -> Diagnostic {
        Diagnostic::error(code, Span::empty(0), format!("synthetic {code}"))
    }

    #[test]
    fn current_acceptance_is_strict_and_preserves_accepted_classes() {
        assert!(matches!(
            classify(
                CasePolicy::CurrentAcceptance,
                None,
                NjavacOutcome::InternalPanic("ignored".to_string())
            ),
            Outcome::CurrentReferenceRejected
        ));
        for candidate in [vec![1, 2], vec![1, 3]] {
            assert!(matches!(
                classify(
                    CasePolicy::CurrentAcceptance,
                    Some(&[1, 2]),
                    NjavacOutcome::Accepted(candidate)
                ),
                Outcome::Accepted { reference, .. } if reference == [1, 2]
            ));
        }
        assert!(matches!(
            classify(
                CasePolicy::CurrentAcceptance,
                Some(&[]),
                NjavacOutcome::Unsupported(diagnostic(DiagnosticCode::UnsupportedSyntax))
            ),
            Outcome::CurrentUnsupported(_)
        ));
        assert!(matches!(
            classify(
                CasePolicy::CurrentAcceptance,
                Some(&[]),
                NjavacOutcome::SyntaxError(diagnostic(DiagnosticCode::SemanticError))
            ),
            Outcome::NjavacSyntaxError(_)
        ));
        assert!(matches!(
            classify(
                CasePolicy::CurrentAcceptance,
                Some(&[]),
                NjavacOutcome::InternalPanic("boom".to_string())
            ),
            Outcome::NjavacInternalPanic(_)
        ));
    }

    #[test]
    fn reference_negative_uses_javac_acceptance_precedence() {
        let policy = CasePolicy::ReferenceNegative {
            code: DiagnosticCode::SemanticError,
        };
        let candidates = [
            NjavacOutcome::Accepted(Vec::new()),
            NjavacOutcome::SyntaxError(diagnostic(DiagnosticCode::SemanticError)),
            NjavacOutcome::Unsupported(diagnostic(DiagnosticCode::UnsupportedSyntax)),
            NjavacOutcome::InternalPanic("boom".to_string()),
        ];
        for candidate in candidates {
            assert_eq!(
                classify(policy, Some(&[]), candidate),
                Outcome::ReferenceNegative(ReferenceNegativeOutcome::Failure(
                    ReferenceNegativeFailure::JavacAccepted {
                        expected: DiagnosticCode::SemanticError,
                    }
                ))
            );
        }
    }

    #[test]
    fn policies_match_only_their_exact_diagnostic_codes() {
        assert!(matches!(
            classify(
                CasePolicy::ReferenceNegative {
                    code: DiagnosticCode::SemanticError
                },
                None,
                NjavacOutcome::SyntaxError(diagnostic(DiagnosticCode::SemanticError))
            ),
            Outcome::ReferenceNegative(ReferenceNegativeOutcome::Pass)
        ));
        assert!(matches!(
            classify(
                CasePolicy::ExpectedUnsupported {
                    code: DiagnosticCode::UnsupportedSyntax
                },
                Some(&[]),
                NjavacOutcome::Unsupported(diagnostic(DiagnosticCode::UnsupportedSyntax))
            ),
            Outcome::ExpectedUnsupported(ExpectedUnsupportedOutcome::Pass)
        ));

        for actual in [
            DiagnosticCode::LexicalError,
            DiagnosticCode::ParseError,
            DiagnosticCode::UnsupportedSemantic,
            DiagnosticCode::UnsupportedCodegen,
        ] {
            let outcome = if actual.kind() == ErrorKind::Unsupported {
                NjavacOutcome::Unsupported(diagnostic(actual))
            } else {
                NjavacOutcome::SyntaxError(diagnostic(actual))
            };
            assert!(matches!(
                classify(
                    CasePolicy::ReferenceNegative {
                        code: DiagnosticCode::SemanticError
                    },
                    None,
                    outcome
                ),
                Outcome::ReferenceNegative(ReferenceNegativeOutcome::Failure(
                    ReferenceNegativeFailure::DiagnosticMismatch { actual: diagnostic, .. }
                )) if diagnostic.code == actual
            ));
        }
    }

    #[test]
    fn expected_unsupported_preserves_candidate_bytes_and_panics() {
        assert_eq!(
            classify(
                CasePolicy::ExpectedUnsupported {
                    code: DiagnosticCode::UnsupportedSemantic
                },
                Some(&[]),
                NjavacOutcome::Accepted(vec![1, 2, 3])
            ),
            Outcome::ExpectedUnsupported(ExpectedUnsupportedOutcome::Failure(
                ExpectedUnsupportedFailure::NjavacAccepted {
                    expected: DiagnosticCode::UnsupportedSemantic,
                    byte_len: 3,
                }
            ))
        );
        assert_eq!(
            classify(
                CasePolicy::ExpectedUnsupported {
                    code: DiagnosticCode::UnsupportedSemantic
                },
                Some(&[]),
                NjavacOutcome::InternalPanic("boom".to_string())
            ),
            Outcome::ExpectedUnsupported(ExpectedUnsupportedOutcome::Failure(
                ExpectedUnsupportedFailure::InternalPanic {
                    expected: DiagnosticCode::UnsupportedSemantic,
                    detail: "boom".to_string(),
                }
            ))
        );
    }

    #[derive(Clone, Copy)]
    enum CandidateKind {
        Accepted,
        Diagnostic,
        Panic,
    }

    fn candidate(kind: CandidateKind, code: DiagnosticCode) -> NjavacOutcome {
        match kind {
            CandidateKind::Accepted => NjavacOutcome::Accepted(vec![1]),
            CandidateKind::Diagnostic if code.kind() == ErrorKind::Unsupported => {
                NjavacOutcome::Unsupported(diagnostic(code))
            }
            CandidateKind::Diagnostic => NjavacOutcome::SyntaxError(diagnostic(code)),
            CandidateKind::Panic => NjavacOutcome::InternalPanic("boom".to_string()),
        }
    }

    #[test]
    fn policy_reference_candidate_matrix_is_exhaustive() {
        let policies = [
            (CasePolicy::CurrentAcceptance, DiagnosticCode::SemanticError),
            (
                CasePolicy::ExpectedUnsupported {
                    code: DiagnosticCode::UnsupportedSemantic,
                },
                DiagnosticCode::UnsupportedSemantic,
            ),
            (
                CasePolicy::ReferenceNegative {
                    code: DiagnosticCode::SemanticError,
                },
                DiagnosticCode::SemanticError,
            ),
        ];
        for (policy, code) in policies {
            for reference_accepted in [false, true] {
                for candidate_kind in [
                    CandidateKind::Accepted,
                    CandidateKind::Diagnostic,
                    CandidateKind::Panic,
                ] {
                    let reference = reference_accepted.then_some(&[][..]);
                    let outcome = classify(policy, reference, candidate(candidate_kind, code));
                    let passes = matches!(
                        (&outcome, policy, reference_accepted, candidate_kind),
                        (
                            Outcome::Accepted { .. },
                            CasePolicy::CurrentAcceptance,
                            true,
                            CandidateKind::Accepted
                        ) | (
                            Outcome::ExpectedUnsupported(ExpectedUnsupportedOutcome::Pass),
                            CasePolicy::ExpectedUnsupported { .. },
                            true,
                            CandidateKind::Diagnostic
                        ) | (
                            Outcome::ReferenceNegative(ReferenceNegativeOutcome::Pass),
                            CasePolicy::ReferenceNegative { .. },
                            false,
                            CandidateKind::Diagnostic
                        )
                    );
                    assert_eq!(
                        passes,
                        matches!(
                            (policy, reference_accepted, candidate_kind),
                            (CasePolicy::CurrentAcceptance, true, CandidateKind::Accepted)
                                | (
                                    CasePolicy::ExpectedUnsupported { .. },
                                    true,
                                    CandidateKind::Diagnostic
                                )
                                | (
                                    CasePolicy::ReferenceNegative { .. },
                                    false,
                                    CandidateKind::Diagnostic
                                )
                        ),
                        "unexpected matrix result: {outcome:?}"
                    );
                }
            }
        }
    }
}
