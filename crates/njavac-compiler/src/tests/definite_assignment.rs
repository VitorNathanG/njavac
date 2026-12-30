use super::inheritance::{accept, refuse};
use crate::diagnostic::DiagnosticCode::SemanticError;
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
