use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn test_directory(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "njavac-benchmark-cli-{name}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn prepare(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let directory = test_directory(name);
    let source = directory.join("Empty.java");
    let source_text = "public class Empty { public static void main(String[] args) {} }\n";
    std::fs::write(&source, source_text).unwrap();
    let snapshot = directory.join("snapshot");
    std::fs::create_dir(&snapshot).unwrap();
    std::fs::write(
        snapshot.join("Empty.class"),
        njavac::compile(source_text, "Empty.java").unwrap(),
    )
    .unwrap();
    (directory, source, snapshot)
}

fn run_offline(directory: &Path, source: &Path, snapshot: &Path, compiler: &Path) -> Output {
    run_offline_with_javap(
        directory,
        source,
        snapshot,
        compiler,
        Path::new("/usr/bin/true"),
    )
}

fn run_offline_with_javap(
    directory: &Path,
    source: &Path,
    snapshot: &Path,
    compiler: &Path,
    javap: &Path,
) -> Output {
    Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .args(["--offline", "--snapshot-dir"])
        .arg(snapshot)
        .args(["--njavac"])
        .arg(compiler)
        .arg("--javap")
        .arg(javap)
        .arg("--out-dir")
        .arg(directory.join("out"))
        .arg(source)
        .output()
        .unwrap()
}

fn script(directory: &Path, name: &str, body: &str) -> PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&path, permissions).unwrap();
    path
}

fn matching_compiler(directory: &Path, snapshot: &Path) -> PathBuf {
    let class_path = snapshot.join("Empty.class");
    let quoted = format!(
        "'{}'",
        class_path.display().to_string().replace('\'', "'\"'\"'")
    );
    script(
        directory,
        "matching",
        &format!("out=$2; mkdir -p \"$out\"; cp {quoted} \"$out/Empty.class\""),
    )
}

#[test]
fn offline_correctness_produces_no_report() {
    let (directory, source, snapshot) = prepare("focused");
    let compiler = matching_compiler(&directory, &snapshot);
    let output = run_offline(&directory, &source, &snapshot, &compiler);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("correctness only; no report generated")
    );
    assert!(!directory.read_dir().unwrap().any(|entry| {
        entry
            .unwrap()
            .path()
            .extension()
            .is_some_and(|extension| extension == "json")
    }));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn usage_errors_exit_two_without_panicking() {
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .args(["--samples", "bad"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked"));

    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .arg(OsString::from_vec(vec![0xff]))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked"));
}

#[test]
fn compiler_failure_missing_output_and_wrong_output_are_distinct_failures() {
    let (directory, source, snapshot) = prepare("failures");

    let failing = script(&directory, "failing", "echo sentinel-error >&2; exit 7");
    let output = run_offline(&directory, &source, &snapshot, &failing);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        stderr.contains("status")
            && stderr.contains("sentinel-error")
            && stderr.contains("command:")
    );

    let stale_dir = directory.join("out/njavac");
    std::fs::create_dir_all(&stale_dir).unwrap();
    std::fs::copy(snapshot.join("Empty.class"), stale_dir.join("Empty.class")).unwrap();
    let output = run_offline(&directory, &source, &snapshot, Path::new("/usr/bin/true"));
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("output missing"));

    let wrong = script(
        &directory,
        "wrong",
        "out=$2; mkdir -p \"$out\"; printf wrong > \"$out/Empty.class\"; exit 0",
    );
    let output = run_offline(&directory, &source, &snapshot, &wrong);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("fixtures differed"));

    let output = run_offline_with_javap(
        &directory,
        &source,
        &snapshot,
        &wrong,
        Path::new("/usr/bin/false"),
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("javap failed"));

    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn record_writes_njavac_snapshots_without_invoking_javac() {
    let (directory, _source, _snapshot) = prepare("record");
    let source_text = "public class Empty { public static void main(String[] args) {} }\n";
    let fixtures = directory.join("fixtures");
    std::fs::create_dir(&fixtures).unwrap();
    std::fs::write(fixtures.join("Empty.java"), source_text).unwrap();
    let bytes = njavac::compile(source_text, "Empty.java").unwrap();
    let class_path = directory.join("snapshot.class");
    std::fs::write(&class_path, &bytes).unwrap();
    let quoted = format!(
        "'{}'",
        class_path.display().to_string().replace('\'', "'\"'\"'")
    );
    let compiler = script(
        &directory,
        "record-compiler",
        &format!("out=$2; mkdir -p \"$out\"; cp {quoted} \"$out/Empty.class\""),
    );
    let recorded = directory.join("recorded");
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .args(["--record", "--fixtures"])
        .arg(&fixtures)
        .args(["--snapshot-dir"])
        .arg(&recorded)
        .args(["--njavac"])
        .arg(&compiler)
        .args(["--out-dir"])
        .arg(directory.join("out"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("njavac snapshots"));
    assert!(!stdout.contains("from the configured javac"));
    assert_eq!(std::fs::read(recorded.join("Empty.class")).unwrap(), bytes);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn live_behavioral_mode_reports_compilation_and_determinism_failures() {
    let (directory, source, snapshot) = prepare("live-failures");
    let observer = directory.join("Observer.java");
    std::fs::write(&observer, "// observer placeholder\n").unwrap();

    let compiler = matching_compiler(&directory, &snapshot);
    let failing_javac = script(
        &directory,
        "failing-javac",
        "echo javac-sentinel >&2; exit 7",
    );
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .args(["--no-performance"])
        .arg(&source)
        .args(["--javac"])
        .arg(&failing_javac)
        .args(["--njavac"])
        .arg(&compiler)
        .args(["--java", "/usr/bin/true", "--observer"])
        .arg(&observer)
        .args(["--out-dir"])
        .arg(directory.join("out-compile"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("javac correctness preflight"));
    assert!(stderr.contains("javac-sentinel"));

    let valid = directory.join("valid.class");
    let repeated = directory.join("repeated.class");
    std::fs::copy(snapshot.join("Empty.class"), &valid).unwrap();
    std::fs::copy(snapshot.join("Empty.class"), &repeated).unwrap();
    let mut bytes = std::fs::read(&repeated).unwrap();
    *bytes.last_mut().unwrap() ^= 0xff;
    std::fs::write(&repeated, bytes).unwrap();
    let quote = |path: &Path| format!("'{}'", path.display().to_string().replace('\'', "'\"'\"'"));
    let javac = script(
        &directory,
        "copy-javac",
        &format!(
            "out=$2; mkdir -p \"$out\"; cp {} \"$out/Empty.class\"",
            quote(&valid)
        ),
    );
    let counter = directory.join("njavac-calls");
    let compiler = script(
        &directory,
        "nondeterministic-njavac",
        &format!(
            "out=$2; mkdir -p \"$out\"; if [ -f {} ]; then cp {} \"$out/Empty.class\"; else : > {}; cp {} \"$out/Empty.class\"; fi",
            quote(&counter),
            quote(&repeated),
            quote(&counter),
            quote(&valid),
        ),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .args(["--no-performance"])
        .arg(&source)
        .args(["--javac"])
        .arg(&javac)
        .args(["--njavac"])
        .arg(&compiler)
        .args(["--java", "/usr/bin/true", "--observer"])
        .arg(&observer)
        .args(["--out-dir"])
        .arg(directory.join("out-determinism"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stdout.contains("non-deterministic njavac output"),
        "{stdout}"
    );
    assert!(stderr.contains("failed behavioral correctness"), "{stderr}");

    let invalid_compiler = script(
        &directory,
        "invalid-class-njavac",
        "out=$2; mkdir -p \"$out\"; printf not-a-class > \"$out/Empty.class\"",
    );
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .args(["--no-performance"])
        .arg(&source)
        .args(["--javac"])
        .arg(&javac)
        .args(["--njavac"])
        .arg(&invalid_compiler)
        .args(["--java", "/usr/bin/true", "--observer"])
        .arg(&observer)
        .args(["--out-dir"])
        .arg(directory.join("out-invalid"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("invalid class file"), "{stdout}");

    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn resource_child_and_allocation_helper_protocols_work_end_to_end() {
    if cfg!(all(
        target_os = "linux",
        target_env = "gnu",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )) {
        for (command, outcome) in [
            ("/usr/bin/true", "success"),
            ("/usr/bin/false", "child_failure"),
            ("/definitely/missing", "spawn_failure"),
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
                .args(["--resource-child", command])
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(response["outcome"], outcome);
        }
    }

    let output = Command::new(env!("CARGO_BIN_EXE_benchmark_alloc"))
        .arg("--selftest-accounting")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let (directory, source, _snapshot) = prepare("allocation-preflight");
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark_alloc"))
        .arg("--verify-only")
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("allocation instrumentation verified for 1 fixtures")
    );
    std::fs::remove_dir_all(directory).unwrap();
}
