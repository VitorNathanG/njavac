use super::compile;
use crate::diagnostic::DiagnosticCode::LexicalError;

/// Check the error for an expression, whose place is between two `¦`.
fn assert_rejection(message: &str, marked: &str) {
    let source = format!("class X {{ String s = {marked}");
    let parts: Vec<_> = source.split('¦').collect();
    let [before, place, _] = parts[..] else {
        panic!("{marked:?} marks one place");
    };
    let error = compile(&parts.concat(), "X.java").expect_err(marked);
    assert_eq!(
        (error.code, error.message.as_str()),
        (LexicalError, message),
        "{marked:?}"
    );
    let end = before.len() + place.len();
    assert_eq!(
        (error.span.start, error.span.end),
        (before.len(), end),
        "{marked:?}"
    );
}

#[test]
fn a_text_block_needs_its_delimiters_and_valid_escapes() {
    for marked in [
        r#"¦"""a¦"""; }"#,
        r#"¦""" "¦""; }"#,
        r#"¦"""¦"#,
        "¦\"\"\"\u{b}¦\n\"\"\"; }",
        "\"\"\"\n  a\"\"\"¦\"\"\";¦ }",
    ] {
        let message = "text block without a line terminator after the opening quotes";
        assert_rejection(message, marked);
    }
    for marked in [
        "¦\"\"\"\n a\"\"; }\n¦",
        "¦\"\"\"\n¦",
        "¦\"\"\"\n a\\\"\"\"; }¦",
    ] {
        assert_rejection("unterminated text block", marked);
    }
    assert_rejection("unknown escape: \\'q'", "\"\"\"\n a¦\\q¦\"\"\"; }");
    // A string literal has no line continuation.
    assert_rejection("unknown escape: \\'\\n'", "\"a¦\\\n¦b\"; }");
    // Only a line terminator directly after the backslash joins two lines.
    assert_rejection("unknown escape: \\' '", "\"\"\"\n a¦\\ ¦\n b\"\"\"; }");
}
