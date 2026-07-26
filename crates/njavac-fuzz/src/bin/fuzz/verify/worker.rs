use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::Config;
use crate::generate::{Gen, Rng};
use crate::javac::{JavacWorker, derive_java, reset_dir, worker_src_path};
use crate::javac_tasks::{execute_cli_tasks, execute_worker_tasks};
use crate::model::{CaseExpectation, Prog, javac_task_ranges};
use crate::render::render;

static NEXT_ISOLATION_TEMP: AtomicU64 = AtomicU64::new(0);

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
    cli_task_succeeded: bool,
    cli: Option<&[u8]>,
    worker: Option<&[u8]>,
) -> WorkerDecision {
    match expectation {
        CaseExpectation::RejectedWith(_) => match (cli_task_succeeded, cli, worker) {
            (false, None, None) => WorkerDecision::AgreeExpectedReject,
            (true, None, None) => WorkerDecision::Diverge(
                "expected rejection, CLI task succeeded without emitting a class",
            ),
            (_, Some(_), Some(_)) => {
                WorkerDecision::Diverge("expected rejection, CLI and worker accepted")
            }
            (_, Some(_), None) => WorkerDecision::Diverge("CLI accepted, worker rejected"),
            (_, None, Some(_)) => WorkerDecision::Diverge("CLI rejected, worker accepted"),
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

fn map_task_statuses_to_cases(
    tasks: &[Range<usize>],
    statuses: &[bool],
    case_count: usize,
) -> Result<Vec<bool>, String> {
    if statuses.len() != tasks.len() {
        return Err(format!(
            "{} task ranges but {} CLI statuses",
            tasks.len(),
            statuses.len()
        ));
    }

    let mut mapped = Vec::with_capacity(case_count);
    let mut cursor = 0;
    for (task_index, (task, status)) in tasks.iter().zip(statuses).enumerate() {
        if task.start >= task.end {
            return Err(format!("task {task_index} is empty or reversed: {task:?}"));
        }
        if task.start != cursor {
            return Err(format!(
                "task {task_index} starts at {}, expected {cursor}",
                task.start
            ));
        }
        if task.end > case_count {
            return Err(format!(
                "task {task_index} ends at {}, beyond case count {case_count}",
                task.end
            ));
        }
        mapped.extend(std::iter::repeat_n(*status, task.end - task.start));
        cursor = task.end;
    }
    if cursor != case_count {
        return Err(format!(
            "task ranges cover {cursor} cases, expected {case_count}"
        ));
    }
    Ok(mapped)
}

struct OwnedTempRoot {
    path: PathBuf,
}

impl OwnedTempRoot {
    fn create() -> Result<OwnedTempRoot, String> {
        const ATTEMPTS: usize = 64;
        for _ in 0..ATTEMPTS {
            let serial = NEXT_ISOLATION_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "njavac-fuzz-task-isolation-{}-{serial}",
                std::process::id()
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(OwnedTempRoot { path }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "cannot create task-isolation temporary root {}: {error}",
                        path.display()
                    ));
                }
            }
        }
        Err(format!(
            "cannot allocate task-isolation temporary root after {ATTEMPTS} attempts"
        ))
    }
}

impl Drop for OwnedTempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub(crate) fn verify_task_isolation(cfg: &Config) -> Result<(), String> {
    let temp = OwnedTempRoot::create()?;
    let src_dir = temp.path.join("src");
    let cli_task_root = temp.path.join("cli-tasks");
    std::fs::create_dir(&src_dir).map_err(|error| {
        format!(
            "cannot create task-isolation source directory {}: {error}",
            src_dir.display()
        )
    })?;

    let cases = [
        (
            "FuzzTaskAcceptedA",
            "FuzzTaskAcceptedA.java",
            "public class FuzzTaskAcceptedA {}\n",
            CaseExpectation::Accepted,
        ),
        (
            "FuzzTaskRejected",
            "FuzzTaskRejected.java",
            "public class FuzzTaskRejected { int value = true; }\n",
            CaseExpectation::RejectedWith(njavac::diagnostic::DiagnosticCode::SemanticError),
        ),
        (
            "FuzzTaskAcceptedB",
            "FuzzTaskAcceptedB.java",
            "public class FuzzTaskAcceptedB {}\n",
            CaseExpectation::Accepted,
        ),
    ];
    let tasks = javac_task_ranges(cases.iter().map(|case| case.3));
    if tasks != [0..1, 1..2, 2..3] {
        return Err(format!("unexpected task-isolation ranges: {tasks:?}"));
    }

    let mut source_paths = Vec::with_capacity(cases.len());
    for (_, java_file, source, _) in &cases {
        let path = src_dir.join(java_file);
        std::fs::write(&path, source).map_err(|error| {
            format!(
                "cannot write task-isolation source {}: {error}",
                path.display()
            )
        })?;
        source_paths.push(path);
    }
    let cli_units: Vec<(&str, &Path)> = cases
        .iter()
        .zip(&source_paths)
        .map(|(case, path)| (case.0, path.as_path()))
        .collect();
    let worker_units: Vec<(&str, &str)> = cases.iter().map(|case| (case.0, case.2)).collect();

    let cli_result = execute_cli_tasks(&cfg.javac, &cli_task_root, &cli_units, &tasks);
    if cli_result.statuses != [true, false, true] {
        return Err(format!(
            "unexpected task-isolation CLI statuses: {:?}",
            cli_result.statuses
        ));
    }
    let mapped_statuses = map_task_statuses_to_cases(&tasks, &cli_result.statuses, cases.len())?;
    if mapped_statuses != [true, false, true] {
        return Err(format!(
            "unexpected mapped task-isolation statuses: {mapped_statuses:?}"
        ));
    }

    let worker_src = worker_src_path();
    let mut worker = JavacWorker::spawn(&derive_java(&cfg.javac), &worker_src);
    let worker_classes = execute_worker_tasks(&mut worker, &worker_units, &tasks).classes;
    drop(worker);

    for index in [0, 2] {
        let name = cases[index].0;
        let cli = cli_result
            .classes
            .get(name)
            .ok_or_else(|| format!("CLI omitted accepted task-isolation class {name}"))?;
        let worker = worker_classes
            .get(name)
            .ok_or_else(|| format!("worker omitted accepted task-isolation class {name}"))?;
        if cli != worker {
            return Err(format!(
                "CLI and worker bytes differ for task-isolation class {name}"
            ));
        }
    }
    let rejected = cases[1].0;
    if cli_result.classes.contains_key(rejected) || worker_classes.contains_key(rejected) {
        return Err(format!(
            "rejection-expected task-isolation class {rejected} was emitted"
        ));
    }

    let decisions: Vec<WorkerDecision> = cases
        .iter()
        .enumerate()
        .map(|(index, case)| {
            worker_decision(
                case.3,
                true,
                mapped_statuses[index],
                cli_result.classes.get(case.0).map(Vec::as_slice),
                worker_classes.get(case.0).map(Vec::as_slice),
            )
        })
        .collect();
    let expected = [
        WorkerDecision::Agree,
        WorkerDecision::AgreeExpectedReject,
        WorkerDecision::Agree,
    ];
    if decisions != expected {
        return Err(format!(
            "unexpected task-isolation decisions: {decisions:?}"
        ));
    }

    Ok(())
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
        let tasks = javac_task_ranges(progs.iter().map(|p| p.kind.expectation()));
        let cli_result = execute_cli_tasks(&cfg.javac, &cli_task_root, &cli_units, &tasks);
        let mapped_statuses = map_task_statuses_to_cases(&tasks, &cli_result.statuses, progs.len())
            .unwrap_or_else(|detail| {
                panic!("fuzz: worker verification task-status mapping failed: {detail}")
            });
        let cli_classes = cli_result.classes;
        let wclasses = execute_worker_tasks(&mut worker, &worker_units, &tasks).classes;

        for (index, (p, s)) in progs.iter().zip(&sources).enumerate() {
            let cli = cli_classes.get(&p.name.class);
            let wrk = wclasses.get(&p.name.class);
            let decision = worker_decision(
                p.kind.expectation(),
                p.kind.is_scheduled(),
                mapped_statuses[index],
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
    use std::ops::Range;

    use njavac::diagnostic::DiagnosticCode;

    use super::{
        CaseExpectation, OwnedTempRoot, WorkerDecision, map_task_statuses_to_cases, worker_decision,
    };

    const A: &[u8] = &[1, 2];
    const B: &[u8] = &[1, 3];

    #[test]
    fn task_isolation_temp_root_allows_a_broad_artifact_ancestor() {
        let artifact_root = std::env::temp_dir();
        let path = {
            let temp = OwnedTempRoot::create().expect("allocate task-isolation temporary root");
            assert!(temp.path.starts_with(&artifact_root));
            temp.path.clone()
        };
        assert!(!path.exists());
    }

    #[test]
    fn random_worker_policy_preserves_rejection_telemetry() {
        for status in [false, true] {
            assert_eq!(
                worker_decision(CaseExpectation::Accepted, false, status, None, None),
                WorkerDecision::AgreeReject
            );
            assert_eq!(
                worker_decision(CaseExpectation::Accepted, false, status, Some(A), Some(A)),
                WorkerDecision::Agree
            );
            for (cli, worker) in [(Some(A), Some(B)), (Some(A), None), (None, Some(A))] {
                assert!(matches!(
                    worker_decision(CaseExpectation::Accepted, false, status, cli, worker),
                    WorkerDecision::Diverge(_)
                ));
            }
        }
    }

    #[test]
    fn scheduled_accepted_worker_policy_requires_acceptance() {
        for status in [false, true] {
            assert!(matches!(
                worker_decision(CaseExpectation::Accepted, true, status, None, None),
                WorkerDecision::Diverge(_)
            ));
            assert_eq!(
                worker_decision(CaseExpectation::Accepted, true, status, Some(A), Some(A)),
                WorkerDecision::Agree
            );
            for (cli, worker) in [(Some(A), Some(B)), (Some(A), None), (None, Some(A))] {
                assert!(matches!(
                    worker_decision(CaseExpectation::Accepted, true, status, cli, worker),
                    WorkerDecision::Diverge(_)
                ));
            }
        }
    }

    #[test]
    fn scheduled_rejection_worker_policy_rejects_any_class() {
        let expectation = CaseExpectation::RejectedWith(DiagnosticCode::SemanticError);
        for status in [false, true] {
            for (cli, worker) in [
                (None, None),
                (Some(A), None),
                (None, Some(A)),
                (Some(A), Some(A)),
            ] {
                let decision = worker_decision(expectation, true, status, cli, worker);
                if !status && cli.is_none() && worker.is_none() {
                    assert_eq!(decision, WorkerDecision::AgreeExpectedReject);
                } else {
                    assert!(matches!(decision, WorkerDecision::Diverge(_)));
                }
            }
        }
    }

    #[test]
    fn task_statuses_expand_over_ordered_ranges() {
        assert_eq!(map_task_statuses_to_cases(&[], &[], 0), Ok(vec![]));
        assert_eq!(
            map_task_statuses_to_cases(&[0..3], &[true], 3),
            Ok(vec![true, true, true])
        );
        assert_eq!(
            map_task_statuses_to_cases(&[0..1, 1..2, 2..3], &[true, false, true], 3),
            Ok(vec![true, false, true])
        );
        assert_eq!(
            map_task_statuses_to_cases(&[0..2, 2..3], &[false, true], 3),
            Ok(vec![false, false, true])
        );
    }

    #[test]
    fn malformed_task_status_mappings_are_rejected() {
        let malformed: Vec<(Vec<Range<usize>>, Vec<bool>, usize)> = vec![
            (vec![0..1], vec![], 1),
            (vec![], vec![true], 0),
            (vec![0..0], vec![true], 0),
            (vec![1..0], vec![true], 1),
            (vec![1..2], vec![true], 2),
            (vec![0..1, 2..3], vec![true, true], 3),
            (vec![0..2, 1..3], vec![true, true], 3),
            (vec![0..2, 0..1], vec![true, true], 2),
            (vec![0..4], vec![true], 3),
            (vec![0..2], vec![true], 3),
            (vec![], vec![], 1),
            (vec![0..1], vec![true], 0),
        ];
        for (tasks, statuses, count) in malformed {
            assert!(map_task_statuses_to_cases(&tasks, &statuses, count).is_err());
        }
    }
}
