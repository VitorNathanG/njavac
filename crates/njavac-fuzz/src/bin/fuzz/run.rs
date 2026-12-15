use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::Config;
use crate::coverage::{FeatureCounts, InteractionCoverage, REQUIRED_MINIMUM, scan};
use crate::evidence::{
    CandidateSnapshot, CaseEvidence, PublishError, ReferenceSnapshot, publication_failure_exit_code,
};
use crate::finding::{
    SigInfo, print_sig_breakdown, report_behavior_finding, report_byte_drift,
    report_compiler_finding,
};
use crate::generate::obligation::schedule as obligation_schedule;
use crate::generate::{Gen, Rng};
use crate::javac::{JavacWorker, derive_java, worker_src_path};
use crate::javac_tasks::execute_worker_tasks;
use crate::model::{Prog, javac_task_ranges};
use crate::obligation::{
    InteractionCategory, ObligationRequest, interaction_keys, schedule_fingerprint,
};
use crate::observe::{ObserveWorker, observer_src_path};
use crate::oracle::{
    ByteOutcome, ExpectedUnsupportedFailure, ExpectedUnsupportedOutcome, ReferenceNegativeFailure,
    ReferenceNegativeOutcome, classify, njavac_compile,
};
use crate::render::{java_line_count, render};
use crate::signature::{behavior_signature, structural_signature};
use crate::validate::validate;

#[derive(Default)]
struct Tally {
    scheduled: u64,
    semantic_obligations: u64,
    scheduled_failures: u64,
    random_boundaries: [u64; 5],
    exact: u64,
    byte_divergent: u64,
    behavior_match: u64,
    current_reference_rejected: u64,
    current_unsupported: u64,
    njavac_syntax_error: u64,
    njavac_internal_panic: u64,
    expected_unsupported_pass: u64,
    expected_unsupported_failure: u64,
    reference_negative_pass: u64,
    reference_negative_failure: u64,
    findings: u64,
    lines: u64,
    characters: u64,
    javac_time: Duration,
    njavac_time: Duration,
    observer_time: Duration,
    features: FeatureCounts,
    interactions: InteractionCoverage,
}

impl Tally {
    fn processed(&self) -> u64 {
        self.exact
            + self.byte_divergent
            + self.current_reference_rejected
            + self.current_unsupported
            + self.njavac_syntax_error
            + self.njavac_internal_panic
            + self.expected_unsupported_pass
            + self.expected_unsupported_failure
            + self.reference_negative_pass
            + self.reference_negative_failure
    }

    fn record_expected_unsupported(&mut self, passed: bool) {
        if passed {
            self.expected_unsupported_pass += 1;
        } else {
            self.expected_unsupported_failure += 1;
            self.scheduled_failures += 1;
        }
    }

    fn record_reference_negative(&mut self, passed: bool) {
        if passed {
            self.reference_negative_pass += 1;
        } else {
            self.reference_negative_failure += 1;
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
}

impl CaseActions {
    fn none() -> Self {
        Self { report: None }
    }
}

fn expected_unsupported_actions(failure: Option<&ExpectedUnsupportedFailure>) -> CaseActions {
    let Some(failure) = failure else {
        return CaseActions::none();
    };
    let (kind, detail) = match failure {
        ExpectedUnsupportedFailure::ReferenceRejected { expected } => (
            "scheduled-expected-unsupported-javac-rejected",
            format!(
                "expected: javac accepts and njavac returns {expected}\nactual: javac rejected the source"
            ),
        ),
        ExpectedUnsupportedFailure::NjavacAccepted { expected, byte_len } => (
            "scheduled-expected-unsupported-njavac-accepted",
            format!(
                "expected: javac accepts and njavac returns {expected}\nactual: njavac emitted a {byte_len}-byte class"
            ),
        ),
        ExpectedUnsupportedFailure::DiagnosticMismatch { expected, actual } => (
            "scheduled-expected-unsupported-diagnostic-mismatch",
            format!(
                "expected: javac accepts and njavac returns {expected}\nactual: njavac returned {} ({})",
                actual.code, actual.message
            ),
        ),
        ExpectedUnsupportedFailure::InternalPanic { expected, detail } => (
            "scheduled-expected-unsupported-internal-panic",
            format!(
                "expected: javac accepts and njavac returns {expected}\nactual: njavac panicked ({detail})"
            ),
        ),
    };
    CaseActions {
        report: Some(CompilerFindingAction { kind, detail }),
    }
}

fn reference_negative_actions(failure: Option<&ReferenceNegativeFailure>) -> CaseActions {
    let Some(failure) = failure else {
        return CaseActions::none();
    };
    let (kind, detail) = match failure {
        ReferenceNegativeFailure::JavacAccepted { expected } => (
            "scheduled-reference-negative-javac-accepted",
            format!(
                "expected: javac rejects and njavac returns {expected}\nactual: javac emitted a class"
            ),
        ),
        ReferenceNegativeFailure::NjavacAccepted { expected, byte_len } => (
            "scheduled-reference-negative-njavac-accepted",
            format!(
                "expected: javac rejects and njavac returns {expected}\nactual: njavac emitted a {byte_len}-byte class"
            ),
        ),
        ReferenceNegativeFailure::DiagnosticMismatch { expected, actual } => (
            "scheduled-reference-negative-diagnostic-mismatch",
            format!(
                "expected: javac rejects and njavac returns {expected}\nactual: njavac returned {} ({})",
                actual.code, actual.message
            ),
        ),
        ReferenceNegativeFailure::InternalPanic { expected, detail } => (
            "scheduled-reference-negative-internal-panic",
            format!(
                "expected: javac rejects and njavac returns {expected}\nactual: njavac panicked ({detail})"
            ),
        ),
    };
    CaseActions {
        report: Some(CompilerFindingAction { kind, detail }),
    }
}

fn stop_after_hard_finding(keep_going: bool) -> bool {
    !keep_going
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PolicyControl {
    Continue,
    Stop,
}

trait PolicyEffects {
    fn report(&mut self, action: &CompilerFindingAction);
}

struct ProductionPolicyEffects<'a> {
    case: &'a CaseEvidence<'a>,
}

impl PolicyEffects for ProductionPolicyEffects<'_> {
    fn report(&mut self, action: &CompilerFindingAction) {
        publish_or_exit(
            report_compiler_finding(self.case, action.kind, &action.detail),
            "compiler finding",
        );
    }
}

fn handle_expected_unsupported<E: PolicyEffects>(
    outcome: &ExpectedUnsupportedOutcome,
    keep_going: bool,
    tally: &mut Tally,
    effects: &mut E,
) -> PolicyControl {
    let failure = match outcome {
        ExpectedUnsupportedOutcome::Pass => {
            tally.record_expected_unsupported(true);
            None
        }
        ExpectedUnsupportedOutcome::Failure(failure) => {
            tally.record_expected_unsupported(false);
            Some(failure)
        }
    };
    let actions = expected_unsupported_actions(failure);
    if let Some(report) = &actions.report {
        effects.report(report);
    }
    if failure.is_some() && stop_after_hard_finding(keep_going) {
        PolicyControl::Stop
    } else {
        PolicyControl::Continue
    }
}

fn handle_reference_negative<E: PolicyEffects>(
    outcome: &ReferenceNegativeOutcome,
    keep_going: bool,
    tally: &mut Tally,
    effects: &mut E,
) -> PolicyControl {
    let failure = match outcome {
        ReferenceNegativeOutcome::Pass => {
            tally.record_reference_negative(true);
            None
        }
        ReferenceNegativeOutcome::Failure(failure) => {
            tally.record_reference_negative(false);
            Some(failure)
        }
    };
    let actions = reference_negative_actions(failure);
    if let Some(report) = &actions.report {
        effects.report(report);
    }
    if failure.is_some() && stop_after_hard_finding(keep_going) {
        PolicyControl::Stop
    } else {
        PolicyControl::Continue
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
    let mut worker = JavacWorker::spawn(&java, &worker_src).unwrap_or_else(|error| {
        eprintln!("fuzz: reference infrastructure failure: {error}");
        std::process::exit(2);
    });
    let mut observer: Option<ObserveWorker> = None;
    let mut g = Gen {
        rng: Rng::new(cfg.seed),
    };
    let mut tally = Tally::default();
    let mut byte_sigs: HashMap<String, SigInfo> = HashMap::new();
    let mut byte_artifact_sigs: HashSet<String> = HashSet::new();
    let mut behavior_sigs: HashMap<String, SigInfo> = HashMap::new();
    let semantic_schedule = if cfg.verify_semantic {
        obligation_schedule()
    } else {
        Vec::new()
    };
    let semantic_key_fingerprint = schedule_fingerprint(&interaction_keys());
    let random_count = if cfg.verify_semantic { 0 } else { cfg.count };
    let total_cases = random_count + semantic_schedule.len() as u64;

    println!(
        "fuzz: seed={} random-index-count={} semantic-witnesses={} total-compiler-cases={} batch={} javac-worker={} observer={} (lazy)",
        cfg.seed,
        random_count,
        semantic_schedule.len(),
        total_cases,
        cfg.batch,
        worker_src.display(),
        observer_src.display(),
    );
    if !cfg.verify_semantic {
        println!(
            "  reproduce this exact random run with: make fuzz SEED={}",
            cfg.seed
        );
    }

    // Generate every outer batch completely before either compiler sees it. The
    // shared RNG stream therefore remains independent of compiler outcomes; case
    // policies subsequently partition the reference javac tasks.
    let mut n: u64 = 0;
    while n < total_cases {
        let (this, progs, requests): (u64, Vec<Prog>, Vec<Option<ObligationRequest>>) =
            if n < random_count {
                let this = cfg.batch.min(random_count - n);
                (
                    this,
                    (0..this).map(|k| g.gen_prog(n + k)).collect(),
                    vec![None; this as usize],
                )
            } else {
                let offset = (n - random_count) as usize;
                let this = (cfg.batch as usize).min(semantic_schedule.len() - offset);
                let witnesses = &semantic_schedule[offset..offset + this];
                (
                    this as u64,
                    witnesses
                        .iter()
                        .map(|witness| witness.prog.clone())
                        .collect(),
                    witnesses
                        .iter()
                        .map(|witness| Some(witness.request))
                        .collect(),
                )
            };
        for (batch_index, (prog, request)) in progs.iter().zip(&requests).enumerate() {
            if let Err(error) = validate(prog) {
                eprintln!(
                    "fuzz: generator model validation failure at case {} ({}): {error}",
                    n + batch_index as u64,
                    prog.name.class,
                );
                std::process::exit(2);
            }
            if let Some(request) = request {
                tally.interactions.record_request_and_model(*request, prog);
            }
        }
        let sources: Vec<String> = progs.iter().map(render).collect();

        let units: Vec<(&str, &str)> = progs
            .iter()
            .zip(&sources)
            .map(|(p, s)| (p.name.class.as_str(), s.as_str()))
            .collect();
        let tasks = reference_task_ranges(&progs, cfg.verify_generator || cfg.verify_semantic);
        let output = execute_worker_tasks(&mut worker, &units, &tasks);
        if let Some(error) = output.infrastructure_failure() {
            eprintln!(
                "fuzz: reference infrastructure failure before classifying batch {n}..{}: {error}",
                n + this
            );
            std::process::exit(2);
        }
        tally.javac_time += output.compile_time;
        let classes = output.classes;

        for (batch_index, ((p, s), request)) in
            progs.iter().zip(&sources).zip(&requests).enumerate()
        {
            tally.features.merge(&scan(p));
            if p.kind.is_scheduled() {
                tally.scheduled += 1;
            }
            if request.is_some() {
                tally.semantic_obligations += 1;
            }
            if let Some(family) = p.random_boundary {
                tally.random_boundaries[family.index()] += 1;
            }
            let (lines, characters) = source_size(s);
            tally.lines += lines as u64;
            tally.characters += characters as u64;
            let want = classes.get(&p.name.class);
            let t_njavac = Instant::now();
            let got = njavac_compile(s, &p.name.source_arg);
            tally.njavac_time += t_njavac.elapsed();
            let case = CaseEvidence {
                cfg,
                prog: p,
                source: s,
                case_index: n + batch_index as u64,
                reference: ReferenceSnapshot::new(want.map(Vec::as_slice)),
                candidate: CandidateSnapshot::from_outcome(&got),
            };
            let outcome = classify(p.policy(), want.map(Vec::as_slice), got);
            if let Some(request) = request {
                tally.interactions.record_outcome(
                    *request,
                    want.is_some(),
                    matches!(&outcome, ByteOutcome::Identical),
                );
            }
            match outcome {
                ByteOutcome::CurrentReferenceRejected => {
                    tally.current_reference_rejected += 1;
                    tally.scheduled_failures += u64::from(p.kind.is_scheduled());
                    let label = p
                        .random_boundary
                        .map(|family| family.label())
                        .unwrap_or_else(|| p.kind.label());
                    publish_or_exit(
                        report_compiler_finding(
                            &case,
                            "current-acceptance-javac-rejected",
                            &format!(
                                "CurrentAcceptance {label} case requires javac to emit the named class"
                            ),
                        ),
                        "compiler finding",
                    );
                    if !cfg.keep_going {
                        finish_and_exit(&tally, cfg, &byte_sigs, &behavior_sigs);
                    }
                }
                ByteOutcome::CurrentUnsupported(diagnostic) => {
                    tally.current_unsupported += 1;
                    tally.scheduled_failures += u64::from(p.kind.is_scheduled());
                    let label = p
                        .random_boundary
                        .map(|family| family.label())
                        .unwrap_or_else(|| p.kind.label());
                    publish_or_exit(
                        report_compiler_finding(
                            &case,
                            "current-acceptance-unsupported",
                            &format!(
                                "CurrentAcceptance {label} case was refused:\n{}",
                                diagnostic.render(&p.name.source_arg, s)
                            ),
                        ),
                        "compiler finding",
                    );
                    if !cfg.keep_going {
                        finish_and_exit(&tally, cfg, &byte_sigs, &behavior_sigs);
                    }
                }
                ByteOutcome::NjavacSyntaxError(diagnostic) => {
                    tally.njavac_syntax_error += 1;
                    publish_or_exit(
                        report_compiler_finding(
                            &case,
                            "syntax-error",
                            &diagnostic.render(&p.name.source_arg, s),
                        ),
                        "compiler finding",
                    );
                    if !cfg.keep_going {
                        finish_and_exit(&tally, cfg, &byte_sigs, &behavior_sigs);
                    }
                }
                ByteOutcome::NjavacInternalPanic(detail) => {
                    tally.njavac_internal_panic += 1;
                    publish_or_exit(
                        report_compiler_finding(&case, "internal-panic", &detail),
                        "compiler finding",
                    );
                    if !cfg.keep_going {
                        finish_and_exit(&tally, cfg, &byte_sigs, &behavior_sigs);
                    }
                }
                ByteOutcome::Identical => tally.exact += 1,
                ByteOutcome::Divergent {
                    javac: a,
                    njavac: b,
                } => {
                    tally.byte_divergent += 1;
                    let rep = njavac_classdump::diff_report(a, &b);
                    let sig = structural_signature(rep.as_deref());
                    let first_byte = !byte_sigs.contains_key(&sig);
                    let info = byte_sigs.entry(sig.clone()).or_insert_with(|| SigInfo {
                        count: 0,
                        example: p.name.class.clone(),
                    });
                    info.count += 1;
                    if observer.is_none() {
                        observer = Some(ObserveWorker::spawn(&java, &observer_src).unwrap_or_else(
                            |error| {
                                eprintln!("fuzz: observer infrastructure failure: {error}");
                                std::process::exit(2);
                            },
                        ));
                    }
                    let t_observer = Instant::now();
                    let observations = observer
                        .as_mut()
                        .expect("observer initialized")
                        .observe_pair(&p.name.class, a, &b)
                        .unwrap_or_else(|error| {
                            eprintln!("fuzz: observer infrastructure failure: {error}");
                            std::process::exit(2);
                        });
                    tally.observer_time += t_observer.elapsed();
                    let behavior_sig = behavior_signature(&observations);
                    if observations.is_conclusive_match() {
                        tally.behavior_match += 1;
                        if first_byte {
                            println!(
                                "\nBYTE DIVERGENCE [{sig}] behavior matches: {} ({} vs {} bytes)",
                                p.name.class,
                                a.len(),
                                b.len(),
                            );
                        }
                        if byte_artifact_sigs.insert(sig) {
                            publish_or_exit(
                                report_byte_drift(
                                    &case,
                                    rep.as_deref(),
                                    &observations,
                                    &structural_signature(rep.as_deref()),
                                    &behavior_sig,
                                ),
                                "byte-drift representative",
                            );
                        }
                        continue;
                    }

                    tally.findings += 1;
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
                    }
                    publish_or_exit(
                        report_behavior_finding(
                            &case,
                            rep.as_deref(),
                            &observations,
                            &sig,
                            &behavior_sig,
                        ),
                        "behavioral finding",
                    );
                    if !cfg.keep_going {
                        finish_and_exit(&tally, cfg, &byte_sigs, &behavior_sigs);
                    }
                }
                ByteOutcome::ExpectedUnsupported(outcome) => {
                    debug_assert!(p.kind.is_scheduled());
                    let mut effects = ProductionPolicyEffects { case: &case };
                    if handle_expected_unsupported(
                        &outcome,
                        cfg.keep_going,
                        &mut tally,
                        &mut effects,
                    ) == PolicyControl::Stop
                    {
                        finish_and_exit(&tally, cfg, &byte_sigs, &behavior_sigs);
                    }
                }
                ByteOutcome::ReferenceNegative(outcome) => {
                    debug_assert!(p.kind.is_scheduled());
                    let mut effects = ProductionPolicyEffects { case: &case };
                    if handle_reference_negative(&outcome, cfg.keep_going, &mut tally, &mut effects)
                        == PolicyControl::Stop
                    {
                        finish_and_exit(&tally, cfg, &byte_sigs, &behavior_sigs);
                    }
                }
            }
        }

        n += this;
        println!(
            "  progress random-index-cases={}/{} semantic-witnesses={}/{} total-compiler-cases={n}/{total_cases} scheduled={} current-javac-rejected={} current-unsupported={} expected-unsupported-pass={} expected-unsupported-fail={} reference-negative-pass={} reference-negative-fail={} exact={} behavior-match={} byte-divergent={} njavac-syntax-error={} njavac-internal-panic={} behavioral-findings={} lines={}",
            n.min(random_count),
            random_count,
            n.saturating_sub(random_count),
            semantic_schedule.len(),
            tally.scheduled,
            tally.current_reference_rejected,
            tally.current_unsupported,
            tally.expected_unsupported_pass,
            tally.expected_unsupported_failure,
            tally.reference_negative_pass,
            tally.reference_negative_failure,
            tally.exact,
            tally.behavior_match,
            tally.byte_divergent,
            tally.njavac_syntax_error,
            tally.njavac_internal_panic,
            tally.findings,
            tally.lines
        );
    }

    summary(&tally, cfg);
    print_sig_breakdown("byte-divergence", &byte_sigs);
    print_sig_breakdown("behavior-finding", &behavior_sigs);
    let gate_failures = verification_failures(cfg, &tally, &semantic_key_fingerprint);
    let gate_failed = !gate_failures.is_empty();
    if cfg.verify_generator {
        print_generator_gate_result(&tally, &gate_failures);
    }
    if cfg.verify_semantic {
        print_semantic_gate_result(&tally, &semantic_key_fingerprint, &gate_failures);
    }
    std::process::exit(if has_hard_findings(&tally) || gate_failed {
        1
    } else {
        0
    });
}

fn reference_task_ranges(progs: &[Prog], isolate_random: bool) -> Vec<std::ops::Range<usize>> {
    if isolate_random {
        (0..progs.len()).map(|index| index..index + 1).collect()
    } else {
        javac_task_ranges(progs.iter().map(Prog::javac_task_case))
    }
}

fn summary(t: &Tally, cfg: &Config) {
    debug_assert_eq!(t.byte_divergent, t.behavior_match + t.findings);
    let processed = t.processed();
    let random_processed = processed.saturating_sub(t.semantic_obligations);
    let semantic_expected = if cfg.verify_semantic {
        interaction_keys().len() as u64 * 2
    } else {
        0
    };
    let random_expected = if cfg.verify_semantic { 0 } else { cfg.count };
    let total_expected = random_expected + semantic_expected;
    println!(
        "\nfuzz done: random-index-cases={random_processed}/{} semantic-witnesses={}/{} total-compiler-cases={processed}/{total_expected} scheduled={} random-boundaries=[wide-local={}, ldc-width={}, modified-utf8={}, source-line={}, code-length={}] current-javac-rejected={} current-unsupported={} expected-unsupported-pass={} expected-unsupported-fail={} reference-negative-pass={} reference-negative-fail={} exact={} behavior-match={} byte-divergent={} njavac-syntax-error={} njavac-internal-panic={} behavioral-findings={}  ({} lines, {} chars compiled)",
        random_expected,
        t.semantic_obligations,
        semantic_expected,
        t.scheduled,
        t.random_boundaries[0],
        t.random_boundaries[1],
        t.random_boundaries[2],
        t.random_boundaries[3],
        t.random_boundaries[4],
        t.current_reference_rejected,
        t.current_unsupported,
        t.expected_unsupported_pass,
        t.expected_unsupported_failure,
        t.reference_negative_pass,
        t.reference_negative_failure,
        t.exact,
        t.behavior_match,
        t.byte_divergent,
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
        println!("  -> {} behavioral finding(s)", t.findings);
    }
    if t.scheduled_failures > 0 {
        println!(
            "  -> {} scheduled coverage failure(s)",
            t.scheduled_failures
        );
    }
    let current_acceptance_failures = t.current_reference_rejected + t.current_unsupported;
    if current_acceptance_failures > 0 {
        println!("  -> {current_acceptance_failures} CurrentAcceptance failure(s)");
    }
    let compiler_findings = t.njavac_syntax_error + t.njavac_internal_panic;
    if compiler_findings > 0 {
        println!("  -> {compiler_findings} compiler finding(s)");
    }
    if t.byte_divergent > 0 {
        println!(
            "  observer time: {:.3}s across {} byte-divergent program(s)",
            t.observer_time.as_secs_f64(),
            t.byte_divergent,
        );
    }
    if !cfg.verify_semantic {
        println!("\nrandom feature occurrences (stable order):");
        for (feature, count) in t.features.iter() {
            println!("  {count:>8}  {}", feature.label());
        }
    }
    if cfg.verify_semantic {
        print_interaction_summary(&t.interactions);
    }
}

fn verification_failures(cfg: &Config, tally: &Tally, actual_fingerprint: &str) -> Vec<String> {
    if cfg.verify_generator {
        return if tally.features.missing_requirements().is_empty() {
            Vec::new()
        } else {
            vec!["legacy random feature requirements are incomplete".to_string()]
        };
    }
    if !cfg.verify_semantic {
        return Vec::new();
    }
    let mut failures = tally.interactions.failures();
    let expected_name = std::env::var("FUZZ_SEMANTIC_SCHEDULE")
        .unwrap_or_else(|_| "accepted-semantic-core".to_string());
    if expected_name != "accepted-semantic-core" {
        failures.push(format!(
            "semantic schedule is accepted-semantic-core, gate requires {expected_name}"
        ));
    }
    let expected_key_count =
        std::env::var("FUZZ_SEMANTIC_KEY_COUNT").unwrap_or_else(|_| "1248".to_string());
    if interaction_keys().len().to_string() != expected_key_count {
        failures.push(format!(
            "semantic key count is {}, gate requires {expected_key_count}",
            interaction_keys().len(),
        ));
    }
    let expected_witness_count =
        std::env::var("FUZZ_SEMANTIC_WITNESS_COUNT").unwrap_or_else(|_| "2496".to_string());
    if tally.semantic_obligations.to_string() != expected_witness_count {
        failures.push(format!(
            "semantic witness count is {}, gate requires {expected_witness_count}",
            tally.semantic_obligations,
        ));
    }
    let expected_fingerprint = std::env::var("FUZZ_SEMANTIC_FINGERPRINT")
        .unwrap_or_else(|_| crate::obligation::EXPECTED_SCHEDULE_FINGERPRINT.to_string());
    if actual_fingerprint != expected_fingerprint {
        failures.push(format!(
            "semantic fingerprint is {actual_fingerprint}, gate requires {expected_fingerprint}",
        ));
    }
    failures
}

fn print_generator_gate_result(tally: &Tally, failures: &[String]) {
    println!(
        "\ngenerator verify: current-javac-rejected={} current-unsupported={} required-minimum={REQUIRED_MINIMUM}",
        tally.current_reference_rejected, tally.current_unsupported,
    );
    for (feature, count) in tally.features.missing_requirements() {
        println!(
            "  MISSING {}: observed {count}, require {REQUIRED_MINIMUM}",
            feature.label()
        );
    }
    for failure in failures {
        println!("  GENERATOR FAILURE: {failure}");
    }
    let failed = !failures.is_empty();
    println!("generator verify: {}", if failed { "FAIL" } else { "PASS" });
}

fn print_semantic_gate_result(tally: &Tally, semantic_fingerprint: &str, failures: &[String]) {
    println!(
        "\nsemantic verify: keys={} witnesses={} fingerprint={semantic_fingerprint}",
        interaction_keys().len(),
        tally.semantic_obligations,
    );
    for failure in failures {
        println!("  SEMANTIC FAILURE: {failure}");
    }
    println!(
        "semantic verify: {}",
        if failures.is_empty() { "PASS" } else { "FAIL" }
    );
}

fn print_interaction_summary(coverage: &InteractionCoverage) {
    println!("\nsemantic interaction coverage (stable order):");
    println!(
        "  category                 keys  passing  requested  modeled  javac-accepted  candidate-exact"
    );
    for category in InteractionCategory::ALL {
        let totals = coverage.totals(Some(category));
        println!(
            "  {:<24} {:>4}  {:>7}  {:>9}  {:>7}  {:>14}  {:>15}",
            category.label(),
            totals.keys,
            totals.passing_rows,
            totals.requested,
            totals.modeled,
            totals.reference_accepted,
            totals.candidate_exact,
        );
    }
    let totals = coverage.totals(None);
    println!(
        "  {:<24} {:>4}  {:>7}  {:>9}  {:>7}  {:>14}  {:>15}",
        "total",
        totals.keys,
        totals.passing_rows,
        totals.requested,
        totals.modeled,
        totals.reference_accepted,
        totals.candidate_exact,
    );
}

fn has_hard_findings(t: &Tally) -> bool {
    t.scheduled_failures > 0
        || t.current_reference_rejected > 0
        || t.current_unsupported > 0
        || t.expected_unsupported_failure > 0
        || t.reference_negative_failure > 0
        || t.findings > 0
        || t.njavac_syntax_error > 0
        || t.njavac_internal_panic > 0
}

fn publish_or_exit(result: Result<std::path::PathBuf, PublishError>, kind: &str) {
    match result {
        Ok(path) => println!("  wrote {kind} bundle to {}", path.display()),
        Err(error) => {
            eprintln!("fuzz: artifact publication infrastructure failure: {error}");
            std::process::exit(publication_failure_exit_code(&Err::<(), _>(error)));
        }
    }
}

fn finish_and_exit(
    tally: &Tally,
    cfg: &Config,
    byte_sigs: &HashMap<String, SigInfo>,
    behavior_sigs: &HashMap<String, SigInfo>,
) -> ! {
    summary(tally, cfg);
    print_sig_breakdown("byte-divergence", byte_sigs);
    print_sig_breakdown("behavior-finding", behavior_sigs);
    std::process::exit(1);
}

fn source_size(source: &str) -> (usize, usize) {
    (java_line_count(source), source.chars().count())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use njavac::diagnostic::{Diagnostic, DiagnosticCode};
    use njavac::span::Span;

    use super::*;
    use crate::coverage::{Feature, FeatureCounts};
    use crate::model::{CaseKind, Prog, ident};

    #[derive(Default)]
    struct RecordingEffects {
        reports: Vec<CompilerFindingAction>,
    }

    impl PolicyEffects for RecordingEffects {
        fn report(&mut self, action: &CompilerFindingAction) {
            self.reports.push(action.clone());
        }
    }

    fn config(verify_generator: bool, verify_semantic: bool) -> Config {
        Config {
            seed: 0,
            seed_set: true,
            count: 1,
            batch: 1,
            javac: String::new(),
            out_dir: PathBuf::new(),
            keep_going: verify_generator || verify_semantic,
            dump_sources: false,
            selftest: false,
            verify_worker: false,
            verify_observer: false,
            verify_generator,
            verify_semantic,
            verify_seed_windows: false,
            census_seeds: Vec::new(),
        }
    }

    #[test]
    fn generator_gate_adds_coverage_while_current_policy_is_always_hard() {
        let mut tally = Tally {
            current_reference_rejected: 1,
            ..Tally::default()
        };
        assert!(has_hard_findings(&tally));
        assert!(verification_failures(&config(false, false), &tally, "").is_empty());
        assert!(
            !verification_failures(
                &config(true, false),
                &tally,
                &schedule_fingerprint(&interaction_keys())
            )
            .is_empty()
        );

        let mut complete = FeatureCounts::default();
        for feature in Feature::ALL {
            complete.record(feature);
            complete.record(feature);
        }
        tally.features = complete;
        assert!(verification_failures(&config(true, false), &tally, "").is_empty());
        // Semantic rows are checked only by their dedicated gate.
        assert!(
            !verification_failures(
                &config(false, true),
                &tally,
                &schedule_fingerprint(&interaction_keys())
            )
            .is_empty()
        );
    }

    #[test]
    fn generator_verification_partitions_every_case_as_a_singleton() {
        let progs: Vec<_> = (0..4)
            .map(|index| Prog::new(ident(index), CaseKind::Random, Vec::new(), Vec::new()))
            .collect();
        assert_eq!(
            reference_task_ranges(&progs, true),
            [0..1, 1..2, 2..3, 3..4]
        );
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
    fn every_terminal_counter_contributes_once() {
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
                current_reference_rejected: 1,
                ..Tally::default()
            },
            Tally {
                current_unsupported: 1,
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
            Tally {
                expected_unsupported_pass: 1,
                ..Tally::default()
            },
            Tally {
                reference_negative_pass: 1,
                ..Tally::default()
            },
        ];
        assert!(counters.iter().all(|tally| tally.processed() == 1));
    }

    #[test]
    fn policy_passes_and_failures_have_distinct_tallies_and_actions() {
        let mut tally = Tally::default();
        let mut effects = RecordingEffects::default();
        assert_eq!(
            handle_expected_unsupported(
                &ExpectedUnsupportedOutcome::Pass,
                false,
                &mut tally,
                &mut effects,
            ),
            PolicyControl::Continue
        );
        assert_eq!(tally.expected_unsupported_pass, 1);
        assert!(effects.reports.is_empty());

        let failure = ExpectedUnsupportedFailure::ReferenceRejected {
            expected: DiagnosticCode::UnsupportedSyntax,
        };
        assert_eq!(
            handle_expected_unsupported(
                &ExpectedUnsupportedOutcome::Failure(failure),
                false,
                &mut tally,
                &mut effects,
            ),
            PolicyControl::Stop
        );
        assert_eq!(tally.expected_unsupported_failure, 1);
        assert_eq!(tally.scheduled_failures, 1);
        assert_eq!(
            effects.reports[0].kind,
            "scheduled-expected-unsupported-javac-rejected"
        );

        let mismatch = Diagnostic::error(
            DiagnosticCode::UnsupportedSemantic,
            Span::empty(0),
            "wrong code",
        );
        assert_eq!(
            handle_reference_negative(
                &ReferenceNegativeOutcome::Failure(ReferenceNegativeFailure::DiagnosticMismatch {
                    expected: DiagnosticCode::SemanticError,
                    actual: mismatch,
                },),
                true,
                &mut tally,
                &mut effects,
            ),
            PolicyControl::Continue
        );
        assert_eq!(tally.reference_negative_failure, 1);
        assert_eq!(tally.scheduled_failures, 2);
        assert_eq!(
            effects.reports[1].kind,
            "scheduled-reference-negative-diagnostic-mismatch"
        );
        assert!(has_hard_findings(&tally));
        assert!(stop_after_hard_finding(false));
        assert!(!stop_after_hard_finding(true));
    }
}
