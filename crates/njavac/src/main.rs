#![forbid(unsafe_code)]

//! njavac CLI — compile Java sources to `.class` files, javac-style.
//!
//!   njavac [--system <jdk>] [-cp <path>] [-d <dir>] <file.java> [<file.java> ...]
//!
//! One invocation compiles its source files together, each once even if it is
//! given several times. Every class gets its own file under `-d <dir>` or beside
//! its source. If a source cannot be read or compiled, no class file is written.
//! Classes of the JDK are read from `--system <jdk>`, else from `JAVA_HOME`. Other
//! compiled classes are read from the directories and JAR files in `-cp <path>`, else in
//! `CLASSPATH`, else from the current directory. Source files are not searched there.
//! Any failure makes the process exit non-zero.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::{ErrorKind, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mimalloc::MiMalloc;
use njavac::{Library, SourceUnit};

/// A process that compiles once takes less time with it than with the allocator of the system. The
/// library leaves the choice to its user.
#[global_allocator]
static ALLOCATOR: MiMalloc = MiMalloc;

const USAGE: &str =
    "usage: njavac [--system <jdk>] [-cp <path>] [-d <dir>] <file.java> [<file.java> ...]";
const CLASS_PATH: &str = "--class-path";

fn main() -> ExitCode {
    let mut out_dir: Option<PathBuf> = None;
    let mut system: Option<OsString> = None;
    let mut class_path: Option<OsString> = None;
    let mut inputs: Vec<OsString> = Vec::new();

    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-d") => {
                let value = args.next().unwrap_or_else(|| usage("-d needs a directory"));
                out_dir = Some(PathBuf::from(value));
            }
            Some("--system") => {
                let value = args.next().filter(|value| !value.is_empty());
                system = Some(value.unwrap_or_else(|| usage("--system needs a directory")));
            }
            Some("-cp" | "-classpath" | CLASS_PATH) => {
                let value = args.next();
                class_path = Some(value.unwrap_or_else(|| usage("a class path is missing")));
            }
            Some("-h" | "--help") => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ if arg.as_encoded_bytes().starts_with(b"-") => {
                let option = arg.as_bytes().strip_prefix(CLASS_PATH.as_bytes());
                match option.and_then(|value| value.strip_prefix(b"=")) {
                    Some(value) => class_path = Some(OsStr::from_bytes(value).to_owned()),
                    None => usage(&format!("unknown option: {}", arg.display())),
                }
            }
            _ => inputs.push(arg),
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

    let class_path = class_path.or_else(|| std::env::var_os("CLASSPATH"));
    let class_path = match split_class_path(&class_path.unwrap_or_default()) {
        Ok(paths) => paths,
        Err(message) => {
            eprintln!("njavac: {message}");
            return ExitCode::FAILURE;
        }
    };
    let library = njavac::library_of(
        system.or_else(|| std::env::var_os("JAVA_HOME")),
        "no JDK is given: use --system or set JAVA_HOME",
    )
    .with_class_path(class_path);
    let result = read_inputs(&inputs).and_then(|inputs| {
        build(&inputs, out_dir.as_deref(), &library).map_err(|message| vec![message])
    });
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

/// The entries of a class path. An empty entry is the current directory, and so is an
/// empty path. An entry `*`, also in a directory, stands for the JAR files there, which
/// are sorted to give the same result each time.
fn split_class_path(class_path: &OsStr) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for entry in std::env::split_paths(class_path) {
        if entry.as_os_str().is_empty() {
            paths.push(PathBuf::from("."));
        } else if is_pattern(&entry) {
            let directory = entry.with_file_name("");
            let files = jar_files(&directory);
            paths.extend(files.map_err(|error| format!("{}: {error}", entry.display()))?);
        } else {
            paths.push(entry);
        }
    }
    Ok(paths)
}

/// Whether an entry is `*`, also in a directory, but without a slash after it.
fn is_pattern(entry: &Path) -> bool {
    let directory = entry.as_os_str().as_bytes().strip_suffix(b"*");
    directory.is_some_and(|it| it.is_empty() || it.ends_with(b"/"))
}

/// The JAR files in a directory, which can be absent or empty for the current one. A name
/// with a colon could not be written in a class path, so `java` leaves it out.
fn jar_files(directory: &Path) -> std::io::Result<Vec<PathBuf>> {
    let listed = match directory.as_os_str().is_empty() {
        true => Path::new("."),
        false => directory,
    };
    let entries = match std::fs::read_dir(listed) {
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(Vec::new());
        }
        entries => entries?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let name = entry?.file_name();
        let bytes = name.as_bytes();
        let is_jar = bytes.ends_with(b".jar") || bytes.ends_with(b".JAR");
        if is_jar && !bytes.contains(&b':') {
            files.push(directory.join(name));
        }
    }
    files.sort();
    Ok(files)
}

fn build(inputs: &[Input<'_>], out_dir: Option<&Path>, library: &Library) -> Result<(), String> {
    let files = compile(inputs, out_dir, library)?;
    remove_old_files(&files)?;
    write_files(&files)
}

/// One source file of the command.
struct Input<'a> {
    path: &'a str,
    source: String,
}

/// Read every input once, or give a message for each one that cannot be read.
fn read_inputs(paths: &[OsString]) -> Result<Vec<Input<'_>>, Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut inputs = Vec::with_capacity(paths.len());
    let mut errors = Vec::new();
    for path in paths {
        if identity(Path::new(path)).is_some_and(|identity| !seen.insert(identity)) {
            continue;
        }
        let source = match path.to_str() {
            Some(path) => std::fs::read_to_string(path).map(|source| Input { path, source }),
            None => Err(std::io::Error::other("the path is not UTF-8")),
        };
        match source {
            Ok(input) => inputs.push(input),
            Err(e) => errors.push(format!("{}: {e}", path.display())),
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
    let directory = resolve(input.parent()?).ok()?;
    Some(directory.join(input.file_name()?))
}

/// The real path of a directory. An empty one is the current directory.
fn resolve(directory: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(if directory.as_os_str().is_empty() {
        Path::new(".")
    } else {
        directory
    })
}

/// Compile the inputs together. Return the class files with their paths, under
/// `out_dir` in the directory of the package or beside the source of each. The error is
/// an ordinary compile diagnostic, a failure of the library, or a path that two classes
/// share; internal invariant failures remain Rust panics.
fn compile(
    inputs: &[Input<'_>],
    out_dir: Option<&Path>,
    library: &Library,
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let units: Vec<_> = inputs
        .iter()
        .map(|input| SourceUnit {
            source: &input.source,
            source_file: input.path,
        })
        .collect();
    let compiled = njavac::compile_units(&units, library).map_err(|error| error.render(&units))?;
    let mut files = Vec::new();
    for (input, unit) in inputs.iter().zip(compiled) {
        // The parent of a bare filename is empty, which is the current directory.
        let directory = out_dir
            .or_else(|| Path::new(input.path).parent())
            .unwrap_or_else(|| Path::new(""));
        for class in unit.classes {
            // Only an output directory has a directory for each package.
            let name = match (out_dir, class.binary_name.rsplit_once('.')) {
                (Some(_), _) => class.binary_name.replace('.', "/"),
                (None, Some((_, name))) => name.to_owned(),
                (None, None) => class.binary_name,
            };
            let path = directory.join(format!("{name}.class"));
            files.push((path, class.bytes));
        }
    }
    check_distinct(&files)?;
    Ok(files)
}

/// Refuse classes of different packages whose files would have one path. A directory
/// that does not exist yet has only its own name.
fn check_distinct(files: &[(PathBuf, Vec<u8>)]) -> Result<(), String> {
    let mut directories = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for (path, _) in files {
        let directory = path.parent().unwrap_or(Path::new(""));
        let resolved = directories
            .entry(directory)
            .or_insert_with(|| resolve(directory).unwrap_or_else(|_| directory.to_path_buf()));
        if !seen.insert((resolved.clone(), path.file_name())) {
            return Err(format!(
                "{}: two classes of this command have this class file",
                path.display()
            ));
        }
    }
    Ok(())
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

/// Create the files in order, with the directories of their packages, and stop at the
/// first failure. Two paths can denote one file, so a file that already exists is not
/// replaced.
fn write_files(files: &[(PathBuf, Vec<u8>)]) -> Result<(), String> {
    let mut directories = BTreeSet::new();
    for (path, bytes) in files {
        if let Some(directory) = path.parent()
            && directories.insert(directory)
        {
            std::fs::create_dir_all(directory)
                .map_err(|e| format!("{}: {e}", directory.display()))?;
        }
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
    eprintln!("{USAGE}");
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
