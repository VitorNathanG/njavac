use super::units::assert_refused;
use crate::diagnostic::DiagnosticCode;

fn assert_statement(code: DiagnosticCode, message: &str, statement: &str) {
    let source = format!("class X {{ int n, m, k; void f() {{ {statement} }} }}");
    assert_refused(code, message, &[&source]);
}

#[test]
fn a_parameterized_type_starts_a_declaration_of_a_local_variable() {
    for ty in [
        "java.util.List<String>",
        "List<?>",
        "List<? extends String>",
        "List<? super int[]>",
        "Map<String, List<String>>",
        "List<List<List<String>>>",
        "List<String>[]",
        "Outer<String>.Inner<String>",
        // The grammar permits no other reading.
        "n < m >",
    ] {
        for statement in [
            format!("¦{ty} x;"),
            format!("for (¦{ty} x = null; n > 0; ) {{ }}"),
            format!("for (¦{ty} x : null) {{ }}"),
            format!("try (¦{ty} x = null) {{ }}"),
            format!("switch (n) {{ case 1: ¦{ty} x = null; }}"),
        ] {
            assert_statement(
                DiagnosticCode::UnsupportedSyntax,
                "parameterized type is unsupported",
                &statement,
            );
        }
        for statement in [
            format!("if (n > 0) ¦{ty} x = null;"),
            format!("switch (n) {{ case 1 -> ¦{ty} x = null; }}"),
        ] {
            assert_statement(
                DiagnosticCode::ParseError,
                "a local declaration is not allowed here",
                &statement,
            );
        }
    }
}

#[test]
fn a_declaration_reports_an_invalid_name_of_its_type() {
    for (name, statement) in [
        ("var", "¦var x = 1;"),
        ("record", "¦record<String> x = null;"),
        ("yield", "for (¦yield[] x = null; ; ) { }"),
    ] {
        let message = format!("`{name}` cannot be used as a type name");
        assert_statement(DiagnosticCode::ParseError, &message, statement);
    }
}

#[test]
fn comparisons_and_shifts_are_no_types() {
    for (statement, code, message) in [
        (
            "n ¦< m;",
            DiagnosticCode::SemanticError,
            "not a statement expression",
        ),
        (
            "n < m ¦>= k;",
            DiagnosticCode::SemanticError,
            "not a statement expression",
        ),
        // One `>` closes the type arguments, and the other one is left.
        (
            "n ¦< m >> k;",
            DiagnosticCode::SemanticError,
            "not a statement expression",
        ),
        (
            "n < var ¦> k;",
            DiagnosticCode::SemanticError,
            "not a statement expression",
        ),
        (
            "n < ¦int> k;",
            DiagnosticCode::ParseError,
            "expected an expression, found `int`",
        ),
    ] {
        assert_statement(code, message, statement);
    }
}
