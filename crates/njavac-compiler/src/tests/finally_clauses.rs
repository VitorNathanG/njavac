use super::exceptions::{accept_members, handlers_in, handlers_of, refuse_members};
use super::inheritance::refuse;
use crate::diagnostic::DiagnosticCode::CodegenError;
use crate::test_library::class_files::jdk;

#[test]
fn exceptions_leave_if_the_finally_block_completes() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "void m() throws E { try { e(); } finally { n(); } }",
            "void m() throws E { try { n(); } finally { e(); } }",
            "void m() { try { e(); } finally { return; } }",
            "void m() { try { e(); } catch (F x) { g(); } finally { throw new U(); } }",
            "void m() { try { try { e(); } finally { n(); } } catch (E x) { } }",
            "void m() { try { try { n(); } finally { e(); } } catch (E x) { } }",
            "void m() { try { e(); } catch (E x) { } finally { n(); } }",
            "void m() throws E { try { e(); } catch (Exception x) { throw x; } finally { n(); } }",
            "void m() { try { try { e(); } finally { n(); } } finally { while (true) n(); } }",
        ],
    );
    refuse_members(
        &library,
        "unreported checked exception thrown by method `e`",
        &[
            "void m() { try { ¦e(); } finally { } }",
            "void m() { try { ¦e(); } finally { if (true) return; } }",
            "void m() { try { ¦e(); e(); } finally { n(); } }",
            "void m() { try { e(); } finally { ¦e(); } }",
            "void m() { try { e(); } catch (E x) { ¦e(); } finally { n(); } }",
            "void m() { try { e(); } catch (E x) { } finally { ¦e(); } }",
            "void m() { try { try { ¦e(); } catch (F x) { } } finally { n(); } }",
        ],
    );
    refuse_members(
        &library,
        "the `try` block never throws `E`",
        &["void m() { try { try { e(); } finally { return; } } catch (¦E x) { } }"],
    );
}

#[test]
fn a_statement_completes_if_its_finally_block_does_too_or_a_jump_reaches_its_end() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "int m() { try { n(); } finally { return 1; } }",
            "int m() { try { return 1; } finally { n(); } }",
            "int m() { while (true) { try { return 1; } finally { break; } } return 2; }",
            "int m(boolean b) { while (true) { try { if (b) continue; break; } finally { n(); } } return 1; }",
            "int m() { do { try { continue; } finally { return 1; } } while (false); }",
            "int m(boolean b) { while (b) continue; do { return 1; } while (false); }",
            "void m() { L: do { while (true) { continue L; } } while (false); n(); }",
            // The jumps stay if the `finally` block completes, and those of that block count, too.
            "int m(boolean b) { L: { if (b) break L; try { n(); } finally { n(); } return 1; } return 2; }",
            "int m(boolean b) { L: { try { n(); } finally { if (b) break L; } return 1; } return 2; }",
            "int m() { while (true) { try { try { break; } finally { n(); } } finally { n(); } } return 1; }",
            "void m() { L: try { return; } finally { break L; } n(); }",
            // The jump before the inner statement still leaves the outer one.
            "int m(boolean b) { L: { if (b) break L; try { break L; } finally { return 1; } } return 2; }",
            "void m(int a) { switch (a) { case 1: try { break; } finally { n(); } default: return; } n(); }",
        ],
    );
    refuse_members(
        &library,
        "unreachable statement",
        &[
            "void m() { try { return; } finally { } ¦n(); }",
            "void m() { try { } finally { return; } ¦n(); }",
            "void m() { while (true) { try { break; } finally { return; } } ¦n(); }",
            "void m() { while (true) { try { n(); } catch (U x) { break; } finally { return; } } ¦n(); }",
            "void m() { L: { try { break L; } finally { while (true) n(); } } ¦n(); }",
            "void m() { L: { try { try { break L; } finally { n(); } } finally { return; } } ¦n(); }",
            "void m() { try { } finally { return; ¦n(); } }",
            // Only the statement before the endless loop can be left.
            "void m(boolean b) { while (true) { if (b) break; } while (true) { n(); } ¦n(); }",
            "void m(boolean b) { L: { if (b) break L; } while (true) { n(); } ¦n(); }",
            "void m(int a) { switch (a) { case 1: break; } while (true) { n(); } ¦n(); }",
            "void m(boolean b) { do { if (b) continue; return; } while (true); ¦n(); }",
        ],
    );
    refuse_members(
        &library,
        "missing return statement",
        &["¦int m() { do { try { continue; } finally { n(); } } while (false); }"],
    );
    refuse_members(
        &library,
        "initializer must be able to complete normally",
        &["¦{ try { n(); } finally { throw new U(); } }"],
    );
}

#[test]
fn a_finally_block_can_run_after_each_assignment() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "int m() { int a; try { n(); } finally { a = 1; } return a; }",
            "int m() { int a; try { a = 1; } finally { n(); } return a; }",
            "int m() { int a; try { a = 1; } catch (U x) { return 2; } finally { n(); } return a; }",
            "void m() { final int a; try { n(); } catch (U x) { } finally { a = 1; } }",
            "void m() { try { final int a; a = 1; } finally { final int a; a = 2; } }",
            "final int a; X() { try { a = 1; } finally { n(); } }",
            "final int a; { try { n(); } finally { a = 1; } }",
        ],
    );
    refuse_members(
        &library,
        "variable `a` might already have been assigned",
        &[
            "void m() { final int a; try { a = 1; } finally { ¦a = 2; } }",
            "void m() { final int a; try { n(); } catch (U x) { a = 1; } finally { ¦a = 2; } }",
            "void m() { final int a; try { n(); } catch (U x) { a = 1; return; } finally { ¦a = 2; } }",
            "void m() { final int a; try { n(); } finally { a = 1; } ¦a = 2; }",
            "void m() { final int a; try { a = 1; } finally { n(); } ¦a = 2; }",
            // The statement cannot complete, but its state is that after the last block.
            "void m(boolean b) { final int a; if (b) { try { a = 1; return; } finally { n(); } } ¦a = 2; }",
            "void m() { final int a; try { try { n(); } finally { a = 1; } } catch (U x) { ¦a = 2; } }",
            // Every variable is unassigned after the last block, which never completes in fact.
            "void m() { final int a; try { a = 1; } finally { if (true) return; } ¦a = 2; }",
        ],
    );
    refuse_members(
        &library,
        "local `a` might not have been initialized",
        &[
            "void m() { int a; try { a = 1; } finally { a = ¦a + 1; } }",
            "int m() { int a; try { n(); } catch (U x) { a = 1; } finally { n(); } return ¦a; }",
        ],
    );
}

#[test]
fn a_jump_has_the_assignments_of_each_finally_block() {
    let library = jdk();
    accept_members(
        &library,
        &[
            "int m() { int a; while (true) { try { break; } finally { a = 1; } } return a; }",
            "int m() { int a; L: { try { try { break L; } finally { a = 1; } } finally { n(); } } return a; }",
            "int m() { int a; L: { try { while (true) { break L; } } finally { a = 1; } } return a; }",
            "int m(int b) { int a; switch (b) { default: try { break; } finally { a = 1; } } return a; }",
            "int m() { int a; do { try { continue; } finally { a = 1; } } while (a > 1); return a; }",
            "void m() { final int a; while (true) { try { n(); } finally { a = 1; break; } } }",
            "final int a; X() { try { return; } finally { a = 1; } }",
            "final int a; X() { try { try { return; } finally { n(); } } finally { a = 1; } }",
            "final int a; X() { while (true) { try { return; } finally { break; } } a = 1; }",
            "final int a; X(boolean b) { a = 1; try { if (b) return; } finally { n(); } }",
        ],
    );
    refuse_members(
        &library,
        "variable `a` might already have been assigned",
        &[
            "void m(boolean b) { final int a; while (true) { try { if (b) break; } finally { a = 1; } return; } ¦a = 2; }",
            "void m() { final int a; L: { try { a = 1; break L; } finally { if (true) return; } } ¦a = 2; }",
            "void m(boolean b) { final int a; L: { try { if (b) { a = 1; } else { break L; } } finally { n(); } return; } ¦a = 2; }",
        ],
    );
    refuse_members(
        &library,
        "variable `a` might be assigned in loop",
        &[
            "void m() { final int a; while (true) { try { ¦a = 1; break; } finally { n(); } } }",
            "void m() { final int a; while (true) { try { n(); } finally { ¦a = 1; } } }",
            "void m() { final int a; while (true) { try { ¦a = 1; continue; } finally { if (true) return; } } }",
            "void m() { final int a; while (true) { try { break; } finally { ¦a = 1; } } }",
            "void m(boolean b) { final int a; L: while (true) { try { while (b) { continue L; } } finally { ¦a = 1; } return; } }",
        ],
    );
    refuse_members(
        &library,
        "local `a` might not have been initialized",
        &[
            "int m(boolean b) { int a; L: { try { if (b) break L; } finally { n(); } a = 1; } return ¦a; }",
            // The block assigns another variable, which has ended.
            "int m() { L: { int x; try { break L; } finally { x = 1; } } int a; return ¦a; }",
        ],
    );
    refuse_members(
        &library,
        "variable `a` might not have been initialized",
        &[
            "final int a; X(boolean b) { try { if (b) ¦return; } finally { n(); } a = 1; }",
            "final int a; X(boolean b) { try { try { if (b) ¦return; } finally { n(); } a = 1; } finally { n(); } }",
        ],
    );
}

#[test]
fn a_handler_protects_no_copy_of_its_finally_block() {
    for (body, expected) in [
        (
            "try { i(); } finally { a = 1; } return a;",
            "0-4:9 any / 1 4 / stack java/lang/Throwable, same",
        ),
        (
            "try { i(); } catch (U x) { a = 2; } finally { a = 1; } return a;",
            "0-4:7 U, 0-10:15 any / 1 4 / stack U, same, stack java/lang/Throwable, same",
        ),
        (
            "try { return i(); } finally { a = 1; }",
            "0-4:8 any / 1 4 / stack java/lang/Throwable",
        ),
        (
            "try { return 1; } finally { return 2; }",
            "0-2:4 any / 1 4 / stack java/lang/Throwable",
        ),
        ("try { return 1; } finally { }", " / 1 3 / "),
        (
            "try { } catch (U x) { a = 3; } finally { a = 1; } return a;",
            " / 1 3 / ",
        ),
        // The clause of the inner statement does not protect the copy of the outer block.
        (
            "try { try { if (a > 0) return i(); i(); } catch (U x) { } } finally { a = 1; } return a;",
            "0-8:19 U, 12-16:19 U, 0-8:25 any, 12-20:25 any / 1 4 / same, stack U, same, stack java/lang/Throwable, same",
        ),
        // The outer statement protects the copy of the inner block.
        (
            "try { try { return i(); } finally { a = 1; } } finally { a = 2; }",
            "0-4:10 any, 0-6:15 any, 10-15:15 any / 1 4 / stack java/lang/Throwable, stack java/lang/Throwable",
        ),
        (
            "while (true) { try { if (a > 0) break; i(); } finally { a++; } } return a;",
            "0-4:20 any, 10-14:20 any / 1 4 / same, same, stack java/lang/Throwable, same, same",
        ),
        (
            "while (true) { try { break; } finally { a++; } } return a;",
            " / 1 3 / ",
        ),
        // The only instruction of the block is a jump to the next one, which has no code. The
        // handler stays as unreachable code with a frame.
        (
            "try { L: { break L; } } catch (U x) { a = 3; } return a;",
            " / 1 4 / stack U, same",
        ),
        // A clause with only an empty statement has a handler.
        (
            "try { i(); } finally { ; } return a;",
            "0-4:7 any / 1 4 / stack java/lang/Throwable, same",
        ),
    ] {
        assert_eq!(handlers_of(body), expected, "{body}");
    }
    let member = "static long m(int a) { try { return a; } finally { long b = a; a = (int) b; } }";
    assert_eq!(
        handlers_in(member, "m", "(I)J"),
        "0-3:11 any / 2 5 / stack java/lang/Throwable"
    );
}

#[test]
fn copies_of_nested_blocks_stop_at_the_limit_of_a_method() {
    let library = jdk();
    let nested = |depth: usize, block: &str| {
        let open = format!("try {{ {block} }} finally {{ ").repeat(depth);
        format!("void m() {{ {open} {block} {} }}", "} ".repeat(depth))
    };
    accept_members(&library, &[&nested(8, "n();"), &nested(40, "")]);
    let program = nested(40, "n();").replace("void m() {", "void ¦m() {");
    let program = format!("class X {{ {program} static void n() {{}} }}");
    refuse(
        &library,
        &[(CodegenError, "method code exceeds 65535 bytes", &[&program])],
    );
}

#[test]
fn an_exception_table_stops_at_its_limit() {
    let program = format!(
        "class X {{ static void m(int a) {{ try {{ {}{}{}}} catch (Error ¦x) {{ }} }} finally {{ a++; }} }} }}",
        "try { ".repeat(20),
        "if (a > 0) return; ".repeat(3_300),
        "} catch (Error x) { } ".repeat(19),
    );
    // The first clause has 3,300 rows and each other one 3,301.
    let message = "exception table count 66019 exceeds 65535";
    refuse(&jdk(), &[(CodegenError, message, &[&program])]);
}
