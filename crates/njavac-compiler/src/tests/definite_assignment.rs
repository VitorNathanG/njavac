use super::inheritance::{accept, refuse};
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::test_library::class_files::jdk;

#[test]
fn a_jump_that_a_finally_block_discards_repeats_no_loop() {
    let program = "class X { void f(boolean b) { final int x; while (b) { try { x = 1; continue; } finally { return; } } } }";
    accept(&jdk(), program);
}

#[test]
fn a_group_assigns_the_variable_of_an_earlier_group() {
    let program =
        "class X { void f(int a) { switch (a) { case 0: final int x; break; case 1: x = 1; } } }";
    accept(&jdk(), program);
}

#[test]
fn a_qualifier_is_read_before_the_arguments_assign() {
    refuse(
        &jdk(),
        &[(
            SemanticError,
            "local `a` might not have been initialized",
            &[
                "class A { void m(A b) { } void f() { A a; ¦a.m(a = this); } }",
                "class A { class In { In(A b) { } } void f() { A a; ¦a.new In(a = this); } }",
            ],
        )],
    );
}

#[test]
fn a_class_in_a_static_initializer_uses_only_effectively_final_variables() {
    refuse(
        &jdk(),
        &[(
            SemanticError,
            "the local `p`, which a class in its scope uses, is neither `final` nor effectively final",
            &["class A { static { int p = 1; class X { int g() { return ¦p; } } p = 2; } }"],
        )],
    );
}

#[test]
fn assignments_are_checked_after_the_other_rules_for_each_top_level_class() {
    refuse(
        &jdk(),
        &[
            (
                SemanticError,
                "cannot assign `boolean` to `int`",
                &[
                    "class X { void f() { int x; x++; } void g() { int y = ¦true; } }",
                    "class X { void f() { int x; x++; } static class In { int y = ¦true; } }",
                    "class X { void f() { int x; x++; class L { int y = ¦true; } } }",
                    "class X { final int x; void g() { int y = ¦true; } }",
                    "class X { void f() { int x = 1; class L { int g() { return x; } } x = 2; int y = ¦true; } }",
                ],
            ),
            (
                SemanticError,
                "unreachable statement",
                &["class X { void f() { int x; x++; } void g() { return; ¦; } }"],
            ),
            (
                UnsupportedSemantic,
                "an enhanced `for` over an `Iterable` is unsupported",
                &["class X { void f(Iterable i) { int x; x++; for (Object o : ¦i) { } } }"],
            ),
            (
                SemanticError,
                "local `x` might not have been initialized",
                &[
                    "class X { void f() { int x; ¦x++; } } class Y { int y = true; }",
                    "class X { void f() { int x; ¦x++; } } | class Y { int y = true; }",
                    "class X { void f() { int x; ¦x++; } void g() { int x; x++; } }",
                    "class X { void f() { int x; x++; } { int x; x++; } static { int x; ¦x++; } }",
                    "class X { void f() { int x; x++; } { int x; ¦x++; } }",
                    "class X { static class In { void g() { int x; x++; } } void f() { int x; ¦x++; } }",
                    "class X { void f() { class L { void g() { int x; ¦x++; } } int x; x++; } }",
                    "class X { void f() { int c = 0; class L { int g() { return c; } } c = 1; int x; ¦x++; } }",
                    // Refused as unsupported after the walk.
                    "interface I { int A = g(); static int g() { return 1; } default void m() { assert false; } } class X { void f() { int x; ¦x++; } }",
                    "class X { void f() { class L { L() { int x; ; super(); ¦x++; } } } }",
                    "class X extends Y { final int b; X() { super(b = 1); int x; ¦x++; } } class Y { Y(int a) { } }",
                ],
            ),
        ],
    );
}

#[test]
fn a_loop_reports_the_first_assignment_that_it_repeats() {
    refuse(
        &jdk(),
        &[
            (
                SemanticError,
                "variable `x` might be assigned in loop",
                &[
                    "class X { void f(boolean b) { final int y, x; while (b) { ¦x = 1; y = 1; } } }",
                    "class X { void f(boolean b) { final int x, y; while (b) { ¦x = 1; y = 1; } } }",
                    "class X { void f(boolean b) { final int x; while (b) { while (b) { } ¦x = 1; } } }",
                    "class X { final int x; X(boolean b) { while (b) { this¦.x = 1; } } }",
                ],
            ),
            (
                SemanticError,
                "variable `x` might already have been assigned",
                &[
                    "class X { void f(boolean b) { final int y, x; while (b) { y = 1; x = 1; ¦x = 2; } } }",
                ],
            ),
            (
                SemanticError,
                "the local `x`, which a class in its scope uses, is neither `final` nor effectively final",
                &[
                    "class X { void f(boolean b) { int x; while (b) { x = 1; class L { int g() { return ¦x; } } } } }",
                    "class X { void f(boolean b) { while (b) { int x = 1; while (b) { class L { int g() { return ¦x; } } } x = 2; } } }",
                ],
            ),
        ],
    );
}

#[test]
fn a_clause_assigns_no_variable_that_was_assigned_before_the_statement() {
    refuse(
        &jdk(),
        &[(
            SemanticError,
            "variable `x` might already have been assigned",
            &[
                "class X { void f() { final int x; x = 1; try { while (true) f(); } catch (RuntimeException e) { ¦x = 2; } } }",
                "class X { void f() { final int x; x = 1; try { return; } finally { ¦x = 2; } } }",
            ],
        )],
    );
}

#[test]
fn the_first_use_that_needs_a_final_variable_is_reported() {
    refuse(
        &jdk(),
        &[
            (
                SemanticError,
                "the resource `r` is neither `final` nor effectively final",
                &[
                    "class X { void f(AutoCloseable r) throws Exception { int c = 0; try (¦r) { } class L { int g() { return c; } } c = 1; r = null; } }",
                ],
            ),
            (
                SemanticError,
                "the local `c`, which a class in its scope uses, is neither `final` nor effectively final",
                &[
                    "class X { void f(AutoCloseable r) throws Exception { int c = 0; class L { int g() { return ¦c; } } try (r) { } c = 1; r = null; } }",
                ],
            ),
        ],
    );
}

#[test]
fn nested_loops_that_assign_do_not_double_the_visits() {
    let loops: String = (1..=40)
        .map(|it| format!("int x{it}; while (b) {{ x{it} = 1; "))
        .collect();
    let ends = "} ".repeat(40);
    accept(
        &jdk(),
        &format!("class X {{ void f(boolean b) {{ {loops} {ends} }} }}"),
    );
}
