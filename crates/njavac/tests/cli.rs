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

    /// Run the command in this directory.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_njavac"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }

    fn read(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).unwrap()
    }

    fn class_files(&self, directory: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.0.join(directory))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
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

fn class_bytes(source: &str, source_file: &str, name: &str) -> Vec<u8> {
    njavac::compile(source, source_file)
        .unwrap()
        .into_iter()
        .find(|class| class.binary_name == name)
        .unwrap()
        .bytes
}

const FIRST: &str = "class Helper {}\npublic class First {}\nclass Last {}\n";
const SECOND: &str = "public class Second {}\n";

#[test]
fn every_class_of_every_source_gets_a_file() {
    let sources = Sources::new(&[
        ("a/First.java", FIRST),
        ("b/Second.java", SECOND),
        ("out/Last.class", "stale"),
    ]);
    let output = sources.run(&["-d", "out", "a/First.java", "b/Second.java"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        sources.class_files("out"),
        ["First.class", "Helper.class", "Last.class", "Second.class"]
    );

    let output = sources.run(&["a/First.java", "b/Second.java"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        sources.class_files("a"),
        ["First.class", "Helper.class", "Last.class"]
    );
    assert_eq!(sources.class_files("b"), ["Second.class"]);

    for name in ["First", "Helper", "Last"] {
        let expected = class_bytes(FIRST, "First.java", name);
        assert_eq!(sources.read(&format!("out/{name}.class")), expected);
        assert_eq!(sources.read(&format!("a/{name}.class")), expected);
    }
    let expected = class_bytes(SECOND, "Second.java", "Second");
    assert_eq!(sources.read("out/Second.class"), expected);
}

#[test]
fn a_source_with_an_error_writes_no_class_and_the_next_one_is_compiled() {
    let sources = Sources::new(&[
        ("Bad.java", "class Good {}\nclass Bad { int x = true; }\n"),
        ("Second.java", SECOND),
    ]);
    let output = sources.run(&["-d", "out", "Bad.java", "Second.java"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("njavac: Bad.java:2:"), "{stderr}");
    assert_eq!(sources.class_files("out"), ["Second.class"]);
}

#[test]
fn only_an_input_of_the_same_directory_and_name_is_skipped() {
    let other = "class First { int other; }\n";
    let sources = Sources::new(&[("a/First.java", FIRST), ("b/First.java", other)]);
    std::os::unix::fs::symlink("a", sources.0.join("linked")).unwrap();
    let output = sources.run(&[
        "a/First.java",
        "a/First.java",
        "out/../a/First.java",
        "linked/First.java",
    ]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stderr, b"");

    // A link in another directory is another source.
    std::fs::create_dir(sources.0.join("c")).unwrap();
    std::os::unix::fs::symlink("../a/First.java", sources.0.join("c/First.java")).unwrap();
    let output = sources.run(&["a/First.java", "c/First.java"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        sources.class_files("c"),
        ["First.class", "Helper.class", "Last.class"]
    );

    // Equal names in different directories are different files.
    let output = sources.run(&["a/First.java", "b/First.java"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        sources.read("b/First.class"),
        class_bytes(other, "First.java", "First")
    );
}

#[test]
fn a_run_never_replaces_a_class_file_that_it_wrote() {
    const ONE: &str = "class One {}\nclass Helper { int one; }\n";
    const TWO: &str = "class Two {}\nclass Helper { int two; }\nclass Three {}\n";
    let files = [
        ("a/One.java", ONE),
        ("a/Two.java", TWO),
        ("a/Second.java", SECOND),
    ];
    let expected = class_bytes(ONE, "One.java", "Helper");
    let assert_refused = |output: Output, file: &str| {
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(file), "{stderr}");
    };

    let sources = Sources::new(&files);
    let output = sources.run(&["-d", "out", "a/One.java", "a/Two.java", "a/Second.java"]);
    assert_refused(output, "out/Helper.class");
    assert_eq!(sources.read("out/Helper.class"), expected);
    assert_eq!(
        sources.class_files("out"),
        ["Helper.class", "One.class", "Second.class", "Two.class"]
    );

    // Two paths to one directory.
    let output = sources.run(&["a/One.java", "out/../a/Two.java"]);
    assert_refused(output, "a/Helper.class");
    assert_eq!(sources.read("a/Helper.class"), expected);

    // An input whose old class file cannot be removed writes nothing.
    let sources = Sources::new(&[files[0], files[2], ("a/Helper.class/file", "")]);
    let output = sources.run(&["a/One.java", "a/Second.java"]);
    assert_refused(output, "a/Helper.class");
    assert!(!sources.0.join("a/One.class").exists());
    assert_eq!(
        sources.read("a/Second.class"),
        class_bytes(SECOND, "Second.java", "Second")
    );

    // Links to one file are replaced, not followed.
    for link in [
        std::fs::hard_link::<PathBuf, PathBuf>,
        std::os::unix::fs::symlink::<PathBuf, PathBuf>,
    ] {
        let sources = Sources::new(&[files[0], ("a/One.class", "old")]);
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
                class_bytes(ONE, "One.java", name)
            );
        }
    }

    // Names that differ only in case denote one file on some file systems.
    const CASES: &str = "class Node { int upper; }\nclass node { int lower; }\n";
    let sources = Sources::new(&[("Cases.java", CASES)]);
    std::fs::write(sources.0.join("probe"), "").unwrap();
    let ignores_case = sources.0.join("PROBE").exists();
    let output = sources.run(&["-d", "out", "Cases.java"]);
    if ignores_case {
        assert_refused(output, "out/node.class");
    } else {
        assert!(output.status.success(), "{output:?}");
    }
    assert_eq!(
        sources.read("out/Node.class"),
        class_bytes(CASES, "Cases.java", "Node")
    );
}
