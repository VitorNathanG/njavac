use crate::Config;
use crate::generate::{Gen, Rng};
use crate::javac::{JavacWorker, derive_java, reset_dir, worker_src_path};
use crate::javac_tasks::{execute_cli_tasks, execute_worker_tasks, one_full_batch_task};
use crate::model::{CaseExpectation, Prog};
use crate::render::render;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkerDecision {
    Agree,
    AgreeReject,
    AgreeExpectedReject,
    Diverge(&'static str),
}

fn worker_decision(
    expectation: CaseExpectation,
    scheduled: bool,
    cli: Option<&[u8]>,
    worker: Option<&[u8]>,
) -> WorkerDecision {
    match expectation {
        CaseExpectation::RejectedWith(_) => match (cli, worker) {
            (None, None) => WorkerDecision::AgreeExpectedReject,
            (Some(_), Some(_)) => {
                WorkerDecision::Diverge("expected rejection, CLI and worker accepted")
            }
            (Some(_), None) => WorkerDecision::Diverge("CLI accepted, worker rejected"),
            (None, Some(_)) => WorkerDecision::Diverge("CLI rejected, worker accepted"),
        },
        CaseExpectation::Accepted => match (cli, worker) {
            (None, None) if scheduled => {
                WorkerDecision::Diverge("scheduled case rejected by CLI and worker")
            }
            (None, None) => WorkerDecision::AgreeReject,
            (Some(a), Some(b)) if a == b => WorkerDecision::Agree,
            (Some(_), Some(_)) => WorkerDecision::Diverge("bytes differ"),
            (Some(_), None) => WorkerDecision::Diverge("CLI accepted, worker rejected"),
            (None, Some(_)) => WorkerDecision::Diverge("CLI rejected, worker accepted"),
        },
    }
}

/// Prove the in-memory worker is byte-identical to the `javac` CLI over `count`
/// generated programs. The CLI remains the ground truth.
pub(crate) fn verify_worker(cfg: &Config) -> i32 {
    let scratch = std::env::temp_dir().join(format!("njavac-fuzz-verify-{}", cfg.seed));
    let src_dir = scratch.join("src");
    let cli_task_root = scratch.join("cli-tasks");
    reset_dir(&scratch);
    std::fs::create_dir_all(&src_dir).expect("create src dir");

    let worker_src = worker_src_path();
    let mut worker = JavacWorker::spawn(&derive_java(&cfg.javac), &worker_src);
    let mut g = Gen {
        rng: Rng::new(cfg.seed),
    };

    let mut agree = 0u64;
    let mut agree_reject = 0u64;
    let mut agree_expected_reject = 0u64;
    let mut diverge = 0u64;
    let mut dumped = 0u32;

    println!(
        "verify-worker: seed={} count={} — worker={} vs CLI={}",
        cfg.seed,
        cfg.count,
        worker_src.display(),
        cfg.javac
    );

    let mut n = 0u64;
    while n < cfg.count {
        let this = cfg.batch.min(cfg.count - n);
        let progs: Vec<Prog> = (0..this).map(|k| g.gen_prog(n + k)).collect();
        let sources: Vec<String> = progs.iter().map(render).collect();

        let mut source_paths = Vec::with_capacity(progs.len());
        for (p, s) in progs.iter().zip(&sources) {
            let path = src_dir.join(&p.name.java_file);
            std::fs::write(&path, s).expect("write source");
            source_paths.push(path);
        }

        let cli_units: Vec<(&str, &std::path::Path)> = progs
            .iter()
            .zip(&source_paths)
            .map(|(p, path)| (p.name.class.as_str(), path.as_path()))
            .collect();
        let worker_units: Vec<(&str, &str)> = progs
            .iter()
            .zip(&sources)
            .map(|(p, s)| (p.name.class.as_str(), s.as_str()))
            .collect();
        let tasks = one_full_batch_task(worker_units.len());
        let cli_result = execute_cli_tasks(&cfg.javac, &cli_task_root, &cli_units, &tasks);
        let _statuses = cli_result.statuses;
        let cli_classes = cli_result.classes;
        let wclasses = execute_worker_tasks(&mut worker, &worker_units, &tasks).classes;

        for (p, s) in progs.iter().zip(&sources) {
            let cli = cli_classes.get(&p.name.class);
            let wrk = wclasses.get(&p.name.class);
            let decision = worker_decision(
                p.kind.expectation(),
                p.kind.is_scheduled(),
                cli.map(Vec::as_slice),
                wrk.map(Vec::as_slice),
            );
            match decision {
                WorkerDecision::Agree => agree += 1,
                WorkerDecision::AgreeReject => agree_reject += 1,
                WorkerDecision::AgreeExpectedReject => agree_expected_reject += 1,
                WorkerDecision::Diverge(kind) => {
                    diverge += 1;
                    if dumped < 20 {
                        println!("  DIVERGENCE {}: {kind}", p.name.class);
                        let dir = cfg.out_dir.join("worker-mismatch");
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::fs::write(dir.join(&p.name.java_file), s);
                        if let Some(a) = cli {
                            let _ =
                                std::fs::write(dir.join(format!("{}.cli.class", p.name.class)), a);
                        }
                        if let Some(b) = wrk {
                            let _ = std::fs::write(
                                dir.join(format!("{}.worker.class", p.name.class)),
                                b,
                            );
                        }
                        dumped += 1;
                    }
                }
            }
        }
        n += this;
        println!(
            "  verify {n}/{}  agree={agree} agree-reject={agree_reject} agree-expected-reject={agree_expected_reject} diverge={diverge}",
            cfg.count
        );
    }

    println!(
        "\nverify-worker done: {} programs  agree={agree} agree-reject={agree_reject} agree-expected-reject={agree_expected_reject} diverge={diverge}",
        cfg.count
    );
    if diverge == 0 {
        println!("  \u{2713} worker is byte-identical to the javac CLI");
        0
    } else {
        println!(
            "  \u{2717} {diverge} divergence(s) — see {}/worker-mismatch/",
            cfg.out_dir.display()
        );
        1
    }
}

#[cfg(test)]
mod tests {
    use njavac::diagnostic::DiagnosticCode;

    use super::{CaseExpectation, WorkerDecision, worker_decision};

    const A: &[u8] = &[1, 2];
    const B: &[u8] = &[1, 3];

    #[test]
    fn random_worker_policy_preserves_rejection_telemetry() {
        assert_eq!(
            worker_decision(CaseExpectation::Accepted, false, None, None),
            WorkerDecision::AgreeReject
        );
        assert_eq!(
            worker_decision(CaseExpectation::Accepted, false, Some(A), Some(A)),
            WorkerDecision::Agree
        );
        assert!(matches!(
            worker_decision(CaseExpectation::Accepted, false, Some(A), Some(B)),
            WorkerDecision::Diverge(_)
        ));
        assert!(matches!(
            worker_decision(CaseExpectation::Accepted, false, Some(A), None),
            WorkerDecision::Diverge(_)
        ));
        assert!(matches!(
            worker_decision(CaseExpectation::Accepted, false, None, Some(A)),
            WorkerDecision::Diverge(_)
        ));
    }

    #[test]
    fn scheduled_accepted_worker_policy_requires_acceptance() {
        assert!(matches!(
            worker_decision(CaseExpectation::Accepted, true, None, None),
            WorkerDecision::Diverge(_)
        ));
        assert_eq!(
            worker_decision(CaseExpectation::Accepted, true, Some(A), Some(A)),
            WorkerDecision::Agree
        );
        assert!(matches!(
            worker_decision(CaseExpectation::Accepted, true, Some(A), Some(B)),
            WorkerDecision::Diverge(_)
        ));
        assert!(matches!(
            worker_decision(CaseExpectation::Accepted, true, Some(A), None),
            WorkerDecision::Diverge(_)
        ));
        assert!(matches!(
            worker_decision(CaseExpectation::Accepted, true, None, Some(A)),
            WorkerDecision::Diverge(_)
        ));
    }

    #[test]
    fn scheduled_rejection_worker_policy_rejects_any_class() {
        let expectation = CaseExpectation::RejectedWith(DiagnosticCode::SemanticError);
        assert_eq!(
            worker_decision(expectation, true, None, None),
            WorkerDecision::AgreeExpectedReject
        );
        for (cli, worker) in [
            (Some(A), Some(A)),
            (Some(A), Some(B)),
            (Some(A), None),
            (None, Some(A)),
        ] {
            assert!(matches!(
                worker_decision(expectation, true, cli, worker),
                WorkerDecision::Diverge(_)
            ));
        }
    }
}
