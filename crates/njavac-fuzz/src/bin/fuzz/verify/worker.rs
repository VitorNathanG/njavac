use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::Config;
use crate::generate::{Gen, Rng};
use crate::javac::{JavacWorker, derive_java, reset_dir, worker_src_path};
use crate::javac_tasks::{JavacTaskStatus, execute_cli_tasks, execute_worker_tasks};
use crate::model::{CasePolicy, JavacTaskCase, Prog, javac_task_ranges};
use crate::render::render;

static NEXT_ISOLATION_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkerDecision {
    Agree,
    AgreeReferenceNegative,
    Diverge(&'static str),
}

fn worker_decision(
    policy: CasePolicy,
    cli_status: &JavacTaskStatus,
    worker_status: &JavacTaskStatus,
    cli: Option<&[u8]>,
    worker: Option<&[u8]>,
) -> WorkerDecision {
    if matches!(cli_status, JavacTaskStatus::InfrastructureFailure(_))
        || matches!(worker_status, JavacTaskStatus::InfrastructureFailure(_))
    {
        return WorkerDecision::Diverge("infrastructure status reached worker comparison");
    }
    if cli_status != worker_status {
        return WorkerDecision::Diverge("CLI and worker task statuses differ");
    }
    match policy {
        CasePolicy::ReferenceNegative { .. } => match (cli_status, cli, worker) {
            (JavacTaskStatus::Rejected, None, None) => WorkerDecision::AgreeReferenceNegative,
            (JavacTaskStatus::Accepted, None, None) => WorkerDecision::Diverge(
                "reference-negative CLI task succeeded without emitting a class",
            ),
            (_, Some(_), Some(_)) => {
                WorkerDecision::Diverge("reference-negative CLI and worker accepted")
            }
            (_, Some(_), None) => WorkerDecision::Diverge("CLI accepted, worker rejected"),
            (_, None, Some(_)) => WorkerDecision::Diverge("CLI rejected, worker accepted"),
            (JavacTaskStatus::InfrastructureFailure(_), _, _) => unreachable!(),
        },
        CasePolicy::CurrentAcceptance | CasePolicy::ExpectedUnsupported { .. } => {
            match (cli, worker) {
                (None, None) => {
                    WorkerDecision::Diverge("reference-accepted policy omitted both classes")
                }
                (Some(_), Some(_)) => WorkerDecision::Agree,
                (Some(_), None) => WorkerDecision::Diverge("CLI accepted, worker rejected"),
                (None, Some(_)) => WorkerDecision::Diverge("CLI rejected, worker accepted"),
            }
        }
    }
}

fn map_task_statuses_to_cases(
    tasks: &[Range<usize>],
    statuses: &[JavacTaskStatus],
    case_count: usize,
) -> Result<Vec<JavacTaskStatus>, String> {
    if statuses.len() != tasks.len() {
        return Err(format!(
            "{} task ranges but {} task statuses",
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
        mapped.extend(std::iter::repeat_n(status.clone(), task.end - task.start));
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
            CasePolicy::CurrentAcceptance,
        ),
        (
            "FuzzTaskRejected",
            "FuzzTaskRejected.java",
            "public class FuzzTaskRejected { int value = true; }\n",
            CasePolicy::ReferenceNegative {
                code: njavac::diagnostic::DiagnosticCode::SemanticError,
            },
        ),
        (
            "FuzzTaskAcceptedB",
            "FuzzTaskAcceptedB.java",
            "public class FuzzTaskAcceptedB {}\n",
            CasePolicy::CurrentAcceptance,
        ),
    ];
    let tasks = javac_task_ranges(cases.iter().map(|case| JavacTaskCase {
        policy: case.3,
        isolate: false,
    }));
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
    if let Some(error) = cli_result.infrastructure_failure() {
        return Err(format!("CLI infrastructure failure: {error}"));
    }
    let expected_statuses = [
        JavacTaskStatus::Accepted,
        JavacTaskStatus::Rejected,
        JavacTaskStatus::Accepted,
    ];
    if cli_result.statuses != expected_statuses {
        return Err(format!(
            "unexpected task-isolation CLI statuses: {:?}",
            cli_result.statuses
        ));
    }
    let mapped_statuses = map_task_statuses_to_cases(&tasks, &cli_result.statuses, cases.len())?;
    if mapped_statuses != expected_statuses {
        return Err(format!(
            "unexpected mapped task-isolation statuses: {mapped_statuses:?}"
        ));
    }

    let worker_src = worker_src_path();
    let mut worker = JavacWorker::spawn(&derive_java(&cfg.javac), &worker_src)
        .map_err(|error| error.to_string())?;
    let worker_result = execute_worker_tasks(&mut worker, &worker_units, &tasks);
    if let Some(error) = worker_result.infrastructure_failure() {
        return Err(format!("worker infrastructure failure: {error}"));
    }
    let mapped_worker_statuses =
        map_task_statuses_to_cases(&tasks, &worker_result.statuses, cases.len())?;
    let worker_classes = worker_result.classes;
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
        if cli.is_empty() || worker.is_empty() {
            return Err(format!(
                "CLI or worker emitted an empty task-isolation class {name}"
            ));
        }
    }
    let rejected = cases[1].0;
    if cli_result.classes.contains_key(rejected) || worker_classes.contains_key(rejected) {
        return Err(format!(
            "reference-negative task-isolation class {rejected} was emitted"
        ));
    }

    let decisions: Vec<WorkerDecision> = cases
        .iter()
        .enumerate()
        .map(|(index, case)| {
            worker_decision(
                case.3,
                &mapped_statuses[index],
                &mapped_worker_statuses[index],
                cli_result.classes.get(case.0).map(Vec::as_slice),
                worker_classes.get(case.0).map(Vec::as_slice),
            )
        })
        .collect();
    let expected = [
        WorkerDecision::Agree,
        WorkerDecision::AgreeReferenceNegative,
        WorkerDecision::Agree,
    ];
    if decisions != expected {
        return Err(format!(
            "unexpected task-isolation decisions: {decisions:?}"
        ));
    }

    Ok(())
}

/// Prove the in-memory worker agrees with the `javac` CLI on task acceptance and
/// emitted class presence over `count` generated programs. The CLI remains the
/// ground truth.
pub(crate) fn verify_worker(cfg: &Config) -> i32 {
    let scratch = std::env::temp_dir().join(format!("njavac-fuzz-verify-{}", cfg.seed));
    let src_dir = scratch.join("src");
    let cli_task_root = scratch.join("cli-tasks");
    if let Err(error) = reset_dir(&scratch) {
        eprintln!("verify-worker: infrastructure failure: {error}");
        return 2;
    }
    if let Err(error) = std::fs::create_dir_all(&src_dir) {
        eprintln!(
            "verify-worker: infrastructure failure creating {}: {error}",
            src_dir.display()
        );
        return 2;
    }

    let worker_src = worker_src_path();
    let mut worker = match JavacWorker::spawn(&derive_java(&cfg.javac), &worker_src) {
        Ok(worker) => worker,
        Err(error) => {
            eprintln!("verify-worker: infrastructure failure: {error}");
            return 2;
        }
    };
    let mut g = Gen {
        rng: Rng::new(cfg.seed),
    };

    let mut agree = 0u64;
    let mut agree_reference_negative = 0u64;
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
            if let Err(error) = std::fs::write(&path, s) {
                eprintln!(
                    "verify-worker: infrastructure failure writing {}: {error}",
                    path.display()
                );
                return 2;
            }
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
        let tasks = javac_task_ranges(progs.iter().map(Prog::javac_task_case));
        let cli_result = execute_cli_tasks(&cfg.javac, &cli_task_root, &cli_units, &tasks);
        if let Some(error) = cli_result.infrastructure_failure() {
            eprintln!("verify-worker: CLI infrastructure failure: {error}");
            return 2;
        }
        let mapped_statuses =
            match map_task_statuses_to_cases(&tasks, &cli_result.statuses, progs.len()) {
                Ok(statuses) => statuses,
                Err(detail) => {
                    eprintln!("verify-worker: infrastructure failure mapping CLI tasks: {detail}");
                    return 2;
                }
            };
        let worker_result = execute_worker_tasks(&mut worker, &worker_units, &tasks);
        if let Some(error) = worker_result.infrastructure_failure() {
            eprintln!("verify-worker: worker infrastructure failure: {error}");
            return 2;
        }
        let mapped_worker_statuses =
            match map_task_statuses_to_cases(&tasks, &worker_result.statuses, progs.len()) {
                Ok(statuses) => statuses,
                Err(detail) => {
                    eprintln!(
                        "verify-worker: infrastructure failure mapping worker tasks: {detail}"
                    );
                    return 2;
                }
            };
        let cli_classes = cli_result.classes;
        let wclasses = worker_result.classes;

        for (index, (p, s)) in progs.iter().zip(&sources).enumerate() {
            let cli = cli_classes.get(&p.name.class);
            let wrk = wclasses.get(&p.name.class);
            let decision = worker_decision(
                p.policy(),
                &mapped_statuses[index],
                &mapped_worker_statuses[index],
                cli.map(Vec::as_slice),
                wrk.map(Vec::as_slice),
            );
            match decision {
                WorkerDecision::Agree => agree += 1,
                WorkerDecision::AgreeReferenceNegative => agree_reference_negative += 1,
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
            "  verify {n}/{}  agree-reference-accepted={agree} agree-reference-negative={agree_reference_negative} diverge={diverge}",
            cfg.count
        );
    }

    println!(
        "\nverify-worker done: {} programs  agree-reference-accepted={agree} agree-reference-negative={agree_reference_negative} diverge={diverge}",
        cfg.count
    );
    if diverge == 0 {
        println!("  \u{2713} worker agrees with the javac CLI on acceptance and classes");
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

    use super::{OwnedTempRoot, WorkerDecision, map_task_statuses_to_cases, worker_decision};
    use crate::javac_tasks::JavacTaskStatus;
    use crate::model::CasePolicy;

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
    fn reference_accepted_worker_policies_are_strict() {
        for policy in [
            CasePolicy::CurrentAcceptance,
            CasePolicy::ExpectedUnsupported {
                code: DiagnosticCode::UnsupportedSyntax,
            },
        ] {
            assert!(matches!(
                worker_decision(
                    policy,
                    &JavacTaskStatus::Rejected,
                    &JavacTaskStatus::Rejected,
                    None,
                    None
                ),
                WorkerDecision::Diverge(_)
            ));
            for (cli, worker) in [(Some(A), Some(A)), (Some(A), Some(B))] {
                assert_eq!(
                    worker_decision(
                        policy,
                        &JavacTaskStatus::Accepted,
                        &JavacTaskStatus::Accepted,
                        cli,
                        worker
                    ),
                    WorkerDecision::Agree
                );
            }
            for (cli, worker) in [(Some(A), None), (None, Some(A))] {
                assert!(matches!(
                    worker_decision(
                        policy,
                        &JavacTaskStatus::Accepted,
                        &JavacTaskStatus::Accepted,
                        cli,
                        worker
                    ),
                    WorkerDecision::Diverge(_)
                ));
            }
        }
    }

    #[test]
    fn reference_negative_worker_policy_rejects_any_class() {
        let policy = CasePolicy::ReferenceNegative {
            code: DiagnosticCode::SemanticError,
        };
        for status in [JavacTaskStatus::Rejected, JavacTaskStatus::Accepted] {
            for (cli, worker) in [
                (None, None),
                (Some(A), None),
                (None, Some(A)),
                (Some(A), Some(A)),
            ] {
                let decision = worker_decision(policy, &status, &status, cli, worker);
                if status == JavacTaskStatus::Rejected && cli.is_none() && worker.is_none() {
                    assert_eq!(decision, WorkerDecision::AgreeReferenceNegative);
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
            map_task_statuses_to_cases(&[0..3], &[JavacTaskStatus::Accepted], 3),
            Ok(vec![
                JavacTaskStatus::Accepted,
                JavacTaskStatus::Accepted,
                JavacTaskStatus::Accepted
            ])
        );
        assert_eq!(
            map_task_statuses_to_cases(
                &[0..1, 1..2, 2..3],
                &[
                    JavacTaskStatus::Accepted,
                    JavacTaskStatus::Rejected,
                    JavacTaskStatus::Accepted
                ],
                3
            ),
            Ok(vec![
                JavacTaskStatus::Accepted,
                JavacTaskStatus::Rejected,
                JavacTaskStatus::Accepted
            ])
        );
        assert_eq!(
            map_task_statuses_to_cases(
                &[0..2, 2..3],
                &[JavacTaskStatus::Rejected, JavacTaskStatus::Accepted],
                3
            ),
            Ok(vec![
                JavacTaskStatus::Rejected,
                JavacTaskStatus::Rejected,
                JavacTaskStatus::Accepted
            ])
        );
    }

    #[test]
    fn malformed_task_status_mappings_are_rejected() {
        let a = JavacTaskStatus::Accepted;
        let malformed: Vec<(Vec<Range<usize>>, Vec<JavacTaskStatus>, usize)> = vec![
            (vec![0..1], vec![], 1),
            (vec![], vec![a.clone()], 0),
            (vec![0..0], vec![a.clone()], 0),
            (vec![1..0], vec![a.clone()], 1),
            (vec![1..2], vec![a.clone()], 2),
            (vec![0..1, 2..3], vec![a.clone(), a.clone()], 3),
            (vec![0..2, 1..3], vec![a.clone(), a.clone()], 3),
            (vec![0..2, 0..1], vec![a.clone(), a.clone()], 2),
            (vec![0..4], vec![a.clone()], 3),
            (vec![0..2], vec![a.clone()], 3),
            (vec![], vec![], 1),
            (vec![0..1], vec![a], 0),
        ];
        for (tasks, statuses, count) in malformed {
            assert!(map_task_statuses_to_cases(&tasks, &statuses, count).is_err());
        }
    }

    #[test]
    fn worker_policy_compares_typed_task_statuses() {
        assert_eq!(
            worker_decision(
                CasePolicy::CurrentAcceptance,
                &JavacTaskStatus::Accepted,
                &JavacTaskStatus::Rejected,
                Some(A),
                Some(A)
            ),
            WorkerDecision::Diverge("CLI and worker task statuses differ")
        );
    }
}
