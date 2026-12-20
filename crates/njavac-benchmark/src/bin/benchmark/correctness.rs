use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use njavac_observe::{Observation, ObservationPair, ObserveWorker, OutputEvidence, Termination};

use super::Config;
use super::resource::format_command;

const PREVIEW_LIMIT: usize = 200;

pub(super) struct LazyObserver<'a> {
    java: &'a str,
    observer_src: &'a Path,
    worker: Option<ObserveWorker>,
}

impl<'a> LazyObserver<'a> {
    pub(super) fn new(java: &'a str, observer_src: &'a Path) -> Self {
        Self {
            java,
            observer_src,
            worker: None,
        }
    }

    fn worker_mut(&mut self) -> Result<&mut ObserveWorker, String> {
        if self.worker.is_none() {
            self.worker = Some(
                ObserveWorker::spawn(self.java, self.observer_src)
                    .map_err(|error| format!("cannot start behavior observer: {error}"))?,
            );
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
) -> Result<(), String> {
    println!(
        "correctness ({} fixtures, javac vs njavac behavior):",
        fixtures.len()
    );
    std::fs::create_dir_all(repeat_dir).map_err(|error| {
        format!(
            "cannot create repeat output directory {}: {error}",
            repeat_dir.display()
        )
    })?;
    clear_outputs(fixtures, &[javac_dir, njavac_dir, repeat_dir])?;
    compile_all(
        &cfg.javac,
        javac_dir,
        fixtures,
        "javac correctness preflight",
    )?;
    compile_all(
        &cfg.njavac,
        njavac_dir,
        fixtures,
        "njavac correctness preflight",
    )?;
    compile_all(
        &cfg.njavac,
        repeat_dir,
        fixtures,
        "njavac determinism preflight",
    )?;

    let java = cfg
        .java
        .as_deref()
        .ok_or_else(|| "reference JVM path was not resolved".to_string())?;
    let mut observer = LazyObserver::new(java, &cfg.observer);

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
    for fixture in fixtures {
        let base = class_name(fixture)?;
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

        if let Some(first_diff_offset) = first_byte_diff(&candidate, &repeat) {
            println!("  FAIL  {base}  (non-deterministic njavac output)");
            failures.push(LiveFailure::Determinism {
                base: base.to_string(),
                first_file: candidate_file,
                repeat_file,
                first_len: candidate.len(),
                repeat_len: repeat.len(),
                first_diff_offset,
            });
            continue;
        }
        let pair = observer.observe_pair(base, &reference, &candidate)?;
        if let Some(detail) = behavior_problem(&pair) {
            println!("  FAIL  {base}  ({detail})");
            failures.push(LiveFailure::Behavior {
                base: base.to_string(),
                reference_file,
                candidate_file,
                detail,
            });
        } else {
            println!(
                "  PASS  {base}  ({} bytes; verifier and behavior match)",
                candidate.len()
            );
        }
    }

    if failures.is_empty() {
        println!(
            "  -> all {} fixtures deterministic and behaviorally equivalent\n",
            fixtures.len()
        );
        return Ok(());
    }

    let first_base = match &failures[0] {
        LiveFailure::Determinism { base, .. } | LiveFailure::Behavior { base, .. } => base,
    };
    println!(
        "\n{}/{} failed. First failure: {first_base}",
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
            println!(
                "njavac output for {base} changed between identical compilations (first diff at byte {first_diff_offset}; lengths {first_len} vs {repeat_len})"
            );
            println!(
                "  first:  {}\n  repeat: {}",
                first_file.display(),
                repeat_file.display()
            );
        }
        LiveFailure::Behavior {
            reference_file,
            candidate_file,
            detail,
            ..
        } => {
            println!("{detail}");
            println!(
                "  reference: {}\n  candidate: {}",
                reference_file.display(),
                candidate_file.display()
            );
        }
    }
    Err(format!(
        "{}/{} fixtures failed behavioral correctness",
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
    use super::{behavior_problem, first_byte_diff, observation_problem, remove_if_exists};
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
}
