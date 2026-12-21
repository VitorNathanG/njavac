use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use njavac_observe::{Observation, ObservationPair, ObserveWorker, OutputEvidence, Termination};

use super::Config;
use super::resource::format_command;

const PREVIEW_LIMIT: usize = 200;

pub(super) fn worker_budget(max_workers: usize, items: usize) -> usize {
    let cpus = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1);
    items.min(cpus).min(max_workers).max(1)
}

fn split_balanced<T>(items: &[T], chunks: usize) -> Vec<&[T]> {
    let base = items.len() / chunks;
    let rem = items.len() % chunks;
    let mut slices = Vec::with_capacity(chunks);
    let mut start = 0;
    for i in 0..chunks {
        let len = base + usize::from(i < rem);
        slices.push(&items[start..start + len]);
        start += len;
    }
    slices
}

/// Process `items` in balanced contiguous chunks across at most `max_workers`
/// scoped threads, preserving item order and deterministic first-error precedence.
pub(super) fn run_chunked<T, S, R, Init, F>(
    max_workers: usize,
    items: &[T],
    init_worker: Init,
    process: F,
) -> Result<Vec<R>, String>
where
    T: Sync,
    R: Send,
    Init: Fn() -> S + Sync,
    F: Fn(&mut S, &T) -> Result<R, String> + Sync,
{
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let workers = worker_budget(max_workers, items.len());
    run_chunked_with_workers(workers, items, init_worker, process)
}

fn run_chunked_with_workers<T, S, R, Init, F>(
    workers: usize,
    items: &[T],
    init_worker: Init,
    process: F,
) -> Result<Vec<R>, String>
where
    T: Sync,
    R: Send,
    Init: Fn() -> S + Sync,
    F: Fn(&mut S, &T) -> Result<R, String> + Sync,
{
    let workers = workers.clamp(1, items.len());
    let chunks: Vec<Result<Vec<R>, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = split_balanced(items, workers)
            .into_iter()
            .map(|chunk| {
                let init_worker = &init_worker;
                let process = &process;
                scope.spawn(move || {
                    let mut state = init_worker();
                    let mut out = Vec::with_capacity(chunk.len());
                    for item in chunk {
                        out.push(process(&mut state, item)?);
                    }
                    Ok(out)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("parallel worker panicked"))
            .collect()
    });
    let mut results = Vec::with_capacity(items.len());
    for chunk in chunks {
        results.extend(chunk?);
    }
    Ok(results)
}

pub(super) struct LazyObserver<'a> {
    java: &'a str,
    observer_path: &'a Path,
    timeout_ms: Option<u64>,
    worker: Option<ObserveWorker>,
}

impl<'a> LazyObserver<'a> {
    pub(super) fn new(java: &'a str, observer_path: &'a Path) -> Self {
        Self {
            java,
            observer_path,
            timeout_ms: None,
            worker: None,
        }
    }

    pub(super) fn with_timeout(java: &'a str, observer_path: &'a Path, timeout_ms: u64) -> Self {
        Self {
            java,
            observer_path,
            timeout_ms: Some(timeout_ms),
            worker: None,
        }
    }

    fn worker_mut(&mut self) -> Result<&mut ObserveWorker, String> {
        if self.worker.is_none() {
            let worker = match self.timeout_ms {
                Some(ms) => ObserveWorker::spawn_with_timeout(self.java, self.observer_path, ms),
                None => ObserveWorker::spawn(self.java, self.observer_path),
            }
            .map_err(|error| format!("cannot start behavior observer: {error}"))?;
            self.worker = Some(worker);
        }
        Ok(self.worker.as_mut().expect("observer initialized"))
    }

    pub(super) fn observe_pair(
        &mut self,
        name: &str,
        reference: &[u8],
        candidate: &[u8],
    ) -> Result<ObservationPair, String> {
        self.worker_mut()?
            .observe_pair(name, reference, candidate)
            .map_err(|error| format!("behavior observer failed for {name}: {error}"))
    }

    pub(super) fn observe_candidate(
        &mut self,
        name: &str,
        candidate: &[u8],
    ) -> Result<Observation, String> {
        self.worker_mut()?
            .observe_candidate(name, candidate)
            .map_err(|error| format!("behavior observer failed for {name}: {error}"))
    }
}

pub(super) fn class_name(fixture: &Path) -> Result<&str, String> {
    fixture
        .file_stem()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} has no UTF-8 class basename", fixture.display()))
}

pub(super) fn remove_if_exists(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("cannot remove {}: {error}", path.display())),
    }
}

pub(super) fn correctness(
    cfg: &Config,
    fixtures: &[PathBuf],
    javac_dir: &Path,
    njavac_dir: &Path,
    repeat_dir: &Path,
    verbose: bool,
    max_workers: usize,
) -> Result<String, String> {
    if verbose {
        println!(
            "correctness ({} fixtures, javac vs njavac behavior):",
            fixtures.len()
        );
    }
    std::fs::create_dir_all(repeat_dir).map_err(|error| {
        format!(
            "cannot create repeat output directory {}: {error}",
            repeat_dir.display()
        )
    })?;
    clear_outputs(fixtures, &[javac_dir, njavac_dir, repeat_dir])?;
    let (javac_res, (njavac_res, repeat_res)) = std::thread::scope(|scope| {
        let jh = scope.spawn(|| {
            compile_all(
                &cfg.javac,
                javac_dir,
                fixtures,
                "javac correctness preflight",
            )
        });
        let nh = scope.spawn(|| {
            let first = compile_all(
                &cfg.njavac,
                njavac_dir,
                fixtures,
                "njavac correctness preflight",
            );
            let second = if first.is_ok() {
                compile_all(
                    &cfg.njavac,
                    repeat_dir,
                    fixtures,
                    "njavac determinism preflight",
                )
            } else {
                Ok(())
            };
            (first, second)
        });
        (
            jh.join().expect("javac correctness thread panicked"),
            nh.join().expect("njavac correctness thread panicked"),
        )
    });
    javac_res?;
    njavac_res?;
    repeat_res?;

    let java = cfg
        .java
        .as_deref()
        .ok_or_else(|| "reference JVM path was not resolved".to_string())?;

    struct PreparedFixture {
        base: String,
        reference_file: PathBuf,
        candidate_file: PathBuf,
        repeat_file: PathBuf,
        reference: Vec<u8>,
        candidate: Vec<u8>,
        repeat_len: usize,
        diff_offset: Option<usize>,
    }

    let mut prepared = Vec::with_capacity(fixtures.len());
    for fixture in fixtures {
        let base = class_name(fixture)?.to_string();
        let reference_file = javac_dir.join(format!("{base}.class"));
        let candidate_file = njavac_dir.join(format!("{base}.class"));
        let repeat_file = repeat_dir.join(format!("{base}.class"));
        let reference = std::fs::read(&reference_file).map_err(|error| {
            format!(
                "reference output missing at {}: {error}",
                reference_file.display()
            )
        })?;
        let candidate = std::fs::read(&candidate_file).map_err(|error| {
            format!(
                "njavac output missing at {}: {error}",
                candidate_file.display()
            )
        })?;
        let repeat = std::fs::read(&repeat_file).map_err(|error| {
            format!(
                "repeated njavac output missing at {}: {error}",
                repeat_file.display()
            )
        })?;
        let diff_offset = first_byte_diff(&candidate, &repeat);
        prepared.push(PreparedFixture {
            base,
            reference_file,
            candidate_file,
            repeat_file,
            reference,
            candidate,
            repeat_len: repeat.len(),
            diff_offset,
        });
    }

    let to_observe: Vec<usize> = prepared
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| item.diff_offset.is_none().then_some(idx))
        .collect();
    let observed = run_chunked(
        max_workers,
        &to_observe,
        || LazyObserver::new(java, cfg.observer.as_path()),
        |observer, &idx| {
            let item = &prepared[idx];
            observer
                .observe_pair(&item.base, &item.reference, &item.candidate)
                .map(|pair| behavior_problem(&pair))
        },
    )?;
    let mut observed_iter = observed.into_iter();

    enum LiveFailure {
        Determinism {
            base: String,
            first_file: PathBuf,
            repeat_file: PathBuf,
            first_len: usize,
            repeat_len: usize,
            first_diff_offset: usize,
        },
        Behavior {
            base: String,
            reference_file: PathBuf,
            candidate_file: PathBuf,
            detail: String,
        },
    }

    let mut failures = Vec::new();
    for item in prepared {
        if let Some(first_diff_offset) = item.diff_offset {
            if verbose {
                println!("  FAIL  {}  (non-deterministic njavac output)", item.base);
            }
            failures.push(LiveFailure::Determinism {
                base: item.base,
                first_file: item.candidate_file,
                repeat_file: item.repeat_file,
                first_len: item.candidate.len(),
                repeat_len: item.repeat_len,
                first_diff_offset,
            });
            continue;
        }
        let problem = observed_iter
            .next()
            .expect("observed count matches deterministic fixtures");
        if let Some(detail) = problem {
            if verbose {
                println!("  FAIL  {}  ({detail})", item.base);
            }
            failures.push(LiveFailure::Behavior {
                base: item.base,
                reference_file: item.reference_file,
                candidate_file: item.candidate_file,
                detail,
            });
        } else if verbose {
            println!(
                "  PASS  {}  ({} bytes; verifier and behavior match)",
                item.base,
                item.candidate.len()
            );
        }
    }

    if failures.is_empty() {
        let summary = format!(
            "all {} fixtures deterministic and behaviorally equivalent",
            fixtures.len()
        );
        if verbose {
            println!("  -> {summary}\n");
        }
        return Ok(summary);
    }

    let first_base = match &failures[0] {
        LiveFailure::Determinism { base, .. } | LiveFailure::Behavior { base, .. } => base,
    };
    let mut report = format!(
        "{}/{} failed. First failure: {first_base}\n",
        failures.len(),
        fixtures.len(),
    );
    match &failures[0] {
        LiveFailure::Determinism {
            base,
            first_file,
            repeat_file,
            first_len,
            repeat_len,
            first_diff_offset,
        } => {
            report.push_str(&format!(
                "njavac output for {base} changed between identical compilations (first diff at byte {first_diff_offset}; lengths {first_len} vs {repeat_len})\n  first:  {}\n  repeat: {}",
                first_file.display(),
                repeat_file.display()
            ));
        }
        LiveFailure::Behavior {
            reference_file,
            candidate_file,
            detail,
            ..
        } => {
            report.push_str(&format!(
                "{detail}\n  reference: {}\n  candidate: {}",
                reference_file.display(),
                candidate_file.display()
            ));
        }
    }
    if verbose {
        println!("\n{report}");
        return Err(format!(
            "{}/{} fixtures failed behavioral correctness",
            failures.len(),
            fixtures.len()
        ));
    }
    Err(format!(
        "{}/{} fixtures failed behavioral correctness\n{report}",
        failures.len(),
        fixtures.len()
    ))
}

pub(super) fn first_byte_diff(left: &[u8], right: &[u8]) -> Option<usize> {
    let common = left.len().min(right.len());
    (0..common)
        .find(|&index| left[index] != right[index])
        .or_else(|| (left.len() != right.len()).then_some(common))
}

fn clear_outputs(fixtures: &[PathBuf], directories: &[&Path]) -> Result<(), String> {
    for directory in directories {
        for fixture in fixtures {
            let base = class_name(fixture)?;
            remove_if_exists(&directory.join(format!("{base}.class")))?;
        }
    }
    Ok(())
}

fn compile_all(
    compiler: &str,
    directory: &Path,
    fixtures: &[PathBuf],
    context: &str,
) -> Result<(), String> {
    let mut command = vec![
        OsString::from(compiler),
        OsString::from("-d"),
        directory.as_os_str().into(),
    ];
    command.extend(fixtures.iter().map(|fixture| fixture.as_os_str().into()));
    run_checked(&command, context)
}

fn termination_problem(side: &str, observation: &Observation) -> Option<String> {
    if observation.termination == Termination::LoadFailed {
        return Some(format!(
            "{side} class failed verification or loading: {}",
            describe_observation(observation)
        ));
    }
    if matches!(
        observation.termination,
        Termination::TimedOut | Termination::NotRun
    ) {
        return Some(format!(
            "{side} observation was inconclusive: {}",
            describe_observation(observation)
        ));
    }
    None
}

pub(super) fn observation_problem(side: &str, observation: &Observation) -> Option<String> {
    if let Some(problem) = termination_problem(side, observation) {
        return Some(problem);
    }
    if observation.stdout.truncated || observation.stderr.truncated {
        return Some(format!(
            "{side} output was truncated: {}",
            describe_observation(observation)
        ));
    }
    None
}

pub(super) fn behavior_problem(pair: &ObservationPair) -> Option<String> {
    for (side, observation) in [
        ("reference", &pair.reference),
        ("candidate", &pair.candidate),
    ] {
        if let Some(problem) = termination_problem(side, observation) {
            return Some(problem);
        }
    }
    if pair.has_truncated_output() {
        return Some(format!(
            "observed output was truncated\n  reference: {}\n  candidate: {}",
            describe_observation(&pair.reference),
            describe_observation(&pair.candidate)
        ));
    }
    if pair.reference != pair.candidate {
        return Some(format!(
            "observed behavior differs\n  reference: {}\n  candidate: {}",
            describe_observation(&pair.reference),
            describe_observation(&pair.candidate)
        ));
    }
    None
}

fn describe_observation(observation: &Observation) -> String {
    format!(
        "termination={:?}, detail={:?}, stdout={}, stderr={}",
        observation.termination,
        observation.detail,
        describe_stream(&observation.stdout),
        describe_stream(&observation.stderr),
    )
}

fn describe_stream(stream: &OutputEvidence) -> String {
    if stream.total_length == 0 {
        return "0 bytes".to_string();
    }
    let slice_len = stream.prefix.len().min(PREVIEW_LIMIT);
    let preview = String::from_utf8_lossy(&stream.prefix[..slice_len]);
    let clipped = if stream.truncated || stream.prefix.len() > PREVIEW_LIMIT {
        ", preview-clipped"
    } else {
        ""
    };
    format!(
        "{} bytes (truncated={}{clipped}, prefix={preview:?})",
        stream.total_length, stream.truncated
    )
}

fn run_checked(command: &[OsString], context: &str) -> Result<(), String> {
    let output = Command::new(&command[0])
        .args(&command[1..])
        .output()
        .map_err(|error| {
            format!(
                "{context} could not start: {error}; command: {}",
                format_command(command),
            )
        })?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "{context} failed with status {}; command: {}; stderr: {}",
        output.status,
        format_command(command),
        String::from_utf8_lossy(&output.stderr).trim(),
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        behavior_problem, first_byte_diff, observation_problem, remove_if_exists, run_chunked,
        run_chunked_with_workers, split_balanced,
    };
    use njavac_observe::{Observation, ObservationPair, OutputEvidence, Termination};

    fn output(bytes: &[u8]) -> OutputEvidence {
        OutputEvidence {
            prefix: bytes.to_vec(),
            total_length: bytes.len() as u64,
            sha256: [0; 32],
            truncated: false,
        }
    }

    fn observation(termination: Termination, stdout: &[u8], detail: &str) -> Observation {
        Observation {
            termination,
            stdout: output(stdout),
            stderr: output(b""),
            detail: detail.to_string(),
        }
    }

    #[test]
    fn behavior_comparison_requires_conclusive_verification_and_equality() {
        let reference = observation(Termination::Returned, b"ok\n", "");
        assert!(
            behavior_problem(&ObservationPair {
                reference: reference.clone(),
                candidate: reference.clone(),
            })
            .is_none()
        );

        let threw = observation(Termination::Threw, b"", "java.lang.Error: x");
        assert!(
            behavior_problem(&ObservationPair {
                reference: threw.clone(),
                candidate: threw.clone(),
            })
            .is_none()
        );

        let mismatch = behavior_problem(&ObservationPair {
            reference: reference.clone(),
            candidate: observation(Termination::Returned, b"different\n", ""),
        })
        .unwrap();
        assert!(mismatch.contains("ok\\n") && mismatch.contains("different\\n"));

        assert!(
            behavior_problem(&ObservationPair {
                reference: reference.clone(),
                candidate: threw,
            })
            .unwrap()
            .contains("observed behavior differs")
        );

        let load_failed = observation(Termination::LoadFailed, b"", "structural: bad major");
        assert!(
            behavior_problem(&ObservationPair {
                reference: load_failed.clone(),
                candidate: load_failed,
            })
            .unwrap()
            .contains("failed verification or loading")
        );

        let timed_out = observation(Termination::TimedOut, b"", "");
        assert!(
            behavior_problem(&ObservationPair {
                reference: timed_out.clone(),
                candidate: timed_out,
            })
            .unwrap()
            .contains("inconclusive")
        );

        let mut truncated = reference;
        truncated.stdout.truncated = true;
        assert!(
            behavior_problem(&ObservationPair {
                reference: truncated.clone(),
                candidate: truncated.clone(),
            })
            .unwrap()
            .contains("truncated")
        );

        let candidate_load_failed =
            observation(Termination::LoadFailed, b"", "structural: bad major");
        let precedence = behavior_problem(&ObservationPair {
            reference: truncated,
            candidate: candidate_load_failed,
        })
        .unwrap();
        assert!(
            precedence.contains("candidate class failed verification or loading"),
            "reference truncation masked candidate load failure: {precedence}"
        );
    }

    #[test]
    fn single_observation_validation_preserves_termination_precedence() {
        let returned = observation(Termination::Returned, b"ok\n", "");
        assert!(observation_problem("candidate", &returned).is_none());

        let threw = observation(Termination::Threw, b"", "java.lang.ArithmeticException");
        assert!(observation_problem("candidate", &threw).is_none());

        let load_failed = observation(Termination::LoadFailed, b"", "structural: bad major");
        assert!(
            observation_problem("candidate", &load_failed)
                .unwrap()
                .contains("failed verification or loading")
        );

        let timed_out = observation(Termination::TimedOut, b"", "");
        assert!(
            observation_problem("candidate", &timed_out)
                .unwrap()
                .contains("inconclusive")
        );

        let not_run = observation(Termination::NotRun, b"", "");
        assert!(
            observation_problem("candidate", &not_run)
                .unwrap()
                .contains("inconclusive")
        );

        let mut stdout_truncated = returned.clone();
        stdout_truncated.stdout.truncated = true;
        assert!(
            observation_problem("candidate", &stdout_truncated)
                .unwrap()
                .contains("truncated")
        );

        let mut stderr_truncated = returned;
        stderr_truncated.stderr.truncated = true;
        assert!(
            observation_problem("candidate", &stderr_truncated)
                .unwrap()
                .contains("truncated")
        );

        let mut load_failed_truncated = load_failed;
        load_failed_truncated.stdout.truncated = true;
        assert!(
            observation_problem("candidate", &load_failed_truncated)
                .unwrap()
                .contains("failed verification or loading")
        );

        let mut timed_out_truncated = timed_out;
        timed_out_truncated.stdout.truncated = true;
        assert!(
            observation_problem("candidate", &timed_out_truncated)
                .unwrap()
                .contains("inconclusive")
        );
    }

    #[test]
    fn first_byte_diff_locates_value_and_length_divergences() {
        assert_eq!(first_byte_diff(b"abc", b"abc"), None);
        assert_eq!(first_byte_diff(b"abc", b"axc"), Some(1));
        assert_eq!(first_byte_diff(b"abc", b"abcd"), Some(3));
    }

    #[test]
    fn removal_ignores_only_not_found() {
        let path = std::env::temp_dir().join(format!("njavac-remove-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        assert!(remove_if_exists(&path).is_ok());
        std::fs::create_dir(&path).unwrap();
        assert!(remove_if_exists(&path).is_err());
        std::fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn run_chunked_preserves_order_skips_empty_and_prefers_first_error() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::mpsc;

        let lengths = |n: usize, chunks: usize| -> Vec<usize> {
            let items: Vec<usize> = (0..n).collect();
            split_balanced(&items, chunks)
                .into_iter()
                .map(<[usize]>::len)
                .collect()
        };
        assert_eq!(lengths(4, 3), vec![2, 1, 1]);
        assert_eq!(lengths(5, 4), vec![2, 1, 1, 1]);
        assert_eq!(lengths(7, 3), vec![3, 2, 2]);

        let inits = AtomicUsize::new(0);
        let empty: Vec<usize> = run_chunked(
            4,
            &[] as &[usize],
            || {
                inits.fetch_add(1, Ordering::Relaxed);
            },
            |_, &item| Ok(item),
        )
        .unwrap();
        assert!(empty.is_empty());
        assert_eq!(inits.load(Ordering::Relaxed), 0);

        let zero_workers = run_chunked(0, &[0, 1, 2, 3, 4], || (), |_, &item| Ok(item)).unwrap();
        assert_eq!(zero_workers, vec![0, 1, 2, 3, 4]);

        let items = [0, 1, 2, 3, 4, 5, 6];
        let ordered = run_chunked_with_workers(
            3,
            &items,
            || 0usize,
            |seen, &item| {
                *seen += 1;
                Ok((item, *seen))
            },
        )
        .unwrap();
        assert_eq!(
            ordered,
            vec![(0, 1), (1, 2), (2, 3), (3, 1), (4, 2), (5, 1), (6, 2)]
        );

        let (tx, rx) = mpsc::channel();
        let rx = std::sync::Mutex::new(rx);
        let err = run_chunked_with_workers(
            2,
            &[0, 1, 2, 3],
            || (),
            |_, &item| {
                if item == 2 {
                    tx.send(()).unwrap();
                    return Err("later-chunk-error".to_string());
                }
                if item == 0 {
                    rx.lock().unwrap().recv().unwrap();
                    return Err("earlier-chunk-error".to_string());
                }
                Ok(item)
            },
        )
        .unwrap_err();
        assert_eq!(err, "earlier-chunk-error");
    }
}
