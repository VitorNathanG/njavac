//! The results of two versions of `njavac` for the same programs.

use std::path::{Path, PathBuf};
use std::process::Output;

use njavac_observe::ClassSet;

use super::Config;
use super::corpus::run_njavac;
use super::correctness::{
    ClassPath, LazyObserver, OwnedTempRoot, first_byte_diff, read_classes, run_chunked,
};
use super::fixture::{Fixture, discover};

/// What a compiler does with a program.
struct Outcome {
    output: Output,
    classes: ClassSet,
}

/// Compile all programs at or below `roots` with `base` and with the compiler of `config`. Fail if
/// an exit status, a message, or a class file differs.
pub(super) fn run(config: &Config, base: &str, roots: &[PathBuf]) -> Result<(), String> {
    let mut programs = Vec::new();
    for root in roots {
        if root.is_dir() {
            programs.extend(discover(root)?);
        } else {
            programs.push(Fixture::at(root)?);
        }
    }
    if programs.is_empty() {
        return Err("no program to compare".to_owned());
    }
    let java = config
        .java
        .as_deref()
        .ok_or_else(|| "reference JVM path was not resolved".to_string())?;
    let temp = OwnedTempRoot::new("compare")?;
    let numbered: Vec<_> = programs.iter().enumerate().collect();
    // A library that does not compile, or output that is no class file, concerns one program.
    let results = run_chunked(
        usize::MAX,
        &numbered,
        || LazyObserver::new(java, config.observer.as_path()),
        |observer, (number, program)| {
            let directory = temp.path().join(number.to_string());
            let library = ClassPath::prepare(observer, &directory, program)?;
            Ok(library.and_then(|library| {
                let compile = |compiler| outcome(compiler, &directory, program, library.as_ref());
                let before = compile(base).map_err(|error| format!("base: {error}"))?;
                let after = compile(&config.njavac)?;
                Ok((before.output.status.success(), difference(&before, &after)))
            }))
        },
    )?;

    let (mut compiled, mut failed) = (0, 0);
    for (program, result) in programs.iter().zip(results) {
        let path = program.path.display();
        let (label, detail) = match result {
            Ok((is_compiled, difference)) => {
                compiled += usize::from(is_compiled);
                let Some(difference) = difference else {
                    continue;
                };
                ("DIFFERENT", difference)
            }
            Err(error) => ("FAIL", error),
        };
        failed += 1;
        println!("  {label}  {path}  ({detail})");
    }
    let total = programs.len();
    println!("{total} programs, of which the base compiles {compiled}");
    if failed == 0 {
        println!("all results are equal");
        return Ok(());
    }
    Err(format!(
        "{failed}/{total} programs have different results or cannot be compared"
    ))
}

/// Both compilers write to the same directory, because a message can contain its name.
fn outcome(
    compiler: &str,
    directory: &Path,
    program: &Fixture,
    library: Option<&ClassPath>,
) -> Result<Outcome, String> {
    let directory = directory.join("classes");
    let output = run_njavac(compiler, &directory, program, library)?;
    let classes = read_classes(&directory)?;
    std::fs::remove_dir_all(&directory)
        .map_err(|error| format!("cannot delete {}: {error}", directory.display()))?;
    Ok(Outcome { output, classes })
}

/// The first difference between the results for one program. The message of a crash can have the
/// number of a thread, so two crashes can differ only in it.
fn difference(before: &Outcome, after: &Outcome) -> Option<String> {
    let (old, new) = (&before.output, &after.output);
    if old.status != new.status {
        let first = |it: &Output| {
            let text = String::from_utf8_lossy(&it.stderr).into_owned();
            let line = text.lines().find(|line| !line.is_empty());
            line.map_or(String::new(), |line| format!(": {line}"))
        };
        let (old_line, new_line) = (first(old), first(new));
        return Some(format!(
            "{}{old_line} -> {}{new_line}",
            old.status, new.status
        ));
    }
    for (old, new) in [(&old.stdout, &new.stdout), (&old.stderr, &new.stderr)] {
        if old != new {
            return Some(line_difference(old, new));
        }
    }
    if let Some(names) = before.classes.name_difference(&after.classes) {
        return Some(names);
    }
    let mut pairs = before.classes.iter().zip(after.classes.iter());
    pairs.find_map(|((name, before), (_, after))| {
        let offset = first_byte_diff(before, after)?;
        Some(format!("class {name} from byte {offset}"))
    })
}

/// The first line that differs between two different texts.
fn line_difference(old: &[u8], new: &[u8]) -> String {
    let lines = |text: &[u8]| -> Vec<String> {
        let lines = text.split(|&byte| byte == b'\n');
        lines.map(|line| line.escape_ascii().to_string()).collect()
    };
    let (old, new) = (lines(old), lines(new));
    let is_different = |&at: &usize| old.get(at) != new.get(at);
    let at = (0..).find(is_different).expect("the texts are different");
    let show = |lines: &[String]| {
        lines
            .get(at)
            .map_or("nothing".into(), |it| format!("`{it}`"))
    };
    format!("{} -> {}", show(&old), show(&new))
}
