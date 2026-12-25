use super::compile;
use crate::diagnostic::DiagnosticCode::LexicalError;
use crate::lexer::{TokenKind, lex};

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
                "0x1._8", "0x1p1_",
            ],
        ),
        ("hexadecimal number without a digit", &["0x", "0x."]),
        ("binary number without a digit", &["0B"]),
        ("exponent without a digit", &["1e", "1.5E+", "0x1p"]),
        (
            "hexadecimal floating-point literal without an exponent",
            &["0x1.8", "0x1."],
        ),
    ]);
}

#[test]
fn a_literal_cannot_round_to_infinity_or_zero() {
    assert_rejections(&[
        (
            "floating-point number too large",
            &[
                "3.4028235677973367e38f",
                "1.7976931348623159e308",
                "1e99999999999999999999",
                "0x1.ffffffp127f",
                "0x1.fffffffffffff8p1023",
                "0x1p130f",
            ],
        ),
        (
            "floating-point number too small",
            &[
                "7.006492321624085e-46f",
                "2.4703282292062327e-324",
                "0x1p-150f",
                "0x1p-1075",
                "0x1p-1138",
                "0x1p-99999999999999999999",
            ],
        ),
    ]);
}

#[test]
fn digits_can_balance_an_exponent_of_any_size() {
    let source = format!("0.{}1e700001", "0".repeat(700_000));
    let tokens = lex(&source).expect("the value is 1");
    assert_eq!(tokens[0].kind, TokenKind::DoubleLit(1.0));
}
