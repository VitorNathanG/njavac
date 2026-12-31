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
        ("var", "¦var[] x = null;"),
        ("record", "¦record<String> x = null;"),
        ("yield", "for (¦yield[] x = null; ; ) { }"),
    ] {
        let message = format!("`{name}` cannot be used as a type name");
        assert_statement(DiagnosticCode::ParseError, &message, statement);
    }
}

#[test]
fn var_and_unnamed_variables_are_unsupported_where_they_are_allowed() {
    for statement in [
        "¦var x = 1;",
        "final ¦var x = 1;",
        "¦var _ = 1;",
        "for (¦var x = 1; ; ) { }",
        "for (final ¦var x : a) { }",
        "for (¦var _ : a) { }",
        "try (¦var x = a) { }",
        "try (Q q = a; final ¦var x = a) { }",
    ] {
        assert_statement(
            DiagnosticCode::UnsupportedSyntax,
            "`var` as the type of a local variable is unsupported",
            statement,
        );
    }
    for statement in [
        "int ¦_ = 1;",
        "int x = 1, ¦_ = 2;",
        "for (int ¦_ = 1; ; ) { }",
        "for (final int ¦_ : a) { }",
        "try (Q ¦_ = a) { }",
        "try { } catch (Error ¦_) { }",
        "try { } catch (final Error | Exception ¦_) { }",
    ] {
        assert_statement(
            DiagnosticCode::UnsupportedSyntax,
            "unnamed variable (_) is unsupported",
            statement,
        );
    }
}

#[test]
fn var_and_unnamed_variables_are_errors_elsewhere() {
    for statement in [
        "¦var x;",
        "¦var x[] = null;",
        "try { } catch (¦var x) { }",
        "class L { void f(¦var x) { } }",
        "class L { ¦var x = 1; }",
        "class L { ¦var f() { return 1; } }",
    ] {
        assert_statement(
            DiagnosticCode::ParseError,
            "`var` cannot be used as a type name",
            statement,
        );
    }
    for statement in [
        "int¦ _;",
        "int¦ _[] = null;",
        "try { } catch (Error¦ _[]) { }",
        "class L { void f(int¦ _) { } }",
        "class L { int¦ _ = 1; }",
    ] {
        assert_statement(
            DiagnosticCode::ParseError,
            "expected identifier, found `_`",
            statement,
        );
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
