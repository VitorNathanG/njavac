use super::class_path::{Root, jdk};
use super::exceptions::{accept_members, handlers_of, refuse_members};
use super::inheritance::{accept, refuse};
use crate::diagnostic::DiagnosticCode::{ParseError, SemanticError, UnsupportedSyntax};
use crate::library::JAVA_LANG_AUTO_CLOSEABLE;
use crate::test_library::{ClassSpec, FINAL, PUBLIC, STATIC};

#[test]
fn a_resource_is_a_declaration_a_variable_or_a_field() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "void m() { try (final Q r = new Q(); Q s = r; r;) { r.close(); } }",
            "final Q f = null; void m(Q p) { try (f; this.f; p.f; X.S; new Q().f) { } } static final Q S = null;",
            "} class Y extends Q { void m() { try (super.f) { } }",
        ],
    );
    let refused = |code, message: &str, statements: &[&str]| {
        let programs: Vec<_> = statements
            .iter()
            .map(|it| format!("class X {{ void m() {{ {it} }} }}"))
            .collect();
        let programs: Vec<_> = programs.iter().map(String::as_str).collect();
        refuse(&library, &[(code, message, &programs)]);
    };
    refused(
        ParseError,
        "a resource must be a declaration, a variable, or a field",
        &[
            "try (¦this) { }",
            "try (¦q()) { }",
            "try (¦q = r) { }",
            "try (¦q[0]) { }",
            "try (¦(q)) { }",
            "try (q; ¦new Q()) { }",
        ],
    );
    refused(
        ParseError,
        "a resource must have an initializer",
        &["try (Q ¦q) { }"],
    );
    refused(
        ParseError,
        "a resource declares only one variable",
        &["try (¦Q q = r, s = r) { }"],
    );
    refused(
        ParseError,
        "unexpected token in expression: RParen",
        &["try (¦) { }"],
    );
    refused(
        ParseError,
        "unexpected token in expression: Semicolon",
        &["try (¦;) { }", "try (q;¦;) { }"],
    );
    refused(
        ParseError,
        "expected Semicolon, found RParen",
        &["for (int _ = 1¦) { }", "int _ = 1¦);"],
    );
    refused(
        ParseError,
        "expected LBrace, found Semicolon",
        &["try (q)¦;"],
    );
    refused(
        UnsupportedSyntax,
        "unnamed local variable (_) is unsupported",
        &["try (Q ¦_ = q) { }"],
    );
}

#[test]
fn a_resource_is_closeable() {
    let library = jdk();
    for (ty, resource) in [
        ("int", "int r = 1"),
        ("String", "String r = null"),
        ("Object", "Object r = new Q()"),
        ("Q[]", "Q[] r = null"),
    ] {
        let message = format!("a resource of type `{ty}` is not an `AutoCloseable`");
        let member = format!("void m() {{ try (¦{resource}) {{ }} }}");
        refuse_members(&library, &message, &[&member]);
    }
}

#[test]
fn a_resource_can_be_a_final_field_of_a_class_file() {
    let hidden = ClassSpec::new(0, "p/Hidden").implements(&[JAVA_LANG_AUTO_CLOSEABLE]);
    let fields = ClassSpec::new(PUBLIC, "p/A")
        .field(
            PUBLIC | STATIC | FINAL,
            "fixed",
            "Ljava/lang/AutoCloseable;",
        )
        .field(PUBLIC | STATIC, "open", "Ljava/lang/AutoCloseable;")
        .field(PUBLIC | STATIC | FINAL, "hidden", "Lp/Hidden;");
    let root = Root::with(&[hidden, fields]);
    let library = root.library(&["d"]);
    accept(
        &library,
        "class X { void m() throws Exception { try (p.A.fixed) { } } }",
    );
    refuse(
        &library,
        &[
            (
                SemanticError,
                "a field that is a resource must be `final`",
                &["class X { void m() throws Exception { try (¦p.A.open) { } } }"],
            ),
            (
                SemanticError,
                "cannot select `close` from a value of type `p.Hidden`, which is not public in its package",
                &["class X { void m() throws Exception { try (¦p.A.hidden) { } } }"],
            ),
        ],
    );
}

#[test]
fn a_statement_throws_what_closing_its_resource_throws() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "void m() throws E { try (R r = new R()) { } }",
            "void m() { try (R r = new R()) { } catch (E x) { } }",
            "void m() { try (Q q = new Q(); R r = null) { g(); } catch (E|G x) { } }",
            "void m() { try (R r = new R()) { } finally { return; } }",
            "void m() { try (AutoCloseable r = new R()) { } catch (Exception x) { } }",
        ],
    );
    refuse_members(
        &library,
        "unreported checked exception thrown by method `close`",
        &[
            "void m() { try (¦R r = new R()) { } }",
            "void m() { try (¦R r = null) { while (true) { } } }",
            "void m() { try (Q q = new Q(); ¦R r = new R()) { } }",
            "void m(R r) { try (¦r) { } catch (F x) { } }",
            "void m() { try (¦AutoCloseable r = new Q()) { } catch (E x) { } }",
        ],
    );
    refuse_members(
        &library,
        "the `try` block never throws `E`",
        &["void m() { try (Q r = new Q()) { } catch (¦E x) { } }"],
    );
}

#[test]
fn a_declared_resource_is_final_and_ends_before_the_clauses() {
    let library = jdk();
    refuse_members(
        &library,
        "cannot assign a value to final variable `r`",
        &["void m() { try (Q r = new Q()) { if (false) ¦r = null; } }"],
    );
    refuse_members(
        &library,
        "cannot find symbol `r`",
        &[
            "void m() { try (Q r = new Q()) { } catch (U x) { ¦r.close(); } }",
            "void m() { try (Q r = new Q()) { } finally { ¦r.close(); } }",
            "void m() { try (Q r = new Q()) { } ¦r.close(); }",
        ],
    );
    refuse_members(
        &library,
        "duplicate local `r`",
        &[
            "void m() { try (Q r = new Q()) { int ¦r; } }",
            "void m() { try (Q r = new Q(); Q ¦r = new Q()) { } }",
            "void m(int r) { try (Q ¦r = new Q()) { } }",
        ],
    );
    refuse_members(
        &library,
        "local `r` might not have been initialized",
        &["static Q r; void m() { try (Q r = ¦r) { } }"],
    );
}

#[test]
fn a_variable_that_is_a_resource_is_effectively_final() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "void m(Q q) { try (q) { } q.close(); }",
            "void m(final Q q) { try (q) { } }",
            "void m() { Q q; q = new Q(); try (q) { } }",
            "void m(boolean b) { Q q; if (b) q = new Q(); else q = null; try (q) { } }",
            "void m(boolean b) { while (b) { Q q; q = new Q(); try (q) { } } }",
            "void m(boolean b) { Q q; while (b) { while (b) { q = new Q(); try (q) { } return; } } }",
            "void m() { Q q; while (true) { q = new Q(); break; } try (q) { } }",
            // `final` would be valid here (JLS 25 §4.12.4).
            "void m(Q p) { Q q; if (false) q = p; else q = null; try (q) { } }",
            "void m(Q p) { Q q = p; q.q = null; try (q) { } }",
        ],
    );
    refuse_members(
        &library,
        "the resource `q` is neither `final` nor effectively final",
        &[
            "void m(Q q) { q = null; try (¦q) { } }",
            "void m(Q q) { try (¦q) { } q = null; }",
            "void m(Q q) { try (¦q) { q = null; } }",
            "void m(Q q) { try (¦q) { } if (false) q = null; }",
            "void m() { Q q = new Q(); try (¦q) { } finally { q = null; } }",
            "void m() { Q q = (q = new Q()); try (¦q) { } }",
            "void m(boolean b) { Q q; if (b) q = null; q = new Q(); try (¦q) { } }",
            "void m(boolean b) { Q q; while (b) { q = new Q(); try (¦q) { } } }",
            "void m(boolean b) { Q q; while (b) { while (b) { q = new Q(); try (¦q) { } break; } } }",
            "void m() { Q q; try { q = new Q(); } catch (U x) { q = null; } try (¦q) { } }",
            "{ Q q = null; try (¦q) { } q = null; }",
            "X(int a) {} X(Q q) { int i = 0; this(i); try (¦q) { } q = null; }",
        ],
    );
    refuse_members(
        &library,
        "a field that is a resource must be `final`",
        &[
            "Q q; void m() { try (¦q) { } }",
            "void m(Q p) { try (¦p.q) { } }",
        ],
    );
    refuse_members(
        &library,
        "local `q` might not have been initialized",
        &["void m() { Q q; try (¦q) { } }"],
    );
    refuse_members(
        &library,
        "variable `q` might not have been initialized",
        &["final Q q; X() { try (¦q) { } q = null; }"],
    );
}

#[test]
fn a_statement_with_a_resource_keeps_the_assignments_of_its_block() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "int m() { final int a; try (Q q = new Q()) { a = 1; } return a; }",
            "int m() { int a; try (Q q = new Q(a = 1)) { } return a; }",
            "int m() { try (Q q = new Q()) { return 1; } }",
            "int m() { while (true) { try (Q q = new Q()) { break; } } return 1; }",
            "void m(boolean b) { final int a; while (true) { try (Q q = new Q()) { if (b) break; } } a = 1; }",
            // No way out of the block that assigns the variable leads to the second assignment.
            "void m(boolean b) { final int a; try (Q q = new Q()) { if (b) { a = 1; return; } } a = 2; }",
            "void m(boolean b) { final int a; try (Q q = new Q()) { if (b) { a = 1; throw new U(); } } a = 2; }",
            "void m(boolean b) { final int a; L: { try (Q q = new Q()) { if (b) { a = 1; break L; } } a = 2; } }",
            "void m(boolean b) { final int a; L: { try (Q q = new Q()) { if (b) a = 1; else break L; } return; } a = 2; }",
            "void m() { final int a; while (true) { try (Q q = new Q()) { a = 1; break; } } }",
        ],
    );
    refuse_members(
        &library,
        "variable `a` might already have been assigned",
        &[
            "void m(boolean b) { final int a; try (Q q = new Q()) { if (b) a = 1; } ¦a = 2; }",
            "void m(boolean b) { final int a; try (Q q = new Q()) { if (b) { a = 1; return; } } catch (U x) { ¦a = 2; } }",
            "void m(boolean b) { final int a; try (Q q = new Q()) { if (b) { a = 1; return; } } finally { ¦a = 2; } }",
            "void m() { final int a; try (Q q = new Q(a = 1)) { } catch (U x) { ¦a = 2; } }",
        ],
    );
    refuse_members(
        &library,
        "local `a` might not have been initialized",
        &["int m() { int a; try (Q q = new Q()) { a = 1; } catch (U x) { } return ¦a; }"],
    );
    refuse_members(
        &library,
        "missing return statement",
        &["¦int m() { try (Q q = new Q()) { } }"],
    );
}

#[test]
fn a_handler_protects_the_block_but_not_the_closing_code() {
    for (body, expected) in [
        ("try (Q q = new Q()) { } return a;", ""),
        (
            "try (Q q = new Q()) { a = 1; } return a;",
            "8-10:21 any, 23-31:34 any",
        ),
        (
            "try (Q q = new Q()) { return i(); }",
            "8-13:24 any, 26-34:37 any",
        ),
        // The handler of the first resource protects the closing of the second one.
        (
            "try (Q q = new Q(); Q r = new Q()) { return i(); }",
            "17-22:43 any, 45-55:58 any, 8-32:70 any, 43-70:70 any, 72-80:83 any",
        ),
    ] {
        let handlers = handlers_of(body);
        let table = handlers.split(" / ").next();
        assert_eq!(table, Some(expected), "{body}");
    }
}
