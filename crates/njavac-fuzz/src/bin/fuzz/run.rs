use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::Config;
use crate::finding::{
    SigInfo, behavior_sig, finding_sig, print_sig_breakdown, report_compiler_finding,
    report_finding,
};
use crate::generate::{Gen, Rng};
use crate::javac::{JavacWorker, derive_java, worker_src_path};
use crate::javac_tasks::execute_worker_tasks;
use crate::model::{Prog, javac_task_ranges};
use crate::observe::{ObserveWorker, observer_src_path};
use crate::oracle::{
    ByteOutcome, ExpectedRejectionFailure, ExpectedRejectionOutcome, classify, njavac_compile,
};
use crate::render::render;

#[derive(Default)]
struct Tally {
    scheduled: u64,
    scheduled_failures: u64,
    exact: u64,
    byte_divergent: u64,
    behavior_match: u64,
    generator_invalid: u64,
    njavac_unsupported: u64,
    njavac_syntax_error: u64,
    njavac_internal_panic: u64,
    expected_rejection_pass: u64,
    expected_rejection_failure: u64,
    findings: u64,
    lines: u64,
    characters: u64,
    javac_time: Duration,
    njavac_time: Duration,
    observer_time: Duration,
}

impl Tally {
    fn processed(&self) -> u64 {
        self.exact
            + self.byte_divergent
            + self.generator_invalid
            + self.njavac_unsupported
            + self.njavac_syntax_error
            + self.njavac_internal_panic
            + self.expected_rejection_pass
            + self.expected_rejection_failure
    }

    fn record_expected_rejection(&mut self, passed: bool) {
        if passed {
            self.expected_rejection_pass += 1;
        } else {
            self.expected_rejection_failure += 1;
            self.scheduled_failures += 1;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CompilerFindingAction {
    kind: &'static str,
    detail: String,
}

#[derive(Debug, PartialEq, Eq)]
struct CaseActions {
    report: Option<CompilerFindingAction>,
    diff: bool,
    observe: bool,
    dump_unsupported: bool,
}

impl CaseActions {
    fn none() -> Self {
        Self {
            report: None,
            diff: false,
            observe: false,
            dump_unsupported: false,
        }
    }
}

fn expected_rejection_actions(failure: Option<&ExpectedRejectionFailure>) -> CaseActions {
    let Some(failure) = failure else {
        return CaseActions::none();
    };
    let (kind, detail) = match failure {
        ExpectedRejectionFailure::JavacAccepted { expected } => (
            "scheduled-expected-rejection-javac-accepted",
            format!(
                "expected: javac rejects and njavac returns {expected}\nactual: javac emitted a class"
            ),
        ),
        ExpectedRejectionFailure::NjavacAccepted { expected, byte_len } => (
            "scheduled-expected-rejection-njavac-accepted",
            format!(
                "expected: javac rejects and njavac returns {expected}\nactual: njavac emitted a {byte_len}-byte class"
            ),
        ),
        ExpectedRejectionFailure::DiagnosticMismatch { expected, actual } => (
            "scheduled-expected-rejection-diagnostic-mismatch",
            format!(
                "expected: javac rejects and njavac returns {expected}\nactual: njavac returned {} ({})",
                actual.code, actual.message
            ),
        ),
        ExpectedRejectionFailure::InternalPanic { expected, detail } => (
            "scheduled-expected-rejection-internal-panic",
            format!(
                "expected: javac rejects and njavac returns {expected}\nactual: njavac panicked ({detail})"
            ),
        ),
    };
    CaseActions {
        report: Some(CompilerFindingAction { kind, detail }),
        diff: false,
        observe: false,
        dump_unsupported: false,
    }
}

fn stop_after_hard_finding(keep_going: bool) -> bool {
    !keep_going
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExpectedRejectionControl {
    Continue,
    Stop,
}

trait ExpectedRejectionEffects {
    fn report(&mut self, action: &CompilerFindingAction);
    fn diff(&mut self);
    fn observe(&mut self);
    fn dump_unsupported(&mut self);
}

struct ProductionExpectedRejectionEffects<'a> {
    cfg: &'a Config,
    prog: &'a Prog,
    source: &'a str,
}

impl ExpectedRejectionEffects for ProductionExpectedRejectionEffects<'_> {
    fn report(&mut self, action: &CompilerFindingAction) {
        report_compiler_finding(
            self.cfg,
            self.prog,
            self.source,
            action.kind,
            &action.detail,
        );
    }

    fn diff(&mut self) {
        unreachable!("expected-rejection dispatch requested a class diff")
    }

    fn observe(&mut self) {
        unreachable!("expected-rejection dispatch requested observation")
    }

    fn dump_unsupported(&mut self) {
        unreachable!("expected-rejection dispatch requested an unsupported dump")
    }
}

fn handle_expected_rejection<E: ExpectedRejectionEffects>(
    outcome: &ExpectedRejectionOutcome,
    keep_going: bool,
    tally: &mut Tally,
    effects: &mut E,
) -> ExpectedRejectionControl {
    let failure = match outcome {
        ExpectedRejectionOutcome::Pass => {
            tally.record_expected_rejection(true);
            None
        }
        ExpectedRejectionOutcome::Failure(failure) => {
            tally.record_expected_rejection(false);
            Some(failure)
        }
    };
    let actions = expected_rejection_actions(failure);
    if let Some(report) = &actions.report {
        effects.report(report);
    }
    if actions.diff {
        effects.diff();
    }
    if actions.observe {
        effects.observe();
    }
    if actions.dump_unsupported {
        effects.dump_unsupported();
    }
    if failure.is_some() && stop_after_hard_finding(keep_going) {
        ExpectedRejectionControl::Stop
    } else {
        ExpectedRejectionControl::Continue
    }
}

/// A fresh seed for a bare `make fuzz`: wall-clock nanoseconds and pid mixed
/// through the SplitMix64 finalizer.
pub(super) fn random_seed() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut x = nanos ^ (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

pub(super) fn run(cfg: &Config) -> ! {
    let java = derive_java(&cfg.javac);
    let worker_src = worker_src_path();
    let observer_src = observer_src_path();
    let mut worker = JavacWorker::spawn(&java, &worker_src);
    let mut observer: Option<ObserveWorker> = None;
    let mut g = Gen {
        rng: Rng::new(cfg.seed),
    };
    let mut tally = Tally::default();
    let mut byte_sigs: HashMap<String, SigInfo> = HashMap::new();
    let mut behavior_sigs: HashMap<String, SigInfo> = HashMap::new();
    let mut unsupported_dumped = 0u32;

    println!(
        "fuzz: seed={} count={} batch={} javac-worker={} observer={} (lazy)\n  reproduce this exact run with: make fuzz SEED={}",
        cfg.seed,
        cfg.count,
        cfg.batch,
        worker_src.display(),
        observer_src.display(),
        cfg.seed
    );

    // Generate every outer batch completely before either compiler sees it. The
    // shared RNG stream therefore remains independent of compiler outcomes; case
    // expectations subsequently partition the reference javac tasks.
    let mut n: u64 = 0;
    while n < cfg.count {
        let this = cfg.batch.min(cfg.count - n);
        let progs: Vec<Prog> = (0..this).map(|k| g.gen_prog(n + k)).collect();
        let sources: Vec<String> = progs.iter().map(render).collect();

        let units: Vec<(&str, &str)> = progs
            .iter()
            .zip(&sources)
            .map(|(p, s)| (p.name.class.as_str(), s.as_str()))
            .collect();
        let tasks = javac_task_ranges(progs.iter().map(|p| p.kind.expectation()));
        let output = execute_worker_tasks(&mut worker, &units, &tasks);
        tally.javac_time += output.compile_time;
        let classes = output.classes;

        for (p, s) in progs.iter().zip(&sources) {
            if p.kind.is_scheduled() {
                tally.scheduled += 1;
            }
            let (lines, characters) = source_size(s);
            tally.lines += lines as u64;
            tally.characters += characters as u64;
            let want = classes.get(&p.name.class);
            let t_njavac = Instant::now();
            let got = njavac_compile(s, &p.name.source_arg);
            tally.njavac_time += t_njavac.elapsed();
            match classify(p.kind.expectation(), want.map(Vec::as_slice), got) {
                ByteOutcome::GeneratorInvalid => {
                    tally.generator_invalid += 1;
                    if p.kind.is_scheduled() {
                        tally.scheduled_failures += 1;
                        report_compiler_finding(
                            cfg,
                            p,
                            s,
                            "scheduled-generator-invalid",
                            &format!("guaranteed {} case was rejected by javac", p.kind.label()),
                        );
                        if !cfg.keep_going {
                            finish_and_exit(&tally, cfg.count, &byte_sigs, &behavior_sigs);
                        }
                    }
                }
                ByteOutcome::NjavacUnsupported(diagnostic) => {
                    tally.njavac_unsupported += 1;
                    if unsupported_dumped < 20 {
                        let dir = cfg.out_dir.join("unsupported");
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::fs::write(dir.join(&p.name.java_file), s);
                        let _ = std::fs::write(
                            dir.join(format!("{}.diagnostic", p.name.class)),
                            diagnostic.render(&p.name.source_arg, s),
                        );
                        unsupported_dumped += 1;
                    }
                    if p.kind.is_scheduled() {
                        tally.scheduled_failures += 1;
                        report_compiler_finding(
                            cfg,
                            p,
                            s,
                            "scheduled-unsupported",
                            &diagnostic.render(&p.name.source_arg, s),
                        );
                        if !cfg.keep_going {
                            finish_and_exit(&tally, cfg.count, &byte_sigs, &behavior_sigs);
                        }
                    }
                }
                ByteOutcome::NjavacSyntaxError(diagnostic) => {
                    tally.njavac_syntax_error += 1;
                    report_compiler_finding(
                        cfg,
                        p,
                        s,
                        "syntax-error",
                        &diagnostic.render(&p.name.source_arg, s),
                    );
                    if !cfg.keep_going {
                        finish_and_exit(&tally, cfg.count, &byte_sigs, &behavior_sigs);
                    }
                }
                ByteOutcome::NjavacInternalPanic(detail) => {
                    tally.njavac_internal_panic += 1;
                    report_compiler_finding(cfg, p, s, "internal-panic", &detail);
                    if !cfg.keep_going {
                        finish_and_exit(&tally, cfg.count, &byte_sigs, &behavior_sigs);
                    }
                }
                ByteOutcome::Identical => tally.exact += 1,
                ByteOutcome::Divergent {
                    javac: a,
                    njavac: b,
                } => {
                    tally.byte_divergent += 1;
                    let rep = njavac_classdump::diff_report(a, &b);
                    let sig = finding_sig(rep.as_deref());
                    let first_byte = !byte_sigs.contains_key(&sig);
                    let info = byte_sigs.entry(sig.clone()).or_insert_with(|| SigInfo {
                        count: 0,
                        example: p.name.class.clone(),
                    });
                    info.count += 1;
                    let observer =
                        observer.get_or_insert_with(|| ObserveWorker::spawn(&java, &observer_src));
                    let t_observer = Instant::now();
                    let observations = observer.observe_pair(&p.name.class, a, &b);
                    tally.observer_time += t_observer.elapsed();
                    if observations.reference == observations.candidate {
                        tally.behavior_match += 1;
                        if first_byte {
                            println!(
                                "\nBYTE DIVERGENCE [{sig}] behavior matches: {} ({} vs {} bytes)",
                                p.name.class,
                                a.len(),
                                b.len(),
                            );
                        }
                        continue;
                    }

                    tally.findings += 1;
                    let behavior_sig = behavior_sig(&observations);
                    let first_behavior = !behavior_sigs.contains_key(&behavior_sig);
                    let info = behavior_sigs
                        .entry(behavior_sig.clone())
                        .or_insert_with(|| SigInfo {
                            count: 0,
                            example: p.name.class.clone(),
                        });
                    info.count += 1;
                    if first_behavior {
                        println!(
                            "\nNEW BEHAVIOR FINDING [{behavior_sig}; bytes={sig}]: {} ({} vs {} bytes)",
                            p.name.class,
                            a.len(),
                            b.len(),
                        );
                        report_finding(cfg, p, s, rep.as_deref(), &observations);
                    }
                    if !cfg.keep_going {
                        finish_and_exit(&tally, cfg.count, &byte_sigs, &behavior_sigs);
                    }
                }
                ByteOutcome::ExpectedRejection(outcome) => {
                    debug_assert!(p.kind.is_scheduled());
                    let mut effects = ProductionExpectedRejectionEffects {
                        cfg,
                        prog: p,
                        source: s,
                    };
                    if handle_expected_rejection(&outcome, cfg.keep_going, &mut tally, &mut effects)
                        == ExpectedRejectionControl::Stop
                    {
                        finish_and_exit(&tally, cfg.count, &byte_sigs, &behavior_sigs);
                    }
                }
            }
        }

        n += this;
        println!(
            "  progress {n}/{}  scheduled={} expected-reject-pass={} expected-reject-fail={} exact={} behavior-match={} byte-divergent={} gen-invalid={} njavac-unsupported={} njavac-syntax-error={} njavac-internal-panic={} behavioral-findings={} lines={}",
            cfg.count,
            tally.scheduled,
            tally.expected_rejection_pass,
            tally.expected_rejection_failure,
            tally.exact,
            tally.behavior_match,
            tally.byte_divergent,
            tally.generator_invalid,
            tally.njavac_unsupported,
            tally.njavac_syntax_error,
            tally.njavac_internal_panic,
            tally.findings,
            tally.lines
        );
    }

    summary(&tally, cfg.count);
    print_sig_breakdown("byte-divergence", &byte_sigs);
    print_sig_breakdown("behavior-finding", &behavior_sigs);
    std::process::exit(if has_hard_findings(&tally) { 1 } else { 0 });
}

fn summary(t: &Tally, count: u64) {
    debug_assert_eq!(t.byte_divergent, t.behavior_match + t.findings);
    let processed = t.processed();
    println!(
        "\nfuzz done: {processed}/{count} cases  scheduled={} expected-reject-pass={} expected-reject-fail={} exact={} behavior-match={} byte-divergent={} gen-invalid={} njavac-unsupported={} njavac-syntax-error={} njavac-internal-panic={} behavioral-findings={}  ({} lines, {} chars compiled)",
        t.scheduled,
        t.expected_rejection_pass,
        t.expected_rejection_failure,
        t.exact,
        t.behavior_match,
        t.byte_divergent,
        t.generator_invalid,
        t.njavac_unsupported,
        t.njavac_syntax_error,
        t.njavac_internal_panic,
        t.findings,
        t.lines,
        t.characters,
    );
    let (jt, nt, n) = (
        t.javac_time.as_secs_f64(),
        t.njavac_time.as_secs_f64(),
        processed.max(1) as f64,
    );
    let ratio = if nt > 0.0 { jt / nt } else { 0.0 };
    let lines = t.lines as f64;
    let characters = t.characters as f64;
    let chars_per_line = if lines > 0.0 { characters / lines } else { 0.0 };
    let lines_per_second = if nt > 0.0 { lines / nt } else { 0.0 };
    let chars_per_second = if nt > 0.0 { characters / nt } else { 0.0 };
    println!(
        "  source shape: {:.1} lines/prog  |  {:.1} chars/line  |  {:.1} chars/prog",
        lines / n,
        chars_per_line,
        characters / n,
    );
    println!(
        "  compile time: javac(worker) {jt:.3}s ({:.3} ms/prog, incl. one-time JVM warmup + IPC)  |  \
         njavac {nt:.3}s ({:.1} µs/prog, {lines_per_second:.0} lines/s, {:.2} Mchars/s)  |  \
         njavac ~{ratio:.0}x faster end-to-end",
        jt * 1e3 / n,
        nt * 1e6 / n,
        chars_per_second / 1e6,
    );
    if t.findings > 0 {
        println!(
            "  -> {} behavioral finding(s); see the fuzz-out/ dir",
            t.findings
        );
    }
    if t.scheduled_failures > 0 {
        println!(
            "  -> {} scheduled coverage failure(s); see the fuzz-out/ dir",
            t.scheduled_failures
        );
    }
    let compiler_findings = t.njavac_syntax_error + t.njavac_internal_panic;
    if compiler_findings > 0 {
        println!("  -> {compiler_findings} compiler finding(s); see the fuzz-out/ dir");
    }
    if t.byte_divergent > 0 {
        println!(
            "  observer time: {:.3}s across {} byte-divergent program(s)",
            t.observer_time.as_secs_f64(),
            t.byte_divergent,
        );
    }
}

fn has_hard_findings(t: &Tally) -> bool {
    t.scheduled_failures > 0
        || t.expected_rejection_failure > 0
        || t.findings > 0
        || t.njavac_syntax_error > 0
        || t.njavac_internal_panic > 0
}

fn finish_and_exit(
    tally: &Tally,
    count: u64,
    byte_sigs: &HashMap<String, SigInfo>,
    behavior_sigs: &HashMap<String, SigInfo>,
) -> ! {
    summary(tally, count);
    print_sig_breakdown("byte-divergence", byte_sigs);
    print_sig_breakdown("behavior-finding", behavior_sigs);
    std::process::exit(1);
}

fn java_line_count(source: &str) -> usize {
    let bytes = source.as_bytes();
    let mut count = 0;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                count += 1;
                index += 1;
                if bytes.get(index) == Some(&b'\n') {
                    index += 1;
                }
            }
            b'\n' => {
                count += 1;
                index += 1;
            }
            _ => index += 1,
        }
    }
    count + usize::from(!source.is_empty() && !matches!(bytes.last(), Some(b'\r') | Some(b'\n')))
}

fn source_size(source: &str) -> (usize, usize) {
    (java_line_count(source), source.chars().count())
}

#[cfg(test)]
mod tests {
    use njavac::diagnostic::{Diagnostic, DiagnosticCode};
    use njavac::span::Span;

    use super::{
        CompilerFindingAction, ExpectedRejectionControl, ExpectedRejectionEffects,
        ExpectedRejectionFailure, ExpectedRejectionOutcome, Tally, handle_expected_rejection,
        has_hard_findings, source_size, stop_after_hard_finding,
    };

    #[derive(Default)]
    struct RecordingEffects {
        reports: Vec<CompilerFindingAction>,
        diffs: u32,
        observations: u32,
        unsupported_dumps: u32,
    }

    impl ExpectedRejectionEffects for RecordingEffects {
        fn report(&mut self, action: &CompilerFindingAction) {
            self.reports.push(action.clone());
        }

        fn diff(&mut self) {
            self.diffs += 1;
        }

        fn observe(&mut self) {
            self.observations += 1;
        }

        fn dump_unsupported(&mut self) {
            self.unsupported_dumps += 1;
        }
    }

    #[test]
    fn source_size_counts_java_lines_and_unicode_scalars() {
        assert_eq!(source_size(""), (0, 0));
        let mixed = "lf\nbare-cr\rcrlf\r\nlast";
        assert_eq!(source_size(mixed), (4, mixed.chars().count()));
        let terminated = "lf\nbare-cr\rcrlf\r\n";
        assert_eq!(source_size(terminated), (3, terminated.chars().count()));
        assert_eq!(source_size("é\n"), (1, 2));
    }

    #[test]
    fn expected_rejection_tallies_are_single_terminal_outcomes() {
        let mut pass = Tally::default();
        pass.scheduled = 1;
        pass.record_expected_rejection(true);
        assert_eq!(pass.processed(), 1);
        assert_eq!(pass.expected_rejection_pass, 1);
        assert_eq!(pass.expected_rejection_failure, 0);
        assert_eq!(pass.generator_invalid, 0);
        assert_eq!(pass.scheduled_failures, 0);
        assert!(!has_hard_findings(&pass));

        let mut failure = Tally::default();
        failure.scheduled = 1;
        failure.record_expected_rejection(false);
        assert_eq!(failure.processed(), 1);
        assert_eq!(failure.expected_rejection_pass, 0);
        assert_eq!(failure.expected_rejection_failure, 1);
        assert_eq!(failure.generator_invalid, 0);
        assert_eq!(failure.scheduled_failures, 1);
        assert!(has_hard_findings(&failure));
    }

    #[test]
    fn every_existing_terminal_counter_contributes_once() {
        let counters = [
            Tally {
                exact: 1,
                ..Tally::default()
            },
            Tally {
                byte_divergent: 1,
                ..Tally::default()
            },
            Tally {
                generator_invalid: 1,
                ..Tally::default()
            },
            Tally {
                njavac_unsupported: 1,
                ..Tally::default()
            },
            Tally {
                njavac_syntax_error: 1,
                ..Tally::default()
            },
            Tally {
                njavac_internal_panic: 1,
                ..Tally::default()
            },
        ];
        assert!(counters.iter().all(|tally| tally.processed() == 1));
    }

    #[test]
    fn expected_rejection_actions_are_exclusive_and_stable() {
        let mut pass_tally = Tally::default();
        let mut pass_effects = RecordingEffects::default();
        assert_eq!(
            handle_expected_rejection(
                &ExpectedRejectionOutcome::Pass,
                false,
                &mut pass_tally,
                &mut pass_effects,
            ),
            ExpectedRejectionControl::Continue
        );
        assert_eq!(pass_tally.processed(), 1);
        assert_eq!(pass_tally.expected_rejection_pass, 1);
        assert_eq!(pass_tally.scheduled_failures, 0);
        assert!(pass_effects.reports.is_empty());
        assert_eq!(pass_effects.diffs, 0);
        assert_eq!(pass_effects.observations, 0);
        assert_eq!(pass_effects.unsupported_dumps, 0);

        let unsupported_mismatch = Diagnostic::error(
            DiagnosticCode::UnsupportedSemantic,
            Span::empty(0),
            "wrong code",
        );
        let syntax_mismatch = Diagnostic::error(
            DiagnosticCode::ParseError,
            Span::empty(0),
            "wrong syntax code",
        );
        let cases = [
            (
                ExpectedRejectionFailure::JavacAccepted {
                    expected: DiagnosticCode::SemanticError,
                },
                "scheduled-expected-rejection-javac-accepted",
                "actual: javac emitted a class",
            ),
            (
                ExpectedRejectionFailure::NjavacAccepted {
                    expected: DiagnosticCode::SemanticError,
                    byte_len: 17,
                },
                "scheduled-expected-rejection-njavac-accepted",
                "actual: njavac emitted a 17-byte class",
            ),
            (
                ExpectedRejectionFailure::DiagnosticMismatch {
                    expected: DiagnosticCode::SemanticError,
                    actual: unsupported_mismatch,
                },
                "scheduled-expected-rejection-diagnostic-mismatch",
                "actual: njavac returned NJS1001 (wrong code)",
            ),
            (
                ExpectedRejectionFailure::DiagnosticMismatch {
                    expected: DiagnosticCode::SemanticError,
                    actual: syntax_mismatch,
                },
                "scheduled-expected-rejection-diagnostic-mismatch",
                "actual: njavac returned NJP0001 (wrong syntax code)",
            ),
            (
                ExpectedRejectionFailure::InternalPanic {
                    expected: DiagnosticCode::SemanticError,
                    detail: "boom".to_string(),
                },
                "scheduled-expected-rejection-internal-panic",
                "actual: njavac panicked (boom)",
            ),
        ];

        for (failure, expected_kind, actual_detail) in cases {
            let mut tally = Tally::default();
            let mut effects = RecordingEffects::default();
            assert_eq!(
                handle_expected_rejection(
                    &ExpectedRejectionOutcome::Failure(failure),
                    false,
                    &mut tally,
                    &mut effects,
                ),
                ExpectedRejectionControl::Stop
            );
            assert_eq!(tally.processed(), 1);
            assert_eq!(tally.expected_rejection_failure, 1);
            assert_eq!(tally.scheduled_failures, 1);
            assert!(has_hard_findings(&tally));
            assert_eq!(effects.diffs, 0);
            assert_eq!(effects.observations, 0);
            assert_eq!(effects.unsupported_dumps, 0);
            let expected_detail =
                format!("expected: javac rejects and njavac returns NJS0001\n{actual_detail}");
            assert_eq!(
                effects.reports,
                vec![CompilerFindingAction {
                    kind: expected_kind,
                    detail: expected_detail,
                }]
            );
        }

        assert!(stop_after_hard_finding(false));
        assert!(!stop_after_hard_finding(true));

        let mut keep_going_tally = Tally::default();
        let mut keep_going_effects = RecordingEffects::default();
        assert_eq!(
            handle_expected_rejection(
                &ExpectedRejectionOutcome::Failure(ExpectedRejectionFailure::JavacAccepted {
                    expected: DiagnosticCode::SemanticError,
                }),
                true,
                &mut keep_going_tally,
                &mut keep_going_effects,
            ),
            ExpectedRejectionControl::Continue
        );
        assert_eq!(keep_going_effects.reports.len(), 1);
    }
}
