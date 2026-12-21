#![forbid(unsafe_code)]

//! Internal implementation of the njavac Java 25 compiler.
//!
//! Pipeline: source text -> lexer -> parser -> sema -> codegen -> class bytes.
//! For the documented supported language, the complete pipeline must preserve
//! Java behavior and emit deterministic, verifier-valid class files.

pub mod ast;
pub mod classfile;
pub mod codegen;
pub mod diagnostic;
#[cfg(test)]
mod fixture_sensitivity;
mod fxhash;
pub mod lexer;
pub mod parser;
pub mod sema;
pub mod span;

/// Compiler-owned stages exposed only through this unpublished workspace crate.
/// Caller-owned work after `compile_observed` returns is deliberately excluded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompilePhase {
    Lex,
    Parse,
    Sema,
    CodegenPlan,
    ClassfileEmit,
    Cleanup,
}

/// Repository-tooling hook around production compiler stages.
///
/// `compile` uses a statically dispatched no-op implementation, so normal
/// compilation does not execute timers or allocation counters.
pub trait CompileObserver {
    fn phase_started(&mut self, phase: CompilePhase);
    fn phase_finished(&mut self, phase: CompilePhase);
}

struct NoopObserver;

impl CompileObserver for NoopObserver {
    #[inline(always)]
    fn phase_started(&mut self, _phase: CompilePhase) {}

    #[inline(always)]
    fn phase_finished(&mut self, _phase: CompilePhase) {}
}

/// Compile Java source text to `.class` bytes.
///
/// `source_file` is the basename used for the `SourceFile` attribute
/// (e.g. "Foo.java"); the class name itself comes from the parsed source.
pub fn compile(source: &str, source_file: &str) -> diagnostic::CompileResult<Vec<u8>> {
    compile_observed(source, source_file, &mut NoopObserver)
}

/// Compile through the production pipeline while notifying repository tooling
/// at exact compiler-owned stage boundaries.
pub fn compile_observed<O: CompileObserver>(
    source: &str,
    source_file: &str,
    observer: &mut O,
) -> diagnostic::CompileResult<Vec<u8>> {
    observer.phase_started(CompilePhase::Lex);
    let tokens = lexer::lex(source);
    observer.phase_finished(CompilePhase::Lex);
    let tokens = tokens?;

    observer.phase_started(CompilePhase::Parse);
    let unit = parser::parse(tokens);
    observer.phase_finished(CompilePhase::Parse);
    let unit = unit?;

    observer.phase_started(CompilePhase::Sema);
    let analysis = sema::analyze(&unit);
    observer.phase_finished(CompilePhase::Sema);
    let analysis = analysis?;

    observer.phase_started(CompilePhase::CodegenPlan);
    let plan = codegen::plan(&unit, &analysis, source_file);
    observer.phase_finished(CompilePhase::CodegenPlan);
    let plan = plan?;

    observer.phase_started(CompilePhase::ClassfileEmit);
    let bytes = plan.to_bytes();
    observer.phase_finished(CompilePhase::ClassfileEmit);
    let bytes = bytes?;

    observer.phase_started(CompilePhase::Cleanup);
    drop(analysis);
    drop(unit);
    observer.phase_finished(CompilePhase::Cleanup);
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{CompileObserver, CompilePhase, compile, compile_observed};
    use crate::classfile::{self, DecodedFrame, decode_stack_map};
    use crate::codegen::{DecodedInsn, decode_instructions_with_pc};
    use crate::diagnostic::{Diagnostic, DiagnosticCode, ErrorKind};

    #[derive(Default)]
    struct Recorder(Vec<(bool, CompilePhase)>);

    impl CompileObserver for Recorder {
        fn phase_started(&mut self, phase: CompilePhase) {
            self.0.push((true, phase));
        }

        fn phase_finished(&mut self, phase: CompilePhase) {
            self.0.push((false, phase));
        }
    }

    fn observed_err(source: &str, source_file: &str) -> (Diagnostic, Vec<CompilePhase>) {
        let mut recorder = Recorder::default();
        let err = compile_observed(source, source_file, &mut recorder)
            .expect_err("expected observed compilation failure");
        assert_eq!(
            recorder.0.len() % 2,
            0,
            "observer emitted an unmatched event"
        );
        for events in recorder.0.chunks_exact(2) {
            assert_eq!(events[0], (true, events[0].1));
            assert_eq!(events[1], (false, events[0].1));
        }
        let phases = recorder
            .0
            .into_iter()
            .step_by(2)
            .map(|event| event.1)
            .collect();
        (err, phases)
    }

    fn observed(source: &str) -> Vec<CompilePhase> {
        observed_err(source, "X.java").1
    }

    #[test]
    fn observer_reports_well_formed_error_prefixes() {
        assert_eq!(observed("@"), vec![CompilePhase::Lex]);
        assert_eq!(
            observed("public"),
            vec![CompilePhase::Lex, CompilePhase::Parse]
        );
        assert_eq!(
            observed(
                "public class X { public static void main(String[] args) { int x; System.out.println(x); } }"
            ),
            vec![CompilePhase::Lex, CompilePhase::Parse, CompilePhase::Sema],
        );
    }

    #[test]
    fn observer_reports_the_complete_successful_sequence() {
        let source = "public class X { public static void main(String[] args) {} }";
        let mut recorder = Recorder::default();
        assert!(compile_observed(source, "X.java", &mut recorder).is_ok());
        assert_eq!(recorder.0.len(), 12);
        let phases: Vec<_> = recorder
            .0
            .chunks_exact(2)
            .map(|events| {
                assert_eq!(events[0], (true, events[0].1));
                assert_eq!(events[1], (false, events[0].1));
                events[0].1
            })
            .collect();
        assert_eq!(
            phases,
            vec![
                CompilePhase::Lex,
                CompilePhase::Parse,
                CompilePhase::Sema,
                CompilePhase::CodegenPlan,
                CompilePhase::ClassfileEmit,
                CompilePhase::Cleanup,
            ],
        );
    }

    #[test]
    fn definite_assignment_still_checks_live_mistyped_and_bitwise_paths() {
        let live_read = "public class X { public static void main(String[] args) { boolean c = true; boolean x; if (c && x) { System.out.println(1); } } }";
        assert_eq!(
            compile(live_read, "X.java").unwrap_err().code,
            DiagnosticCode::SemanticError,
        );

        let dead_wrong_type = "public class X { public static void main(String[] args) { int x; if (false && x) { System.out.println(1); } } }";
        assert_eq!(
            compile(dead_wrong_type, "X.java").unwrap_err().code,
            DiagnosticCode::SemanticError,
        );

        let bitwise_condition = "public class X { public static void main(String[] args) { boolean c = true; int x; if (false & c) {} else { x = 1; } System.out.println(x); } }";
        assert_eq!(
            compile(bitwise_condition, "X.java").unwrap_err().code,
            DiagnosticCode::SemanticError,
        );
    }

    #[test]
    fn non_constant_boolean_cast_collapses_definite_assignment() {
        let wrap = |body: &str| {
            format!("public class X {{ public static void main(String[] args) {{ {body} }} }}")
        };

        // Constant boolean casts continue to establish definite assignment per JLS 25 15.29 / 16.1.1.
        for body in [
            "int x; if ((boolean) true) { x = 1; } System.out.println(x);",
            "int x; if ((boolean) false) {} else { x = 1; } System.out.println(x);",
            "int x; if (!((boolean) false)) { x = 1; } System.out.println(x);",
            "int x; if ((boolean) (1 < 2)) { x = 1; } System.out.println(x);",
            "int x; if ((boolean) (true || 1 / 0 == 0)) { x = 1; } System.out.println(x);",
            "int x; if (!((boolean) (false && 1L % 0L == 0L))) { x = 1; } System.out.println(x);",
            // Dead outer short-circuit context stays dead even when inner non-constant cast is Dynamic.
            "boolean r = true; boolean v; if (false && ((boolean) (r && false) && v)) { System.out.println(1); }",
        ] {
            assert!(
                compile(&wrap(body), "X.java").is_ok(),
                "rejected valid boolean cast DA case: {body}"
            );
        }

        // Non-constant boolean casts collapse when-true/when-false DA and DU per
        // JLS 25 16.1.7 / 16.1.10. Pair each wrapped case with its unwrapped control
        // so removing the cast compiles cleanly and failure proves cast collapse.
        for (unwrapped_ok, wrapped_err, expected_msg) in [
            (
                "boolean r = true; boolean v; if ((r && false) && v) {}",
                "boolean r = true; boolean v; if ((boolean) (r && false) && v) {}",
                "might not have been initialized",
            ),
            (
                "boolean r = false; boolean v; if ((r || true) || v) {}",
                "boolean r = false; boolean v; if ((boolean) (r || true) || v) {}",
                "might not have been initialized",
            ),
            (
                "boolean r = false; int x; if (r && false) {} else { x = 1; } System.out.println(x);",
                "boolean r = false; int x; if ((boolean) (r && false)) {} else { x = 1; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean r = false; int x; if (!(r && false)) { x = 1; } System.out.println(x);",
                "boolean r = false; int x; if (!((boolean) (r && false))) { x = 1; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean r = false; int x; if (r || true) { x = 1; } System.out.println(x);",
                "boolean r = false; int x; if ((boolean) (r || true)) { x = 1; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean r = false; int x; if (true || r) { x = 1; } System.out.println(x);",
                "boolean r = false; int x; if ((boolean) (true || r)) { x = 1; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean r = false; int x; if (false && r) {} else { x = 1; } System.out.println(x);",
                "boolean r = false; int x; if ((boolean) (false && r)) {} else { x = 1; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean r = false; int x; if (true || r) { x = 1; } System.out.println(x);",
                "boolean r = false; int x; if ((boolean) (boolean) (true || r)) { x = 1; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "int x; if (1 / 0 == 0 && false) {} else { x = 1; } System.out.println(x);",
                "int x; if ((boolean) (1 / 0 == 0 && false)) {} else { x = 1; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean r = true; final int x; x = 1; if (r && false) { x = 2; }",
                "boolean r = true; final int x; x = 1; if ((boolean) (r && false)) { x = 2; }",
                "might already have been assigned",
            ),
            (
                "boolean c = true; int x; if (c && (x = 1) > 0) { System.out.println(x); }",
                "boolean c = true; int x; if ((boolean) (c && (x = 1) > 0)) { System.out.println(x); }",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; if (c || (x = 1) < 0) {} else { System.out.println(x); }",
                "boolean c = true; int x; if ((boolean) (c || (x = 1) < 0)) {} else { System.out.println(x); }",
                "might not have been initialized",
            ),
            (
                "boolean c = true; final int x; if (c && ((x = 1) > 0 || true)) {} else { x = 2; }",
                "boolean c = true; final int x; if ((boolean) (c && ((x = 1) > 0 || true))) {} else { x = 2; }",
                "might already have been assigned",
            ),
            (
                "boolean r = true; int x; int y = (r && false) ? x : 1;",
                "boolean r = true; int x; int y = (boolean) (r && false) ? x : 1;",
                "might not have been initialized",
            ),
            (
                "boolean r = true; final int x; x = 1; int y = (r && false) ? (x = 2) : 0;",
                "boolean r = true; final int x; x = 1; int y = (boolean) (r && false) ? (x = 2) : 0;",
                "might already have been assigned",
            ),
            (
                "boolean r = true; int x; while (r && false) { System.out.println(x); }",
                "boolean r = true; int x; while ((boolean) (r && false)) { System.out.println(x); }",
                "might not have been initialized",
            ),
            (
                "boolean r = false; int x; while (r || true) { x = 1; break; } System.out.println(x);",
                "boolean r = false; int x; while ((boolean) (r || true)) { x = 1; break; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean r = true; final int x; x = 1; while (r && false) { x = 2; }",
                "boolean r = true; final int x; x = 1; while ((boolean) (r && false)) { x = 2; }",
                "might already have been assigned",
            ),
            (
                "boolean r = true; int x; for (; r && false; ) { System.out.println(x); }",
                "boolean r = true; int x; for (; (boolean) (r && false); ) { System.out.println(x); }",
                "might not have been initialized",
            ),
            (
                "boolean r = false; int x; for (; r || true; ) { x = 1; break; } System.out.println(x);",
                "boolean r = false; int x; for (; (boolean) (r || true); ) { x = 1; break; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean r = true; final int x; x = 1; for (; r && false; ) { x = 2; }",
                "boolean r = true; final int x; x = 1; for (; (boolean) (r && false); ) { x = 2; }",
                "might already have been assigned",
            ),
            (
                "boolean r = false; int x; do { if (r) { x = 1; break; } } while (r || true); System.out.println(x);",
                "boolean r = false; int x; do { if (r) { x = 1; break; } } while ((boolean) (r || true)); System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean r = true; final int x; do { x = 1; } while (r && false);",
                "boolean r = true; final int x; do { x = 1; } while ((boolean) (r && false));",
                "might be assigned in loop",
            ),
            (
                "boolean r = true; final int x; x = 1; do { if (r) break; } while ((r || true) || (x = 2) > 0);",
                "boolean r = true; final int x; x = 1; do { if (r) break; } while (((boolean) (r || true)) || (x = 2) > 0);",
                "might already have been assigned",
            ),
        ] {
            assert!(
                compile(&wrap(unwrapped_ok), "X.java").is_ok(),
                "unwrapped control failed to compile: {unwrapped_ok}"
            );
            assert_semantic_with_msg(&wrap(wrapped_err), expected_msg);
        }
    }

    #[test]
    fn jls_constant_folding_handles_long_ushr_and_abrupt_short_circuits() {
        let wrap = |body: &str| {
            format!("public class X {{ public static void main(String[] args) {{ {body} }} }}")
        };

        // Accepted JLS 25 15.29 constant folding, implicit narrowing, and parenthesized CodeFree DA.
        for body in [
            "byte b0 = (int) (1L >>> 1L); byte b1 = (int) (-9223372036854775808L >>> 63L); byte b2 = (int) (-1L >>> 57L); byte b3 = (int) (-1L >>> 122L); byte b4 = (int) (-1L >>> -5L); byte b5 = (int) (1L >>> 64L); byte b6 = (int) (-1L >>> 4294967356L); short s = (int) (-1L >>> 56L); char c = (int) (-1L >>> 56L); System.out.println(b0 + b1 + b2 + b3 + b4 + b5 + b6 + s + c);",
            "int x; if ((1L >>> 1L) == 0L) { x = 1; } System.out.println(x);",
            "int x; if (true || (1 / 0 == 0)) { x = 1; } System.out.println(x);",
            "int x; if (false && (1 / 0 == 0)) {} else { x = 1; } System.out.println(x);",
            "int x; if ((true || 1 / 0 == 0) == true) { x = 1; } System.out.println(x);",
            "int x; if ((boolean) (true || 1 / 0 == 0)) { x = 1; } System.out.println(x);",
            "int x; if ((false && 1 / 0 == 0) == false) { x = 1; } System.out.println(x);",
            "int x; if (!((boolean) (false && 1 / 0 == 0))) { x = 1; } System.out.println(x);",
            "int x; if ((true || 1 % 0 == 0) == true) { x = 1; } System.out.println(x);",
            "int x; if ((false && 1L / 0L == 0L) == false) { x = 1; } System.out.println(x);",
            "int x; if ((true || 1L % 0L == 0L) == true) { x = 1; } System.out.println(x);",
            "int x; if ((true || (1) / (0) == 0) == true) { x = 1; } System.out.println(x);",
            "int x; if ((true || (false && 1 / 0 == 0)) == true) { x = 1; } System.out.println(x);",
            "int x; if ((true || true && 1 / 0 == 0) == true) { x = 1; } System.out.println(x);",
            "int x; if ((true || true | 1 / 0 == 0) == true) { x = 1; } System.out.println(x);",
            "int x; if ((true || 1 / (int) (0.0 / 0.0) == 0) == true) { x = 1; } System.out.println(x);",
            "byte bf = (int) (0.0f / 0.0f); byte bd = (int) (0.0 / 0.0); byte br = (int) (1.0f % 0.0f); byte dr = (int) (1.0 % 0.0); System.out.println(bf + bd + br + dr);",
        ] {
            assert!(
                compile(&wrap(body), "X.java").is_ok(),
                "rejected valid JLS 15.29 constant case: {body}"
            );
        }

        // Rejected DA cases where Paren, runtime operands, or evaluated abrupt operands prevent folding.
        for body in [
            "int x; if ((true || (1 / 0 == 0)) == true) { x = 1; } System.out.println(x);",
            "int x; if ((boolean) (true || (1 / 0 == 0))) { x = 1; } System.out.println(x);",
            "int x; if ((true || (1 / 0) == 0) == true) { x = 1; } System.out.println(x);",
            "int x; if ((false && (1 / 0 == 0)) == false) { x = 1; } System.out.println(x);",
            "int x; if ((true || (1 % 0 == 0)) == true) { x = 1; } System.out.println(x);",
            "int x; if ((false && (1L / 0L == 0L)) == false) { x = 1; } System.out.println(x);",
            "int x; if ((true || (1L % 0L == 0L)) == true) { x = 1; } System.out.println(x);",
            "int x; if ((true || (true && 1 / 0 == 0)) == true) { x = 1; } System.out.println(x);",
            "int x; if ((true || (true | 1 / 0 == 0)) == true) { x = 1; } System.out.println(x);",
            "boolean r = false; int x; if ((true || r) == true) { x = 1; } System.out.println(x);",
            "boolean r = true; int x; if ((false && r) == false) { x = 1; } System.out.println(x);",
            "boolean r = true; int x; if ((true || 1 / 0 == 0 && r) == true) { x = 1; } System.out.println(x);",
            "boolean r = true; int x; if ((true || r && 1 / 0 == 0) == true) { x = 1; } System.out.println(x);",
            "int r = 0; int x; if ((true || 1 / 0 == r) == true) { x = 1; } System.out.println(x);",
            "int r = 0; int x; if ((true || r == 1 / 0) == true) { x = 1; } System.out.println(x);",
            "int r = 0; int x; if ((true || 1 / 0 + r == 0) == true) { x = 1; } System.out.println(x);",
            "int r = 0; int x; if ((true || r + 1 / 0 == 0) == true) { x = 1; } System.out.println(x);",
            "int x; if ((1 / 0 == 0 && false) == false) { x = 1; } System.out.println(x);",
            "int x; if ((1 / 0 == 0 || true) == true) { x = 1; } System.out.println(x);",
            "int x; if (false || 1 / 0 == 0) {} else { x = 1; } System.out.println(x);",
            "int x; if (false || 1 / 0 == 0) { x = 1; } System.out.println(x);",
            "int x; if ((false || 1 / 0 == 0) == false) { x = 1; } System.out.println(x);",
            "int x; if ((false || 1 / 0 == 0) == true) { x = 1; } System.out.println(x);",
            "int x; if (true && 1 / 0 == 0) { x = 1; } System.out.println(x);",
            "int x; if (true && 1 / 0 == 0) {} else { x = 1; } System.out.println(x);",
            "int x; if ((true && 1 / 0 == 0) == true) { x = 1; } System.out.println(x);",
            "int x; if ((true && 1 / 0 == 0) == false) { x = 1; } System.out.println(x);",
            "int x; if ((true | 1 / 0 == 0) == true) { x = 1; } System.out.println(x);",
            "int x; if ((false & 1 / 0 == 0) == false) { x = 1; } System.out.println(x);",
        ] {
            let err = compile(&wrap(body), "X.java")
                .expect_err(&format!("accepted non-constant DA case: {body}"));
            assert_eq!(err.code, DiagnosticCode::SemanticError, "{body}");
            assert!(
                err.message.contains("might not have been initialized"),
                "{body}: unexpected message {:?}",
                err.message
            );
        }

        // Rejected narrowing cases for abrupt expressions and out-of-range constants.
        for body in [
            "byte b = 1 / 0;",
            "byte b = 1 % 0;",
            "byte b = (int) (1L / 0L);",
            "byte b = (int) (1L % 0L);",
            "byte b = 1 / (int) (0.0 / 0.0);",
            "byte b = (int) (256L >>> 1L);",
            "byte b = (int) (-1L >>> 56L);",
            "byte b = (int) (1.0 / 0.0);",
            "byte b = (int) (-1.0 / 0.0);",
        ] {
            let err = compile(&wrap(body), "X.java")
                .expect_err(&format!("accepted invalid narrowing case: {body}"));
            assert_eq!(err.code, DiagnosticCode::SemanticError, "{body}");
            assert!(
                err.message.contains("cannot assign"),
                "{body}: unexpected message {:?}",
                err.message
            );
        }
    }

    #[test]
    fn constant_folding_and_runtime_abrupt_emit_expected_opcodes() {
        let wrap = |body: &str| {
            format!("public class X {{ public static void main(String[] args) {{ {body} }} }}")
        };

        // Constant float/double / 0.0 and % 0.0 fold without runtime fdiv/ddiv/frem/drem.
        let float_zero_src = read_fixture("operators/FloatZeroConst.java");
        let float_zero_bytes =
            compile(&float_zero_src, "FloatZeroConst.java").expect("FloatZeroConst compiles");
        let float_zero_insns = decode_instructions(&decode_class(&float_zero_bytes).main_code);
        for forbidden in [0x6eu8, 0x6f, 0x72, 0x73] {
            assert!(
                !float_zero_insns.contains(&DecodedInsn::Other(forbidden)),
                "FloatZeroConst unexpectedly emitted opcode 0x{forbidden:02x}"
            );
        }

        // JLS-first constant folding emits zero lushr, idiv, ldiv, irem, or lrem.
        let folded_body = "\
            System.out.println(-1L >>> 1L);
            byte b = (int) (1L >>> 1L); System.out.println(b);
            int d0; if ((boolean) (true || 1 / 0 == 0)) { d0 = 1; } System.out.println(d0);
            int d1; if ((true || 1 % 0 == 0) == true) { d1 = 2; } System.out.println(d1);
            int d2; if ((false && 1L / 0L == 0L) == false) { d2 = 3; } System.out.println(d2);
            int d3; if (!((boolean) (false && 1L % 0L == 0L))) { d3 = 4; } System.out.println(d3);";
        let folded_bytes = compile(&wrap(folded_body), "X.java").expect("folded probe compiles");
        let folded_insns = decode_instructions(&decode_class(&folded_bytes).main_code);
        for forbidden in [0x6cu8, 0x6d, 0x70, 0x71, 0x7d] {
            assert!(
                !folded_insns.contains(&DecodedInsn::Other(forbidden)),
                "folded probe unexpectedly emitted opcode 0x{forbidden:02x}"
            );
        }

        // Runtime-abrupt expressions compiled in isolation must retain their division/remainder opcode.
        for (body, expected_opcode) in [
            (
                "boolean b = true | 1 / 0 == 0; System.out.println(b);",
                0x6cu8,
            ),
            (
                "boolean b = false & 1 / 0 == 0; System.out.println(b);",
                0x6c,
            ),
            (
                "boolean b = 1 / 0 == 0 && false; System.out.println(b);",
                0x6c,
            ),
            ("if (1 / 0 == 0 && false) { System.out.println(1); }", 0x6c),
            (
                "boolean b = 1 / 0 == 0 || true; System.out.println(b);",
                0x6c,
            ),
            ("if (1 / 0 == 0 || true) { System.out.println(1); }", 0x6c),
            (
                "boolean b = false || 1 / 0 == 0; System.out.println(b);",
                0x6c,
            ),
            ("if (false || 1 / 0 == 0) { System.out.println(1); }", 0x6c),
            (
                "boolean b = true && 1 / 0 == 0; System.out.println(b);",
                0x6c,
            ),
            ("if (true && 1 / 0 == 0) { System.out.println(1); }", 0x6c),
            (
                "boolean b = (boolean) (1 / 0 == 0 && false); System.out.println(b);",
                0x6c,
            ),
            (
                "if ((boolean) (1 / 0 == 0 && false)) { System.out.println(1); }",
                0x6c,
            ),
            (
                "boolean b = true | 1 % 0 == 0; System.out.println(b);",
                0x70,
            ),
            (
                "boolean b = true | 1L / 0L == 0L; System.out.println(b);",
                0x6d,
            ),
            (
                "boolean b = true | 1L % 0L == 0L; System.out.println(b);",
                0x71,
            ),
        ] {
            let bytes = compile(&wrap(body), "X.java")
                .unwrap_or_else(|err| panic!("failed to compile `{body}`: {err:?}"));
            let insns = decode_instructions(&decode_class(&bytes).main_code);
            assert!(
                insns.contains(&DecodedInsn::Other(expected_opcode)),
                "`{body}` failed to emit expected opcode 0x{expected_opcode:02x}"
            );
        }
    }

    #[test]
    fn implicit_constant_narrowing_checks_folded_range() {
        let accepted = "public class X { public static void main(String[] args) { byte byteLow = -128; byte byteHigh = 127; short shortLow = -32768; short shortHigh = 32767; char charLow = 0; char charHigh = 65535; byte folded = 64 + 63; byte shiftZero = (int) (1L >>> 1L); char byteToChar = (byte) 1; byte shortToByte = (short) 1; byte charToByte = 'a'; short charToShort = 'a'; char shortToChar = (short) 1; byte explicit = (byte) 128; explicit += 1; } }";
        assert!(compile(accepted, "X.java").is_ok());

        for statement in [
            "byte value = -129;",
            "byte value = 128;",
            "short value = -32769;",
            "short value = 32768;",
            "char value = -1;",
            "char value = 65536;",
            "byte value = 64 + 64;",
            "byte value; value = 128;",
            "byte value = (int) (256L >>> 1L);",
            "byte value = (int) (-1L >>> 56L);",
        ] {
            let source = format!(
                "public class X {{ public static void main(String[] args) {{ {statement} }} }}"
            );
            assert_eq!(
                compile(&source, "X.java").unwrap_err().code,
                DiagnosticCode::SemanticError,
                "accepted {statement}"
            );
        }
    }

    struct DecodedClass {
        pool: classfile::DecodedPool,
        this_class: String,
        main_code: Vec<u8>,
        main_max_locals: u16,
        main_lines: Option<Vec<(u16, u16)>>,
        main_frames: Option<Vec<DecodedFrame>>,
        init_lines: Option<Vec<(u16, u16)>>,
    }

    fn decode_class(bytes: &[u8]) -> DecodedClass {
        let mut c = classfile::Cursor::new(bytes);
        assert_eq!(c.u32(), 0xCAFE_BABE);
        let _minor = c.u16();
        assert_eq!(c.u16(), 69);
        let pool = classfile::DecodedPool::parse(&mut c);
        let _access = c.u16();
        let this_class = pool.class_name(c.u16()).to_string();
        let _super_class = c.u16();
        let interfaces_count = usize::from(c.u16());
        let _ = c.take(interfaces_count * 2);
        let fields_count = c.u16();
        for _ in 0..fields_count {
            let _ = c.take(6);
            let attrs = c.u16();
            for _ in 0..attrs {
                let _name = c.u16();
                let len = usize::try_from(c.u32()).expect("attribute length fits usize");
                let _ = c.take(len);
            }
        }
        let methods_count = c.u16();
        let mut main_code = None;
        let mut main_max_locals = 0u16;
        let mut main_lines: Option<Vec<(u16, u16)>> = None;
        let mut main_frames: Option<Vec<DecodedFrame>> = None;
        let mut init_lines: Option<Vec<(u16, u16)>> = None;
        for _ in 0..methods_count {
            let _flags = c.u16();
            let name = pool.utf8(c.u16());
            let desc = pool.utf8(c.u16());
            let is_main = name == "main" && desc == "([Ljava/lang/String;)V";
            let is_init = name == "<init>" && desc == "()V";
            let attrs = c.u16();
            for _ in 0..attrs {
                let attr_name = pool.utf8(c.u16());
                let attr_len = usize::try_from(c.u32()).expect("attribute length fits usize");
                let attr_bytes = c.take(attr_len);
                if (is_main || is_init) && attr_name == "Code" {
                    let mut cc = classfile::Cursor::new(attr_bytes);
                    let _max_stack = cc.u16();
                    let max_locals = cc.u16();
                    let code_len = usize::try_from(cc.u32()).expect("code length fits usize");
                    let code = cc.take(code_len).to_vec();
                    let ex_len = usize::from(cc.u16());
                    let _ = cc.take(ex_len * 8);
                    let sub_attrs = cc.u16();
                    let mut lines: Option<Vec<(u16, u16)>> = None;
                    let mut frames: Option<Vec<DecodedFrame>> = None;
                    for _ in 0..sub_attrs {
                        let sub_name = pool.utf8(cc.u16());
                        let sub_len = usize::try_from(cc.u32()).expect("sub-attr length fits");
                        let sub_bytes = cc.take(sub_len);
                        if sub_name == "LineNumberTable" {
                            assert!(
                                lines.is_none(),
                                "duplicate LineNumberTable attribute on {name}"
                            );
                            let mut lc = classfile::Cursor::new(sub_bytes);
                            let count = lc.u16();
                            let mut entries = Vec::with_capacity(usize::from(count));
                            for _ in 0..count {
                                let start_pc = lc.u16();
                                let line_no = lc.u16();
                                entries.push((start_pc, line_no));
                            }
                            assert_eq!(lc.pos, sub_bytes.len());
                            lines = Some(entries);
                        } else if sub_name == "StackMapTable" {
                            assert!(
                                frames.is_none(),
                                "duplicate StackMapTable attribute on {name}"
                            );
                            frames = Some(decode_stack_map(sub_bytes, &pool));
                        }
                    }
                    if is_main {
                        main_code = Some(code);
                        main_max_locals = max_locals;
                        main_lines = lines;
                        main_frames = frames;
                    } else if is_init {
                        init_lines = lines;
                    }
                }
            }
        }
        DecodedClass {
            pool,
            this_class,
            main_code: main_code.expect("missing main Code attribute"),
            main_max_locals,
            main_lines,
            main_frames,
            init_lines,
        }
    }

    fn decode_instructions(code: &[u8]) -> Vec<DecodedInsn> {
        decode_instructions_with_pc(code)
            .expect("emitted bytecode decodes cleanly")
            .into_iter()
            .map(|(_, insn)| insn)
            .collect()
    }

    pub(crate) fn read_fixture(rel: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(rel);
        std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("failed to read fixture {}: {err}", path.display()))
    }

    #[test]
    fn fixture_ldc_width_emits_ldc_at_255_and_ldc_w_from_256() {
        let source = read_fixture("literals/LdcWidth.java");
        let bytes = compile(&source, "LdcWidth.java").expect("LdcWidth fixture compiles");
        let decoded = decode_class(&bytes);
        let insns = decode_instructions(&decoded.main_code);

        assert!(
            insns.contains(&DecodedInsn::Ldc(255)),
            "expected LDC 255 in LdcWidth"
        );
        assert_eq!(
            *decoded.pool.get(255),
            classfile::DecodedEntry::Integer(100_000)
        );
        assert!(
            insns.contains(&DecodedInsn::LdcW(256)),
            "expected LDC_W 256 in LdcWidth"
        );
        assert_eq!(
            *decoded.pool.get(256),
            classfile::DecodedEntry::Float(3.5f32.to_bits())
        );
        assert!(
            insns.contains(&DecodedInsn::LdcW(257)),
            "expected LDC_W 257 in LdcWidth"
        );
        assert_eq!(
            *decoded.pool.get(257),
            classfile::DecodedEntry::Integer(200_000)
        );
        assert!(
            insns.iter().any(|insn| match *insn {
                DecodedInsn::LdcW(idx) if idx >= 258 => {
                    matches!(
                        decoded.pool.get(idx),
                        classfile::DecodedEntry::StringConst(_)
                    )
                }
                _ => false,
            }),
            "expected LDC_W for String constant at index >= 258"
        );
    }

    #[test]
    fn fixture_wide_local_all_types_emits_wide_for_all_families_and_iinc() {
        let source = read_fixture("types/WideLocalAllTypes.java");
        let bytes =
            compile(&source, "WideLocalAllTypes.java").expect("WideLocalAllTypes fixture compiles");
        let decoded = decode_class(&bytes);
        let insns = decode_instructions(&decoded.main_code);

        for expected_op in [0x15u8, 0x36, 0x16, 0x37, 0x17, 0x38, 0x18, 0x39, 0x84] {
            assert!(
                insns.iter().any(|insn| matches!(
                    *insn,
                    DecodedInsn::Wide { op, slot } if op == expected_op && slot >= 256
                )),
                "missing WIDE opcode 0x{expected_op:02x} at slot >= 256"
            );
        }
    }

    #[test]
    fn fixture_mixed_line_terminators_records_exact_line_numbers() {
        let source = read_fixture("basics/MixedLineTerminators.java");
        let bytes = compile(&source, "MixedLineTerminators.java")
            .expect("MixedLineTerminators fixture compiles");
        let decoded = decode_class(&bytes);
        let lines: Vec<u16> = decoded
            .main_lines
            .expect("missing LineNumberTable")
            .iter()
            .map(|&(_, line)| line)
            .collect();
        assert_eq!(lines, vec![4, 6, 8, 9, 10]);
    }

    #[test]
    fn dollar_and_underscore_class_identifiers_are_deterministic() {
        for class_name in ["Probe$0", "_Probe0$", "Probe_0"] {
            let source = format!(
                "public class {class_name} {{ public static void main(String[] args) {{ System.out.println(7); }} }}"
            );
            let file = format!("{class_name}.java");
            let first = compile(&source, &file).expect("class identifier compiles");
            let second = compile(&source, &file).expect("repeat compile succeeds");
            assert_eq!(first, second, "non-deterministic bytes for {class_name}");
            let decoded = decode_class(&first);
            assert_eq!(decoded.this_class, class_name);
        }
    }

    fn assert_code(source: &str, expected: DiagnosticCode) {
        let err = compile(source, "Negative.java")
            .expect_err(&format!("expected {expected:?} for source: {source}"));
        assert_eq!(
            err.code, expected,
            "wrong diagnostic code for source: {source} (got {:?}: {})",
            err.code, err.message
        );
    }

    fn wrap_main(body: &str) -> String {
        format!("public class Negative {{ public static void main(String[] args) {{ {body} }} }}")
    }

    #[test]
    fn negative_diagnostics_match_documented_codes() {
        // NJL0001 (LexicalError)
        for body in [
            "System.out.println(\"unterminated);",
            "System.out.println(\"raw\nnewline\");",
            "char c = '';",
            "char c = 'a;",
            "char c = '\\u123g';",
            "char c = '\\q';",
            "/* unterminated block comment",
            "int x = `1`;",
            "int x = 4294967296;",
            "int x = 0x1_0000_0000;",
            "long x = 18446744073709551616L;",
            "long x = 0x1_0000_0000_0000_0000L;",
            "double d = 1.0e;",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::LexicalError);
        }

        // NJP0001 (ParseError)
        assert_code("public", DiagnosticCode::ParseError);
        assert_code(
            "public class Negative { public void main(String[] args) {} }",
            DiagnosticCode::ParseError,
        );
        for body in [
            "int x = 1",
            "if (true) int x = 1;",
            "int x = 1 + ;",
            "if (true {}",
            "String s = \"a\";",
            "?",
            ":",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::ParseError);
        }

        // NJP1001 (UnsupportedSyntax): remaining unimplemented statements and `@`.
        for body in [
            "return;",
            "throw e;",
            "try {}",
            "synchronized (x) {}",
            "assert true;",
            "@",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::UnsupportedSyntax);
        }

        // NJS1001 (UnsupportedSemantic)
        for whole in [
            "public class Negative {}",
            "public class Negative { public static void main(String[] args) {} public static void other(String[] args) {} }",
            "public class Negative { public static void foo(String[] args) {} }",
            "public class Negative { public static void main() {} }",
            "public class Negative { public static void main(int x) {} }",
            "public class Negative { public static void main(String[] a, int b) {} }",
        ] {
            assert_code(whole, DiagnosticCode::UnsupportedSemantic);
        }
        for body in [
            "System.out.print(1);",
            "System.out.println();",
            "System.out.println(1, 2);",
            "System.out.println(args);",
            "System.out.println(\"a\" + \"b\");",
            "System.out.println(\"a\" + 1);",
            "System.out.println(\"a\" == \"b\");",
            "boolean c = true; System.out.println(c ? \"a\" : \"b\");",
            "boolean c = true; System.out.println(c ? \"a\" : 1);",
            "boolean c = true; System.out.println(c ? true : 1);",
            "args = args;",
            "switch (\"a\") {}",
            "switch (args) {}",
            "switch (1) { case foo(1 + 2): break; }",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::UnsupportedSemantic);
        }
        // NJC0001 (CodegenError)
        let oversized_lit = format!("System.out.println(\"{}\");", "a".repeat(65_536));
        assert_code(&wrap_main(&oversized_lit), DiagnosticCode::CodegenError);

        // NJS0001 (SemanticError): wrap expression probes in value, condition, or declaration contexts so statement-position rejection does not short-circuit expression type checking.
        for body in [
            "int x = \"a\";",
            "System.out.println(true + 1);",
            "System.out.println(1.0f << 1);",
            "System.out.println(true < false);",
            "System.out.println((int) true);",
            "System.out.println((boolean) 1);",
            "System.out.println(~1.0);",
            "System.out.println(-true);",
            "System.out.println(!1);",
            "System.out.println(true == 1);",
            "System.out.println(1 && true);",
            "boolean b = true; b++;",
            "boolean b = true; b += true;",
            "double d = 1.0; d &= 1;",
            "args = 1;",
            "args += args;",
            "args += 1;",
            "args++;",
            "int i = 1.0;",
            "int x = 1; byte b = x;",
            "short s = 1; byte b = s;",
            "if (1) {}",
            "int x = 1; int x = 2;",
            "System.out.println(missing);",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::SemanticError);
        }
    }

    #[test]
    fn max_locals_enforces_exact_65535_limit_with_balanced_observer() {
        use std::fmt::Write as _;

        // args (slot 0) + 32_766 longs (slots 1..=65_532) -> next_slot == 65_533.
        let mut prefix = String::with_capacity(420_000);
        prefix.push_str("public class X { public static void main(String[] args) {");
        for i in 0..32_766usize {
            let _ = write!(prefix, " long l{i};");
        }

        // Exact 65_535 slots succeeds.
        let ok_src = format!("{prefix} long last; }} }}");
        let ok_bytes = compile(&ok_src, "X.java").expect("65_535 local slots should compile");
        assert_eq!(decode_class(&ok_bytes).main_max_locals, 65_535);

        // 65_535 + 1 int -> NJC0001 on overflowing local name.
        let over_int_src = format!("{prefix} long last; int overflowInt; }} }}");
        let int_start = over_int_src.find("overflowInt").unwrap();
        let (err, phases) = observed_err(&over_int_src, "X.java");
        assert_eq!(err.code, DiagnosticCode::CodegenError);
        assert_eq!(err.kind(), ErrorKind::SyntaxError);
        assert!(err.message.contains("local slots"), "{:?}", err.message);
        assert_eq!(
            err.span,
            crate::span::Span::new(int_start, int_start + "overflowInt".len())
        );
        assert_eq!(
            phases,
            vec![CompilePhase::Lex, CompilePhase::Parse, CompilePhase::Sema]
        );

        // 65_534 + 2 long -> NJC0001 on overflowing local name.
        let over_long_src = format!("{prefix} int pad; long overflowLong; }} }}");
        let long_start = over_long_src.find("overflowLong").unwrap();
        let (err, phases) = observed_err(&over_long_src, "X.java");
        assert_eq!(err.code, DiagnosticCode::CodegenError);
        assert_eq!(err.kind(), ErrorKind::SyntaxError);
        assert!(err.message.contains("local slots"), "{:?}", err.message);
        assert_eq!(
            err.span,
            crate::span::Span::new(long_start, long_start + "overflowLong".len())
        );
        assert_eq!(
            phases,
            vec![CompilePhase::Lex, CompilePhase::Parse, CompilePhase::Sema]
        );
    }

    #[test]
    fn code_length_enforces_exact_65535_limit_with_balanced_observer() {
        let mut increments = String::with_capacity(21_844 * 6);
        for _ in 0..21_844 {
            increments.push_str("v0++; ");
        }

        // int v0 = 0 (2B) + 21_844 * Iinc (65_532B) + RETURN (1B) = exact 65_535 bytes.
        let ok_src = format!(
            "public class X {{ public static void main(String[] args) {{ int v0 = 0; {increments}}} }}"
        );
        let ok_bytes = compile(&ok_src, "X.java").expect("65_535-byte code should compile");
        assert_eq!(decode_class(&ok_bytes).main_code.len(), 65_535);

        // int v0 = 10 (3B via BIPUSH) + 21_844 * Iinc + RETURN = exact 65_536 bytes.
        let over_src = format!(
            "public class X {{ public static void main(String[] args) {{ int v0 = 10; {increments}}} }}"
        );
        let main_start = over_src.find("main").unwrap();
        let (err, phases) = observed_err(&over_src, "X.java");
        assert_eq!(err.code, DiagnosticCode::CodegenError);
        assert_eq!(err.kind(), ErrorKind::SyntaxError);
        assert!(
            err.message.contains("code") && err.message.contains("65536"),
            "{:?}",
            err.message
        );
        assert_eq!(
            err.span,
            crate::span::Span::new(main_start, main_start + "main".len())
        );
        assert_eq!(
            phases,
            vec![
                CompilePhase::Lex,
                CompilePhase::Parse,
                CompilePhase::Sema,
                CompilePhase::CodegenPlan,
            ]
        );
    }

    #[test]
    fn constant_pool_overflow_in_codegen_plan_reports_statement_span_and_balanced_observer() {
        use std::fmt::Write as _;

        // gen_init uses 6 pool slots (next_index = 7); 32_764 distinct longs fill slots
        // 7..=65_534 (next_index = 65_535); the 32_765th assignment overflows during CodegenPlan.
        let mut src = String::with_capacity(420_000);
        src.push_str("public class X { public static void main(String[] args) { long x = 0L; ");
        for i in 2i64..=32_765 {
            let _ = write!(src, "x = {i}L; ");
        }
        let stmt_start = src.len();
        let overflow_stmt = "x = 32766L;";
        src.push_str(overflow_stmt);
        let stmt_end = src.len();
        src.push_str(" } }");

        let main_start = src.find("main").unwrap();
        let main_span = crate::span::Span::new(main_start, main_start + "main".len());
        let (err, phases) = observed_err(&src, "X.java");
        assert_eq!(err.code, DiagnosticCode::CodegenError);
        assert_eq!(err.kind(), ErrorKind::SyntaxError);
        assert!(err.message.contains("constant pool"), "{:?}", err.message);
        assert_ne!(err.span, main_span);
        assert_eq!(err.span, crate::span::Span::new(stmt_start, stmt_end));
        assert_eq!(
            phases,
            vec![
                CompilePhase::Lex,
                CompilePhase::Parse,
                CompilePhase::Sema,
                CompilePhase::CodegenPlan,
            ]
        );
    }

    #[test]
    fn modified_utf8_limits_and_classfile_emit_observer_balance() {
        // Exact 65_535-byte ASCII literal succeeds (JLS-first divergence vs javac 25.0.2).
        let ok_lit = "a".repeat(65_535);
        let ok_src = wrap_main(&format!("System.out.println(\"{ok_lit}\");"));
        let ok_bytes = compile(&ok_src, "Negative.java").expect("65_535-byte ASCII should compile");
        assert!(
            decode_class(&ok_bytes)
                .pool
                .contains_utf8(ok_lit.as_bytes())
        );

        // CodegenPlan Modified UTF-8 failures on string literals.
        for (literal_body, expected_len) in [
            ("a".repeat(65_536), "65536"),
            ("\\0".repeat(32_768), "65536"),
            ("\\u0800".repeat(21_846), "65538"),
        ] {
            let stmt = format!("System.out.println(\"{literal_body}\");");
            let src = wrap_main(&stmt);
            let stmt_start = src.find("System.out.println").unwrap();
            let (err, phases) = observed_err(&src, "Negative.java");
            assert_eq!(err.code, DiagnosticCode::CodegenError);
            assert_eq!(err.kind(), ErrorKind::SyntaxError);
            assert!(
                err.message.contains("UTF-8") && err.message.contains(expected_len),
                "{:?}",
                err.message
            );
            assert_eq!(
                err.span,
                crate::span::Span::new(stmt_start, stmt_start + stmt.len())
            );
            assert_eq!(
                phases,
                vec![
                    CompilePhase::Lex,
                    CompilePhase::Parse,
                    CompilePhase::Sema,
                    CompilePhase::CodegenPlan,
                ]
            );
        }

        // Balanced CompilePhase::ClassfileEmit failures (class name matches source_file):
        // 65_531-byte class name with 65_536-byte "<name>.java" fails on SourceFile.
        let class_65531 = "C".repeat(65_531);
        let src_file_65536 = format!("{class_65531}.java");
        let src =
            format!("public class {class_65531} {{ public static void main(String[] args) {{}} }}");
        let name_start = "public class ".len();
        let (err, phases) = observed_err(&src, &src_file_65536);
        assert_eq!(err.code, DiagnosticCode::CodegenError);
        assert_eq!(err.kind(), ErrorKind::SyntaxError);
        assert!(
            err.message.contains("UTF-8") && err.message.contains("65536"),
            "{:?}",
            err.message
        );
        assert_eq!(
            err.span,
            crate::span::Span::new(name_start, name_start + class_65531.len())
        );
        assert_eq!(
            phases,
            vec![
                CompilePhase::Lex,
                CompilePhase::Parse,
                CompilePhase::Sema,
                CompilePhase::CodegenPlan,
                CompilePhase::ClassfileEmit,
            ]
        );

        // 65_536-byte class name with 65_541-byte "<name>.java" fails on this_class first ("65536").
        let class_65536 = "C".repeat(65_536);
        let src_file_65541 = format!("{class_65536}.java");
        let src =
            format!("public class {class_65536} {{ public static void main(String[] args) {{}} }}");
        let (err, phases) = observed_err(&src, &src_file_65541);
        assert_eq!(err.code, DiagnosticCode::CodegenError);
        assert_eq!(err.kind(), ErrorKind::SyntaxError);
        assert!(
            err.message.contains("UTF-8") && err.message.contains("65536"),
            "{:?}",
            err.message
        );
        assert_eq!(
            err.span,
            crate::span::Span::new(name_start, name_start + class_65536.len())
        );
        assert_eq!(
            phases,
            vec![
                CompilePhase::Lex,
                CompilePhase::Parse,
                CompilePhase::Sema,
                CompilePhase::CodegenPlan,
                CompilePhase::ClassfileEmit,
            ]
        );
    }

    #[test]
    fn source_lines_past_65535_omit_overflow_entries_and_empty_line_table() {
        for nl in ["\n", "\r", "\r\n"] {
            let mut src = String::with_capacity(66_000 * nl.len() + 256);
            src.push_str("public class OverLines {");
            src.push_str(nl);
            src.push_str("    public static void main(String[] args) {");
            src.push_str(nl);
            src.push_str("        System.out.println(1);");
            src.push_str(nl);
            for _ in 0..65_531 {
                src.push_str(nl);
            }
            src.push_str("        System.out.println(2);");
            src.push_str(nl);
            src.push_str("        System.out.println(3);");
            src.push_str(nl);
            src.push_str("        System.out.println(4);");
            src.push_str(nl);
            src.push_str("    }");
            src.push_str(nl);
            src.push('}');

            let bytes = compile(&src, "OverLines.java").expect("over-65535 lines should compile");
            let decoded = decode_class(&bytes);
            let main_lines = decoded
                .main_lines
                .expect("expected LineNumberTable on main");
            assert_eq!(main_lines, vec![(0, 3), (7, 65_535)]);
            assert_eq!(decoded.init_lines, Some(vec![(0, 1)]));

            let invoke_count = decode_instructions(&decoded.main_code)
                .into_iter()
                .filter(|insn| *insn == DecodedInsn::Other(0xb6))
                .count();
            assert_eq!(invoke_count, 4);
        }

        // Class starting at exact line 65_536 (65_535 leading newlines) omits LineNumberTable
        // on both <init> and main and leaves "LineNumberTable" out of the constant pool.
        let mut all_over = String::with_capacity(66_000);
        for _ in 0..65_535 {
            all_over.push('\n');
        }
        all_over.push_str(
            "public class AllOver {\n    public static void main(String[] args) {\n        System.out.println(1);\n    }\n}\n",
        );
        let bytes =
            compile(&all_over, "AllOver.java").expect("all-over-65535 lines should compile");
        let decoded = decode_class(&bytes);
        assert!(decoded.main_lines.is_none());
        assert!(decoded.init_lines.is_none());
        assert!(!decoded.pool.contains_utf8(b"LineNumberTable"));
    }

    fn assert_semantic_with_msg(source: &str, needle: &str) {
        let err = compile(source, "Negative.java").expect_err(&format!(
            "expected NJS0001 containing {needle:?} for: {source}"
        ));
        assert_eq!(
            err.code,
            DiagnosticCode::SemanticError,
            "wrong code for {source}: {:?}: {}",
            err.code,
            err.message
        );
        assert!(
            err.message.contains(needle),
            "expected message containing {needle:?} for {source}, got {:?}",
            err.message
        );
    }

    #[test]
    fn jls_3_10_1_decimal_min_magnitude_bounds_reject_non_negated_forms() {
        for body in [
            "int x = 2147483648;",
            "int x = 2_147_483_648;",
            "int x = +2147483648;",
            "int x = -(2147483648);",
            "int x = -+2147483648;",
            "int x = 1 - 2147483648;",
            "int x = -2147483648++;",
            "int x = -2147483648--;",
            "long x = 9223372036854775808L;",
            "long x = +9223372036854775808L;",
            "long x = -(9223372036854775808L);",
            "long x = 1L - 9223372036854775808L;",
            "long x = -9223372036854775808L++;",
            "long x = -9223372036854775808L--;",
            "int x = 2147483649;",
            "int x = -2147483649;",
            "long x = 9223372036854775809L;",
            "long x = -9223372036854775809L;",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::LexicalError);
        }
        assert_code(
            "public class 2147483648 { public static void main(String[] args) {} }",
            DiagnosticCode::ParseError,
        );
    }

    #[test]
    fn blocks_scoping_and_final_syntax_boundaries_return_expected_codes() {
        for whole in [
            "public class final { public static void main(String[] args) {} }",
            "public final class X { public static void main(String[] args) {} }",
            "public class X { public static final void main(String[] args) {} }",
            "public class X { public static void main(final final String[] args) {} }",
        ] {
            assert_code(whole, DiagnosticCode::ParseError);
        }
        for body in [
            "if (true) final int x = 1;",
            "if (true) {} else int x = 1;",
            "final final int x = 1;",
            "int final = 1;",
            "final String s = \"a\";",
            "Foo::bar;",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::ParseError);
        }
        for body in [
            "int x = 1; { int x = 2; }",
            "{ int x = 1; } System.out.println(x);",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::SemanticError);
        }
    }

    #[test]
    fn conditional_void_and_precedence_negatives_bypass_statement_masking() {
        for (body, needle) in [
            ("System.out.println(1 ? \"a\" : \"b\");", "boolean"),
            ("System.out.println(1 && args);", "boolean"),
            ("true ? 1 : 2;", "statement expression"),
            ("(System.out.println(1));", "statement expression"),
            ("System.out.println((System.out.println(1)));", "void"),
            ("System.out.println(System.out.println(1));", "void"),
            ("System.out.println(System.out.println(1) + args);", "void"),
            ("System.out.println(\"a\" + System.out.println(1));", "void"),
            (
                "System.out.println(\"a\" == System.out.println(1));",
                "void",
            ),
            (
                "boolean c = true; System.out.println(c ? System.out.println(1) : args);",
                "void",
            ),
            (
                "boolean c = true; System.out.println(c ? \"a\" : System.out.println(1));",
                "void",
            ),
            ("System.out.println(+true);", "numeric"),
            ("System.out.println(+\"a\");", "numeric"),
            (
                "boolean c = true; int a = 0, b = 0; int r = c ? a = 1 : b = 2;",
                "left-hand side",
            ),
        ] {
            assert_semantic_with_msg(&wrap_main(body), needle);
        }

        for body in [
            "int x = 2; byte b = true ? 1 : x;",
            "boolean c = true; byte b = c ? 1 : 2;",
            "byte b = true ? 1 : (1 / 0);",
            "boolean c = true; byte b0 = 1; byte b = c ? b0 : 128;",
            "boolean c = true; byte b0 = 1; byte b = c ? b0 : (short) 1;",
            "boolean c = true; byte b0 = 1; byte b = c ? b0 : 'A';",
            "boolean c = true; char ch = 'A'; char r = c ? ch : (byte) 65;",
            "boolean c = true; char ch = 'A'; char r = c ? (byte) 65 : ch;",
            "byte b0 = 1; byte b = +b0;",
            "final int Z = 1 / 0; byte b = true ? 1 : Z;",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::SemanticError);
        }
        assert_semantic_with_msg(
            &wrap_main("final int D = true ? 1 : D; byte b = D;"),
            "cannot assign",
        );
    }

    #[test]
    fn compound_constant_boolean_non_constant_merges_and_final_dadu_negatives() {
        // Compound constant-boolean DA/DU leakage (including unevaluated integral division by zero).
        for body in [
            "int x; if (false && (1 == 1)) {} else { System.out.println(x); }",
            "int x; if (true || (1 == 1)) { System.out.println(x); }",
            "int x; if (true ? true : false) { System.out.println(x); }",
            "int x; if (true ? false : true) {} else { System.out.println(x); }",
            "int x; boolean b = false && true; System.out.println(x);",
            "final int x; x = 1; boolean b = true || false; x = 2;",
            "int x; if (false && 1 / 0 == 0) {} else { System.out.println(x); }",
            "int x; if (true || 1 / 0 == 0) { System.out.println(x); }",
            "int x; if (true ? true : 1 / 0 == 0) { System.out.println(x); }",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::SemanticError);
        }

        // Non-constant boolean merges, expression targets, dead-branch DA/DU, and final DU.
        for body in [
            "1 = 2;",
            "int x = 1; (x + 1) = 2;",
            "int x = 1; (x + 1)++;",
            "1++;",
            "int x = 1; (x++)++;",
            "int x = 1; (x = 1);",
            "int x = 1; (x++);",
            "int x; int y = x + (x = 2);",
            "int x; x += (x = 1);",
            "boolean c = true; int x; if (c && (x = 1) > 0) {} else { System.out.println(x); }",
            "boolean c = true; int x; if (c || (x = 1) > 0) { System.out.println(x); }",
            "boolean c = true; int x; boolean b = c && (x = 1) > 0; System.out.println(x);",
            "boolean c = true; int x; if (c ? (x = 1) == 1 : false) {} else { System.out.println(x); }",
            "if (false) { int v; System.out.println(v); }",
            "if (false) { int x = x; }",
            "if (false) { final int y; y++; }",
            "if (false) { final int x; x = 1; x = 2; }",
            "final int x = 1; x = 2;",
            "final int x = 1; x += 1;",
            "final int x = 1; if (false) { x = 2; }",
            "final int x = 1; if (false) { x += 1; }",
            "final int x = 1; if (false) { x++; }",
            "final int a = (a = 1);",
            "final int a = false ? (a = 1) : 2;",
            "final int x; x = 1; x = 2;",
            "boolean c = true; final int x; if (c) { x = 1; } x = 2;",
            "final int a = 1, b; b = 2; b = 3;",
            "final int x; x = (x = 1);",
            "final int x; if (false) { x = (x = 1); }",
            "final int x; if (false) { x += (x = 1); }",
            "final int x; if (false) { x = 1; } x = 2;",
            "final int x; if (false) { x = 1; x = 2; }",
            "final int x; if (false) { x++; x++; }",
            "final int x; if (false) { x += 1; x += 1; }",
            "final int x; if (false && (x = 1) == 1) {} x = 2;",
            "final int x; if (true || (x = 1) == 1) {} x = 2;",
            "final int x; int y = true ? 1 : (x = 2); x = 3;",
            "final int x; boolean b = true ? true : (x = 1) == 1; x = 2;",
            "final int x; x = 1; x += 1;",
            "final int x; x = 1; x++;",
            "int x; x++;",
            "final int x; x = 10; byte b = x;",
            "int r = 10; final int x = r; byte b = x;",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::SemanticError);
        }

        // Reassigning final formal parameter (live and dead branches).
        for body in ["args = args;", "if (false) { args = args; }"] {
            let src = format!(
                "public class Negative {{ public static void main(final String[] args) {{ {body} }} }}"
            );
            assert_code(&src, DiagnosticCode::SemanticError);
        }
    }

    #[test]
    fn line_number_table_tracks_declarators_and_omits_code_free_leaks_before_goto() {
        // Each zero-code statement (`;`, `{}`, standalone `int r2;`, trailing
        // uninitialized declarator `q`, folded empty `if`, zero-code loops, and `L: ;`)
        // sits immediately before `emit_goto(end_label)` at the end of a dynamic
        // `if`/`else` `then` arm so any leaked `mark_line` attaches to `GOTO`.
        let src = "\
public class Lines {
    public static void main(String[] args) {
        boolean c = true;
        boolean r = false;
        int x = 0;
        if (c) {
            x = 1;
            ;
        } else {
            x = 2;
        }
        if (c) {
            x = 3;
            {}
        } else {
            x = 4;
        }
        if (c) {
            x = 5;
            int r2;
        } else {
            x = 6;
        }
        if (c) {
            int p = 1,
                q;
        } else {
            x = 7;
        }
        if (c) {
            x = 8;
            if (true ? true : false) {}
        } else {
            x = 9;
        }
        if (c) {
            x = 10;
            while (false && r) {}
        } else {
            x = 11;
        }
        if (c) {
            x = 12;
            for (; false && r; ) {}
        } else {
            x = 13;
        }
        if (c) {
            x = 14;
            for (int i; false && r; ) {}
        } else {
            x = 15;
        }
        if (c) {
            x = 16;
            do {} while (false);
        } else {
            x = 17;
        }
        if (c) {
            x = 18;
            L: ;
        } else {
            x = 19;
        }
        int
            a = 1,
            b,
            c2 = 2;
        int d = true ? 1 : 2;
        if (true ? true : false) {
            x = a + c2 + d;
        }
    }
}
";
        let bytes = compile(src, "Lines.java").expect("Lines compiles");
        let decoded = decode_class(&bytes);
        let lines = decoded.main_lines.expect("expected LineNumberTable");
        let recorded_lines: Vec<u16> = lines.iter().map(|&(_, line)| line).collect();
        assert_eq!(
            recorded_lines,
            vec![
                3, 4, 5, 6, 7, 10, 12, 13, 16, 18, 19, 22, 24, 25, 28, 30, 31, 34, 36, 37, 40, 42,
                43, 46, 48, 49, 52, 54, 55, 58, 60, 61, 64, 67, 69, 70, 72, 74
            ]
        );
        // Verify no LineNumberTable entry lands on any GOTO (0xa7) instruction.
        let goto_pcs: Vec<u16> = decode_instructions_with_pc(&decoded.main_code)
            .expect("Lines bytecode decodes")
            .into_iter()
            .filter_map(|(pc, insn)| {
                matches!(insn, DecodedInsn::Branch16 { op: 0xa7, .. }).then_some(pc)
            })
            .collect();
        assert_eq!(goto_pcs.len(), 10);
        for &(start_pc, line) in &lines {
            assert!(
                !goto_pcs.contains(&start_pc),
                "spurious LineNumberTable entry at GOTO pc {start_pc} (line {line})"
            );
        }

        // Verify multi-line reachable loops, switch selector and explicit continue lines,
        // non-empty CodeFree(true) back-edge GOTO non-leak, and omitted unreachable clauses.
        let loop_src = "\
public class LoopLines {
    public static void main(String[] args) {
        int acc = 0;
        int i;
        for (
            i = 0;
            i < 3;
            i++
        ) {
            if (i == 1) {
                continue;
            }
            acc += i;
        }
        switch (
            acc
        ) {
            case 0:
                acc += 2;
                break;
            default:
                acc += 3;
                break;
        }
        do {
            acc++;
        }
        while (acc < 10);
        while (true) {
            acc++;
            if (acc > 12) {
                break;
            }
        }
        do {
            acc++;
            if (acc > 15) {
                break;
            }
        }
        while (true);
        for (
            int u = 0;
            u < 2;
            u++
        ) {
            acc += u;
            break;
        }
        do {
            acc++;
            break;
        }
        while (acc < 100);
        for (
            int e = 0;
            e < 0;
        ) {}
    }
}
";
        let loop_bytes = compile(loop_src, "LoopLines.java").expect("LoopLines compiles");
        let loop_decoded = decode_class(&loop_bytes);
        let loop_lines = loop_decoded
            .main_lines
            .expect("expected LineNumberTable on LoopLines");
        let loop_recorded: Vec<u16> = loop_lines.iter().map(|&(_, line)| line).collect();
        // Unreachable `u++` (line 45), unreachable `while (acc < 100);` (line 54), and empty-body
        // dynamic `for` keyword (line 55) must be omitted, and `while (true)` / `while (true);`
        // must not leak onto non-empty loop back-edges.
        assert_eq!(
            loop_recorded,
            vec![
                3, 6, 7, 10, 11, 13, 8, 15, 19, 20, 22, 23, 26, 28, 30, 31, 32, 36, 37, 38, 43, 44,
                47, 48, 51, 52, 56, 57, 59
            ]
        );
        let loop_insns =
            decode_instructions_with_pc(&loop_decoded.main_code).expect("LoopLines decodes");
        let cont_line_pc = loop_lines
            .iter()
            .find_map(|&(pc, line)| (line == 11).then_some(pc))
            .expect("missing LineNumberTable entry for explicit continue");
        assert!(
            matches!(
                loop_insns
                    .iter()
                    .find(|&&(pc, _)| pc == cont_line_pc)
                    .map(|(_, insn)| insn),
                Some(DecodedInsn::Branch16 { op: 0xa7, offset }) if *offset > 0
            ),
            "continue line 11 did not map to forward transfer GOTO at pc {cont_line_pc}"
        );
        let switch_line_pc = loop_lines
            .iter()
            .find_map(|&(pc, line)| (line == 15).then_some(pc))
            .expect("missing LineNumberTable entry for switch selector");
        let switch_idx = loop_insns
            .iter()
            .position(|&(pc, _)| pc == switch_line_pc)
            .expect("switch line pc not on instruction boundary");
        assert!(
            matches!(
                loop_insns.get(switch_idx + 1).map(|(_, insn)| insn),
                Some(DecodedInsn::TableSwitch { .. } | DecodedInsn::LookupSwitch { .. })
            ),
            "switch line 15 did not precede switch instruction"
        );
        let back_goto_pcs: Vec<u16> = loop_insns
            .into_iter()
            .filter_map(|(pc, insn)| match insn {
                DecodedInsn::Branch16 { op: 0xa7, offset } if offset < 0 => Some(pc),
                _ => None,
            })
            .collect();
        // Four backward GOTOs: reachable `for`, non-empty `while (true)`, non-empty `do ... while (true)`,
        // and multi-line empty-body dynamic `for`.
        assert_eq!(back_goto_pcs.len(), 4);
        for &back_pc in &back_goto_pcs {
            assert!(
                !loop_lines.iter().any(|&(start_pc, _)| start_pc == back_pc),
                "spurious LineNumberTable entry at back-edge GOTO pc {back_pc}"
            );
        }
    }

    #[test]
    fn loops_labels_and_switch_syntax_and_unsupported_boundaries() {
        // Promoted keywords, reserved keywords, null, _, and restricted TypeIdentifiers as class names.
        for name in [
            "while", "for", "do", "break", "continue", "switch", "case", "default", "goto",
            "const", "null", "_", "var", "record", "sealed", "permits", "yield",
        ] {
            let src =
                format!("public class {name} {{ public static void main(String[] args) {{}} }}");
            assert_code(&src, DiagnosticCode::ParseError);
        }

        // Unpromoted reserved words rejected in declarations and formal parameter position,
        // while contextual keywords remain valid variable names.
        for kw in [
            "abstract",
            "assert",
            "catch",
            "const",
            "enum",
            "extends",
            "finally",
            "goto",
            "implements",
            "import",
            "instanceof",
            "interface",
            "native",
            "new",
            "null",
            "package",
            "private",
            "protected",
            "return",
            "strictfp",
            "super",
            "synchronized",
            "this",
            "throw",
            "throws",
            "transient",
            "try",
            "volatile",
        ] {
            assert_code(
                &wrap_main(&format!("int {kw} = 1;")),
                DiagnosticCode::ParseError,
            );
        }
        assert_code(
            "public class X { public static void main(String[] abstract) {} }",
            DiagnosticCode::ParseError,
        );
        assert!(
            compile(
                &wrap_main("int var = 1; int yield = 2; int record = 3; int sealed = 4; int permits = 5; int when = 6; System.out.println(var + yield + record + sealed + permits + when);"),
                "ContextualNames.java"
            )
            .is_ok()
        );

        // NJP0001 parse-error matrix across loops, labels, switch, unnamed locals, and reserved words.
        for body in [
            // Promoted keywords in identifier or expression positions.
            "int while = 1;",
            "int for = 1;",
            "int do = 1;",
            "int break = 1;",
            "int continue = 1;",
            "int switch = 1;",
            "int case = 1;",
            "int default = 1;",
            "int x = switch;",
            "int x = switch + 1;",
            "int x = case;",
            "int x = default;",
            "int x = while;",
            "int x = for;",
            "int x = do;",
            "int x = break;",
            "int x = continue;",
            "int x = ->;",
            "int x = ::;",
            "switch (1) { case switch: break; }",
            // Unpromoted reserved keywords, null, and _ in identifier or label positions.
            "for (int return = 0; ; ) {}",
            "for (int null = 0; ; ) {}",
            "return: ;",
            "return::bar;",
            "null: ;",
            "_: ;",
            "break return;",
            "break _;",
            "continue try;",
            "continue null;",
            "for (_(); ; ) {}",
            "for (return(); ; ) {}",
            "for (foo.return(1); ; ) {}",
            // Unbraced local declarations and malformed loop/switch shapes.
            "while (true) int x = 1;",
            "for (;;) int x = 1;",
            "do int x = 1; while (false);",
            "L: int x = 1;",
            "do {} while (false)",
            "switch (1) { int x = 1; case 1: break; }",
            "case 1: ;",
            "default: ;",
            "switch (1) { case default: break; }",
            // Mixed colon and arrow switch labels inside the same switch block (same-group and cross-group).
            "switch (1) { case 1: case 2 -> {} }",
            "switch (1) { case 1: default -> {} }",
            "switch (1) { case 1: case 2, 3 -> {} }",
            "switch (1) { case 1: case null -> {} }",
            "switch (1) { case 1: case null, default -> {} }",
            "switch (1) { case 1: case String s -> {} }",
            "switch (1) { case 1: break; case 2 -> {} }",
            "switch (1) { case 1: break; default -> {} }",
            "switch (1) { case 1: break; case 2, 3 -> {} }",
            "switch (1) { case 1: break; case null -> {} }",
            "switch (1) { case 1: break; case null, default -> {} }",
            "switch (1) { case 1: break; case String s -> {} }",
            // Unparenthesized assignments in case labels.
            "int x = 0; switch (1) { case x = 1: break; }",
            "switch (1) { case 1 = 2: break; }",
            "switch (1) { case 1 = 2 -> {} }",
            "int x = 0; switch (1) { case x += 1 -> {} }",
            "switch (1) { case 1, 2 = 3: break; }",
            "int x = 0; switch (1) { case 1, x += 2: break; }",
            // Preview primitive patterns, top-level var, and restricted type identifiers.
            "switch (1) { case int x: break; }",
            "switch (1) { case final int x: break; }",
            "switch (1) { case var x: break; }",
            "switch (1) { case var _: break; }",
            "switch (1) { case final var x: break; }",
            "switch (1) { case record x: break; }",
            "switch (1) { case yield x: break; }",
            "switch (1) { case sealed x: break; }",
            "switch (1) { case permits x: break; }",
            "switch (1) { case Outer.record x: break; }",
            "switch (1) { case Outer.var x: break; }",
            "switch (1) { case Outer<A>.var.Inner x: break; }",
            "switch (1) { case var<String>.Inner x: break; }",
            "switch (1) { case Point(record x): break; }",
            "for (record x : arr) {}",
            "for (yield x : arr) {}",
            "for (sealed x : arr) {}",
            "for (permits x : arr) {}",
            // Invalid unnamed local declarations.
            "int _;",
            "final int _;",
            "int a = 1, _;",
            "int _ = 1, _;",
            "for (int _; ; ) {}",
            "int _[];",
            "int _[] = 0;",
            "int _ foo;",
            "int _ = ;",
            "for (int _ = ; ; ) {}",
            "for (int _ = 0 : arr) {}",
            // Malformed enhanced-for and switch pattern/null/comma/guard/double-colon forms.
            "for (var[] x : arr) {}",
            "for (var x[] : arr) {}",
            "for (int _[] : arr) {}",
            "for (final int _[] : arr) {}",
            "for (String _[] : arr) {}",
            "for (List<var> x : arr) {}",
            "for (List<yield> x : arr) {}",
            "for (List<int> x : list) {}",
            "for (List<int[> x : list) {}",
            "for (List<> x : list) {}",
            "switch (1) { case List<int> x: break; }",
            "for (List<String[0]> x : list) {}",
            "switch (1) { case List<String[0]> l: break; }",
            "for (List<String[> x : list) {}",
            "for (int[ x : arr) {}",
            "for (int x[ : arr) {}",
            "switch (1) { case Point(int[ x): break; }",
            "switch (1) { case String[ s: break; }",
            "for (List<? extends > x : list) {}",
            "for (List<? super > x : list) {}",
            "for (List<String x : list) {}",
            "switch (1) { case List<String x: break; }",
            "for (Map<String, > x : list) {}",
            "switch (1) { case Map<String, > m: break; }",
            "switch (1) { case Point(int x, ): break; }",
            "switch (1) { case Point(int x: break; }",
            "switch (1) { case Point(_ x): break; }",
            "switch (1) { case Outer.(): break; }",
            "for (Outer.[] x : arr) {}",
            "for (List<String>> x : list) {}",
            "for (List<List<String>>> x : list) {}",
            "switch (1) { case List<String>> x when flag: break; }",
            "switch (1) { case List<List<String>>> x when flag: break; }",
            "for (null x : arr) {}",
            "for (int null : arr) {}",
            "for (var null : arr) {}",
            "for (var return : arr) {}",
            "for (var : arr) {}",
            "for (int : arr) {}",
            "for (String : arr) {}",
            "for (return x : arr) {}",
            "for (return.Inner x : arr) {}",
            "for (int return : arr) {}",
            "for (int new : arr) {}",
            "for (int x :: y) {}",
            "switch (1) { case final : break; }",
            "switch (1) { case final 1: break; }",
            "switch (1) { case final Point(int x): break; }",
            "switch (1) { case Point(final _): break; }",
            "switch (1) { case Outer(final Inner(int x)): break; }",
            "switch (1) { case int[]: break; }",
            "switch (1) { case int[0]: break; }",
            "switch (1) { case int[] return: break; }",
            "switch (1) { case Foo[](int x): break; }",
            "switch (1) { case Point(var[] a): break; }",
            "switch (1) { case Point(var null): break; }",
            "switch (1) { case Point(var) when flag: break; }",
            "switch (1) { case _ x: break; }",
            "switch (1) { case _(): break; }",
            "switch (1) { case _, String s: break; }",
            "switch (1) { case _.Inner x: break; }",
            "switch (1) { case null x: break; }",
            "switch (1) { case null(): break; }",
            "switch (1) { case String null: break; }",
            "switch (1) { case Point(null a): break; }",
            "switch (1) { case null, 1: break; }",
            "switch (1) { case null :: break; }",
            "switch (1) { case null, default :: break; }",
            "switch (1) { case new x: break; }",
            "switch (1) { case return x: break; }",
            "switch (1) { case return.Inner x: break; }",
            "switch (1) { case String return: break; }",
            "switch (1) { case return(): break; }",
            "switch (1) { case System.out.return(): break; }",
            "switch (1) { case foo._(1): break; }",
            "switch (1) { case 1, : break; }",
            "switch (1) { case 1, ; break; }",
            "switch (1) { case 1, default: break; }",
            "switch (1) { case 1, null: break; }",
            "switch (1) { case 1, String _: break; }",
            "switch (1) { case 1, String s: break; }",
            "switch (1) { case 1, 2 :: break; }",
            "switch (1) { case 1, 2; break; }",
            "switch (1) { case 1, 2 when true: break; }",
            "switch (1) { case String s :: break; }",
            "switch (1) { case String _, : break; }",
            "switch (1) { case String _, 1: break; }",
            "switch (1) { case String _, int x: break; }",
            "switch (1) { case String s when: break; }",
            "switch (1) { case String s when -> {} }",
            "switch (1) { case String s when :: break; }",
            "switch (1) { case String s when , break; }",
            "switch (1) { case String s when ; break; }",
            "switch (1) { case String s when } }",
            "switch (1) { case String s when case 1: break; }",
            "switch (1) { case String s when _: break; }",
            "switch (1) { case String s when ): break; }",
            "switch (1) { case String s when {: break; }",
            "switch (1) { case String s when return: break; }",
            "switch (1) { case String s when ==: break; }",
            "switch (1) { case String s when 2147483648: break; }",
            "switch (1) { case String s when 9223372036854775808L: break; }",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::ParseError);
        }

        // NJP1001 unsupported valid Java 25 syntax matrix.
        for body in [
            "int _ = 1;",
            "final int _ = 1;",
            "int a = 1, _ = 2;",
            "for (int _ = 0; ; ) {}",
            "for (int x : arr) {}",
            "for (int var : arr) {}",
            "for (int _ : arr) {}",
            "for (int[] _ : arr) {}",
            "for (final int x : arr) {}",
            "for (int[] a : m) {}",
            "for (int x[] : arr) {}",
            "for (String s : args) {}",
            "for (final String s : args) {}",
            "for (var x : args) {}",
            "for (var _ : arr) {}",
            "for (final var x : args) {}",
            "for (var.Inner x : arr) {}",
            "for (Outer<A>.Inner<B> x : list) {}",
            "for (List<String> x : list) {}",
            "for (Map<String, Integer> x : list) {}",
            "for (List<List<String>> x : list) {}",
            "for (List<List<List<String>>> x : list) {}",
            "for (List<int[]> x : list) {}",
            "for (List<int[][]> x : list) {}",
            "for (List<String[]> x : list) {}",
            "for (List<?> x : list) {}",
            "for (List<? extends Number> x : list) {}",
            "for (List<? super Number> x : list) {}",
            "switch (1) { case 1 -> {} }",
            "switch (1) { default -> {} }",
            "switch (1) { case 1, 2: break; }",
            "switch (1) { case 1, 2, 3: break; }",
            "switch (1) { case 1, 2 -> {} }",
            "switch (1) { case null: break; }",
            "switch (1) { case null, default: break; }",
            "switch (1) { case null -> {} }",
            "switch (1) { case null, default -> {} }",
            "switch (1) { case String s: break; }",
            "switch (1) { case String s -> {} }",
            "switch (1) { case String _: break; }",
            "switch (1) { case java.lang.String s: break; }",
            "switch (1) { case var.Inner x: break; }",
            "switch (1) { case a.var.Inner x: break; }",
            "switch (1) { case final String s: break; }",
            "switch (1) { case int[] a: break; }",
            "switch (1) { case int[][] a: break; }",
            "switch (1) { case final int[] a: break; }",
            "switch (1) { case String[] a: break; }",
            "switch (1) { case List<String> l: break; }",
            "switch (1) { case Map<String, Integer> m: break; }",
            "switch (1) { case List<List<String>> x: break; }",
            "switch (1) { case List<List<List<String>>> x: break; }",
            "switch (1) { case List<int[]> l: break; }",
            "switch (1) { case List<String[]> l: break; }",
            "switch (1) { case Outer<String>.Inner s: break; }",
            "switch (1) { case Outer<String>.Inner(int x): break; }",
            "switch (1) { case Point(): break; }",
            "switch (1) { case Point(int x, int y): break; }",
            "switch (1) { case Point(int[] a): break; }",
            "switch (1) { case Outer(Inner(int x)): break; }",
            "switch (1) { case Point(var a, _): break; }",
            "switch (1) { case Point(_, var b): break; }",
            "switch (1) { case Point(var _): break; }",
            "switch (1) { case Point(final var _): break; }",
            "switch (1) { case Point(var.Inner x): break; }",
            "switch (1) { case String s when flag: break; }",
            "switch (1) { case String s when !flag: break; }",
            "switch (1) { case String s when true: break; }",
            "switch (1) { case String s when false: break; }",
            "switch (1) { case String s when 1 == 1: break; }",
            "switch (1) { case String s when 1L == 1L: break; }",
            "switch (1) { case String s when 1.0f > 0f: break; }",
            "switch (1) { case String s when 1.0 > 0.0: break; }",
            "switch (1) { case String s when 'a' == 'a': break; }",
            "switch (1) { case String s when \"a\".isEmpty(): break; }",
            "switch (1) { case String s when +x > 0: break; }",
            "switch (1) { case String s when ~x != 0: break; }",
            "switch (1) { case String s when ++x > 0: break; }",
            "switch (1) { case String s when --x > 0: break; }",
            "switch (1) { case String s when null == s: break; }",
            "switch (1) { case String s when this != null: break; }",
            "switch (1) { case String s when super.ok(): break; }",
            "switch (1) { case String s when boolean.class != null: break; }",
            "switch (1) { case String s when byte.class != null: break; }",
            "switch (1) { case String s when short.class != null: break; }",
            "switch (1) { case String s when char.class != null: break; }",
            "switch (1) { case String s when int.class != null: break; }",
            "switch (1) { case String s when long.class != null: break; }",
            "switch (1) { case String s when float.class != null: break; }",
            "switch (1) { case String s when double.class != null: break; }",
            "switch (1) { case String s when void.class != null: break; }",
            "switch (1) { case String s when switch (k) { default -> true; }: break; }",
            "switch (1) { case String s when (flag): break; }",
            "switch (1) { case String s when -2147483648 == 0: break; }",
            "switch (1) { case Object o when new Foo<A, B>() {}::equals != null: break; }",
            "switch (1) { case String _, Integer _: break; }",
            "switch (1) { case int[] _, long[] _: break; }",
            "switch (1) { case Box(String _), Box(Integer _) when flag -> {} }",
            "int x = switch (1) { default -> 1; };",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::UnsupportedSyntax);
        }
    }

    #[test]
    fn loops_labels_and_switch_semantic_negatives() {
        // JLS 25 14.22 reachability, including JLS-first constant-folded while/for/do.
        for body in [
            "while (false) {}",
            "while (false) ;",
            "final boolean F = false; while (F) {}",
            "for (; false; ) ;",
            "while (true) {} System.out.println(1);",
            "while (true) {} int y;",
            "for (;;) {} System.out.println(1);",
            "do {} while (true); System.out.println(1);",
            "do { while (true) {} } while (false); System.out.println(1);",
            "L: while (true) {} System.out.println(1);",
            "while (true) { break; System.out.println(1); }",
            "while (true) { continue; int y; }",
            "int k = 1; switch (k) { case 1: break; int y; }",
            "int k = 1; switch (k) { case 1: while (true) {} default: while (true) {} } System.out.println(1);",
            "int k = 1; switch (k) { default: int x = 1; case 1: while (true) {} } System.out.println(1);",
            "boolean c = true; if (c) { while (true) {} } else { while (true) {} } System.out.println(1);",
            "while ((1L >>> 1L) != 0L) {}",
            "while (false && 1 / 0 == 0) {}",
            "while ((1L >>> 1L) == 0L) {} System.out.println(1);",
            "while (true || 1 / 0 == 0) {} System.out.println(1);",
            "for (; (1L >>> 1L) != 0L; ) {}",
            "for (; false && 1 / 0 == 0; ) {}",
            "for (; (1L >>> 1L) == 0L; ) {} System.out.println(1);",
            "for (; true || 1 / 0 == 0; ) {} System.out.println(1);",
            "do {} while ((1L >>> 1L) == 0L); System.out.println(1);",
            "do {} while (true || 1 / 0 == 0); System.out.println(1);",
            "boolean c = true; L1: { L2: while (true) { while (true) { if (c) { continue L2; } break L1; } } System.out.println(1); }",
            "boolean c = true; L1: { L2: while (true) { while (true) { if (c) { break L1; } continue L2; } } System.out.println(1); }",
        ] {
            assert_semantic_with_msg(&wrap_main(body), "unreachable statement");
        }

        // Non-statement expressions in for init/update, non-boolean conditions (including unreachable).
        for body in [
            "for (1 + 2; ; ) {}",
            "int i = 0; for ((i = 0); i < 1; i++) {}",
            "for (int i = 0; i < 10; 1 + 2) { break; }",
            "int a = 1, b = 2; for (a < b >> 1; ; ) {}",
            "int a = 1, b = 2, c = 3, y = 4; for (a < b ? c > y : false; ; ) {}",
            "int a = 1, b = 2, c = 3, d = 4, e = 1, f = 5; for (a < b && c < d ? d >> e : f; ; ) {}",
            "while (123) {}",
            "for (; 123; ) {}",
            "do {} while (123);",
            "do { break; } while (123);",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::SemanticError);
        }

        // Symmetric switch, loop, labeled-exit, and direct multi-transfer DA/DU join failures.
        for (body, needle) in [
            (
                "boolean c = true; int x; while (c) { x = 1; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "int x; for (int i = 0; i < 3; i++) { x = 1; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L: { if (c) break L; x = 1; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L: { if (c) { x = 1; break L; } } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; final int x; L: { if (c) break L; x = 1; } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; final int x; L: { if (c) { x = 1; break L; } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; int x; while (true) { if (c) { x = 1; break; } break; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; while (true) { if (c) break; x = 1; break; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; while (c) { x = 1; break; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; while (c || (x = 1) > 0) { if (c) break; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; final int x; while (c || (x = 1) > 0) { break; } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; final int x; for (; c || (x = 1) > 0; ) { break; } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; int x; do { if (c) break; x = 1; } while (false); System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; do { if (c) { x = 1; break; } } while (false); System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; final int x; while (c) { if (c) continue; x = 1; }",
                "might be assigned in loop",
            ),
            (
                "boolean c = true; final int x; while (c) { if (c) { x = 1; continue; } continue; }",
                "might be assigned in loop",
            ),
            (
                "boolean c = true; final int x; while (c) { if (c) continue; x = 1; continue; }",
                "might be assigned in loop",
            ),
            (
                "int x; for (int i = 0; i < 3; i++, System.out.println(x)) { if (i == 0) continue; x = 1; }",
                "might not have been initialized",
            ),
            (
                "int x; for (int i = 0; i < 3; i++, System.out.println(x)) { if (i == 0) { x = 1; continue; } }",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; do { if (c) continue; x = 1; } while (x > 0);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; do { if (c) { x = 1; continue; } } while (x > 0);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; final int x; for (int i = 0; i < 3; i++) { if (c) { x = 1; continue; } break; }",
                "might be assigned in loop",
            ),
            (
                "boolean c = true; final int x; do { if (c) { x = 1; continue; } break; } while (c);",
                "might be assigned in loop",
            ),
            (
                "int k = 1; int x; switch (k) { case 1: x = 1; break; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "int k = 1; int x; switch (k) { case 1: x = 1; break; default: break; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "int k = 1; int x; switch (k) { case 1: break; default: x = 1; break; } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "int k = 1; int x; switch (k) { case 1: x = 1; break; default: } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "int k = 1; final int x; switch (k) { case 1: x = 1; break; default: break; } x = 2;",
                "might already have been assigned",
            ),
            (
                "int k = 1; final int x; switch (k) { case 1: break; default: x = 1; break; } x = 2;",
                "might already have been assigned",
            ),
            (
                "int k = 1; final int x; switch (k) { case 1: break; default: x = 1; } x = 2;",
                "might already have been assigned",
            ),
            (
                "int k = 1; final int x; switch (k) { case 1: x = 1; } x = 2;",
                "might already have been assigned",
            ),
            (
                "int k = 1; final int x; x = 1; switch (k) { case 0: break; case 1: x = 2; }",
                "might already have been assigned",
            ),
            (
                "int k = 1; switch (k) { case 0: final int x; x = 1; case 1: x = 2; }",
                "might already have been assigned",
            ),
            (
                "int k = 1; final int x; switch (k) { case 0: x = 1; case 1: x = 2; }",
                "might already have been assigned",
            ),
            (
                "int k = 1; switch (k) { case 0: int x = 1; case 1: System.out.println(x); }",
                "might not have been initialized",
            ),
        ] {
            assert_semantic_with_msg(&wrap_main(body), needle);
        }

        // All eight unmasked sibling-reuse DA truncation failures.
        for body in [
            "for (int i = 0; i < 3; i++) {} int u; System.out.println(u);",
            "boolean r = false; for (int i = 0; false && r; ) {} int u; System.out.println(u);",
            "for (int i = 0; ; i++) { break; } int u; System.out.println(u);",
            "while (true) { int a = 1; break; } int u; System.out.println(u);",
            "do { int a = 1; break; } while (true); int u; System.out.println(u);",
            "L: for (int i = 0; ; i++) { break L; } int u; System.out.println(u);",
            "L: { int a = 1; break L; } int u; System.out.println(u);",
            "int k = 1; switch (k) { case 1: int a = 1; break; default: a = 2; break; } int u; System.out.println(u);",
        ] {
            assert_semantic_with_msg(&wrap_main(body), "might not have been initialized");
        }

        // Scoping, shadowing, and break/continue/label resolution errors.
        for body in [
            "for (int i = 0; i < 1; i++) {} System.out.println(i);",
            "int i = 0; for (int i = 0; i < 1; i++) {}",
            "for (int i = 0; i < 1; i++) { int i = 2; }",
            "do { int x = 1; } while (x > 0);",
            "break;",
            "continue;",
            "switch (1) { case 1: continue; }",
            "break missing;",
            "continue missing;",
            "L: { L: ; }",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::SemanticError);
        }
        assert_semantic_with_msg(&wrap_main("L: { break; }"), "break outside switch or loop");
        assert_semantic_with_msg(&wrap_main("L: { continue; }"), "continue outside of loop");
        for body in ["L: { break missing; }", "L: { continue missing; }"] {
            assert_semantic_with_msg(&wrap_main(body), "undefined label");
        }
        for body in [
            "L1: L2: while (true) { continue L1; }",
            "boolean c = true; L: if (c) while (c) { continue L; }",
            "L: { continue L; }",
            "L: switch (1) { case 1: continue L; }",
        ] {
            assert_semantic_with_msg(&wrap_main(body), "not a loop label");
        }

        // Switch selector, case-constant, range, cross-sub-int, duplicate, and scope errors.
        for body in [
            "switch (1L) {}",
            "switch (1.0f) {}",
            "switch (1.0) {}",
            "switch (true) {}",
            "switch (1) { case 1 / 0: break; }",
            "int x = 0; switch (1) { case (x = 1): break; }",
            "switch (1) { case System.out.println(1): break; }",
            "int x = 1; switch (1) { case System.out.println(x): break; }",
            "final int A = 1, B = 2, C = 3, D = 4; final boolean E = false; switch (1) { case A < B ? C > D : E: break; }",
            "switch (1) { case List<String>> x: break; }",
            "switch (1) { case List<List<String>>> x: break; }",
            "final int A = 1, B = 8, C = 1; switch (1) { case A < B >> C: break; }",
            "final int A = 1, B = 8, C = 1; switch (1) { case A < B >>> C: break; }",
            "int var = 1, String = 2, x = 3; switch (1) { case var<String> x: break; }",
            "int List = 1, var = 2, x = 3; switch (1) { case List<var> x: break; }",
            "int List = 1, yield = 2, x = 3; switch (1) { case List<yield> x: break; }",
            "int v = 1; switch (1) { case v: break; }",
            "final int v; v = 1; switch (1) { case v: break; }",
            "switch (1) { case 1: final int K = 2; break; case K: break; }",
            "switch (1) { case 1L: break; }",
            "switch (1) { case true: break; }",
            "byte b = 0; switch (b) { case 128: break; }",
            "byte b = 0; switch (b) { case -129: break; }",
            "short s = 0; switch (s) { case 32768: break; }",
            "short s = 0; switch (s) { case -32769: break; }",
            "char ch = 0; switch (ch) { case -1: break; }",
            "char ch = 0; switch (ch) { case 65536: break; }",
            "char ch = 0; switch (ch) { case (byte) -1: break; }",
            "short s = 0; switch (s) { case '\\u8000': break; }",
            "byte b = 0; switch (b) { case '\\u0080': break; }",
            "switch (1) { case 1: int a = 1; break; case 2: int a = 2; break; }",
        ] {
            assert_code(&wrap_main(body), DiagnosticCode::SemanticError);
        }
        for body in [
            "switch (1) { case 1: case 1: break; }",
            "switch (65) { case 'A': break; case 65: break; }",
        ] {
            assert_semantic_with_msg(&wrap_main(body), "duplicate case label");
        }
        for body in [
            "switch (1) { default: default: break; }",
            "switch (1) { default: break; case 1: break; default: break; }",
        ] {
            assert_semantic_with_msg(&wrap_main(body), "duplicate default label");
        }

        // Method call syntax `Point(var)` in a case label is not a record pattern (`NJP1001`).
        assert_code(
            &wrap_main("switch (1) { case Point(var): break; }"),
            DiagnosticCode::UnsupportedSemantic,
        );

        // NJC0001 end-to-end check when a switch pushes method code_length past 65,535 bytes.
        let mut big_switch = String::with_capacity(160_000);
        big_switch.push_str("int sel = 0; switch (sel) {");
        for i in 0..6_200usize {
            use std::fmt::Write as _;
            let _ = write!(big_switch, " case {}: break;", i * 10);
        }
        big_switch.push('}');
        let err = compile(&wrap_main(&big_switch), "BigSwitch.java")
            .expect_err("oversized switch must fail codegen");
        assert_eq!(err.code, DiagnosticCode::CodegenError);
        assert!(
            err.message.contains("code"),
            "expected code-length error, got `{}`",
            err.message
        );
    }

    #[test]
    fn blank_final_loop_du_matches_jls_25() {
        // Accepted blank-final loop DU cases (including vacuous back-edges, nested for-init
        // locals excluded from parent-loop propagation, and vacuous pre-loop break closure).
        for body in [
            "boolean c1 = true, c2 = false; while (c1) { for (final int x; c2; ) { x = 1; break; } }",
            "boolean c1 = true, c2 = false; L: while (c1) { for (final int x; c2; ) { x = 1; break L; } }",
            "final int x; for (int i = 0; i < 2; i++, x = 1) { break; }",
            "final int x; x = 1; for (int i = 0; i < 2; x = 2) { break; }",
            "final int x; do { break; } while ((x = 1) > 0);",
            "final int x; x = 1; do { break; } while ((x = 2) > 0);",
            "boolean c = true; final int x; while ((x = 1) > 0 && false) {}",
            "final int x; while (true) { if (false) { break; } if (false) { x = 1; } } x = 2;",
            "boolean c = true; final int x; while (c) { if (false) { x = 1; } }",
            "boolean c = true; final int x; for (; c; ) { if (false) { x = 1; } }",
            "boolean c1 = true; final int x; L: while (c1) { while (true) { if (c1) { continue L; } } } x = 2;",
            "boolean c = true; final int x; L: { if (c) { break L; } while (true) { if (false) { break L; } if (false) { x = 1; } } } x = 2;",
            "boolean c = true; final int x; L: { while (true) { if (c) { break L; } } } x = 2;",
            "boolean c2 = true; final int x; L: { while (true) { while (c2) { if (c2) { break L; } } } } x = 2;",
            "boolean c2 = true; final int x; L: { while (true) { while (true) { if (c2) { break L; } } } } x = 2;",
            "boolean c1 = true, c2 = true; final int x; while (c1) { while (c2) {} x = 2; break; }",
            "boolean c1 = true, c2 = true; final int x; while (true) { while (c2) {} if (c1) { break; } } x = 2;",
            "boolean c1 = true, c2 = true; final int x; while (c1) { if (false) { while (c2) { x = 1; break; } } }",
            "int x; L: { while (true) { while (true) { x = 1; break L; } } } System.out.println(x);",
            "boolean c = true; int x; L: { while (true) { if (c) { x = 1; break L; } x = 2; break L; } } System.out.println(x);",
            "boolean c = true; int x; L: { while (true) { if (c) { x = 1; break L; } while (true) { x = 2; break L; } } } System.out.println(x);",
            "boolean c = true; int x; L: { if (c) { x = 1; break L; } while (true) { x = 2; break L; } } System.out.println(x);",
            "int x; L: for (int i = 0; i < 3; i++, System.out.println(x)) { if (i == 0) { x = 1; continue L; } while (true) { x = 2; continue L; } }",
            "boolean c = true; int x; L: while (true) { while (true) { if (c) { continue L; } x = 1; break L; } } System.out.println(x);",
            "boolean c = true; int x; L: while (true) { while (true) { if (c) { x = 1; break L; } continue L; } } System.out.println(x);",
            "boolean c = true; int x; L: for (int i = 0; i < 3; i++, System.out.println(x)) { while (true) { if (c) { x = 1; continue L; } break L; } }",
            "boolean c = true; int x; L: for (int i = 0; i < 3; i++, System.out.println(x)) { while (true) { if (c) { break L; } x = 1; continue L; } }",
            "boolean c = true; L1: { L2: while (true) { while (true) { if (c) { continue L2; } break L1; } } } System.out.println(1);",
            "boolean c = true; L1: { L2: while (true) { while (true) { if (c) { break L1; } continue L2; } } } System.out.println(1);",
            "int x; for (int i = 0; i < 2; i++, System.out.println(x)) { for (int j = 0; j < 2; j++) { if (j == 0) { continue; } } x = 1; }",
            "int x; while (true) { while (true) { break; } x = 1; break; } System.out.println(x);",
            "boolean c = true; int x; A: { B: { while (true) { if (c) { x = 1; break B; } break A; } } System.out.println(x); }",
            "boolean c = true; int x; A: { B: { while (true) { if (c) { break A; } x = 1; break B; } } System.out.println(x); }",
            "boolean c = true; int x; L1: for (int i = 0; i < 2; i++, System.out.println(x)) { L2: for (int j = 0; j < 2; j++) { while (true) { if (c) { x = 1; continue L1; } continue L2; } } x = 2; }",
            "boolean c = true; int x; L1: for (int i = 0; i < 2; i++, System.out.println(x)) { L2: for (int j = 0; j < 2; j++) { while (true) { if (c) { continue L2; } x = 1; continue L1; } } x = 2; }",
        ] {
            assert!(
                compile(&wrap_main(body), "OkLoopDu.java").is_ok(),
                "rejected valid JLS 25 blank-final loop DU case: {body}"
            );
        }

        // Rejected blank-final loop DU and multi-transfer cases, checking exact semantic
        // messages (including JLS-first rejection of if (false) inside while (c) / for (; c; )
        // followed by x = 2, vacuous CompoundAssign/Update, merging multiple transfers to
        // the same outer label, and forwarding transfers through nested loops).
        for (body, needle) in [
            (
                "boolean c = true; final int x; while (c) { x = 1; }",
                "might be assigned in loop",
            ),
            (
                "boolean c = true; for (final int x; c; ) { x = 1; }",
                "might be assigned in loop",
            ),
            (
                "boolean c = true; for (final int x; c; x = 1) {}",
                "might be assigned in loop",
            ),
            (
                "final int x; for (int i = 0; i < 2; i++, x = 1) { break; } x = 2;",
                "might already have been assigned",
            ),
            (
                "final int x; do { break; } while ((x = 1) > 0); x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; final int x; while ((x = 1) > 0 && c) {}",
                "might be assigned in loop",
            ),
            (
                "boolean c = true; final int x; for (; (x = 1) > 0 && c; ) {}",
                "might be assigned in loop",
            ),
            (
                "boolean c = true; final int x; do {} while ((x = 1) > 0 && c);",
                "might be assigned in loop",
            ),
            (
                "boolean c = true; final int x; while (c) { if (false) { x = 1; } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; final int x; for (; c; ) { if (false) { x = 1; } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; final int x; while (true) { if (c) { break; } if (false) { x = 1; } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; final int x; if (false) { while (c) { x = 1; } }",
                "might be assigned in loop",
            ),
            (
                "boolean c = true; final int x; if (false) { while (c) { x += 1; } }",
                "might be assigned in loop",
            ),
            (
                "boolean c = true; final int x; if (false) { while (c) { x++; } }",
                "might be assigned in loop",
            ),
            (
                "boolean c = true; final int x; L: while (c) { x = 1; continue L; }",
                "might be assigned in loop",
            ),
            (
                "boolean c1 = true, c2 = true; final int x; L: while (c1) { while (c2) { x = 1; break; } }",
                "might be assigned in loop",
            ),
            (
                "boolean c1 = true, c2 = true; final int x; L: while (c1) { while (c2) { x = 1; continue L; } }",
                "might be assigned in loop",
            ),
            (
                "boolean c1 = true; final int x; L: while (c1) { while (true) { if (c1) { continue L; } if (false) { x = 1; } } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; final int x; L: { while (true) { if (c) { break L; } if (false) { x = 1; } } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; int x; L: { while (true) { if (c) { break L; } x = 1; break L; } } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L: { while (true) { if (c) { x = 1; break L; } break L; } } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L: { while (true) { if (c) { x = 1; break L; } while (true) { break L; } } } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L: { while (true) { if (c) { break L; } while (true) { x = 1; break L; } } } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L: { if (c) { x = 1; break L; } while (true) { break L; } } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L: { if (c) { break L; } while (true) { x = 1; break L; } } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "int x; L: for (int i = 0; i < 3; i++, System.out.println(x)) { if (i == 0) { x = 1; continue L; } while (true) { continue L; } }",
                "might not have been initialized",
            ),
            (
                "int x; L: for (int i = 0; i < 3; i++, System.out.println(x)) { if (i == 0) { continue L; } while (true) { x = 1; continue L; } }",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L: while (true) { while (true) { if (c) { x = 1; continue L; } break L; } } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L: while (true) { while (true) { if (c) { break L; } x = 1; continue L; } } System.out.println(x);",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L: for (int i = 0; i < 3; i++, System.out.println(x)) { while (true) { if (c) { x = 1; break L; } continue L; } }",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L: for (int i = 0; i < 3; i++, System.out.println(x)) { while (true) { if (c) { continue L; } x = 1; break L; } }",
                "might not have been initialized",
            ),
            (
                "for (int i = 0; i < 2; i++) { int x; for (int j = 0; j < 2; j++, System.out.println(x)) { if (j == 0) { continue; } x = 1; } }",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; A: { B: { while (true) { if (c) { break B; } x = 1; break A; } } System.out.println(x); }",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; A: { B: { while (true) { if (c) { x = 1; break A; } break B; } } System.out.println(x); }",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L1: for (int i = 0; i < 2; i++, System.out.println(x)) { L2: for (int j = 0; j < 2; j++) { while (true) { if (c) { continue L1; } x = 1; continue L2; } } x = 2; }",
                "might not have been initialized",
            ),
            (
                "boolean c = true; int x; L1: for (int i = 0; i < 2; i++, System.out.println(x)) { L2: for (int j = 0; j < 2; j++) { while (true) { if (c) { x = 1; continue L2; } continue L1; } } x = 2; }",
                "might not have been initialized",
            ),
            (
                "boolean c1 = true, c2 = true; final int x; L: { while (c1) { if (c2) { x = 1; break L; } break L; } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c1 = true, c2 = true; final int x; L: { while (c1) { if (c2) { break L; } x = 1; break L; } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; final int x; while (c) { if (false) { break; } if (false) { x = 1; } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c = true; final int x; L: { while (true) { if (c) { break L; } if (false) { break L; } if (false) { x = 1; } } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c2 = true; final int x; L: { while (true) { while (true) { if (c2) { break L; } if (false) { x = 1; } } } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c2 = true; final int x; L: { while (true) { while (c2) { if (c2) { break L; } } if (false) { x = 1; } } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c1 = true, c2 = true; final int x; while (c1) { while (c2) { if (false) { x = 1; } } x = 2; break; }",
                "might already have been assigned",
            ),
            (
                "boolean c1 = true, c2 = true; final int x; while (true) { while (c2) {} if (c1) { break; } if (false) { x = 1; } } x = 2;",
                "might already have been assigned",
            ),
            (
                "boolean c1 = true, c2 = true; final int x; while (c1) { if (false) { while (c2) { x = 1; break; } } } x = 2;",
                "might already have been assigned",
            ),
        ] {
            assert_semantic_with_msg(&wrap_main(body), needle);
        }
    }

    #[test]
    fn fixture_while_at_pc_zero_emits_same_zero_frame_and_backward_goto_zero() {
        let source = read_fixture("control-flow/WhileAtPcZero.java");
        let bytes = compile(&source, "WhileAtPcZero.java").expect("WhileAtPcZero compiles");
        let decoded = decode_class(&bytes);
        let frames = decoded
            .main_frames
            .expect("WhileAtPcZero missing StackMapTable");
        assert_eq!(frames.first(), Some(&DecodedFrame::Same(0)));
        let insns = decode_instructions_with_pc(&decoded.main_code).expect("bytecode decodes");
        assert!(
            insns.iter().any(|&(pc, ref insn)| matches!(
                *insn,
                DecodedInsn::Branch16 { op: 0xa7, offset }
                    if offset < 0 && i32::from(pc) + i32::from(offset) == 0
            )),
            "WhileAtPcZero missing backward GOTO targeting pc 0"
        );
    }

    #[test]
    fn fixture_switch_integral_emits_both_switch_forms_across_all_alignments() {
        let source = read_fixture("control-flow/SwitchIntegral.java");
        let bytes = compile(&source, "SwitchIntegral.java").expect("SwitchIntegral compiles");
        let decoded = decode_class(&bytes);
        let insns = decode_instructions_with_pc(&decoded.main_code).expect("bytecode decodes");
        let mut saw_table = false;
        let mut saw_lookup = false;
        let mut residues = [false; 4];
        for (pc, insn) in insns {
            match insn {
                DecodedInsn::TableSwitch { .. } => {
                    saw_table = true;
                    residues[usize::from(pc) & 3] = true;
                }
                DecodedInsn::LookupSwitch { .. } => {
                    saw_lookup = true;
                    residues[usize::from(pc) & 3] = true;
                }
                _ => {}
            }
        }
        assert!(saw_table, "SwitchIntegral missing TABLESWITCH");
        assert!(saw_lookup, "SwitchIntegral missing LOOKUPSWITCH");
        assert_eq!(
            residues,
            [true, true, true, true],
            "SwitchIntegral switches did not cover all four pc % 4 alignments: {residues:?}"
        );
    }

    #[test]
    fn fixture_diverging_control_forms_omit_dead_tails_and_return() {
        for rel in [
            "control-flow/DivergingWhileTrue.java",
            "control-flow/DivergingControlForms.java",
        ] {
            let source = read_fixture(rel);
            let file = rel.rsplit('/').next().unwrap();
            let bytes = compile(&source, file).unwrap_or_else(|e| panic!("{rel} failed: {e:?}"));
            let decoded = decode_class(&bytes);
            let insns = decode_instructions(&decoded.main_code);
            assert!(
                insns.iter().all(|insn| insn.opcode() != 0xb1),
                "{rel} unexpectedly emitted RETURN"
            );
            if rel.ends_with("DivergingControlForms.java") {
                assert!(
                    !decoded.pool.contains_integer(999_999),
                    "DivergingControlForms leaked dead-tail sentinel 999_999 into constant pool"
                );
            }
        }
    }
}
