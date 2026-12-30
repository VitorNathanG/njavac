use std::ffi::OsString;
use std::fmt::Write as _;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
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

fn library() -> njavac::Library {
    njavac::library_of(
        Some(std::env::var_os("JAVA_HOME").expect("the tests need JAVA_HOME")),
        "no JDK",
    )
}

fn compile_one(source: &str, source_file: &str) -> Vec<u8> {
    let mut classes = njavac::compile(source, source_file, &library()).unwrap();
    assert_eq!(classes.len(), 1);
    classes.remove(0).bytes
}

fn prepare(name: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let directory = test_directory(name);
    let source = directory.join("Empty.java");
    let source_text = "public class Empty { public static void main(String[] args) {} }\n";
    std::fs::write(&source, source_text).unwrap();
    let class_file = directory.join("Empty.class");
    std::fs::write(&class_file, compile_one(source_text, "Empty.java")).unwrap();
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

#[test]
fn a_report_measures_every_class_in_new_directories() {
    let directory = test_directory("report");
    let sources = [
        (
            "Double/Double.java",
            "public class Double { public static void main(String[] args) { new Part(); } }\n",
        ),
        ("Double/Part.java", "class Part {}\n"),
        (
            "Empty.java",
            "public class Empty { public static void main(String[] args) {} }\nclass Extra {}\n",
        ),
    ];
    write_tree(&directory.join("fixtures"), &sources);
    let out_dir = directory.join("out");
    write_tree(&out_dir, &[("Extra.class", "foreign")]);
    let units = sources.map(|(source_file, source)| njavac::SourceUnit {
        source,
        source_file,
    });
    let classes: Vec<_> = njavac::compile_units(&units, &library())
        .unwrap()
        .into_iter()
        .flat_map(|unit| unit.classes)
        .collect();
    for class in &classes {
        let path = directory.join(format!("{}.class", class.binary_name));
        std::fs::write(path, &class.bytes).unwrap();
    }
    // Each run must start with an empty directory.
    let compiler = |name: &str, files: &str| {
        let body = format!(
            "if [ \"$1\" = -version ]; then echo scripted; exit; fi\n[ -z \"$(ls -A \"$2\")\" ] || exit 8\ncd {} && cp {files} \"$2\"",
            quote(&directory),
        );
        script(&directory, name, &body)
    };
    let complete = compiler(
        "complete",
        "Double.class Part.class Empty.class Extra.class",
    );
    let partial = compiler("partial", "Double.class Part.class Empty.class");
    let without_part = compiler("without-part", "Double.class Empty.class Extra.class");
    let report = directory.join("report.json");
    let run = |javac: &Path, njavac: &Path| {
        Command::new(env!("CARGO_BIN_EXE_benchmark"))
            .args(["--samples", "2", "--warmup", "1", "--rounds", "20"])
            .arg("--fixtures")
            .arg(directory.join("fixtures"))
            .arg("--javac")
            .arg(javac)
            .arg("--njavac")
            .arg(njavac)
            .arg("--alloc-helper")
            .arg(env!("CARGO_BIN_EXE_benchmark_alloc"))
            .arg("--out-dir")
            .arg(&out_dir)
            .arg("--json")
            .arg(&report)
            .env("NJAVAC_BENCHMARK_ALLOW_HOST", "1")
            .output()
            .unwrap()
    };

    for (javac, njavac, class) in [
        (&partial, &complete, "Extra.class"),
        (&complete, &partial, "Extra.class"),
        (&complete, &without_part, "Part.class"),
    ] {
        let output = run(javac, njavac);
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("omitted") && stderr.contains(class),
            "{stderr}"
        );
        assert!(!report.exists());
    }

    let output = run(&complete, &complete);
    assert!(output.status.success(), "{output:?}");
    let bytes: usize = classes.iter().map(|class| class.bytes.len()).sum();
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&report).unwrap()).unwrap();
    let workload = &json["workload"];
    assert_eq!(workload["output_class_bytes"], bytes);
    assert_eq!(workload["files"], 3);
    let minimal = workload["minimal_input_fixture"].as_str().unwrap();
    assert!(minimal.ends_with("Empty.java"), "{minimal}");
    let performance = &json["measurements"]["performance"];
    assert_eq!(performance["whole_corpus_cli_compile"]["files"], 3);
    assert_eq!(
        performance["minimal_input_fresh_process_compile"]["files"],
        1
    );

    assert_eq!(
        std::fs::read(out_dir.join("Extra.class")).unwrap(),
        b"foreign"
    );
    assert_eq!(out_dir.read_dir().unwrap().count(), 1);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn only_a_report_needs_a_fixture_of_one_file() {
    let directory = test_directory("only-directories");
    write_tree(
        &directory.join("fixtures"),
        &[
            ("Pair/Pair.java", "class Pair {}"),
            ("Pair/Part.java", "class Part {}"),
            ("Two/Part.java", "class Part {}"),
            ("Two/Two.java", "class Two {}"),
            ("Linked/Linked.java", "class Linked { Part part; }"),
            ("Linked/class-path/Part.java", "public class Part {}"),
        ],
    );
    let compiler = script(&directory, "compiler", "echo scripted");
    let report = directory.join("report.json");
    let run = |arguments: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_benchmark"))
            .args(arguments)
            .arg("--fixtures")
            .arg(directory.join("fixtures"))
            .arg("--javac")
            .arg(&compiler)
            .arg("--njavac")
            .arg(&compiler)
            .arg("--alloc-helper")
            .arg(env!("CARGO_BIN_EXE_benchmark_alloc"))
            .arg("--out-dir")
            .arg(directory.join("out"))
            .env("NJAVAC_BENCHMARK_ALLOW_HOST", "1")
            .output()
            .unwrap()
    };
    let output = run(&["--verify-instrumentation"]);
    assert!(output.status.success(), "{output:?}");
    let selection = "2 fixtures, without 1 with a library";
    assert!(
        String::from_utf8_lossy(&output.stdout).contains(selection),
        "{output:?}"
    );

    let output = run(&["--json", report.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no fixture of one file for the minimal input"),
        "{stderr}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(selection), "{stdout}");
    assert!(!report.exists());
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn the_speed_counts_the_lines_of_all_fixtures_and_compares_them_with_a_minimum() {
    let directory = test_directory("speed");
    // A blank line is a line, too. With files, the slow compiler has less than 101 kLOC/s.
    let blank_lines = "\n".repeat(20_000);
    let pair = &format!("class Pair {{\n{blank_lines}}}\n");
    write_tree(
        &directory.join("fixtures"),
        &[
            ("One.java", "class One {}\n"),
            ("Pair/Pair.java", pair),
            ("Pair/Part.java", "class Part {}\n"),
            ("Linked/Linked.java", "class Linked { Base base; }\n"),
            ("Linked/class-path/Base.java", "public class Base {}\n"),
        ],
    );
    let slow = |name: &str, classes: &str| {
        let body = format!("sleep 0.2 && cd \"$2\" && touch {classes}");
        script(&directory, name, &body)
    };
    let complete = slow("complete", "One.class Pair.class Part.class");
    let partial = slow("partial", "One.class Pair.class");
    let power = "a power mode";
    let run = |njavac: &Path, minimum: &str| {
        Command::new(env!("CARGO_BIN_EXE_benchmark"))
            .args([
                "--speed",
                "--samples",
                "2",
                "--warmup",
                "1",
                "--minimum",
                minimum,
            ])
            .arg("--fixtures")
            .arg(directory.join("fixtures"))
            .arg("--njavac")
            .arg(njavac)
            .arg("--out-dir")
            .arg(directory.join("out"))
            .env("NJAVAC_BENCHMARK_ALLOW_HOST", "1")
            .env("NJAVAC_BENCH_POWER_MODE", power)
            .output()
            .unwrap()
    };
    let output = run(&complete, "101");
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for text in [
        "3 files, 20004 lines",
        power,
        "of 2 runs",
        "minimum 101 kLOC/s for the fastest in memory: met, ",
    ] {
        assert!(stdout.contains(text), "{stdout}");
    }
    let time = |name: &str| -> f64 {
        let line = stdout.lines().find_map(|line| line.strip_prefix(name));
        let time = line.unwrap().split_whitespace().next().unwrap();
        time.parse().unwrap()
    };
    assert!(time("with files") >= 200.0, "{stdout}");
    let output = run(&partial, "1");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Part.class"));
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_comparison_names_each_program_with_another_result() {
    let directory = test_directory("compare");
    let programs = directory.join("programs");
    write_tree(
        &programs,
        &[
            ("fixtures/Bytes.java", ""),
            ("fixtures/Linked/Linked.java", ""),
            ("fixtures/Linked/class-path/Lib.java", ""),
            ("fixtures/Name.java", ""),
            ("fixtures/Pair/Pair.java", ""),
            ("fixtures/Pair/Part.java", ""),
            ("corpus/Printed.java", ""),
            ("corpus/Refused.java", ""),
            ("corpus/Same.java", ""),
            ("corpus/Status.java", ""),
        ],
    );
    // Each version writes classes or a message for the source files after `-d DIRECTORY`.
    let compiler = |name: &str, bytes: &str, class: &str, message: &str, status: &str| {
        let body = format!(
            "cd \"$2\" && shift 2; case \"$*\" in \
             */Bytes.java) printf {bytes} >Bytes.class;; \
             -cp*/Linked.java) touch Linked.class;; \
             */Name.java) touch {class}.class;; \
             */Printed.java) echo {message};; \
             */Pair.java*/Part.java) touch Pair.class Part.class;; \
             */Refused.java) printf 'same line\\n{message}\\n' >&2; exit 1;; \
             */Same.java) printf same >Same.class;; \
             */Status.java) echo 'status {status}' >&2; exit {status};; \
             *) exit 9;; esac"
        );
        script(&directory, name, &body)
    };
    let base = compiler("base", "abcd", "Name", "old", "1");
    let current = compiler("current", "abxd", "Other", "new", "0");
    let observer = directory.join("Observe.java");
    std::fs::write(&observer, "").unwrap();
    let replies = Replies::new(&directory, "java").compiled("Lib", &[("Lib", b"library")]);
    let java = replies.java(&directory, "java", &source_worker(&observer), None);
    let compare = |current: &Path, path: Option<&Path>| {
        Command::new(env!("CARGO_BIN_EXE_benchmark"))
            .arg("--compare")
            .arg(&base)
            .arg("--njavac")
            .arg(current)
            .arg("--javac")
            .arg(&java)
            .arg("--java")
            .arg(&java)
            .arg("--observer")
            .arg(&observer)
            .args(path)
            .current_dir(&programs)
            .output()
            .unwrap()
    };

    let output = compare(&base, None);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "8 programs, of which the base compiles 6\nall results are equal\n"
    );

    let output = compare(&current, None);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "  DIFFERENT  fixtures/Bytes.java  (class Bytes from byte 2)\n\
         \x20 DIFFERENT  fixtures/Name.java  (missing class Name)\n\
         \x20 DIFFERENT  corpus/Printed.java  (`old` -> `new`)\n\
         \x20 DIFFERENT  corpus/Refused.java  (`old` -> `new`)\n\
         \x20 DIFFERENT  corpus/Status.java  (exit status: 1: status 1 -> exit status: 0: status 0)\n\
         8 programs, of which the base compiles 6\n"
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("5/8 programs"));

    let same = Path::new("corpus/Same.java");
    assert!(compare(&current, Some(same)).status.success());
    std::fs::remove_dir_all(directory).unwrap();
}

fn quote(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\"'\"'"))
}

fn copy_compiler(directory: &Path, name: &str, class_file: &Path) -> PathBuf {
    script(
        directory,
        name,
        &format!("cp {} \"$2/Empty.class\"", quote(class_file)),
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

/// Replies of a scripted observer: a directory for each kind of request, with a
/// file for each fixture and a `default` for the others.
struct Replies(PathBuf);

impl Replies {
    fn new(directory: &Path, name: &str) -> Self {
        let root = directory.join(format!("{name}-replies"));
        for request in ["compile", "pair", "candidate"] {
            std::fs::create_dir_all(root.join(request)).unwrap();
        }
        let returned = encode_observation(0, "");
        std::fs::write(root.join("candidate/default"), &returned).unwrap();
        Self(root).pair("default", &returned, &returned)
    }

    fn compiled(self, fixture: &str, classes: &[(&str, &[u8])]) -> Self {
        let mut reply = 1i32.to_be_bytes().to_vec();
        encode_class_set(&mut reply, classes);
        std::fs::write(self.0.join("compile").join(fixture), reply).unwrap();
        self
    }

    fn refused(self, fixture: &str, diagnostics: &str) -> Self {
        self.refused_at(fixture, diagnostics, "", 0)
    }

    fn refused_at(self, fixture: &str, diagnostics: &str, file: &str, line: i32) -> Self {
        let mut reply = 0i32.to_be_bytes().to_vec();
        encode_frame(&mut reply, diagnostics.as_bytes());
        encode_frame(&mut reply, file.as_bytes());
        reply.extend(line.to_be_bytes());
        std::fs::write(self.0.join("compile").join(fixture), reply).unwrap();
        self
    }

    fn pair(self, fixture: &str, reference: &[u8], candidate: &[u8]) -> Self {
        std::fs::write(
            self.0.join("pair").join(fixture),
            [reference, candidate].concat(),
        )
        .unwrap();
        self
    }

    /// A `java` that accepts only `worker` as the arguments after the JVM options,
    /// and ends at a request that has no reply.
    fn java(&self, directory: &Path, name: &str, worker: &str, capture: Option<&Path>) -> PathBuf {
        let ready = printf_octal(&READY_BYTES);
        let input = capture.map_or(String::new(), |path| format!("tee {} | ", quote(path)));
        script(
            directory,
            name,
            &format!(
                r#"if [ "$*" != "-Xverify:all -XX:-ShowCodeDetailsInExceptionMessages "{worker} ]; then exit 99; fi
replies={replies}
number() {{
  set -- $(dd bs=1 count=4 2>/dev/null | od -An -tu1)
  [ $# -eq 4 ] || return 1
  echo $(( ($1 << 24) | ($2 << 16) | ($3 << 8) | $4 ))
}}
frame() {{ length=$(number) && dd bs=1 count="$length" 2>/dev/null; }}
class_set() {{
  classes=$(number) || return 1
  while [ "$classes" -gt 0 ]; do frame >/dev/null; frame >/dev/null; classes=$((classes - 1)); done
}}
reply() {{ if [ -f "$replies/$1/$2" ]; then cat "$replies/$1/$2"; else cat "$replies/$1/default"; fi; }}
serve() {{
  printf '{ready}'
  while opcode=$(dd bs=1 count=1 2>/dev/null | od -An -tu1) && [ -n "$opcode" ]; do
    if [ $opcode -eq 2 ]; then
      frame >/dev/null
      number >/dev/null
      source=$(frame)
      reply compile "$(basename "$source" .java)" || exit 1
    else
      name=$(frame)
      class_set
      class_set
      if [ $opcode -eq 0 ]; then kind=pair; else kind=candidate; fi
      reply $kind "$name" || exit 1
    fi
  done
}}
{input}serve"#,
                replies = quote(&self.0),
            ),
        )
    }
}

fn source_worker(observer: &Path) -> String {
    quote(&std::fs::canonicalize(observer).unwrap())
}

fn encode_class_set(out: &mut Vec<u8>, classes: &[(&str, &[u8])]) {
    out.extend_from_slice(&(classes.len() as i32).to_be_bytes());
    for (name, bytes) in classes {
        encode_frame(out, name.as_bytes());
        encode_frame(out, bytes);
    }
}

fn encode_frame(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as i32).to_be_bytes());
    out.extend_from_slice(bytes);
}

#[test]
fn live_focused_correctness_produces_no_report() {
    let (directory, source, class_file, observer) = prepare("focused-live");
    let ref_bytes = std::fs::read(&class_file).unwrap();
    let cand_bytes = compile_one(
        "public class Empty { public static void main(String[] args) { int k = 1; } }\n",
        "Empty.java",
    );
    assert_ne!(ref_bytes, cand_bytes);
    let cand_file = directory.join("EmptyCand.class");
    std::fs::write(&cand_file, &cand_bytes).unwrap();
    let njavac = copy_compiler(&directory, "cand-compiler", &cand_file);
    let capture = directory.join("observer-request.bin");
    let java = Replies::new(&directory, "pass")
        .compiled("Empty", &[("Empty", &ref_bytes)])
        .java(
            &directory,
            "fake-java-pass",
            &source_worker(&observer),
            Some(&capture),
        );
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .arg(&source)
        .arg("--javac")
        .arg("/usr/bin/true")
        .arg("--njavac")
        .arg(&njavac)
        .arg("--java")
        .arg(&java)
        .arg("--observer")
        .arg(&observer)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut expected_req = vec![2u8];
    encode_frame(&mut expected_req, b"");
    expected_req.extend(1i32.to_be_bytes());
    encode_frame(&mut expected_req, source.to_str().unwrap().as_bytes());
    expected_req.push(0);
    encode_frame(&mut expected_req, b"Empty");
    encode_class_set(&mut expected_req, &[("Empty", &ref_bytes)]);
    encode_class_set(&mut expected_req, &[("Empty", &cand_bytes)]);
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
fn a_fixture_argument_is_named_by_its_real_directory() {
    let directory = test_directory("arguments");
    write_tree(
        &directory,
        &[("Pair/Pair.java", ""), ("Pair/Part.java", "")],
    );
    let run = |argument: &str| {
        Command::new(env!("CARGO_BIN_EXE_benchmark"))
            .args(["--javac", "/usr/bin/true", "--njavac", "/usr/bin/true"])
            .args(["--java", "/usr/bin/true", "--observer", "Pair.java"])
            .arg(argument)
            .current_dir(directory.join("Pair"))
            .output()
            .unwrap()
    };
    let output = run("Part.java");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("belongs to the directory fixture"),
        "{stderr}"
    );
    let output = run(".");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot start behavior observer for Pair:"),
        "{stderr}"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

fn write_tree(root: &Path, files: &[(&str, &str)]) {
    std::fs::create_dir_all(root).unwrap();
    for (name, content) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
}

#[test]
fn correctness_reports_the_failure_of_each_fixture_in_order() {
    let directory = test_directory("failures");
    let fixtures = directory.join("fixtures");
    let trees = directory.join("trees");
    let observer = directory.join("Observe.java");
    std::fs::write(&observer, "// placeholder observer\n").unwrap();
    let out_dir = directory.join("out");
    let temp_dir = directory.join("temp");
    std::fs::create_dir_all(&temp_dir).unwrap();
    write_tree(&out_dir.join("njavac"), &[("Left.class", "main")]);

    type Files = &'static [(&'static str, &'static str)];
    // Each fixture with the files of its first compilation, those of the second one if
    // they differ, and its result.
    let cases: [(&str, Files, Option<Files>, &str); 16] = [
        (
            "Pass",
            &[("Pass.class", "main"), ("Other.class", "other")],
            None,
            "PASS  Pass  (9 bytes;",
        ),
        (
            "Refused",
            &[],
            None,
            "FAIL  Refused  (njavac compilation failed with status",
        ),
        (
            "NoReference",
            &[("NoReference.class", "main")],
            None,
            "FAIL  NoReference  (reference compilation refused: reference-sentinel)",
        ),
        (
            "Nested",
            &[("Nested.class", "main")],
            Some(&[("Nested.class", "main"), ("p/q/Third.class", "")]),
            "FAIL  Nested  (non-deterministic njavac output: unexpected class p.q.Third)",
        ),
        (
            "Foreign",
            &[("Foreign.class", "main"), ("p/notes.txt", "")],
            None,
            "notes.txt is not a class file)",
        ),
        (
            "DottedPackage",
            &[
                ("DottedPackage.class", "main"),
                ("p.q/Other.class", "other"),
            ],
            None,
            "p.q is not a class file)",
        ),
        (
            "Dotted",
            &[("Dotted.class", "main"), ("p.Other.class", "other")],
            None,
            "p.Other.class is not a class file)",
        ),
        (
            "Bytes",
            &[("Bytes.class", "main"), ("Other.class", "other")],
            Some(&[("Bytes.class", "main"), ("Other.class", "otter")]),
            "FAIL  Bytes  (non-deterministic njavac output: class Other (first diff at byte 2; lengths 5 vs 5))",
        ),
        (
            "Behavior",
            &[("Behavior.class", "main"), ("Other.class", "other")],
            None,
            "FAIL  Behavior  (observed behavior differs",
        ),
        (
            "Load",
            &[("Load.class", "main"), ("Other.class", "other")],
            None,
            "FAIL  Load  (candidate class failed verification or loading: termination=LoadFailed, detail=\"structural: load-sentinel\"",
        ),
        (
            "Shared",
            &[("Shared.class", "main"), ("Other.class", "other")],
            None,
            "Pass.java also declares class Other)",
        ),
        (
            "HidingObject",
            &[("HidingObject.class", "main"), ("Object.class", "other")],
            None,
            "FAIL  HidingObject  (class Object hides java.lang.Object in other fixtures)",
        ),
        (
            "HidingString",
            &[("HidingString.class", "main"), ("String.class", "other")],
            None,
            "FAIL  HidingString  (class String hides java.lang.String in other fixtures)",
        ),
        (
            "Order",
            &[("Order.class", "main")],
            None,
            "FAIL  Order  (non-deterministic njavac output: class Other (first diff at byte 0; lengths 13 vs 11))",
        ),
        (
            "Hiding",
            &[("Hiding.class", "main"), ("System.class", "other")],
            None,
            "FAIL  Hiding  (class System hides java.lang.System in other fixtures)",
        ),
        (
            "Zero",
            &[("Zero.class", "main")],
            None,
            "PASS  Zero  (4 bytes;",
        ),
    ];
    let returned = encode_observation(0, "");
    let mut replies = Replies::new(&directory, "failures")
        .pair(
            "Behavior",
            &returned,
            &encode_observation(1, "java.lang.Error"),
        )
        .pair(
            "Load",
            &returned,
            &encode_observation(2, "structural: load-sentinel"),
        );
    for (index, (name, first, repeat, _)) in cases.iter().enumerate() {
        // The run sorts its fixtures by path.
        let group = fixtures.join(format!("{index:02}"));
        if *name == "Order" {
            write_tree(
                &group.join(name),
                &[("Order.java", ""), ("Another.java", "")],
            );
        } else {
            write_tree(&group, &[(&format!("{name}.java"), "")]);
        }
        write_tree(&trees.join("njavac").join(name), first);
        write_tree(
            &trees.join("njavac-repeat").join(name),
            repeat.unwrap_or(first),
        );
        replies = match *name {
            "NoReference" => replies.refused(name, "reference-sentinel\n"),
            "HidingObject" => replies.compiled(name, &[(name, b"main"), ("Object", b"other")]),
            "HidingString" => replies.compiled(name, &[(name, b"main"), ("String", b"other")]),
            "Hiding" => replies.compiled(name, &[(name, b"main"), ("System", b"other")]),
            "Zero" => replies.compiled(name, &[(name, b"main")]),
            _ => replies.compiled(name, &[(name, b"main"), ("Other", b"other")]),
        };
    }
    let njavac = script(
        &directory,
        "tree-njavac",
        &format!(
            "name=$(basename \"$2\")\nif [ \"$name\" = Refused ]; then echo njavac-sentinel >&2; exit 9; fi\ncp -R {}/\"$(basename \"$(dirname \"$2\")\")/$name/.\" \"$2\"\nif [ \"$name\" = Order ]; then basename \"$3\" > \"$2/Other.class\"; fi",
            quote(&trees)
        ),
    );
    let run = |java: &Path| {
        Command::new(env!("CARGO_BIN_EXE_benchmark"))
            .arg("--no-performance")
            .arg("--fixtures")
            .arg(&fixtures)
            .arg("--javac")
            .arg("/usr/bin/true")
            .arg("--njavac")
            .arg(&njavac)
            .arg("--java")
            .arg(java)
            .arg("--observer")
            .arg(&observer)
            .arg("--out-dir")
            .arg(&out_dir)
            .env("TMPDIR", &temp_dir)
            .output()
            .unwrap()
    };

    let output = run(&replies.java(&directory, "java", &source_worker(&observer), None));
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut rest = &*stdout;
    for (_, _, _, expected) in &cases {
        let position = rest
            .find(expected)
            .unwrap_or_else(|| panic!("missing or misplaced {expected:?} in:\n{stdout}"));
        rest = &rest[position + expected.len()..];
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("14/16 fixtures failed correctness. First failure: Refused: ")
            && stderr.contains("njavac-sentinel"),
        "{stderr}"
    );

    // The run deletes its own directory, and leaves the output directory alone.
    assert_eq!(temp_dir.read_dir().unwrap().count(), 0);
    assert!(out_dir.join("njavac/Left.class").is_file());
    assert_eq!(out_dir.read_dir().unwrap().count(), 1);

    // A rejected reply that the observer is still writing ends the run.
    std::fs::write(replies.0.join("compile/Behavior"), [7; 1 << 20]).unwrap();
    let output = run(&replies.java(&directory, "java-reply", &source_worker(&observer), None));
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("reference compiler failed for Behavior") && !stderr.contains("panicked"),
        "{stderr}"
    );

    // The observer ends at the first request without a reply.
    std::fs::remove_file(replies.0.join("pair/default")).unwrap();
    let output = run(&replies.java(&directory, "java-abort", &source_worker(&observer), None));
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("behavior observer failed for Pass") && !stderr.contains("panicked"),
        "{stderr}"
    );
    let output = run(Path::new("/usr/bin/true"));
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot start behavior observer for Pass"),
        "{stderr}"
    );

    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn the_corpus_reports_each_unexpected_result_of_a_compiler() {
    let directory = test_directory("corpus");
    let observer = directory.join("Observe.java");
    std::fs::write(&observer, "// placeholder observer\n").unwrap();
    let marked = "x // error: NJS0001\n";
    // Each program below `refused` with the commands of its compilation, and its result.
    let error = |line: u32| format!("echo \"njavac: $3:{line}:1: error[NJS0001]: scripted\" >&2");
    let refused = [
        ("Right", format!("{}; exit 1", error(1)), "PASS"),
        (
            "OtherLine",
            format!("{}; exit 1", error(2)),
            "at corpus/refused/OtherLine.java:2 instead of",
        ),
        (
            "Panic",
            format!("{}; exit 101", error(1)),
            "njavac ended with exit status: 101",
        ),
        (
            "Signal",
            "kill -9 $$".to_owned(),
            "njavac ended with signal: 9",
        ),
        (
            "Twice",
            format!("{0}; {0}; exit 1", error(1)),
            "njavac gave no single diagnostic",
        ),
        (
            "Silent",
            "exit 1".to_owned(),
            "njavac gave no single diagnostic",
        ),
        (
            "Leftover",
            format!("{}; touch \"$2/A.class\"; exit 1", error(1)),
            "njavac left output",
        ),
        (
            "Accepted",
            "printf main > \"$2/Accepted.class\"".to_owned(),
            "njavac accepts the program",
        ),
        (
            "ReferenceCrash",
            format!("{}; exit 1", error(1)),
            "the reference compiler crashes on the program without a first error at",
        ),
        (
            "ReferenceLine",
            format!("{}; exit 1", error(1)),
            "without a first error at",
        ),
        (
            "ReferenceAccepts",
            format!("{}; exit 1", error(1)),
            "the reference compiler accepts the program",
        ),
    ];
    let mut replies = Replies::new(&directory, "corpus")
        .compiled("default", &[("Any", b"class")])
        .refused_at("ReferenceCrash", "stack trace", "", -1);
    for (name, ..) in &refused {
        write_tree(
            &directory,
            &[(&format!("corpus/refused/{name}.java"), marked)],
        );
        let line = match *name {
            "ReferenceCrash" | "ReferenceAccepts" => continue,
            "ReferenceLine" => 2,
            _ => 1,
        };
        let file = format!("corpus/refused/{name}.java");
        replies = replies.refused_at(name, "reason", &file, line);
    }
    // `encode_observation` has no output, so these programs state none.
    let threw = encode_observation(1, "java.lang.Error");
    std::fs::write(
        directory.join("corpus-replies/candidate/Fixed"),
        encode_observation(0, ""),
    )
    .unwrap();
    std::fs::write(directory.join("corpus-replies/candidate/Broken"), &threw).unwrap();
    let replies = replies.refused_at("Differs", "reason", "corpus/divergences/Differs.java", 1);
    write_tree(
        &directory,
        &[
            ("corpus/unsupported/Valid.java", marked),
            ("corpus/divergences/Differs.java", "x // javac: error\n"),
            ("corpus/divergences/Differs.out", ""),
            ("corpus/divergences/Fixed.java", ""),
            ("corpus/divergences/Fixed.out", ""),
            ("corpus/divergences/Broken.java", ""),
            ("corpus/divergences/Broken.out", ""),
            ("corpus/divergences/Random.java", ""),
            ("corpus/divergences/Random.out", ""),
        ],
    );
    let mut arms = String::new();
    for (name, commands, _) in &refused {
        writeln!(arms, "{name}) {commands};;").unwrap();
    }
    let njavac = script(
        &directory,
        "njavac",
        &format!(
            "name=$(basename \"$3\" .java)\ncase $name in\n{arms}Valid) {}; exit 1;;\nRandom) printf \"$2\" > \"$2/Random.class\";;\n*) printf main > \"$2/$name.class\";;\nesac",
            error(1)
        ),
    );
    let java = replies.java(&directory, "java", &source_worker(&observer), None);
    let run = |arguments: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_benchmark"))
            .current_dir(&directory)
            .arg("--corpus")
            .args(arguments)
            .args(["--javac", "/usr/bin/true"])
            .arg("--njavac")
            .arg(&njavac)
            .arg("--java")
            .arg(&java)
            .arg("--observer")
            .arg(&observer)
            .output()
            .unwrap()
    };
    let output = run(&[]);
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let divergences = [
        ("divergences/Broken", "java.lang.Error"),
        ("divergences/Differs", "PASS"),
        (
            "divergences/Fixed",
            "the reference compiler gives the stated output, too",
        ),
        ("divergences/Random", "non-deterministic njavac output"),
        ("unsupported/Valid", "PASS"),
    ];
    let expected = refused
        .iter()
        .map(|(name, _, result)| (format!("refused/{name}"), *result))
        .chain(divergences.map(|(name, result)| (name.to_owned(), result)));
    for (name, result) in expected {
        let place = format!("  corpus/{name}.java  (");
        let line = stdout.lines().find(|line| line.contains(&place));
        let line = line.unwrap_or_else(|| panic!("no result of {name}: {stdout}"));
        assert!(line.contains(result), "{line}");
        assert_eq!(line.starts_with("  PASS"), result == "PASS", "{line}");
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("13/16 programs failed. First failure: corpus/divergences/Broken.java: "),
        "{stderr}"
    );

    assert!(run(&["corpus/refused/Right.java"]).status.success());
    assert!(run(&["./corpus/unsupported/"]).status.success());
    let missing = run(&["corpus/refused/Missing.java"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no case of the corpus"));

    // The observations of both compilers get the class of the library.
    write_tree(
        &directory,
        &[
            ("corpus/divergences/Linked/Linked.java", ""),
            ("corpus/divergences/Linked/Linked.out", ""),
            ("corpus/divergences/Linked/class-path/a/Part.java", ""),
        ],
    );
    let capture = directory.join("requests.bin");
    let java = Replies::new(&directory, "linked")
        .compiled("default", &[("Linked", b"reference")])
        .compiled("Part", &[("a.Part", b"library")])
        .java(
            &directory,
            "linked-java",
            &source_worker(&observer),
            Some(&capture),
        );
    let njavac = script(
        &directory,
        "linked-njavac",
        "[ \"$3 $(cat \"$4/a/Part.class\") $5\" = \"-cp library corpus/divergences/Linked/Linked.java\" ] \
         && printf candidate > \"$2/Linked.class\"",
    );
    let requests = |mode: &str| {
        Command::new(env!("CARGO_BIN_EXE_benchmark"))
            .current_dir(&directory)
            .args([mode, "corpus/divergences/Linked"])
            .args(["--javac", "/usr/bin/true"])
            .arg("--njavac")
            .arg(&njavac)
            .arg("--java")
            .arg(&java)
            .arg("--observer")
            .arg(&observer)
            .output()
            .unwrap();
        std::fs::read(&capture).unwrap()
    };
    let linked = |emitted: &'static [u8]| [("Linked", emitted), ("a.Part", b"library".as_slice())];
    let reference = linked(b"reference");
    let candidate = linked(b"candidate");
    for (mode, opcode, first, second) in [
        ("--corpus", 1u8, [].as_slice(), candidate.as_slice()),
        ("--corpus", 1, &[], &reference),
        ("--no-performance", 0, &reference, &candidate),
    ] {
        let mut observation = vec![opcode];
        encode_frame(&mut observation, b"Linked");
        encode_class_set(&mut observation, first);
        encode_class_set(&mut observation, second);
        let requests = requests(mode);
        assert!(
            requests
                .windows(observation.len())
                .any(|it| it == observation),
            "{mode}: {}",
            String::from_utf8_lossy(&requests)
        );
    }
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
    let bytes = std::fs::read(&class_file).unwrap();
    let replies = Replies::new(&directory, "env").compiled("Empty", &[("Empty", &bytes)]);
    let java = replies.java(&directory, "fake-java-env", &source_worker(&observer), None);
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
    let local_java = replies.java(
        &directory,
        "fake-java-local",
        &source_worker(&local_observer),
        None,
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
    let dir_java = replies.java(
        &directory,
        "fake-java-dir",
        &format!("\"-cp \"{}\" Observe\"", quote(&canonical_dir)),
        None,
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

    let refusing_java = Replies::new(&directory, "refusing")
        .refused("default", "reference-sentinel")
        .java(&directory, "refusing-java", &source_worker(&observer), None);

    for mode_flag in ["--verify-observer", "--verify-boundaries"] {
        let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
            .current_dir(&empty_cwd)
            .arg("--njavac")
            .arg("/nonexistent/njavac")
            .arg("--alloc-helper")
            .arg("/nonexistent/benchmark_alloc")
            .arg(mode_flag)
            .arg("--javac")
            .arg("/usr/bin/true")
            .arg("--java")
            .arg(&refusing_java)
            .arg("--observer")
            .arg(&observer)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{mode_flag}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("reference-sentinel"),
            "{mode_flag}: {stderr}"
        );
        assert!(!stderr.contains("panicked"), "{mode_flag}: {stderr}");
    }

    // The reference is compiled first, so only then is a missing JDK the failure.
    let accepting_java = Replies::new(&directory, "accepting")
        .compiled("default", &[("Any", b"class")])
        .java(
            &directory,
            "accepting-java",
            &source_worker(&observer),
            None,
        );
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .arg("--verify-boundaries")
        .args(["--njavac", "/nonexistent/njavac"])
        .args(["--alloc-helper", "/nonexistent/benchmark_alloc"])
        .args(["--javac", "/usr/bin/true"])
        .arg("--java")
        .arg(&accepting_java)
        .arg("--observer")
        .arg(&observer)
        .env_remove("JAVA_HOME")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no JDK is given"), "{stderr}");

    let fixtures_dir = directory.join("fixtures");
    std::fs::create_dir_all(&fixtures_dir).unwrap();
    let fixture_source = "public class Empty { public static void main(String[] args) {} }\n";
    std::fs::write(fixtures_dir.join("Empty.java"), fixture_source).unwrap();
    let class_bytes = compile_one(fixture_source, "Empty.java");
    let class_file = directory.join("Empty.class");
    std::fs::write(&class_file, &class_bytes).unwrap();
    let copy_njavac = copy_compiler(&directory, "copy-njavac", &class_file);
    let linked = fixtures_dir.join("Client");
    write_tree(
        &linked,
        &[
            ("Client.java", "class Client { Part part; }"),
            ("class-path/Part.java", "public class Part {}"),
        ],
    );
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .arg("--verify-all")
        .arg("--fixtures")
        .arg(&fixtures_dir)
        .arg("--javac")
        .arg("/usr/bin/true")
        .arg("--njavac")
        .arg(&copy_njavac)
        .arg("--alloc-helper")
        .arg(env!("CARGO_BIN_EXE_benchmark_alloc"))
        .arg("--java")
        .arg(&refusing_java)
        .arg("--observer")
        .arg(&observer)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("FAIL  correctness"), "{stdout}");
    assert!(stdout.contains("FAIL  corpus"), "{stdout}");
    assert!(stdout.contains("FAIL  verify-observer"), "{stdout}");
    assert!(stdout.contains("FAIL  verify-boundaries"), "{stdout}");
    assert!(stdout.contains("PASS  verify-instrumentation"), "{stdout}");
    for mode in ["correctness: ", "verify-observer: ", "verify-boundaries: "] {
        let failure = stderr.lines().find(|line| line.contains(mode));
        assert!(
            failure.is_some_and(|line| line.contains("reference-sentinel")),
            "{mode}: {stderr}"
        );
    }
    assert!(
        stderr.contains(
            "2/2 fixtures failed correctness. First failure: Client: reference compilation of the library refused: reference-sentinel"
        ),
        "{stderr}"
    );
    std::fs::remove_dir_all(linked).unwrap();

    // A fixture that passes is checked for a name of `java.lang`, which needs a JDK.
    let matching_java = Replies::new(&directory, "matching")
        .compiled("default", &[("Empty", &class_bytes)])
        .java(&directory, "matching-java", &source_worker(&observer), None);
    let output = Command::new(env!("CARGO_BIN_EXE_benchmark"))
        .arg("--verify-all")
        .arg("--fixtures")
        .arg(&fixtures_dir)
        .args(["--javac", "/usr/bin/true"])
        .arg("--njavac")
        .arg(&copy_njavac)
        .arg("--alloc-helper")
        .arg(env!("CARGO_BIN_EXE_benchmark_alloc"))
        .arg("--java")
        .arg(&matching_java)
        .arg("--observer")
        .arg(&observer)
        .env_remove("JAVA_HOME")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    let failure = stderr.lines().find(|line| line.contains("correctness: "));
    assert!(
        failure.is_some_and(|line| line.contains("Empty: no JDK is given")),
        "{stderr}"
    );

    let mut alt_bytes = class_bytes.clone();
    *alt_bytes.last_mut().unwrap() ^= 0xff;
    let alt_file = directory.join("EmptyAlt.class");
    std::fs::write(&alt_file, &alt_bytes).unwrap();
    let nondet_njavac = script(
        &directory,
        "nondet-verify-all-njavac",
        &format!(
            "case $2 in */njavac-repeat/*) cp {} \"$2/Empty.class\";; *) cp {} \"$2/Empty.class\";; esac",
            quote(&alt_file),
            quote(&class_file),
        ),
    );
    // No observer starts for a fixture that fails before its reference compilation.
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
        .output()
        .unwrap();
    assert_eq!(nondet_out.status.code(), Some(1));
    let nondet_stderr = String::from_utf8_lossy(&nondet_out.stderr);
    assert!(
        nondet_stderr.contains(
            "correctness: 1/1 fixtures failed correctness. First failure: Empty: non-deterministic njavac output: class Empty (first diff at byte"
        ),
        "{nondet_stderr}"
    );

    std::fs::remove_dir_all(directory).unwrap();
}
