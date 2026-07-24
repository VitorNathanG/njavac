use std::any::Any;

use njavac::diagnostic::{CompileResult, Diagnostic, DiagnosticCode, ErrorKind};
use njavac::span::Span;

use crate::model::CaseExpectation;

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
        classify(CaseExpectation::Accepted, Some(&[]), unsupported),
        ByteOutcome::NjavacUnsupported(_)
    ) {
        return Err("unsupported diagnostic was misclassified".to_string());
    }

    let syntax = capture_outcome(|| Err(Diagnostic::parse(Span::empty(0), "selftest syntax")));
    if !matches!(
        classify(CaseExpectation::Accepted, Some(&[]), syntax),
        ByteOutcome::NjavacSyntaxError(_)
    ) {
        return Err("syntax diagnostic was not classified as an invalid rejection".to_string());
    }

    let panic = capture_outcome(|| panic!("selftest injected invariant panic"));
    match classify(CaseExpectation::Accepted, Some(&[]), panic) {
        ByteOutcome::NjavacInternalPanic(detail)
            if detail == "selftest injected invariant panic" => {}
        ByteOutcome::NjavacInternalPanic(detail) => {
            return Err(format!("panic payload was not preserved: {detail}"));
        }
        _ => return Err("injected panic was not classified as an internal failure".to_string()),
    }
    Ok(())
}

/// Exact-byte result after applying javac-first oracle precedence.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ByteOutcome<'a> {
    GeneratorInvalid,
    NjavacUnsupported(Diagnostic),
    NjavacSyntaxError(Diagnostic),
    NjavacInternalPanic(String),
    Identical,
    Divergent { javac: &'a [u8], njavac: Vec<u8> },
    ExpectedRejection(ExpectedRejectionOutcome),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ExpectedRejectionOutcome {
    Pass,
    Failure(ExpectedRejectionFailure),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ExpectedRejectionFailure {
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

/// Apply the case's declared reference/candidate expectation before any physical
/// byte comparison. Accepted cases preserve javac-first invalid-input precedence;
/// rejected cases require javac rejection plus one exact structured diagnostic.
pub(super) fn classify<'a>(
    expectation: CaseExpectation,
    javac: Option<&'a [u8]>,
    njavac: NjavacOutcome,
) -> ByteOutcome<'a> {
    if let CaseExpectation::RejectedWith(expected) = expectation {
        if javac.is_some() {
            return ByteOutcome::ExpectedRejection(ExpectedRejectionOutcome::Failure(
                ExpectedRejectionFailure::JavacAccepted { expected },
            ));
        }
        return match njavac {
            NjavacOutcome::Unsupported(diagnostic) | NjavacOutcome::SyntaxError(diagnostic)
                if diagnostic.code == expected =>
            {
                ByteOutcome::ExpectedRejection(ExpectedRejectionOutcome::Pass)
            }
            NjavacOutcome::Unsupported(actual) | NjavacOutcome::SyntaxError(actual) => {
                ByteOutcome::ExpectedRejection(ExpectedRejectionOutcome::Failure(
                    ExpectedRejectionFailure::DiagnosticMismatch { expected, actual },
                ))
            }
            NjavacOutcome::Accepted(bytes) => ByteOutcome::ExpectedRejection(
                ExpectedRejectionOutcome::Failure(ExpectedRejectionFailure::NjavacAccepted {
                    expected,
                    byte_len: bytes.len(),
                }),
            ),
            NjavacOutcome::InternalPanic(detail) => {
                ByteOutcome::ExpectedRejection(ExpectedRejectionOutcome::Failure(
                    ExpectedRejectionFailure::InternalPanic { expected, detail },
                ))
            }
        };
    }

    let Some(javac) = javac else {
        return ByteOutcome::GeneratorInvalid;
    };

    match njavac {
        NjavacOutcome::Unsupported(diagnostic) => ByteOutcome::NjavacUnsupported(diagnostic),
        NjavacOutcome::SyntaxError(diagnostic) => ByteOutcome::NjavacSyntaxError(diagnostic),
        NjavacOutcome::InternalPanic(detail) => ByteOutcome::NjavacInternalPanic(detail),
        NjavacOutcome::Accepted(bytes) if javac == bytes => ByteOutcome::Identical,
        NjavacOutcome::Accepted(bytes) => ByteOutcome::Divergent {
            javac,
            njavac: bytes,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diagnostic(code: DiagnosticCode) -> Diagnostic {
        Diagnostic::error(code, Span::empty(0), format!("synthetic {code}"))
    }

    #[test]
    fn accepted_expectation_retains_javac_first_classification() {
        assert!(matches!(
            classify(
                CaseExpectation::Accepted,
                None,
                NjavacOutcome::InternalPanic("ignored".to_string())
            ),
            ByteOutcome::GeneratorInvalid
        ));
        assert!(matches!(
            classify(
                CaseExpectation::Accepted,
                Some(&[1, 2]),
                NjavacOutcome::Accepted(vec![1, 2])
            ),
            ByteOutcome::Identical
        ));
        assert!(matches!(
            classify(
                CaseExpectation::Accepted,
                Some(&[1, 2]),
                NjavacOutcome::Accepted(vec![1, 3])
            ),
            ByteOutcome::Divergent { .. }
        ));
        assert!(matches!(
            classify(
                CaseExpectation::Accepted,
                Some(&[]),
                NjavacOutcome::Unsupported(diagnostic(DiagnosticCode::UnsupportedSyntax))
            ),
            ByteOutcome::NjavacUnsupported(_)
        ));
        assert!(matches!(
            classify(
                CaseExpectation::Accepted,
                Some(&[]),
                NjavacOutcome::SyntaxError(diagnostic(DiagnosticCode::SemanticError))
            ),
            ByteOutcome::NjavacSyntaxError(_)
        ));
        assert!(matches!(
            classify(
                CaseExpectation::Accepted,
                Some(&[]),
                NjavacOutcome::InternalPanic("boom".to_string())
            ),
            ByteOutcome::NjavacInternalPanic(_)
        ));
    }

    #[test]
    fn expected_rejection_uses_javac_acceptance_precedence() {
        let expectation = CaseExpectation::RejectedWith(DiagnosticCode::SemanticError);
        let candidates = [
            NjavacOutcome::Accepted(Vec::new()),
            NjavacOutcome::SyntaxError(diagnostic(DiagnosticCode::SemanticError)),
            NjavacOutcome::Unsupported(diagnostic(DiagnosticCode::UnsupportedSyntax)),
            NjavacOutcome::InternalPanic("boom".to_string()),
        ];
        for candidate in candidates {
            assert_eq!(
                classify(expectation, Some(&[]), candidate),
                ByteOutcome::ExpectedRejection(ExpectedRejectionOutcome::Failure(
                    ExpectedRejectionFailure::JavacAccepted {
                        expected: DiagnosticCode::SemanticError,
                    }
                ))
            );
        }
    }

    #[test]
    fn expected_rejection_matches_exact_codes_across_diagnostic_kinds() {
        assert!(matches!(
            classify(
                CaseExpectation::RejectedWith(DiagnosticCode::SemanticError),
                None,
                NjavacOutcome::SyntaxError(diagnostic(DiagnosticCode::SemanticError))
            ),
            ByteOutcome::ExpectedRejection(ExpectedRejectionOutcome::Pass)
        ));
        assert!(matches!(
            classify(
                CaseExpectation::RejectedWith(DiagnosticCode::UnsupportedSyntax),
                None,
                NjavacOutcome::Unsupported(diagnostic(DiagnosticCode::UnsupportedSyntax))
            ),
            ByteOutcome::ExpectedRejection(ExpectedRejectionOutcome::Pass)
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
                    CaseExpectation::RejectedWith(DiagnosticCode::SemanticError),
                    None,
                    outcome
                ),
                ByteOutcome::ExpectedRejection(ExpectedRejectionOutcome::Failure(
                    ExpectedRejectionFailure::DiagnosticMismatch { actual: diagnostic, .. }
                )) if diagnostic.code == actual
            ));
        }
    }

    #[test]
    fn expected_rejection_preserves_candidate_bytes_and_panics() {
        assert_eq!(
            classify(
                CaseExpectation::RejectedWith(DiagnosticCode::SemanticError),
                None,
                NjavacOutcome::Accepted(vec![1, 2, 3])
            ),
            ByteOutcome::ExpectedRejection(ExpectedRejectionOutcome::Failure(
                ExpectedRejectionFailure::NjavacAccepted {
                    expected: DiagnosticCode::SemanticError,
                    byte_len: 3,
                }
            ))
        );
        assert_eq!(
            classify(
                CaseExpectation::RejectedWith(DiagnosticCode::SemanticError),
                None,
                NjavacOutcome::InternalPanic("boom".to_string())
            ),
            ByteOutcome::ExpectedRejection(ExpectedRejectionOutcome::Failure(
                ExpectedRejectionFailure::InternalPanic {
                    expected: DiagnosticCode::SemanticError,
                    detail: "boom".to_string(),
                }
            ))
        );
    }
}
