use super::compile;
use crate::diagnostic::DiagnosticCode::LexicalError;

/// Check the error for each literal, whose place is the whole literal.
fn assert_rejections(rows: &[(&str, &[&str])]) {
    for (message, literals) in rows {
        for literal in *literals {
            let before = "class X { Object o = ";
            let source = format!("{before}{literal}; }}");
            let error = compile(&source, "X.java").expect_err(literal);
            let span = (error.span.start, error.span.end);
            assert_eq!(
                (error.code, error.message.as_str(), span),
                (
                    LexicalError,
                    *message,
                    (before.len(), before.len() + literal.len())
                ),
                "{literal}"
            );
        }
    }
}

#[test]
fn digits_can_have_underscores_only_between_them() {
    assert_rejections(&[
        (
            "illegal underscore",
            &[
                "0x_1", "0x1_", "0b_1", "0b1_", "1_", "0_", "1._5", "1.5_", "1e_1", "1e-1__",
            ],
        ),
        ("hexadecimal number without a digit", &["0x"]),
        ("binary number without a digit", &["0B"]),
        ("exponent without a digit", &["1e", "1.5E+"]),
    ]);
}
