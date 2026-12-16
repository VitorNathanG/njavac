use std::collections::HashMap;
use std::fmt;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const MAX_UNITS: usize = 100_000;
const MAX_CLASSES: usize = 100_000;
const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
const MAX_DETAIL_BYTES: usize = 4 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InfrastructureFailure {
    detail: String,
}

impl InfrastructureFailure {
    pub(super) fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }

    pub(super) fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for InfrastructureFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.detail().fmt(f)
    }
}

#[derive(Debug)]
pub(super) enum JavacOutcome<T> {
    Accepted(T),
    Rejected(T),
    InfrastructureFailure {
        error: InfrastructureFailure,
        partial: T,
    },
}

pub(super) fn reset_dir(dir: &Path) -> Result<(), InfrastructureFailure> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(InfrastructureFailure::new(format!(
                "cannot remove directory {}: {error}",
                dir.display()
            )));
        }
    }
    std::fs::create_dir_all(dir).map_err(|error| {
        InfrastructureFailure::new(format!(
            "cannot create directory {}: {error}",
            dir.display()
        ))
    })
}

/// One `javac -d <out> @<argfile>` invocation. An ordinary nonzero exit is a
/// compiler rejection; failure to launch or obtain status is infrastructure.
pub(super) fn run_javac_batch(javac: &str, out: &Path, argfile: &Path) -> JavacOutcome<()> {
    run_javac_command(
        Command::new(javac)
            .arg("-d")
            .arg(out)
            .arg(format!("@{}", argfile.display()))
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
        javac,
    )
}

pub(super) fn run_javac_one(javac: &str, out: &Path, src: &Path) -> JavacOutcome<()> {
    run_javac_command(
        Command::new(javac)
            .arg("-d")
            .arg(out)
            .arg(src)
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
        javac,
    )
}

fn run_javac_command(command: &mut Command, javac: &str) -> JavacOutcome<()> {
    match command.status() {
        Ok(status) if status.success() => JavacOutcome::Accepted(()),
        Ok(_) => JavacOutcome::Rejected(()),
        Err(error) => JavacOutcome::InfrastructureFailure {
            error: InfrastructureFailure::new(format!(
                "cannot execute javac `{javac}` or read its status: {error}"
            )),
            partial: (),
        },
    }
}

/// The `java` launcher next to a `.../bin/javac` (they share a `bin/`); falls back
/// to a bare `java` on `PATH`. Overridable with the `JAVA` env var.
pub(super) fn derive_java(javac: &str) -> String {
    std::env::var("JAVA").unwrap_or_else(|_| {
        javac
            .strip_suffix("javac")
            .map(|prefix| format!("{prefix}java"))
            .unwrap_or_else(|| "java".to_string())
    })
}

/// A persistent in-memory `javac` worker (`tools/FuzzJavac.java`, source-launched
/// once). The protocol is documented in that worker source.
pub(super) struct JavacWorker {
    child: Child,
    /// `Option` so `Drop` can `take()` it to close the pipe (EOF -> worker exits)
    /// BEFORE reaping — otherwise `wait()` deadlocks on a worker still reading.
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

type BatchClasses = HashMap<String, Vec<u8>>;
type BatchRequestResult = Result<JavacOutcome<BatchClasses>, (std::io::Error, BatchClasses)>;

impl JavacWorker {
    pub(super) fn spawn(
        java: &str,
        worker_src: &Path,
    ) -> Result<JavacWorker, InfrastructureFailure> {
        let mut child = Command::new(java)
            .arg(worker_src)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| {
                InfrastructureFailure::new(format!(
                    "cannot spawn javac worker `{java} {}`: {error}",
                    worker_src.display()
                ))
            })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| InfrastructureFailure::new("spawned javac worker has no stdin pipe"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| InfrastructureFailure::new("spawned javac worker has no stdout pipe"))?;
        Ok(JavacWorker {
            child,
            stdin: Some(stdin),
            stdout: BufReader::new(stdout),
        })
    }

    /// Compile one caller-supplied request as one javac task, retaining classes
    /// emitted before a compiler exception or protocol failure.
    pub(super) fn compile_batch(
        &mut self,
        units: &[(&str, &str)],
    ) -> JavacOutcome<HashMap<String, Vec<u8>>> {
        match self.request_batch(units) {
            Ok(outcome) => outcome,
            Err((error, partial)) => JavacOutcome::InfrastructureFailure {
                error: self.protocol_failure(error),
                partial,
            },
        }
    }

    fn request_batch(&mut self, units: &[(&str, &str)]) -> BatchRequestResult {
        let mut classes = HashMap::new();
        if units.len() > MAX_UNITS {
            return Err((
                invalid_data("source-unit count exceeds protocol limit"),
                classes,
            ));
        }
        let stdin = self.stdin.as_mut().ok_or_else(|| {
            (
                invalid_data("worker stdin is already closed"),
                HashMap::new(),
            )
        })?;
        stdin
            .write_all(&(units.len() as i32).to_be_bytes())
            .map_err(|error| (error, HashMap::new()))?;
        for (name, src) in units {
            write_frame(stdin, name.as_bytes()).map_err(|error| (error, HashMap::new()))?;
            write_frame(stdin, src.as_bytes()).map_err(|error| (error, HashMap::new()))?;
        }
        stdin.flush().map_err(|error| (error, HashMap::new()))?;

        let status = read_i32(&mut self.stdout).map_err(|error| (error, HashMap::new()))?;
        let runtime_detail = match status {
            0 | 1 => None,
            2 => Some(
                String::from_utf8(
                    read_frame(&mut self.stdout, MAX_DETAIL_BYTES)
                        .map_err(|error| (error, HashMap::new()))?,
                )
                .map_err(|_| (invalid_data("non-utf8 worker error detail"), HashMap::new()))?,
            ),
            _ => {
                return Err((
                    invalid_data(format!("invalid worker status {status}")),
                    classes,
                ));
            }
        };
        let n = read_count(&mut self.stdout, "class count", MAX_CLASSES)
            .map_err(|error| (error, HashMap::new()))?;
        classes.reserve(n);
        for _ in 0..n {
            let name = String::from_utf8(
                read_frame(&mut self.stdout, MAX_FRAME_BYTES)
                    .map_err(|error| (error, classes.clone()))?,
            )
            .map_err(|_| (invalid_data("non-utf8 class name"), classes.clone()))?;
            let bytes = read_frame(&mut self.stdout, MAX_FRAME_BYTES)
                .map_err(|error| (error, classes.clone()))?;
            if classes.insert(name.clone(), bytes).is_some() {
                return Err((
                    invalid_data(format!("duplicate class {name} in worker response")),
                    classes,
                ));
            }
        }
        Ok(match status {
            0 => JavacOutcome::Rejected(classes),
            1 => JavacOutcome::Accepted(classes),
            2 => JavacOutcome::InfrastructureFailure {
                error: InfrastructureFailure::new(format!(
                    "javac worker caught RuntimeException: {}",
                    runtime_detail.unwrap_or_else(|| "no detail".to_string())
                )),
                partial: classes,
            },
            _ => unreachable!(),
        })
    }

    fn protocol_failure(&mut self, error: std::io::Error) -> InfrastructureFailure {
        let process = match self.child.try_wait() {
            Ok(Some(status)) => format!("worker exited with status {status}"),
            Ok(None) => "worker is still running".to_string(),
            Err(status_error) => format!("cannot read worker process status: {status_error}"),
        };
        InfrastructureFailure::new(format!("javac worker protocol error: {error}; {process}"))
    }
}

impl Drop for JavacWorker {
    fn drop(&mut self) {
        // Close stdin first so the worker sees EOF before it is reaped.
        self.stdin.take();
        let _ = self.child.wait();
    }
}

fn write_frame(w: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(invalid_data(format!(
            "outbound frame length {} exceeds {MAX_FRAME_BYTES}",
            bytes.len()
        )));
    }
    w.write_all(&(bytes.len() as i32).to_be_bytes())?;
    w.write_all(bytes)
}

fn read_i32(r: &mut impl Read) -> std::io::Result<i32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(i32::from_be_bytes(b))
}

fn read_count(r: &mut impl Read, label: &str, maximum: usize) -> std::io::Result<usize> {
    let value = read_i32(r)?;
    if value < 0 || value as usize > maximum {
        return Err(invalid_data(format!("invalid {label} {value}")));
    }
    Ok(value as usize)
}

fn read_frame(r: &mut impl Read, maximum: usize) -> std::io::Result<Vec<u8>> {
    let len = read_i32(r)?;
    if len < 0 || len as usize > maximum {
        return Err(invalid_data(format!("invalid frame length {len}")));
    }
    let mut buf = vec![0u8; len as usize];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

fn invalid_data(detail: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, detail.into())
}

/// The worker's Java source. The sanctioned fuzz image sets `FUZZ_WORKER` to its
/// baked source; the relative path is the direct-binary fallback.
pub(super) fn worker_src_path() -> PathBuf {
    std::env::var("FUZZ_WORKER")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("tools/FuzzJavac.java"))
}

#[cfg(test)]
mod tests {
    use super::{MAX_FRAME_BYTES, read_count, read_frame};

    #[test]
    fn protocol_rejects_negative_and_oversized_lengths_and_counts() {
        assert!(read_frame(&mut (-1i32).to_be_bytes().as_slice(), MAX_FRAME_BYTES).is_err());
        assert!(
            read_frame(
                &mut ((MAX_FRAME_BYTES + 1) as i32).to_be_bytes().as_slice(),
                MAX_FRAME_BYTES
            )
            .is_err()
        );
        assert!(read_count(&mut (-1i32).to_be_bytes().as_slice(), "count", 3).is_err());
        assert!(read_count(&mut 4i32.to_be_bytes().as_slice(), "count", 3).is_err());
    }
}
