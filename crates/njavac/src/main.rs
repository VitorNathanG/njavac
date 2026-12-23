#![forbid(unsafe_code)]

//! njavac CLI — compile Java sources to `.class` files, javac-style.
//!
//!   njavac [-d <dir>] <file.java> [<file.java> ...]
//!
//! One invocation compiles its source files together, each once even if it is
//! given several times. Every class gets its own file under `-d <dir>` or beside
//! its source. If a source cannot be read or compiled, no class file is written.
//! Any failure makes the process exit non-zero.

use std::collections::BTreeSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use njavac::SourceUnit;

fn main() -> ExitCode {
    let mut out_dir: Option<PathBuf> = None;
    let mut inputs: Vec<String> = Vec::new();

    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "-d" => {
                out_dir = Some(PathBuf::from(
                    args.next().unwrap_or_else(|| usage("-d needs a directory")),
                ))
            }
            "-h" | "--help" => {
                println!("usage: njavac [-d <dir>] <file.java> [<file.java> ...]");
                return ExitCode::SUCCESS;
            }
            flag if flag.starts_with('-') && flag.len() > 1 => {
                usage(&format!("unknown option: {flag}"))
            }
            _ => inputs.push(a),
        }
    }

    if inputs.is_empty() {
        usage("no source files");
    }
    if let Some(dir) = &out_dir
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        eprintln!("njavac: cannot create {}: {e}", dir.display());
        return ExitCode::FAILURE;
    }

    let result = read_inputs(&inputs)
        .and_then(|inputs| build(&inputs, out_dir.as_deref()).map_err(|message| vec![message]));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(messages) => {
            for message in messages {
                eprintln!("njavac: {message}");
            }
            ExitCode::FAILURE
        }
    }
}

fn build(inputs: &[Input<'_>], out_dir: Option<&Path>) -> Result<(), String> {
    let files = compile(inputs, out_dir)?;
    remove_old_files(&files)?;
    write_files(&files)
}

/// One source file of the command.
struct Input<'a> {
    path: &'a str,
    source: String,
}

/// Read every input once, or give a message for each one that cannot be read.
fn read_inputs(paths: &[String]) -> Result<Vec<Input<'_>>, Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut inputs = Vec::with_capacity(paths.len());
    let mut errors = Vec::new();
    for path in paths {
        if identity(Path::new(path)).is_some_and(|identity| !seen.insert(identity)) {
            continue;
        }
        match std::fs::read_to_string(path) {
            Ok(source) => inputs.push(Input { path, source }),
            Err(e) => errors.push(format!("{path}: {e}")),
        }
    }
    if errors.is_empty() {
        Ok(inputs)
    } else {
        Err(errors)
    }
}

/// A path that is equal for two inputs with the same directory and file name. A
/// link to a source file is another input: its classes go beside the link.
fn identity(input: &Path) -> Option<PathBuf> {
    let parent = match input.parent()? {
        parent if parent.as_os_str().is_empty() => Path::new("."),
        parent => parent,
    };
    Some(std::fs::canonicalize(parent).ok()?.join(input.file_name()?))
}

/// Compile the inputs together. Return the class files with their paths, under
/// `out_dir` or beside the source of each. The error is an ordinary compile
/// diagnostic; internal invariant failures remain Rust panics.
fn compile(
    inputs: &[Input<'_>],
    out_dir: Option<&Path>,
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let units: Vec<_> = inputs
        .iter()
        .map(|input| SourceUnit {
            source: &input.source,
            source_file: input.path,
        })
        .collect();
    let compiled = njavac::compile_units(&units).map_err(|error| {
        let input = &inputs[error.unit];
        error.diagnostic.render(input.path, &input.source)
    })?;
    let mut files = Vec::new();
    for (input, unit) in inputs.iter().zip(compiled) {
        // The parent of a bare filename is empty, which is the current directory.
        let directory = out_dir
            .or_else(|| Path::new(input.path).parent())
            .unwrap_or_else(|| Path::new(""));
        for class in unit.classes {
            let path = directory.join(format!("{}.class", class.binary_name));
            files.push((path, class.bytes));
        }
    }
    Ok(files)
}

fn remove_old_files(files: &[(PathBuf, Vec<u8>)]) -> Result<(), String> {
    for (path, _) in files {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(format!("{}: {e}", path.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Create the files in order and stop at the first failure. Two paths can denote
/// one file, so a file that already exists is not replaced.
fn write_files(files: &[(PathBuf, Vec<u8>)]) -> Result<(), String> {
    for (path, bytes) in files {
        std::fs::File::create_new(path)
            .and_then(|mut file| file.write_all(bytes))
            .map_err(|e| match e.kind() {
                ErrorKind::AlreadyExists => format!(
                    "{}: already exists, written for another class of this command or by another process",
                    path.display()
                ),
                _ => format!("{}: {e}", path.display()),
            })?;
    }
    Ok(())
}

fn usage(msg: &str) -> ! {
    eprintln!("njavac: {msg}");
    eprintln!("usage: njavac [-d <dir>] <file.java> [<file.java> ...]");
    std::process::exit(2);
}

#[cfg(test)]
mod tests {
    use super::write_files;

    #[test]
    fn writing_stops_at_a_path_that_the_run_already_wrote() {
        let directory =
            std::env::temp_dir().join(format!("njavac-write-files-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let path = |name: &str| directory.join(name);
        let error = write_files(&[
            (path("Node.class"), b"first".to_vec()),
            (path("Node.class"), b"second".to_vec()),
            (path("Third.class"), b"third".to_vec()),
        ])
        .unwrap_err();
        let first = std::fs::read(path("Node.class")).unwrap();
        let third = path("Third.class").exists();
        std::fs::remove_dir_all(&directory).unwrap();
        assert!(error.contains("Node.class: already exists"), "{error}");
        assert_eq!(first, b"first");
        assert!(!third);
    }
}
