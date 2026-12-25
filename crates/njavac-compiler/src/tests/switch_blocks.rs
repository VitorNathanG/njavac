use super::inheritance::{accept, refuse};
use crate::diagnostic::DiagnosticCode::{ParseError, SemanticError};
use crate::test_library::class_files::jdk;

fn in_method(code: &str) -> String {
    format!("class A {{ static int f(int a, int r) {{ {code} }} }}")
}

#[test]
fn a_block_has_one_form_and_a_rule_one_body() {
    let mix = "a `switch` cannot have both `:` and `->` after its labels";
    refuse(
        &jdk(),
        &[
            (
                ParseError,
                mix,
                &[
                    &in_method("switch (a) { case 1 -> r = 1; case 2¦: r = 2; } return r;"),
                    &in_method("switch (a) { case 1 -> r = 1; default¦: } return r;"),
                    &in_method("switch (a) { case 2: r = 2; case 1, 3 ¦-> r = 1; } return r;"),
                    &in_method("switch (a) { case 2: case 1 ¦-> r = 1; } return r;"),
                    &in_method("switch (a) { case 2: default ¦-> r = 1; } return r;"),
                ],
            ),
            (
                ParseError,
                "expected `->`, found `r`",
                &[&in_method(
                    "switch (a) { case 1 -> r = 1; case 2¦ r = 2; } return r;",
                )],
            ),
            (
                ParseError,
                "expected `:`, found `,`",
                &[&in_method(
                    "switch (a) { default¦, case 1 -> r = 1; } return r;",
                )],
            ),
            (
                ParseError,
                "expected `case`, `default`, or `}`, found `;`",
                &[&in_method("switch (a) { case 1 -> { }¦; } return r;")],
            ),
            (
                ParseError,
                "expected an expression, found `;`",
                &[&in_method("switch (a) { case 1 -> ¦; } return r;")],
            ),
            (
                ParseError,
                "a local declaration is not allowed here",
                &[
                    &in_method("switch (a) { case 1 -> ¦int q = 1; } return r;"),
                    &in_method("switch (a) { case 1 -> ¦String q = null; } return r;"),
                ],
            ),
            (
                ParseError,
                "expected an expression, found `return`",
                &[&in_method("switch (a) { case 1 -> ¦return 1; } return r;")],
            ),
            (
                ParseError,
                "expected an expression, found `break`",
                &[&in_method("switch (a) { case 1 -> ¦break; } return r;")],
            ),
            (
                ParseError,
                "expected an expression, found `if`",
                &[&in_method(
                    "switch (a) { case 1 -> ¦if (a > 0) r = 1; } return r;",
                )],
            ),
            (
                ParseError,
                "expected an expression, found `default`",
                &[&in_method(
                    "switch (a) { case 1, ¦default -> r = 1; } return r;",
                )],
            ),
            (
                ParseError,
                "expected an expression, found `->`",
                &[&in_method("switch (a) { case 1, ¦-> r = 1; } return r;")],
            ),
            (
                SemanticError,
                "not a statement expression",
                &[
                    &in_method("switch (a) { case 1 -> ¦5; } return r;"),
                    &in_method("switch (a) { case 1 -> ¦(r = 1); } return r;"),
                ],
            ),
        ],
    );
}

#[test]
fn each_constant_of_a_list_is_checked() {
    refuse(
        &jdk(),
        &[
            (
                SemanticError,
                "duplicate case label `1`",
                &[
                    &in_method("switch (a) { case 1, ¦1 -> r = 1; } return r;"),
                    &in_method("switch (a) { case 1: r = 1; case 2, ¦1: r = 2; } return r;"),
                ],
            ),
            (
                SemanticError,
                "switch case constant is out of range for selector type",
                &[&in_method(
                    "switch ((byte) a) { case 1, ¦200 -> r = 1; } return r;",
                )],
            ),
            (
                SemanticError,
                "switch case label must be a constant expression",
                &[&in_method("switch (a) { case 1, ¦r -> r = 1; } return r;")],
            ),
            (
                SemanticError,
                "switch case label must be an integral constant expression",
                &[&in_method(
                    "switch (a) { case 1, ¦null -> r = 1; } return r;",
                )],
            ),
        ],
    );
}

#[test]
fn the_end_of_a_switch_depends_on_every_rule() {
    let library = jdk();
    for code in [
        // A rule, a missing `default`, or a `break` reaches the end, or nothing does.
        "switch (a) { case 1 -> r = 1; default -> throw new RuntimeException(); } return r;",
        "int v; switch (a) { case 1 -> v = 1; default -> throw new RuntimeException(); } return v;",
        "switch (a) { case 1 -> { return 1; } default -> throw new RuntimeException(); }",
        "switch (a) { case 1 -> { return 1; } } return r;",
        "switch (a) { default -> { if (a > 0) break; return 1; } } return r;",
        // The assignments of one rule do not count in another one.
        "final int v; switch (a) { case 1 -> v = 1; case 2 -> v = 2; default -> v = 3; } return v;",
        "int v; switch (a) { case 1 -> { v = 1; break; } default -> { v = 2; } } return v;",
        // Each block has its own scope.
        "switch (a) { case 1 -> { int q = 1; r = q; } default -> { int q = 2; r = q; } } return r;",
    ] {
        accept(&library, &in_method(code));
    }
    refuse(
        &library,
        &[
            (
                SemanticError,
                "unreachable statement",
                &[&in_method(
                    "switch (a) { case 1 -> { return 1; } \
                     default -> throw new RuntimeException(); } ¦return r;",
                )],
            ),
            (
                SemanticError,
                "cannot find symbol `q`",
                &[&in_method(
                    "switch (a) { case 1 -> { int q = 1; } default -> r = ¦q; } return r;",
                )],
            ),
            (
                SemanticError,
                "local `v` might not have been initialized",
                &[
                    &in_method("int v; switch (a) { case 1 -> v = 1; } return ¦v;"),
                    &in_method("int v; switch (a) { case 1 -> { } default -> v = 1; } return ¦v;"),
                    &in_method("int v; switch (a) { case 1 -> v = 1; default -> { } } return ¦v;"),
                    &in_method(
                        "int v; switch (a) { case 1 -> v = 1; default -> r = ¦v; } return r;",
                    ),
                ],
            ),
            (
                SemanticError,
                "variable `v` might already have been assigned",
                &[&in_method(
                    "final int v; switch (a) { case 1 -> v = 1; default -> { } } ¦v = 2; return v;",
                )],
            ),
        ],
    );
}
