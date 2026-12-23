#![forbid(unsafe_code)]

//! njavac CLI — compile Java sources to `.class` files, javac-style.
//!
//!   njavac [-d <dir>] <file.java> [<file.java> ...]
//!
//! One invocation independently compiles any number of source files, each once
//! even if it is given several times. Every class gets its own file under
//! `-d <dir>` or beside the source, after all sources are compiled. A source that
//! does not compile writes no class file and does not abort later sources, and
//! any failure makes the process exit non-zero.

use std::collections::BTreeSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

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

    let mut failed = false;
    let mut report = |result: Result<(), String>| {
        if let Err(msg) = result {
            eprintln!("njavac: {msg}");
            failed = true;
        }
    };
    let mut seen = BTreeSet::new();
    let mut compiled = Vec::new();
    for input in &inputs {
        if identity(Path::new(input)).is_some_and(|path| !seen.insert(path)) {
            continue;
        }
        report(compile_one(input, out_dir.as_deref()).map(|output| compiled.push(output)));
    }
    // Two names can denote one file. Without the files of earlier runs, a file
    // that already exists was written by this run.
    compiled.retain(|output| {
        let removed = output.remove_old_files();
        let keep = removed.is_ok();
        report(removed);
        keep
    });
    for output in &compiled {
        report(output.write());
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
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

/// The class files of one source file.
struct Output {
    files: Vec<(PathBuf, Vec<u8>)>,
}

impl Output {
    fn remove_old_files(&self) -> Result<(), String> {
        for (path, _) in &self.files {
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != ErrorKind::NotFound => {
                    return Err(format!("{}: {e}", path.display()));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn write(&self) -> Result<(), String> {
        for (path, bytes) in &self.files {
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
}

/// Compile one source file. Returns a human-readable error from I/O or a returned
/// compile diagnostic, so the caller can report it and keep going. Internal
/// invariant failures remain ordinary Rust panics.
fn compile_one(input: &str, out_dir: Option<&Path>) -> Result<Output, String> {
    let path = Path::new(input);
    let source = std::fs::read_to_string(path).map_err(|e| format!("{input}: {e}"))?;
    let source_file = path
        .file_name()
        .ok_or_else(|| format!("{input}: not a file"))?
        .to_string_lossy();
    let classes = njavac::compile(&source, &source_file)
        .map_err(|diagnostic| diagnostic.render(input, &source))?;

    // javac's rule: with -d write under that directory, otherwise beside the
    // source (a bare filename has an empty parent, i.e. the current directory).
    let dir = out_dir
        .or_else(|| path.parent())
        .unwrap_or_else(|| Path::new(""));
    let files = classes
        .into_iter()
        .map(|class| {
            (
                dir.join(format!("{}.class", class.binary_name)),
                class.bytes,
            )
        })
        .collect();
    Ok(Output { files })
}

fn usage(msg: &str) -> ! {
    eprintln!("njavac: {msg}");
    eprintln!("usage: njavac [-d <dir>] <file.java> [<file.java> ...]");
    std::process::exit(2);
}
