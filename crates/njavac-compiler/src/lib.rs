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

    observer.phase_started(CompilePhase::Cleanup);
    drop(analysis);
    drop(unit);
    observer.phase_finished(CompilePhase::Cleanup);
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{CompileObserver, CompilePhase, compile, compile_observed};
    use crate::diagnostic::DiagnosticCode;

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

    fn observed(source: &str) -> Vec<CompilePhase> {
        let mut recorder = Recorder::default();
        assert!(compile_observed(source, "X.java", &mut recorder).is_err());
        assert_eq!(
            recorder.0.len() % 2,
            0,
            "observer emitted an unmatched event"
        );
        for events in recorder.0.chunks_exact(2) {
            assert_eq!(events[0], (true, events[0].1));
            assert_eq!(events[1], (false, events[0].1));
        }
        recorder
            .0
            .into_iter()
            .step_by(2)
            .map(|event| event.1)
            .collect()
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
        assert_eq!(
            observed(
                "public class X { public static void main(String[] args) { boolean a = true; boolean b = false; boolean c = a & (b == true); } }"
            ),
            vec![
                CompilePhase::Lex,
                CompilePhase::Parse,
                CompilePhase::Sema,
                CompilePhase::CodegenPlan,
            ],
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

        let long_shift_condition = "public class X { public static void main(String[] args) { int x; if ((1L >>> 1L) == 0L) { x = 1; } System.out.println(x); } }";
        assert_eq!(
            compile(long_shift_condition, "X.java").unwrap_err().code,
            DiagnosticCode::SemanticError,
        );
    }

    #[test]
    fn casted_runtime_short_circuit_dead_read_is_accepted() {
        let source = "public class X { public static void main(String[] args) { boolean runtime = true; boolean value; if ((boolean) (runtime && false) && value) { System.out.println(1); } } }";
        assert!(compile(source, "X.java").is_ok());
    }

    #[test]
    fn implicit_constant_narrowing_checks_folded_range() {
        let accepted = "public class X { public static void main(String[] args) { byte byteLow = -128; byte byteHigh = 127; short shortLow = -32768; short shortHigh = 32767; char charLow = 0; char charHigh = 65535; byte folded = 64 + 63; char byteToChar = (byte) 1; byte shortToByte = (short) 1; byte charToByte = 'a'; short charToShort = 'a'; char shortToChar = (short) 1; byte explicit = (byte) 128; explicit += 1; } }";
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
            "byte value = (int) (1L >>> 1L);",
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

    #[test]
    fn live_stack_code_free_shortcuts_are_accepted() {
        for statement in [
            "result = false ^ (true || value);",
            "System.out.println(true || value);",
            "result ^= true || value;",
            "if (false == (true || value)) {}",
            "System.out.println(false || (boolean) (true || value));",
            "System.out.println(true && value);",
            "System.out.println(false || ((true || value) ^ false));",
        ] {
            let source = format!(
                "public class X {{ public static void main(String[] args) {{ boolean value = false; boolean result = false; {statement} }} }}"
            );
            compile(&source, "X.java").unwrap_or_else(|diagnostic| {
                panic!("live-stack shortcut failed for {statement}: {diagnostic:?}")
            });
        }
    }

    #[test]
    fn live_stack_branch_materialization_remains_unsupported() {
        for statement in [
            "result = false ^ (value || false);",
            "System.out.println(value || false);",
            "result ^= value || false;",
            "if (false == (value || false)) {}",
        ] {
            let source = format!(
                "public class X {{ public static void main(String[] args) {{ boolean value = false; boolean result = false; {statement} }} }}"
            );
            assert_eq!(
                compile(&source, "X.java").unwrap_err().code,
                DiagnosticCode::UnsupportedCodegen,
                "branch materialization unexpectedly reached lowering for {statement}"
            );
        }
    }
}
