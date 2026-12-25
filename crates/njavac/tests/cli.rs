use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static SERIAL: AtomicUsize = AtomicUsize::new(0);

/// A new directory with source files, deleted when dropped.
struct Sources(PathBuf);

impl Sources {
    fn new(files: &[(&str, &str)]) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "njavac-cli-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed),
        ));
        std::fs::create_dir(&directory).unwrap();
        std::fs::create_dir(directory.join("out")).unwrap();
        for (name, text) in files {
            let path = directory.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Self(directory)
    }

    /// Run the command in this directory with the JDK of the tests.
    fn run<A: AsRef<OsStr>>(&self, args: &[A]) -> Output {
        self.run_with_home(Some(&jdk()), args)
    }

    fn run_with_home<A: AsRef<OsStr>>(&self, home: Option<&OsStr>, args: &[A]) -> Output {
        self.command(home).args(args).output().unwrap()
    }

    fn command(&self, home: Option<&OsStr>) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_njavac"));
        match home {
            Some(home) => command.env("JAVA_HOME", home),
            None => command.env_remove("JAVA_HOME"),
        };
        command.current_dir(&self.0).env_remove("CLASSPATH");
        command
    }

    fn read(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).unwrap()
    }

    fn class_files(&self, directory: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.0.join(directory))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| Path::new(name).extension().is_some_and(|e| e == "class"))
            .collect();
        names.sort();
        names
    }
}

impl Drop for Sources {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The directory of the JDK of the tests.
fn jdk() -> OsString {
    std::env::var_os("JAVA_HOME").expect("the tests need JAVA_HOME")
}

/// The class `name` of `files` compiled together.
fn class_bytes(files: &[(&str, &str)], name: &str) -> Vec<u8> {
    let units: Vec<_> = files
        .iter()
        .map(|&(source_file, source)| njavac::SourceUnit {
            source,
            source_file,
        })
        .collect();
    njavac::compile_units(&units, &njavac::library_of(Some(jdk()), NO_JDK))
        .unwrap()
        .into_iter()
        .flat_map(|unit| unit.classes)
        .find(|class| class.binary_name == name)
        .unwrap()
        .bytes
}

fn assert_refused(output: &Output, messages: &[&str]) {
    assert_eq!(output.status.code(), Some(1));
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    let found: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with("njavac: "))
        .collect();
    assert_eq!(found.len(), messages.len(), "{stderr}");
    for (line, message) in found.iter().zip(messages) {
        assert!(line.starts_with(&format!("njavac: {message}")), "{stderr}");
    }
}

const FIRST: (&str, &str) = (
    "a/First.java",
    "class Helper {}\npublic class First { Second second = new Second(); }\nclass Last {}\n",
);
const SECOND: (&str, &str) = (
    "b/Second.java",
    "public class Second { int f(First first) { return new Helper().hashCode(); } }\n",
);

#[test]
fn files_that_use_each_other_compile_in_both_orders() {
    let files = [FIRST, SECOND];
    for order in [[FIRST.0, SECOND.0], [SECOND.0, FIRST.0]] {
        let sources = Sources::new(&[FIRST, SECOND, ("out/Last.class", "stale")]);
        let output = sources.run(&["-d", "out", order[0], order[1]]);
        assert!(output.status.success(), "{output:?}");
        let output = sources.run(&order);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            sources.class_files("out"),
            ["First.class", "Helper.class", "Last.class", "Second.class"]
        );
        assert_eq!(
            sources.class_files("a"),
            ["First.class", "Helper.class", "Last.class"]
        );
        assert_eq!(sources.class_files("b"), ["Second.class"]);
        for (directory, name) in [
            ("a", "First"),
            ("a", "Helper"),
            ("a", "Last"),
            ("b", "Second"),
        ] {
            let expected = class_bytes(&files, name);
            assert_eq!(sources.read(&format!("out/{name}.class")), expected);
            assert_eq!(sources.read(&format!("{directory}/{name}.class")), expected);
        }
    }
}

#[test]
fn an_error_in_one_file_leaves_no_new_class_file() {
    let bad = ("Bad.java", "class Good {}\nclass Bad { int x = true; }\n");
    let sources = Sources::new(&[FIRST, SECOND, bad]);
    std::fs::write(sources.0.join("out/First.class"), "old").unwrap();
    // The repeated file does not count when the message finds the file at fault.
    let output = sources.run(&["-d", "out", FIRST.0, FIRST.0, SECOND.0, "Bad.java"]);
    assert_refused(&output, &["Bad.java:2:"]);
    assert_eq!(sources.class_files("out"), ["First.class"]);
    assert_eq!(sources.read("out/First.class"), b"old");

    let output = sources.run(&["-d", "missing", "Bad.java"]);
    assert_refused(&output, &["Bad.java:2:"]);
    assert!(sources.0.join("missing").is_dir());

    let output = sources.run(&["No.java", FIRST.0, "a", SECOND.0]);
    assert_refused(&output, &["No.java: ", "a: "]);
    assert!(sources.class_files("a").is_empty());

    // One class in two files.
    let sources = Sources::new(&[FIRST, SECOND, ("Last.java", "class Last {}\n")]);
    let output = sources.run(&["Last.java", FIRST.0, SECOND.0]);
    assert_refused(&output, &["a/First.java:3:7: "]);
    assert!(sources.class_files(".").is_empty());
}

#[test]
fn only_an_input_of_the_same_directory_and_name_is_skipped() {
    let other = ("b/First.java", "class Other {}\n");
    let alone = ("a/First.java", "class First {}\n");
    let sources = Sources::new(&[alone, other, ("Bare.java", "class Bare {}\n")]);
    std::os::unix::fs::symlink("a", sources.0.join("linked")).unwrap();
    let output = sources.run(&[
        "a/First.java",
        "a/First.java",
        "out/../a/First.java",
        "linked/First.java",
        "Bare.java",
        "./Bare.java",
        "Bare.java",
    ]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stderr, b"");
    assert_eq!(sources.class_files("a"), ["First.class"]);
    assert_eq!(sources.class_files("."), ["Bare.class"]);

    // Equal names in different directories are different files.
    let output = sources.run(&["a/First.java", "b/First.java"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(sources.class_files("b"), ["Other.class"]);

    // A link in another directory is another source, here with the same class.
    std::fs::create_dir(sources.0.join("c")).unwrap();
    std::os::unix::fs::symlink("../a/First.java", sources.0.join("c/First.java")).unwrap();
    let output = sources.run(&["a/First.java", "c/First.java"]);
    assert_refused(&output, &["c/First.java:1:7: "]);
    let output = sources.run(&["c/First.java"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(sources.class_files("c"), ["First.class"]);
}

#[test]
fn an_old_class_file_that_cannot_be_removed_stops_the_run() {
    let sources = Sources::new(&[
        ("a/One.java", "class One {}\n"),
        ("b/Two.java", "class Two {}\n"),
        ("c/Three.java", "class Three {}\n"),
        ("a/One.class", "old"),
        ("b/Two.class/file", ""),
        ("c/Three.class", "old"),
    ]);
    let output = sources.run(&["a/One.java", "b/Two.java", "c/Three.java"]);
    assert_refused(&output, &["b/Two.class: "]);
    assert!(sources.class_files("a").is_empty());
    assert_eq!(sources.read("c/Three.class"), b"old");
}

#[test]
fn a_failed_write_stops_the_run() {
    let large = format!(
        "class One {{}}\nclass Two {{ String s = \"{}\"; }}\nclass Three {{}}\n",
        "x".repeat(20_000)
    );
    let sources = Sources::new(&[("One.java", &large), ("Four.java", "class Four {}\n")]);
    // A file-size limit of 8 or 16 KiB, reported as an error instead of a signal.
    let output = Command::new("sh")
        .args(["-c", "trap '' XFSZ; ulimit -f 16; exec \"$0\" \"$@\""])
        .arg(env!("CARGO_BIN_EXE_njavac"))
        .args(["-d", "out", "One.java", "Four.java"])
        .current_dir(&sources.0)
        .output()
        .unwrap();
    assert_refused(&output, &["out/Two.class: "]);
    assert_eq!(
        sources.read("out/One.class"),
        class_bytes(&[("One.java", &large)], "One")
    );
    assert!(!sources.0.join("out/Three.class").exists());
    assert!(!sources.0.join("out/Four.class").exists());
}

#[test]
fn links_between_old_class_files_are_replaced() {
    let pair = ("a/One.java", "class One {}\nclass Helper { int one; }\n");
    for link in [
        std::fs::hard_link::<PathBuf, PathBuf>,
        std::os::unix::fs::symlink::<PathBuf, PathBuf>,
    ] {
        let sources = Sources::new(&[pair, ("a/One.class", "old")]);
        let directory = std::fs::canonicalize(&sources.0).unwrap();
        link(
            directory.join("a/One.class"),
            directory.join("a/Helper.class"),
        )
        .unwrap();
        let output = sources.run(&["a/One.java"]);
        assert!(output.status.success(), "{output:?}");
        for name in ["One", "Helper"] {
            assert_eq!(
                sources.read(&format!("a/{name}.class")),
                class_bytes(&[pair], name)
            );
        }
    }
}

/// A program that needs a class of the JDK, and one that needs none.
const USER: (&str, &str) = ("User.java", "class User { Math math; }\n");
const PLAIN: (&str, &str) = (
    "Plain.java",
    "class Plain { Object f(String s) { return s + 1; } }\n",
);
const NO_JDK: &str = "no JDK is given: use --system or set JAVA_HOME";

/// A name that is not UTF-8.
fn unusual(name: &str) -> OsString {
    let mut bytes = name.as_bytes().to_vec();
    bytes.push(0xff);
    OsString::from_vec(bytes)
}

fn assert_usage(output: &Output, message: &str) {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(message), "{stderr}");
    assert!(
        stderr.contains("usage: njavac [--system <jdk>] [-cp <path>] [-d <dir>] <file.java>"),
        "{stderr}"
    );
}

#[test]
fn only_a_program_that_uses_the_jdk_needs_one() {
    let sources = Sources::new(&[USER, PLAIN, ("out/User.class", "old"), ("empty/x", "")]);
    for home in [None, Some(OsStr::new("")), Some(OsStr::new("absent"))] {
        let output = sources.run_with_home(home, &["-d", "out", "Plain.java"]);
        assert!(output.status.success(), "{output:?}");
        let message = match home {
            Some(home) if !home.is_empty() => "absent/lib/modules: ",
            _ => NO_JDK,
        };
        let output = sources.run_with_home(home, &["-d", "out", "Plain.java", "User.java"]);
        assert_refused(&output, &[message]);
        assert_eq!(sources.class_files("out"), ["Plain.class", "User.class"]);
        assert_eq!(sources.read("out/User.class"), b"old");
        let output = sources.run_with_home(home, &["-d", "empty", "Plain.java", "User.java"]);
        assert_refused(&output, &[message]);
        assert!(sources.class_files("empty").is_empty());
    }
}

#[test]
fn the_last_system_option_wins_over_the_environment() {
    let sources = Sources::new(&[USER, ("text/lib/modules", &"no image ".repeat(20))]);
    let home = Some(OsStr::new("home"));
    for (args, message) in [
        (
            &["--system", "first", "User.java"][..],
            "first/lib/modules: ",
        ),
        (
            &["--system", "first", "User.java", "--system", "last"],
            "last/lib/modules: ",
        ),
        (
            &["--system", "text", "User.java"],
            "text/lib/modules: the file is not a JDK image",
        ),
        (&["User.java"], "home/lib/modules: "),
    ] {
        assert_refused(&sources.run_with_home(home, args), &[message]);
    }
}

#[test]
fn wrong_arguments_are_usage_errors() {
    let sources = Sources::new(&[PLAIN]);
    for (args, message) in [
        (
            &["Plain.java", "--system"][..],
            "--system needs a directory",
        ),
        (
            &["--system", "", "Plain.java"],
            "--system needs a directory",
        ),
        (&["Plain.java", "-d"], "-d needs a directory"),
        (
            &["--class-path", "a", "Plain.java", "-classpath"],
            "a class path is missing",
        ),
        (&["--class-pathx=a"], "unknown option: --class-pathx=a"),
        (&["-cp=a"], "unknown option: -cp=a"),
        (&["-"], "unknown option: -"),
        (&["--source", "Plain.java"], "unknown option: --source"),
        (&[], "no source files"),
    ] {
        assert_usage(&sources.run(args), message);
    }
    assert_usage(&sources.run(&[unusual("-x")]), "unknown option: -x");
    assert!(sources.class_files(".").is_empty());
}

#[test]
fn paths_need_not_be_utf_8() {
    let sources = Sources::new(&[PLAIN, USER]);
    let plain = OsString::from("Plain.java");
    let user = OsString::from("User.java");
    let system = OsString::from("--system");
    let home = unusual("home");
    let link = unusual("jdk");
    std::os::unix::fs::symlink(jdk(), sources.0.join(&link)).unwrap();

    let args = [
        system.clone(),
        link.clone(),
        "-d".into(),
        unusual("out"),
        plain.clone(),
    ];
    let output = sources.run_with_home(Some(&link), &args);
    assert!(output.status.success(), "{output:?}");
    assert!(sources.0.join(unusual("out")).join("Plain.class").is_file());

    for output in [
        sources.run(&[system, home.clone(), user.clone()]),
        sources.run_with_home(Some(&home), &[user]),
    ] {
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.starts_with("njavac: home\u{fffd}/lib/modules: "),
            "{stderr}"
        );
    }

    let output = sources.run(&[unusual("--class-path="), plain.clone()]);
    assert!(output.status.success(), "{output:?}");
    std::fs::remove_file(sources.0.join("Plain.class")).unwrap();

    let output = sources.run(&[plain, unusual("Source")]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.ends_with(": the path is not UTF-8\n"), "{stderr}");
    assert!(sources.class_files(".").is_empty());
}

#[test]
fn a_file_without_classes_gives_no_class_file() {
    let sources = Sources::new(&[("Empty.java", ";\n"), PLAIN]);
    let output = sources.run(&["-d", "out", "Empty.java", "Plain.java"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(sources.class_files("out"), ["Plain.class"]);
}

#[test]
fn the_last_class_path_wins_over_the_environment() {
    let sources = Sources::new(&[
        ("a/Used.java", "class Used { int a; }\n"),
        ("b/Used.java", "class Used { int b; }\n"),
        (
            "A.java",
            "class A { int f(Used used) { return used.a; } }\n",
        ),
        (
            "B.java",
            "class B { int f(Used used) { return used.b; } }\n",
        ),
        ("bad/some.jar", "PK\u{3}\u{4}"),
        ("bad/more.JAR", "no archive"),
        ("bad/less.Jar", "no archive"),
        ("bad/a:b.jar", "no archive"),
        ("root.jar", "no archive"),
        ("text", "no archive"),
    ]);
    for source in ["a/Used.java", "b/Used.java"] {
        assert!(sources.run(&[source]).status.success());
    }
    let run = |variable: Option<&str>, args: &[&str]| {
        let mut command = sources.command(Some(&jdk()));
        if let Some(variable) = variable {
            command.env("CLASSPATH", variable);
        }
        command.args(args).args(["-d", "out"]).output().unwrap()
    };
    for (variable, args) in [
        (None, &["-cp", "a", "A.java"][..]),
        (None, &["A.java", "-classpath", "b", "--class-path", "a"]),
        (None, &["--class-path=a", "A.java"]),
        (None, &["-cp", "text:absent:a:b", "A.java"]),
        (Some("a"), &["A.java"]),
        (Some("a"), &["-cp", "b", "B.java"]),
        (Some("bad/some.jar"), &["-cp", "b", "B.java"]),
        (None, &["-cp", "a/*:absent/*:bad/*/:a", "A.java"]),
    ] {
        let output = run(variable, args);
        assert!(output.status.success(), "{variable:?} {args:?}: {output:?}");
    }

    // An empty entry, also of an empty path, is the current directory.
    std::fs::copy(sources.0.join("a/Used.class"), sources.0.join("Used.class")).unwrap();
    for (variable, args) in [
        (None, &["A.java"][..]),
        (Some(""), &["A.java"]),
        (Some("b"), &["-cp", "", "A.java"]),
        (None, &["-cp", "absent:", "A.java"]),
    ] {
        let output = run(variable, args);
        assert!(output.status.success(), "{variable:?} {args:?}: {output:?}");
    }
    // Neither the current directory nor the variable adds to the option.
    let output = run(Some("a"), &["-cp", "b", "A.java"]);
    assert_refused(&output, &["A.java:1:"]);
    for (path, file) in [
        ("bad/some.jar", "bad/some.jar"),
        ("a:bad/some.jar", "bad/some.jar"),
        ("bad/*", "bad/more.JAR"),
        ("*", "root.jar"),
    ] {
        let message = format!("njavac: {file}: the file is not a JAR file");
        for output in [
            run(None, &["-cp", path, "A.java"]),
            run(Some(path), &["A.java"]),
        ] {
            assert_eq!(output.status.code(), Some(1));
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(stderr.contains(&message), "{stderr}");
        }
    }
}
