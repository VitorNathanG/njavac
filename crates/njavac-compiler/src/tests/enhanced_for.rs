use super::inheritance::{accept, method, refuse};
use crate::diagnostic::DiagnosticCode::{SemanticError, UnsupportedSemantic};
use crate::test_library::class_files::{class_path, jdk};

fn in_method(code: &str) -> String {
    format!("class A {{ static int f(int[] a, Integer[] b, Object o) {{ {code} }} }}")
}

#[test]
fn the_expression_is_an_array_whose_elements_convert() {
    let row = |code: &str| in_method(&format!("{code} return 0;"));
    refuse(
        &jdk(),
        &[
            (
                SemanticError,
                "cannot iterate over a value of type `int`",
                &[&row("for (int x : ¦1) { }")],
            ),
            (
                SemanticError,
                "cannot iterate over a value of type `null`",
                &[&row("for (Object x : ¦null) { }")],
            ),
            (
                SemanticError,
                "cannot iterate over a value of type `Object`",
                &[&row("for (Object x : ¦o) { }")],
            ),
            (
                UnsupportedSemantic,
                "an enhanced `for` over an `Iterable` is unsupported",
                &["class A { void m(Iterable i) { for (Object x : ¦i) { } } }"],
            ),
            (
                SemanticError,
                "cannot assign `int` to `short`",
                &[&row("for (short x : ¦a) { }")],
            ),
            (
                SemanticError,
                "cannot assign `int` to `int[]`",
                &[&row("for (int x[] : ¦a) { }")],
            ),
        ],
    );
}

#[test]
fn the_element_class_need_not_be_accessible() {
    let (_directory, library) =
        class_path("package class p/Hidden : -\nclass p/Open : -\nfield hidden [Lp/Hidden;");
    let program = "class A { void m(p.Open o) { for (Object x : o.hidden) { } } }";
    accept(&library, program);
}

#[test]
fn the_variable_is_in_scope_only_in_the_body() {
    refuse(
        &jdk(),
        &[
            (
                SemanticError,
                "cannot find symbol `x`",
                &[
                    &in_method("for (int x : new int[] {¦x}) { } return 0;"),
                    &in_method("for (int x : a) { } return ¦x;"),
                ],
            ),
            (
                SemanticError,
                "duplicate local `x`",
                &[
                    &in_method("for (int x : a) { int ¦x; } return 0;"),
                    &in_method("int x; for (int ¦x : a) { } return 0;"),
                ],
            ),
            (
                SemanticError,
                "cannot assign a value to final variable `x`",
                &[&in_method("for (final int x : a) ¦x = 1; return 0;")],
            ),
            (
                SemanticError,
                "switch case label must be a constant expression",
                &[&in_method(
                    "for (final int x : a) switch (1) { case ¦x: } return 0;",
                )],
            ),
            (
                SemanticError,
                "the local `x`, which a class in its scope uses, is neither `final` nor effectively final",
                &[&in_method(
                    "for (int x : a) { x++; new Object() { int g() { return ¦x; } }; } return 0;",
                )],
            ),
            (
                SemanticError,
                "cannot find symbol `var.Inner`",
                &[&in_method("for (¦var.Inner x : a) { } return 0;")],
            ),
        ],
    );
    accept(
        &jdk(),
        &in_method("for (int x : a) { x = 2; } for (int x : a) { } int x = 1; return x;"),
    );
}

#[test]
fn the_body_can_run_any_number_of_times() {
    let unassigned = "local `y` might not have been initialized";
    refuse(
        &jdk(),
        &[
            (
                SemanticError,
                unassigned,
                &[
                    &in_method("int y; for (int x : a) y = x; return ¦y;"),
                    &in_method("int y; for (int x : a) { y = x; break; } return ¦y;"),
                ],
            ),
            (
                SemanticError,
                "variable `y` might be assigned in loop",
                &[
                    &in_method("final int y; for (int x : a) ¦y = x; return 0;"),
                    &in_method(
                        "final int y; for (int x : a) { if (x > 0) { ¦y = x; continue; } break; } return 0;",
                    ),
                ],
            ),
            (
                SemanticError,
                "variable `y` might already have been assigned",
                &[&in_method(
                    "final int y; for (int x : a) { y = x; break; } ¦y = 1; return 0;",
                )],
            ),
        ],
    );
    for code in [
        "final int y; for (int x : a) { y = x; break; } return 0;",
        "final int y; for (int x : a) { y = x; return y; } y = 1; return y;",
        "int y; for (int x : (y = 1) > 0 ? a : a) { y++; } return y;",
        "int y; for (int x : a) { if (x > 0) continue; y = x; } y = 2; return y;",
    ] {
        accept(&jdk(), &in_method(code));
    }
}

#[test]
fn the_index_can_be_in_any_slot() {
    let before: String = (0..126).map(|it| format!("long l{it} = 0; ")).collect();
    let source = in_method(&format!("{before}for (int x : a) {{ }} return 0;"));
    let classes = accept(&jdk(), &source);
    let descriptor = "([I[Ljava/lang/Integer;Ljava/lang/Object;)I";
    let code = &method(&classes[0], "f", descriptor).code;
    // The parameters take 3 slots, so the array is in slot 255, and the index in slot 257.
    let wide = [0xc4, 0x84, 0x01, 0x01, 0x00, 0x01, 0xa7];
    assert!(code.windows(wide.len()).any(|it| it == wide));
}
