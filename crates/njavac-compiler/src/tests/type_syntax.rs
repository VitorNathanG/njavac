use super::units::{assert_refused, compile};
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

#[test]
fn names_with_ignorable_characters_are_no_contextual_keywords() {
    let files = [
        (
            "var.java",
            "package p; public class v\u{200b}ar { public static int f; }",
        ),
        (
            "X.java",
            "import p.v\u{200b}ar; import static p.v\u{200b}ar.*; import static p.v\u{200b}ar.f; \
             class X extends v\u{200b}ar { rec\u{200b}ord r; rec\u{200b}ord m(Object o, int k) { \
             v\u{200b}ar x = (v\u{200b}ar) o; for (v\u{200b}ar[] y : new v\u{200b}ar[1][]) { } \
             k = v\u{200b}ar.f; Class c = v\u{200b}ar[].class; Object i = this.new yi\u{200b}eld(); \
             return o instanceof v\u{200b}ar ? null : r; } \
             class yi\u{200b}eld { yi\u{200b}eld() { yi\u{200b}eld.this.toString(); } } } \
             class rec\u{200b}ord { } \
             class module { module next; } class non { non next; } class when { when next; }",
        ),
    ];
    compile(&files).unwrap_or_else(|error| panic!("{error:?}"));
}

#[test]
fn a_contextual_keyword_names_no_type() {
    // Only the class of the package has the field.
    let package = (
        "X.java",
        "package var; public class X { public static int f; }",
    );
    let class = "class C { static class v\u{200b}ar { static int f; static class X { } } \
                 int m() { return var.X.f; } int n() { return new var.X().f; } }";
    compile(&[package, ("C.java", class)]).unwrap_or_else(|error| panic!("{error:?}"));
    let class = "class v\u{200b}ar { static int f; static void g() { } class In { } void m() { STATEMENT } }";
    for (message, statement) in [
        ("cannot find symbol `var`", "int x = ¦var.f;"),
        ("cannot find symbol `var`", "Object x = ¦var.this;"),
        ("cannot find symbol `var.In`", "Object x = (¦var.In) null;"),
    ] {
        assert_refused(
            DiagnosticCode::SemanticError,
            message,
            &[&class.replace("STATEMENT", statement)],
        );
    }
    let package = "package p; class v\u{200b}ar { public static int f; }";
    let member = "package p; class A { public static class v\u{200b}ar { \
                  public static int f; public static class In { } } }";
    for (message, source) in [
        (
            "cannot find symbol `p.var`",
            "package p; class C { int x = ¦p.var.f; }",
        ),
        (
            "cannot find symbol `var`",
            "package p; class C { int x = p.A.¦var.f; }",
        ),
        (
            "cannot find symbol `var`",
            "package p; import p.A.¦var.In; class C { }",
        ),
    ] {
        assert_refused(
            DiagnosticCode::SemanticError,
            message,
            &[source, package, member],
        );
    }
    for (message, source) in [
        (
            "`var` cannot be used as a type name",
            "class v\u{200b}ar { ¦var() { } }",
        ),
        (
            "`var` cannot be used as a type name",
            "class C { class v\u{200b}ar { } Object x = this.new ¦var(); }",
        ),
        (
            "expected `class`, found `non`",
            "¦non-seal\u{200b}ed class C { }",
        ),
        (
            "expected `class`, found `sealed`",
            "¦seal\u{200b}ed class C permits D { }",
        ),
    ] {
        assert_refused(DiagnosticCode::ParseError, message, &[source]);
    }
}
