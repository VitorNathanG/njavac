use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use njavac_observe::{Observation, ObservationPair, ObserveWorker, Termination};

use super::Config;
use super::resource::format_command;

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
    if cfg.offline {
        offline_correctness(cfg, fixtures, njavac_dir)
    } else {
        live_correctness(cfg, fixtures, javac_dir, njavac_dir, repeat_dir)
    }
}

fn offline_correctness(
    cfg: &Config,
    fixtures: &[PathBuf],
    njavac_dir: &Path,
) -> Result<(), String> {
    println!(
        "correctness ({} fixtures, vs njavac snapshots):",
        fixtures.len()
    );
    clear_outputs(fixtures, &[njavac_dir])?;
    compile_all(
        &cfg.njavac,
        njavac_dir,
        fixtures,
        "njavac snapshot preflight",
    )?;

    struct SnapshotFailure {
        base: String,
        snapshot_file: PathBuf,
        candidate_file: PathBuf,
        snapshot: Vec<u8>,
        candidate: Vec<u8>,
    }

    let mut failures = Vec::new();
    for fixture in fixtures {
        let base = class_name(fixture)?;
        let snapshot_file = Path::new(&cfg.snapshot_dir).join(format!("{base}.class"));
        let candidate_file = njavac_dir.join(format!("{base}.class"));
        let snapshot = std::fs::read(&snapshot_file).map_err(|error| {
            format!(
                "njavac snapshot missing at {}: {error}",
                snapshot_file.display()
            )
        })?;
        let candidate = std::fs::read(&candidate_file).map_err(|error| {
            format!(
                "njavac output missing at {}: {error}",
                candidate_file.display()
            )
        })?;
        if snapshot == candidate {
            println!("  PASS  {base}  ({} bytes)", candidate.len());
        } else {
            println!("  FAIL  {base}");
            failures.push(SnapshotFailure {
                base: base.to_string(),
                snapshot_file,
                candidate_file,
                snapshot,
                candidate,
            });
        }
    }
    if failures.is_empty() {
        println!("  -> all {} match njavac snapshots\n", fixtures.len());
        return Ok(());
    }

    let failure = &failures[0];
    println!(
        "\n{}/{} failed. First mismatch: {}",
        failures.len(),
        fixtures.len(),
        failure.base,
    );
    if fixtures.len() > 1 && failures.len() == fixtures.len() {
        println!(
            "(every fixture failed in --offline mode; rebuild the njavac snapshot cache at {})",
            cfg.snapshot_dir,
        );
    }
    if let Some(report) = njavac_classdump::diff_report(&failure.snapshot, &failure.candidate) {
        println!("\nstructural divergence (classdiff; snapshot vs candidate):");
        for line in report.lines() {
            println!("  {line}");
        }
    }
    println!("\njavap divergence (snapshot vs candidate):");
    let snapshot_lines = javap_lines(cfg, &failure.snapshot_file)?;
    let candidate_lines = javap_lines(cfg, &failure.candidate_file)?;
    print_first_divergence(&snapshot_lines, &candidate_lines, "snapshot", "candidate");
    Err(format!(
        "{}/{} fixtures differed from njavac snapshots",
        failures.len(),
        fixtures.len()
    ))
}

fn live_correctness(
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
    let mut observer: Option<ObserveWorker> = None;

    enum LiveFailure {
        Determinism {
            base: String,
            first_file: PathBuf,
            repeat_file: PathBuf,
            first: Vec<u8>,
            repeat: Vec<u8>,
        },
        InvalidClass {
            base: String,
            file: PathBuf,
            detail: String,
        },
        Behavior {
            base: String,
            reference_file: PathBuf,
            candidate_file: PathBuf,
            reference: Vec<u8>,
            candidate: Vec<u8>,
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

        if candidate != repeat {
            println!("  FAIL  {base}  (non-deterministic njavac output)");
            failures.push(LiveFailure::Determinism {
                base: base.to_string(),
                first_file: candidate_file,
                repeat_file,
                first: candidate,
                repeat,
            });
            continue;
        }
        if let Err(error) = njavac_classdump::inspect(&candidate) {
            let detail = format!("njavac emitted an invalid class file: {error}");
            println!("  FAIL  {base}  ({detail})");
            failures.push(LiveFailure::InvalidClass {
                base: base.to_string(),
                file: candidate_file,
                detail,
            });
            continue;
        }
        if observer.is_none() {
            observer = Some(
                ObserveWorker::spawn(java, Path::new(&cfg.observer))
                    .map_err(|error| format!("cannot start behavior observer: {error}"))?,
            );
        }
        let pair = observer
            .as_mut()
            .expect("observer initialized")
            .observe_pair(base, &reference, &candidate)
            .map_err(|error| format!("behavior observer failed for {base}: {error}"))?;
        if let Some(detail) = behavior_problem(&pair) {
            println!("  FAIL  {base}  ({detail})");
            failures.push(LiveFailure::Behavior {
                base: base.to_string(),
                reference_file,
                candidate_file,
                reference,
                candidate,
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
        LiveFailure::Determinism { base, .. }
        | LiveFailure::InvalidClass { base, .. }
        | LiveFailure::Behavior { base, .. } => base,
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
            first,
            repeat,
        } => {
            println!("njavac output for {base} changed between identical compilations");
            if let Some(report) = njavac_classdump::diff_report(first, repeat) {
                println!("\nstructural divergence (classdiff; first vs repeat):");
                for line in report.lines() {
                    println!("  {line}");
                }
            }
            println!(
                "  first:  {}\n  repeat: {}",
                first_file.display(),
                repeat_file.display()
            );
        }
        LiveFailure::InvalidClass { file, detail, .. } => {
            println!("{detail}\n  class: {}", file.display());
        }
        LiveFailure::Behavior {
            reference_file,
            candidate_file,
            reference,
            candidate,
            detail,
            ..
        } => {
            println!("{detail}");
            if let Some(report) = njavac_classdump::diff_report(reference, candidate) {
                println!("\nstructural divergence (classdiff; reference vs candidate):");
                for line in report.lines() {
                    println!("  {line}");
                }
            }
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

fn behavior_problem(pair: &ObservationPair) -> Option<String> {
    for (side, observation) in [
        ("reference", &pair.reference),
        ("candidate", &pair.candidate),
    ] {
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
        "termination={:?}, detail={:?}, stdout={} bytes (truncated={}), stderr={} bytes (truncated={})",
        observation.termination,
        observation.detail,
        observation.stdout.total_length,
        observation.stdout.truncated,
        observation.stderr.total_length,
        observation.stderr.truncated,
    )
}

pub(super) fn record_snapshots(
    cfg: &Config,
    fixtures: &[PathBuf],
    snapshot_dir: &Path,
) -> Result<(), String> {
    std::fs::create_dir_all(snapshot_dir).map_err(|error| {
        format!(
            "cannot create snapshot directory {}: {error}",
            snapshot_dir.display()
        )
    })?;
    clear_outputs(fixtures, &[snapshot_dir])?;
    println!(
        "recording {} njavac snapshots into {} (one invocation):",
        fixtures.len(),
        snapshot_dir.display(),
    );
    compile_all(
        &cfg.njavac,
        snapshot_dir,
        fixtures,
        "njavac snapshot recording",
    )?;
    for fixture in fixtures {
        let path = snapshot_dir.join(format!("{}.class", class_name(fixture)?));
        if !path.is_file() {
            return Err(format!("snapshot recording omitted {}", path.display()));
        }
    }
    println!(
        "  -> recorded {}/{} njavac snapshots",
        fixtures.len(),
        fixtures.len()
    );
    Ok(())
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

fn javap_lines(cfg: &Config, class: &Path) -> Result<Vec<String>, String> {
    let command = [
        OsString::from(&cfg.javap),
        OsString::from("-v"),
        OsString::from("-p"),
        class.as_os_str().into(),
    ];
    let output = Command::new(&command[0])
        .args(&command[1..])
        .output()
        .map_err(|error| {
            format!(
                "cannot run javap on {}: {error}; command: {}",
                class.display(),
                format_command(&command),
            )
        })?;
    if !output.status.success() {
        return Err(format!(
            "javap failed for {} with status {}; command: {}; stderr: {}",
            class.display(),
            output.status,
            format_command(&command),
            String::from_utf8_lossy(&output.stderr).trim(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| {
            !line.starts_with("Classfile ")
                && !line.starts_with("  Last modified")
                && !line.starts_with("  SHA-256")
        })
        .map(str::to_string)
        .collect())
}

fn print_first_divergence(
    expected: &[String],
    actual: &[String],
    expected_label: &str,
    actual_label: &str,
) {
    let length = expected.len().max(actual.len());
    let Some(index) = (0..length).find(|&index| expected.get(index) != actual.get(index)) else {
        println!("(bytes differ but javap output matches)");
        return;
    };
    let start = index.saturating_sub(4);
    println!(
        "first divergence at javap line {} ('<' {expected_label}, '>' {actual_label}):",
        index + 1
    );
    for line_index in start..=index {
        if let Some(line) = expected.get(line_index) {
            println!("  {} < {line}", if line_index == index { "*" } else { " " });
        }
    }
    for line_index in start..=index {
        if let Some(line) = actual.get(line_index) {
            println!("  {} > {line}", if line_index == index { "*" } else { " " });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{behavior_problem, javap_lines, remove_if_exists};
    use crate::Config;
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

        assert!(
            behavior_problem(&ObservationPair {
                reference: reference.clone(),
                candidate: observation(Termination::Returned, b"different\n", ""),
            })
            .is_some()
        );

        assert!(
            behavior_problem(&ObservationPair {
                reference: reference.clone(),
                candidate: observation(Termination::Threw, b"", "java.lang.Error: x"),
            })
            .is_some()
        );

        assert!(
            behavior_problem(&ObservationPair {
                reference: reference.clone(),
                candidate: observation(Termination::LoadFailed, b"", "VerifyError"),
            })
            .is_some()
        );

        assert!(
            behavior_problem(&ObservationPair {
                reference: observation(Termination::TimedOut, b"", ""),
                candidate: observation(Termination::NotRun, b"", ""),
            })
            .is_some()
        );

        let mut truncated = reference.clone();
        truncated.stdout.truncated = true;
        assert!(
            behavior_problem(&ObservationPair {
                reference,
                candidate: truncated,
            })
            .is_some()
        );
    }

    #[test]
    fn removal_ignores_only_not_found() {
        let path = std::env::temp_dir().join(format!("njavac-remove-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        assert!(remove_if_exists(&path).is_ok());
        std::fs::create_dir(&path).unwrap();
        assert!(remove_if_exists(&path).is_err());
        std::fs::remove_dir(&path).unwrap();
    }

    #[test]
    fn javap_failure_is_not_treated_as_a_diff() {
        let mut config = Config::defaults();
        config.javap = "/usr/bin/false".to_string();
        assert!(javap_lines(&config, std::path::Path::new("missing.class")).is_err());
    }
}
