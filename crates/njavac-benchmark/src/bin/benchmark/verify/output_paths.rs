//! Where the command writes the classes of packages.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::correctness::OwnedTempRoot;

const FILES: [(&str, &str); 6] = [
    (
        "src/A.java",
        "package p.q; public class A {}\nclass Side {}\n",
    ),
    ("src/r/A.java", "package r; class A { p.q.A a; }\n"),
    ("src/B.java", "package s; class B {}\nclass A {}\n"),
    (
        "src/Wrong.java",
        "package s; class Wrong { int x = true; }\n",
    ),
    ("out/p/q/A.class", "old"),
    ("src/A.class", "old"),
];

/// One command, the message with which it fails, or an empty one, and the files that it
/// writes.
struct Run {
    options: &'static [&'static str],
    sources: &'static [&'static str],
    message: &'static str,
    expected: &'static [&'static str],
}

/// The files below a directory with their contents, and the directories without.
type Snapshot = BTreeMap<PathBuf, Option<Vec<u8>>>;

fn snapshot(directory: &Path) -> Result<Snapshot, String> {
    let mut found = Snapshot::new();
    let mut open = vec![directory.to_path_buf()];
    while let Some(next) = open.pop() {
        let context = |error| format!("cannot read {}: {error}", next.display());
        for entry in std::fs::read_dir(&next).map_err(context)? {
            let path = entry.map_err(context)?.path();
            let name = path.strip_prefix(directory).expect("the path is below it");
            let content = if path.is_dir() {
                open.push(path.clone());
                None
            } else {
                Some(std::fs::read(&path).map_err(context)?)
            };
            found.insert(name.to_path_buf(), content);
        }
    }
    Ok(found)
}

/// Run `njavac`, which takes the JDK from the environment, for some of [`FILES`], and
/// compare the class files that it writes.
pub(super) fn verify_output_paths(njavac: &str) -> Result<(), String> {
    let with_output = &["-d", "out"];
    let runs = [
        Run {
            options: with_output,
            sources: &["src/A.java", "src/r/A.java", "src/B.java"],
            message: "",
            expected: &[
                "out/p/q/A.class",
                "out/p/q/Side.class",
                "out/r/A.class",
                "out/s/A.class",
                "out/s/B.class",
            ],
        },
        // Beside the source, whatever the package.
        Run {
            options: &[],
            sources: &["src/A.java", "src/r/A.java"],
            message: "",
            expected: &["src/A.class", "src/Side.class", "src/r/A.class"],
        },
        Run {
            options: &[],
            sources: &["src/A.java", "src/r/../B.java"],
            message: "two classes of this command",
            expected: &[],
        },
        Run {
            options: with_output,
            sources: &["src/A.java", "src/Wrong.java"],
            message: "src/Wrong.java:1:",
            expected: &[],
        },
        Run {
            options: with_output,
            sources: &["src/r/A.java"],
            message: "src/r/A.java:1:",
            expected: &[],
        },
    ];
    for Run {
        options,
        sources,
        message,
        expected,
    } in runs
    {
        let temp = OwnedTempRoot::new("output-paths")?;
        for (name, content) in FILES {
            let path = temp.path().join(name);
            path.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, content))
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        }
        let before = snapshot(temp.path())?;
        let output = Command::new(njavac)
            .args(options)
            .args(sources)
            .current_dir(temp.path())
            .output()
            .map_err(|error| format!("{njavac} could not start: {error}"))?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        let after = snapshot(temp.path())?;
        let written: Vec<_> = after
            .iter()
            .filter(|&(path, content)| content.is_some() && before.get(path) != Some(content))
            .map(|(path, _)| path.display().to_string())
            .collect();
        // A failed command changes nothing.
        let is_expected = if message.is_empty() {
            output.status.success() && written == expected
        } else {
            !output.status.success() && stderr.contains(message) && after == before
        };
        if !is_expected {
            return Err(format!(
                "njavac {options:?} {sources:?}: wrote {written:?}: {stderr}"
            ));
        }
    }
    Ok(())
}
