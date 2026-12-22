use std::ffi::OsString;
use std::fmt::Write as _;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

const READY_BYTES: [u8; 4] = 0x4e4a_4f42_i32.to_be_bytes();
const EMPTY_SHA256: [u8; 32] = [
    0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f, 0xb9, 0x24,
    0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b, 0x78, 0x52, 0xb8, 0x55,
];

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

fn prepare(name: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let directory = test_directory(name);
    let source = directory.join("Empty.java");
    let source_text = "public class Empty { public static void main(String[] args) {} }\n";
    std::fs::write(&source, source_text).unwrap();
    let class_file = directory.join("Empty.class");
    std::fs::write(
        &class_file,
        njavac::compile(source_text, "Empty.java").unwrap(),
    )
    .unwrap();
    let observer = directory.join("Observer.java");
    std::fs::write(&observer, "// fake observer placeholder\n").unwrap();
    (directory, source, class_file, observer)
}

fn script(directory: &Path, name: &str, body: &str) -> PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&path, permissions).unwrap();
    path
}

fn quote(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\"'\"'"))
}

fn copy_compiler(directory: &Path, name: &str, class_file: &Path) -> PathBuf {
    script(
        directory,
        name,
        &format!(
            "out=$2; mkdir -p \"$out\"; cp {} \"$out/Empty.class\"",
            quote(class_file)
        ),
    )
}

fn encode_empty_stream(out: &mut Vec<u8>) {
    out.extend_from_slice(&0i32.to_be_bytes());
    out.extend_from_slice(&0u64.to_be_bytes());
    out.extend_from_slice(&32i32.to_be_bytes());
    out.extend_from_slice(&EMPTY_SHA256);
    out.extend_from_slice(&0i32.to_be_bytes());
}

fn encode_observation(status: i32, detail: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&status.to_be_bytes());
    encode_empty_stream(&mut out);
    encode_empty_stream(&mut out);
    out.extend_from_slice(&(detail.len() as i32).to_be_bytes());
    out.extend_from_slice(detail.as_bytes());
    out
}

fn printf_octal(bytes: &[u8]) -> String {
    let mut escaped = String::with_capacity(bytes.len() * 4);
    for &byte in bytes {
        write!(&mut escaped, "\\{:03o}", byte).unwrap();
    }
    escaped
}

fn fake_java_observer_capturing(
    directory: &Path,
    name: &str,
    expected_observer: &Path,
    ref_obs: &[u8],
    cand_obs: &[u8],
    capture: Option<&Path>,
) -> PathBuf {
    let mut response = Vec::with_capacity(ref_obs.len() + cand_obs.len());
    response.extend_from_slice(ref_obs);
    response.extend_from_slice(cand_obs);
    let ready = printf_octal(&READY_BYTES);
    let pair = printf_octal(&response);
    let canonical_observer = std::fs::canonicalize(expected_observer).unwrap();
    let io_body = match capture {
        Some(path) => {
            let quoted = quote(path);
            format!("dd bs=1 count=1 of={quoted} 2>/dev/null\nprintf '{pair}'\ncat >> {quoted}")
        }
        None => format!("dd bs=1 count=1 >/dev/null 2>&1\nprintf '{pair}'\ncat >/dev/null"),
    };
    script(
        directory,
        name,
        &format!(
            "if [ \"$#\" -ne 3 ] || [ \"$1\" != \"-Xverify:all\" ] || [ \"$2\" != \"-XX:-ShowCodeDetailsInExceptionMessages\" ] || [ \"$3\" != {} ]; then exit 99; fi\nprintf '{ready}'\n{io_body}",
            quote(&canonical_observer)
        ),
    )
}

fn fake_java_observer(
    directory: &Path,
    name: &str,
    expected_observer: &Path,
    ref_obs: &[u8],
    cand_obs: &[u8],
) -> PathBuf {
    fake_java_observer_capturing(directory, name, expected_observer, ref_obs, cand_obs, None)
}

fn encode_frame(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as i32).to_be_bytes());
    out.extend_from_slice(bytes);
}

fn run_live(
    source: &Path,
    no_performance: bool,
    javac: &Path,
    njavac: &Path,
    java: &Path,
    observer: &Path,
    out_dir: &Path,
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_benchmark"));
    if no_performance {
        command.arg("--no-performance");
    }
    command
        .arg(source)
        .arg("--javac")
        .arg(javac)
        .arg("--njavac")
        .arg(njavac)
        .arg("--java")
        .arg(java)
        .arg("--observer")
        .arg(observer)
        .arg("--out-dir")
        .arg(out_dir)
        .output()
        .unwrap()
}

#[test]
fn live_focused_correctness_produces_no_report() {
    let (directory, source, class_file, observer) = prepare("focused-live");
    let ref_bytes = std::fs::read(&class_file).unwrap();
    let cand_bytes = njavac::compile(
        "public class Empty { public static void main(String[] args) { int k = 1; } }\n",
        "Empty.java",
    )
    .unwrap();
    assert_ne!(ref_bytes, cand_bytes);
    let cand_file = directory.join("EmptyCand.class");
    std::fs::write(&cand_file, &cand_bytes).unwrap();
    let javac = copy_compiler(&directory, "ref-compiler", &class_file);
    let njavac = copy_compiler(&directory, "cand-compiler", &cand_file);
    let capture = directory.join("observer-request.bin");
    let returned = encode_observation(0, "");
    let java = fake_java_observer_capturing(
        &directory,
        "fake-java-pass",
        &observer,
        &returned,
        &returned,
        Some(&capture),
    );
    let output = run_live(
        &source,
        false,
        &javac,
        &njavac,
        &java,
        &observer,
        &directory.join("out"),
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut expected_req = vec![0u8];
    encode_frame(&mut expected_req, b"Empty");
    encode_frame(&mut expected_req, &ref_bytes);
    encode_frame(&mut expected_req, &cand_bytes);
    assert_eq!(std::fs::read(&capture).unwrap(), expected_req);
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
fn live_behavioral_mode_reports_compile_missing_determinism_and_load_failures() {
    let (directory, source, class_file, observer) = prepare("live-failures");
    let javac = copy_compiler(&directory, "copy-javac", &class_file);
    let returned = encode_observation(0, "");
    let pass_java = fake_java_observer(&directory, "fake-java-ok", &observer, &returned, &returned);

    let failing_javac = script(
        &directory,
        "failing-javac",
        "echo javac-sentinel >&2; exit 7",
    );
    let output = run_live(
        &source,
        true,
        &failing_javac,
        &javac,
        &pass_java,
        &observer,
        &directory.join("out-javac-fail"),
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("javac correctness preflight"));
    assert!(stderr.contains("javac-sentinel"));

    let failing_njavac = script(
        &directory,
        "failing-njavac",
        "echo njavac-sentinel >&2; exit 9",
    );
    let output = run_live(
        &source,
        true,
        &javac,
        &failing_njavac,
        &pass_java,
        &observer,
        &directory.join("out-njavac-fail"),
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("njavac correctness preflight"));
    assert!(stderr.contains("njavac-sentinel"));

    let stale_out = directory.join("out-missing");
    std::fs::create_dir_all(stale_out.join("njavac")).unwrap();
    std::fs::copy(&class_file, stale_out.join("njavac/Empty.class")).unwrap();
    let output = run_live(
        &source,
        true,
        &javac,
        Path::new("/usr/bin/true"),
        &pass_java,
        &observer,
        &stale_out,
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("output missing"));

    let repeated = directory.join("repeated.class");
    let mut bytes = std::fs::read(&class_file).unwrap();
    *bytes.last_mut().unwrap() ^= 0xff;
    std::fs::write(&repeated, bytes).unwrap();
    let counter = directory.join("njavac-calls");
    let nondet_compiler = script(
        &directory,
        "nondeterministic-njavac",
        &format!(
            "out=$2; mkdir -p \"$out\"; if [ -f {} ]; then cp {} \"$out/Empty.class\"; else : > {}; cp {} \"$out/Empty.class\"; fi",
            quote(&counter),
            quote(&repeated),
            quote(&counter),
            quote(&class_file),
        ),
    );
    let det_out = directory.join("out-determinism");
    let output = run_live(
        &source,
        true,
        &javac,
        &nondet_compiler,
        &pass_java,
        &observer,
        &det_out,
    );
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stdout.contains("non-deterministic njavac output"),
        "{stdout}"
    );
    assert!(stdout.contains("first diff at byte"), "{stdout}");
    assert!(stderr.contains("failed behavioral correctness"), "{stderr}");
    assert!(det_out.join("njavac/Empty.class").is_file());
    assert!(det_out.join("njavac-repeat/Empty.class").is_file());

    let load_failed = encode_observation(2, "structural: expected major version 69, got 68");
    let fail_java = fake_java_observer(
        &directory,
        "fake-java-load-fail",
        &observer,
        &returned,
        &load_failed,
    );
    let output = run_live(
        &source,
        true,
        &javac,
        &javac,
        &fail_java,
        &observer,
        &directory.join("out-load-fail"),
    );
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("candidate class failed verification or loading")
            && stdout.contains("structural: expected major version 69, got 68"),
        "{stdout}"
    );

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

    let (directory, source, _class_file, _observer) = prepare("allocation-preflight");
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

#[test]
fn observer_path_honors_njavac_observer_env_and_single_component_cwd_file() {
    let (directory, source, class_file, observer) = prepare("observer-env");
    let compiler = copy_compiler(&directory, "matching", &class_file);
    let returned = encode_observation(0, "");
    let java = fake_java_observer(&directory, "fake-java-env", &observer, &returned, &returned);
    let empty_cwd = directory.join("empty-cwd");
    std::fs::create_dir_all(&empty_cwd).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .current_dir(&empty_cwd)
        .env("NJAVAC_OBSERVER", &observer)
        .arg("--no-performance")
        .arg(&source)
        .arg("--javac")
        .arg(&compiler)
        .arg("--njavac")
        .arg(&compiler)
        .arg("--java")
        .arg(&java)
        .arg("--out-dir")
        .arg(directory.join("out-env"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("correctness only; no report generated")
    );

    let cwd_with_observer = directory.join("cwd-observer");
    std::fs::create_dir_all(&cwd_with_observer).unwrap();
    let local_observer = cwd_with_observer.join("Observe.java");
    std::fs::write(&local_observer, "// local single-component observer\n").unwrap();
    let local_java = fake_java_observer(
        &directory,
        "fake-java-local",
        &local_observer,
        &returned,
        &returned,
    );
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .current_dir(&cwd_with_observer)
        .env_remove("NJAVAC_OBSERVER")
        .arg("--no-performance")
        .arg(&source)
        .arg("--javac")
        .arg(&compiler)
        .arg("--njavac")
        .arg(&compiler)
        .arg("--java")
        .arg(&local_java)
        .arg("--observer")
        .arg("Observe.java")
        .arg("--out-dir")
        .arg(directory.join("out-local"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("correctness only; no report generated")
    );

    let compiled_observer_dir = directory.join("compiled-observer");
    std::fs::create_dir_all(&compiled_observer_dir).unwrap();
    std::fs::write(compiled_observer_dir.join("Observe.class"), b"fake").unwrap();
    let canonical_dir = std::fs::canonicalize(&compiled_observer_dir).unwrap();
    let ready = printf_octal(&READY_BYTES);
    let mut pair_bytes = Vec::new();
    pair_bytes.extend_from_slice(&returned);
    pair_bytes.extend_from_slice(&returned);
    let pair = printf_octal(&pair_bytes);
    let dir_java = script(
        &directory,
        "fake-java-dir",
        &format!(
            "if [ \"$#\" -ne 5 ] || [ \"$1\" != \"-Xverify:all\" ] || [ \"$2\" != \"-XX:-ShowCodeDetailsInExceptionMessages\" ] || [ \"$3\" != \"-cp\" ] || [ \"$4\" != {} ] || [ \"$5\" != \"Observe\" ]; then exit 99; fi\nprintf '{ready}'\ndd bs=1 count=1 >/dev/null 2>&1\nprintf '{pair}'\ncat >/dev/null",
            quote(&canonical_dir)
        ),
    );
    let dir_output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .arg("--no-performance")
        .arg(&source)
        .arg("--javac")
        .arg(&compiler)
        .arg("--njavac")
        .arg(&compiler)
        .arg("--java")
        .arg(&dir_java)
        .arg("--observer")
        .arg(&compiled_observer_dir)
        .arg("--out-dir")
        .arg(directory.join("out-dir-obs"))
        .output()
        .unwrap();
    assert!(
        dir_output.status.success(),
        "{}",
        String::from_utf8_lossy(&dir_output.stderr)
    );

    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn verify_modes_enforce_cwd_independence_lazy_spawn_and_verify_all_aggregation() {
    let directory = test_directory("verify-cwd-lazy");
    let empty_cwd = directory.join("empty-cwd");
    std::fs::create_dir_all(&empty_cwd).unwrap();
    let observer = directory.join("Observe.java");
    std::fs::write(&observer, "// placeholder observer\n").unwrap();

    for (mode_flag, sentinel) in [
        ("--verify-observer", "verify-observer-javac-sentinel"),
        ("--verify-boundaries", "verify-boundaries-javac-sentinel"),
    ] {
        let failing_javac = script(
            &directory,
            &format!("fail-javac-{sentinel}"),
            &format!("echo {sentinel} >&2; exit 1"),
        );
        let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
            .current_dir(&empty_cwd)
            .arg("--njavac")
            .arg("/nonexistent/njavac")
            .arg("--alloc-helper")
            .arg("/nonexistent/benchmark_alloc")
            .arg(mode_flag)
            .arg("--javac")
            .arg(&failing_javac)
            .arg("--java")
            .arg("/usr/bin/true")
            .arg("--observer")
            .arg(&observer)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{mode_flag}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(sentinel), "{mode_flag}: {stderr}");
        assert!(!stderr.contains("panicked"), "{mode_flag}: {stderr}");
        assert!(!stderr.contains("READY"), "{mode_flag}: {stderr}");
    }

    let fixtures_dir = directory.join("fixtures");
    std::fs::create_dir_all(&fixtures_dir).unwrap();
    let fixture_source = "public class Empty { public static void main(String[] args) {} }\n";
    std::fs::write(fixtures_dir.join("Empty.java"), fixture_source).unwrap();
    let class_bytes = njavac::compile(fixture_source, "Empty.java").unwrap();
    let class_file = directory.join("Empty.class");
    std::fs::write(&class_file, &class_bytes).unwrap();
    let copy_njavac = copy_compiler(&directory, "copy-njavac", &class_file);
    let failing_javac = script(
        &directory,
        "fail-verify-all-javac",
        "echo verify-all-javac-sentinel >&2; exit 1",
    );
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .arg("--verify-all")
        .arg("--fixtures")
        .arg(&fixtures_dir)
        .arg("--javac")
        .arg(&failing_javac)
        .arg("--njavac")
        .arg(&copy_njavac)
        .arg("--alloc-helper")
        .arg(env!("CARGO_BIN_EXE_benchmark_alloc"))
        .arg("--java")
        .arg("/usr/bin/true")
        .arg("--observer")
        .arg(&observer)
        .arg("--out-dir")
        .arg(directory.join("out-verify-all-javac"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("FAIL  correctness"), "{stdout}");
    assert!(stdout.contains("FAIL  verify-observer"), "{stdout}");
    assert!(stdout.contains("FAIL  verify-boundaries"), "{stdout}");
    assert!(stdout.contains("PASS  verify-instrumentation"), "{stdout}");
    assert!(stderr.contains("correctness: "), "{stderr}");
    assert!(stderr.contains("verify-observer: "), "{stderr}");
    assert!(stderr.contains("verify-boundaries: "), "{stderr}");
    assert!(stderr.contains("verify-all-javac-sentinel"), "{stderr}");
    assert!(!stderr.contains("READY"), "{stderr}");

    let mut alt_bytes = class_bytes.clone();
    *alt_bytes.last_mut().unwrap() ^= 0xff;
    let alt_file = directory.join("EmptyAlt.class");
    std::fs::write(&alt_file, &alt_bytes).unwrap();
    let counter = directory.join("verify-all-nondet-count");
    let nondet_njavac = script(
        &directory,
        "nondet-verify-all-njavac",
        &format!(
            "out=$2; mkdir -p \"$out\"; if [ -f {} ]; then cp {} \"$out/Empty.class\"; else : > {}; cp {} \"$out/Empty.class\"; fi",
            quote(&counter),
            quote(&alt_file),
            quote(&counter),
            quote(&class_file),
        ),
    );
    let nondet_out = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .arg("--verify-all")
        .arg("--fixtures")
        .arg(&fixtures_dir)
        .arg("--javac")
        .arg(&copy_njavac)
        .arg("--njavac")
        .arg(&nondet_njavac)
        .arg("--alloc-helper")
        .arg(env!("CARGO_BIN_EXE_benchmark_alloc"))
        .arg("--java")
        .arg("/usr/bin/true")
        .arg("--observer")
        .arg(&observer)
        .arg("--out-dir")
        .arg(directory.join("out-verify-all-nondet"))
        .output()
        .unwrap();
    assert_eq!(nondet_out.status.code(), Some(1));
    let nondet_stderr = String::from_utf8_lossy(&nondet_out.stderr);
    assert!(
        nondet_stderr.contains("correctness: 1/1 fixtures failed behavioral correctness")
            && nondet_stderr
                .contains("njavac output for Empty changed between identical compilations")
            && nondet_stderr.contains("first diff at byte"),
        "{nondet_stderr}"
    );

    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn parallel_multi_fixture_correctness_reports_mixed_failures_and_mid_chunk_abort() {
    let directory = test_directory("parallel-correctness");
    let fixtures_dir = directory.join("fixtures");
    std::fs::create_dir_all(&fixtures_dir).unwrap();
    let observer = directory.join("Observe.java");
    std::fs::write(&observer, "// placeholder observer\n").unwrap();

    let classes_dir = directory.join("classes");
    std::fs::create_dir_all(&classes_dir).unwrap();
    for idx in 0..6 {
        let name = format!("Case{idx}");
        let src =
            format!("public class {name} {{ public static void main(String[] args) {{}} }}\n");
        std::fs::write(fixtures_dir.join(format!("{name}.java")), &src).unwrap();
        let bytes = njavac::compile(&src, &format!("{name}.java")).unwrap();
        std::fs::write(classes_dir.join(format!("{name}.class")), &bytes).unwrap();
    }

    let copy_all = script(
        &directory,
        "copy-all-javac",
        &format!(
            "out=$2; mkdir -p \"$out\"; cp {}/*.class \"$out/\"",
            quote(&classes_dir)
        ),
    );
    let mut alt_case1 = std::fs::read(classes_dir.join("Case1.class")).unwrap();
    *alt_case1.last_mut().unwrap() ^= 0xff;
    let alt_case1_file = directory.join("Case1Alt.class");
    std::fs::write(&alt_case1_file, &alt_case1).unwrap();
    let counter = directory.join("parallel-nondet-count");
    let nondet_case1 = script(
        &directory,
        "nondet-case1",
        &format!(
            "out=$2; mkdir -p \"$out\"; cp {}/*.class \"$out/\"; if [ -f {} ]; then cp {} \"$out/Case1.class\"; else : > {}; fi",
            quote(&classes_dir),
            quote(&counter),
            quote(&alt_case1_file),
            quote(&counter),
        ),
    );

    let returned = encode_observation(0, "");
    let threw = encode_observation(1, "java.lang.ArithmeticException: div");
    let ready = printf_octal(&READY_BYTES);
    let ok_pair = {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&returned);
        bytes.extend_from_slice(&returned);
        printf_octal(&bytes)
    };
    let mismatch_pair = {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&returned);
        bytes.extend_from_slice(&threw);
        printf_octal(&bytes)
    };
    let read_u32_fn = "read_u32() {\n  set -- $(dd bs=1 count=4 2>/dev/null | od -An -tu1)\n  [ $# -eq 4 ] || return 1\n  echo $(( ($1 << 24) | ($2 << 16) | ($3 << 8) | $4 ))\n}";
    // Reads framed protocol requests using POSIX coreutils and mismatches only Case2.
    let mixed_java = script(
        &directory,
        "fake-java-mixed",
        &format!(
            "{read_u32_fn}\nprintf '{ready}'\nwhile [ \"$(dd bs=1 count=1 2>/dev/null | wc -c)\" -eq 1 ]; do\n  nlen=$(read_u32) || break\n  name=$(dd bs=1 count=\"$nlen\" 2>/dev/null)\n  rlen=$(read_u32) || break\n  dd bs=1 count=\"$rlen\" >/dev/null 2>&1\n  clen=$(read_u32) || break\n  dd bs=1 count=\"$clen\" >/dev/null 2>&1\n  if [ \"$name\" = \"Case2\" ]; then\n    printf '{mismatch_pair}'\n  else\n    printf '{ok_pair}'\n  fi\ndone"
        ),
    );
    let mixed = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .arg("--no-performance")
        .arg("--fixtures")
        .arg(&fixtures_dir)
        .arg("--javac")
        .arg(&copy_all)
        .arg("--njavac")
        .arg(&nondet_case1)
        .arg("--java")
        .arg(&mixed_java)
        .arg("--observer")
        .arg(&observer)
        .arg("--out-dir")
        .arg(directory.join("out-mixed"))
        .output()
        .unwrap();
    assert_eq!(mixed.status.code(), Some(1));
    let mixed_stdout = String::from_utf8_lossy(&mixed.stdout);
    let mixed_stderr = String::from_utf8_lossy(&mixed.stderr);
    let expected_lines = [
        "PASS  Case0",
        "FAIL  Case1  (non-deterministic njavac output)",
        "FAIL  Case2  (observed behavior differs",
        "PASS  Case3",
        "PASS  Case4",
        "PASS  Case5",
        "2/6 failed. First failure: Case1",
    ];
    let mut prev_pos = None;
    for needle in expected_lines {
        let pos = mixed_stdout
            .find(needle)
            .unwrap_or_else(|| panic!("missing {needle:?} in:\n{mixed_stdout}"));
        if let Some(prev) = prev_pos {
            assert!(
                prev < pos,
                "out-of-order line {needle:?} in:\n{mixed_stdout}"
            );
        }
        prev_pos = Some(pos);
    }
    assert!(
        mixed_stderr.contains("2/6 fixtures failed behavioral correctness")
            && !mixed_stderr.contains("panicked"),
        "{mixed_stderr}"
    );

    // Drain request 0 completely before replying ok_pair and exiting so the worker
    // succeeds on Case0 and fails mid-chunk on Case1 without a BrokenPipe race.
    let abort_java = script(
        &directory,
        "fake-java-mid-abort",
        &format!(
            "{read_u32_fn}\nprintf '{ready}'\ndd bs=1 count=1 >/dev/null 2>&1\nnlen=$(read_u32) || exit 1\ndd bs=1 count=\"$nlen\" >/dev/null 2>&1\nrlen=$(read_u32) || exit 1\ndd bs=1 count=\"$rlen\" >/dev/null 2>&1\nclen=$(read_u32) || exit 1\ndd bs=1 count=\"$clen\" >/dev/null 2>&1\nprintf '{ok_pair}'\nexit 0"
        ),
    );
    let aborted = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .arg("--no-performance")
        .arg("--fixtures")
        .arg(&fixtures_dir)
        .arg("--javac")
        .arg(&copy_all)
        .arg("--njavac")
        .arg(&copy_all)
        .arg("--java")
        .arg(&abort_java)
        .arg("--observer")
        .arg(&observer)
        .arg("--out-dir")
        .arg(directory.join("out-abort"))
        .output()
        .unwrap();
    assert_eq!(aborted.status.code(), Some(1));
    let abort_stderr = String::from_utf8_lossy(&aborted.stderr);
    assert!(
        abort_stderr.contains("behavior observer failed for Case1")
            && !abort_stderr.contains("panicked"),
        "{abort_stderr}"
    );

    std::fs::remove_dir_all(directory).unwrap();
}
