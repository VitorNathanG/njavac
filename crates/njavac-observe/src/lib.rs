#![forbid(unsafe_code)]

//! Persistent JVM observer for verifying and observing reference and candidate class behavior.
//!
//! The observer reuses a configured JVM worker across opcode-tagged framed
//! requests (`OP_OBSERVE_PAIR` for a reference/candidate pair of class sets,
//! `OP_OBSERVE_CANDIDATE` for a candidate alone, also after the reference timed
//! out or ended the JVM, or `OP_COMPILE` for reference compilation) and replaces
//! the worker after a timeout or an exit. Candidate classes
//! undergo structural and bytecode verification via `java.lang.classfile`
//! before loading in fresh class loaders.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};

use sha2::{Digest, Sha256};

const READY: i32 = 0x4e4a4f42;
const OP_OBSERVE_PAIR: u8 = 0;
const OP_OBSERVE_CANDIDATE: u8 = 1;
const OP_COMPILE: u8 = 2;
/// In place of the line of an error of the reference compiler.
const CRASHED: i32 = -1;

/// The bytes of each class of a program by binary name, in name order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassSet(BTreeMap<String, Vec<u8>>);

impl ClassSet {
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.0.get(name).map(Vec::as_slice)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.0
            .iter()
            .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
    }

    /// Describe the first class, in name order, that only one of the sets has.
    pub fn name_difference(&self, candidate: &ClassSet) -> Option<String> {
        let missing = self.0.keys().find(|name| !candidate.0.contains_key(*name));
        let extra = candidate.0.keys().find(|name| !self.0.contains_key(*name));
        match (missing, extra) {
            (Some(missing), Some(extra)) if extra < missing => {
                Some(format!("unexpected class {extra}"))
            }
            (Some(missing), _) => Some(format!("missing class {missing}")),
            (None, Some(extra)) => Some(format!("unexpected class {extra}")),
            (None, None) => None,
        }
    }
}

impl<N: Into<String>, B: Into<Vec<u8>>> FromIterator<(N, B)> for ClassSet {
    fn from_iter<I: IntoIterator<Item = (N, B)>>(classes: I) -> Self {
        Self(
            classes
                .into_iter()
                .map(|(name, bytes)| (name.into(), bytes.into()))
                .collect(),
        )
    }
}

/// A failed compilation of the reference compiler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub diagnostics: String,
    /// The place of the first error. A crash has none.
    pub position: Option<SourcePosition>,
    /// Whether the compiler failed outside its diagnostics, as with an exception.
    pub crashed: bool,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.diagnostics)
    }
}

/// A line of a source file, counted from one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePosition {
    pub file: PathBuf,
    pub line: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Termination {
    Returned,
    Threw,
    LoadFailed,
    TimedOut,
    /// The program ended the JVM. The detail has the status.
    Exited,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub termination: Termination,
    pub stdout: OutputEvidence,
    pub stderr: OutputEvidence,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputEvidence {
    pub prefix: Vec<u8>,
    pub total_length: u64,
    pub sha256: [u8; 32],
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservationPair {
    pub reference: Observation,
    pub candidate: Observation,
}

impl ObservationPair {
    pub fn has_truncated_output(&self) -> bool {
        self.reference.stdout.truncated
            || self.reference.stderr.truncated
            || self.candidate.stdout.truncated
            || self.candidate.stderr.truncated
    }

    pub fn is_conclusive_match(&self) -> bool {
        let conclusive = |termination| {
            matches!(
                termination,
                Termination::Returned | Termination::Threw | Termination::Exited
            )
        };
        conclusive(self.reference.termination)
            && conclusive(self.candidate.termination)
            && self.reference == self.candidate
            && !self.has_truncated_output()
    }
}

struct WorkerProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

pub struct ObserveWorker {
    process: Option<WorkerProcess>,
    java: String,
    worker_path: PathBuf,
    timeout_ms: Option<u64>,
}

impl ObserveWorker {
    pub fn spawn(java: &str, worker_path: &Path) -> std::io::Result<ObserveWorker> {
        Self::spawn_inner(java, worker_path, None)
    }

    pub fn spawn_with_timeout(
        java: &str,
        worker_path: &Path,
        timeout_ms: u64,
    ) -> std::io::Result<ObserveWorker> {
        if i64::try_from(timeout_ms)
            .ok()
            .filter(|&ms| ms > 0)
            .is_none()
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "observer timeout_ms must be in 1..=i64::MAX",
            ));
        }
        Self::spawn_inner(java, worker_path, Some(timeout_ms))
    }

    fn spawn_inner(
        java: &str,
        worker_path: &Path,
        timeout_ms: Option<u64>,
    ) -> std::io::Result<ObserveWorker> {
        let process = spawn_process(java, worker_path, timeout_ms)?;
        Ok(ObserveWorker {
            process: Some(process),
            java: java.to_string(),
            worker_path: worker_path.to_path_buf(),
            timeout_ms,
        })
    }

    /// Compile `sources` together with the reference compiler, which finds other classes only
    /// in the JDK and in the directory `class_path`.
    pub fn compile(
        &mut self,
        sources: &[&Path],
        class_path: Option<&Path>,
    ) -> std::io::Result<Result<ClassSet, Refusal>> {
        let text = |path: &Path| {
            path.to_str().map(str::to_owned).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "non-utf8 path")
            })
        };
        let sources: Vec<String> = sources
            .iter()
            .map(|path| text(path))
            .collect::<Result<_, _>>()?;
        let class_path = class_path.map_or(Ok(String::new()), text)?;
        let process = self.ensure_running()?;
        process.stdin.write_all(&[OP_COMPILE])?;
        write_frame(&mut process.stdin, class_path.as_bytes())?;
        write_count(&mut process.stdin, sources.len())?;
        for source in sources {
            write_frame(&mut process.stdin, source.as_bytes())?;
        }
        process.stdin.flush()?;
        read_compilation(&mut process.stdout)
    }

    /// Run `main` of the class `entry` of each set.
    pub fn observe_pair(
        &mut self,
        entry: &str,
        reference: &ClassSet,
        candidate: &ClassSet,
    ) -> std::io::Result<ObservationPair> {
        self.request(OP_OBSERVE_PAIR, entry, Some(reference), candidate)?;
        let reference_result = self.receive()?;
        let candidate_result = if self.process.is_some() {
            self.receive()?
        } else {
            self.observe_candidate(entry, Some(reference), candidate)?
        };
        Ok(ObservationPair {
            reference: reference_result,
            candidate: candidate_result,
        })
    }

    /// Run `main` of the class `entry`, after a comparison with the declarations of
    /// `reference` if there is one.
    pub fn observe_candidate(
        &mut self,
        entry: &str,
        reference: Option<&ClassSet>,
        candidate: &ClassSet,
    ) -> std::io::Result<Observation> {
        self.request(OP_OBSERVE_CANDIDATE, entry, reference, candidate)?;
        self.receive()
    }

    fn ensure_running(&mut self) -> std::io::Result<&mut WorkerProcess> {
        if self.process.is_none() {
            self.process = Some(spawn_process(
                &self.java,
                &self.worker_path,
                self.timeout_ms,
            )?);
        }
        Ok(self
            .process
            .as_mut()
            .expect("observer worker process initialized"))
    }

    fn request(
        &mut self,
        opcode: u8,
        entry: &str,
        reference: Option<&ClassSet>,
        candidate: &ClassSet,
    ) -> std::io::Result<()> {
        let stdin = &mut self.ensure_running()?.stdin;
        stdin.write_all(&[opcode])?;
        write_frame(stdin, entry.as_bytes())?;
        match reference {
            Some(reference) => write_class_set(stdin, reference)?,
            None => write_count(stdin, 0)?,
        }
        write_class_set(stdin, candidate)?;
        stdin.flush()
    }

    /// The next observation. No process is left after a program that ended it.
    fn receive(&mut self) -> std::io::Result<Observation> {
        let process = self.process.as_mut().expect("a request started the worker");
        let mut observation = read_observation(&mut process.stdout)?;
        match observation.termination {
            Termination::TimedOut => {
                self.retire()?;
            }
            Termination::Exited => {
                let status = self.retire()?.and_then(|status| status.code());
                let status = status.ok_or_else(|| {
                    std::io::Error::other("the observer ended without an exit status")
                })?;
                observation.detail = format!("exit status {status}");
            }
            Termination::Returned | Termination::Threw | Termination::LoadFailed => {}
        }
        Ok(observation)
    }

    fn retire(&mut self) -> std::io::Result<Option<ExitStatus>> {
        let Some(mut process) = self.process.take() else {
            return Ok(None);
        };
        // An unread reply would keep the worker from ending.
        drop((process.stdin, process.stdout));
        process.child.wait().map(Some)
    }
}

impl Drop for ObserveWorker {
    fn drop(&mut self) {
        let _ = self.retire();
    }
}

/// JVM launch arguments for invoking the observer (`-Xverify:all` and
/// `-XX:-ShowCodeDetailsInExceptionMessages`, plus either `-cp <dir> Observe`
/// for a precompiled directory or `<file>` for a source file).
pub fn worker_args(worker_path: &Path) -> Vec<OsString> {
    build_worker_args(worker_path, worker_path.is_dir(), None)
}

fn build_worker_args(worker_path: &Path, is_dir: bool, timeout_ms: Option<u64>) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("-Xverify:all"),
        OsString::from("-XX:-ShowCodeDetailsInExceptionMessages"),
    ];
    if is_dir {
        args.push(OsString::from("-cp"));
        args.push(worker_path.as_os_str().to_os_string());
        args.push(OsString::from("Observe"));
    } else {
        args.push(worker_path.as_os_str().to_os_string());
    }
    if let Some(ms) = timeout_ms {
        args.push(OsString::from("--timeout-ms"));
        args.push(OsString::from(ms.to_string()));
    }
    args
}

fn spawn_process(
    java: &str,
    worker_path: &Path,
    timeout_ms: Option<u64>,
) -> std::io::Result<WorkerProcess> {
    let is_dir = worker_path.is_dir();
    let args = build_worker_args(worker_path, is_dir, timeout_ms);
    let mut child = Command::new(java)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            let formatted_args = args
                .iter()
                .map(|arg| arg.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ");
            std::io::Error::new(
                error.kind(),
                format!("cannot spawn observer worker `{java} {formatted_args}`: {error}"),
            )
        })?;
    let stdin = child.stdin.take().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::BrokenPipe, "observer stdin unavailable")
    })?;
    let child_stdout = child.stdout.take().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "observer stdout unavailable",
        )
    })?;
    let mut stdout = BufReader::new(child_stdout);
    let ready = read_i32(&mut stdout).map_err(|error| {
        let _ = child.kill();
        let _ = child.wait();
        std::io::Error::new(
            error.kind(),
            format!("observer worker failed before READY ({error})"),
        )
    });
    let ready = ready?;
    if ready != READY {
        let _ = child.kill();
        let _ = child.wait();
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("observer worker sent invalid READY marker {ready:#x}"),
        ));
    }
    Ok(WorkerProcess {
        child,
        stdin,
        stdout,
    })
}

fn write_frame(w: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    let len = i32::try_from(bytes.len())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "frame too large"))?;
    w.write_all(&len.to_be_bytes())?;
    w.write_all(bytes)
}

fn write_count(w: &mut impl Write, count: usize) -> std::io::Result<()> {
    let count = i32::try_from(count)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "too many items"))?;
    w.write_all(&count.to_be_bytes())
}

fn write_class_set(w: &mut impl Write, classes: &ClassSet) -> std::io::Result<()> {
    write_count(w, classes.0.len())?;
    for (name, bytes) in classes.iter() {
        write_frame(w, name.as_bytes())?;
        write_frame(w, bytes)?;
    }
    Ok(())
}

fn read_class_set(r: &mut impl Read) -> std::io::Result<ClassSet> {
    let invalid = |message| std::io::Error::new(std::io::ErrorKind::InvalidData, message);
    let mut classes = BTreeMap::new();
    for _ in 0..read_i32(r)? {
        let name = String::from_utf8(read_frame(r)?).map_err(|_| invalid("non-utf8 class name"))?;
        if classes.insert(name, read_frame(r)?).is_some() {
            return Err(invalid("duplicate class in set"));
        }
    }
    if classes.is_empty() {
        return Err(invalid("empty class set"));
    }
    Ok(ClassSet(classes))
}

fn read_compilation(r: &mut impl Read) -> std::io::Result<Result<ClassSet, Refusal>> {
    let invalid = |message| std::io::Error::new(std::io::ErrorKind::InvalidData, message);
    match read_i32(r)? {
        1 => Ok(Ok(read_class_set(r)?)),
        0 => {
            let mut text =
                || String::from_utf8(read_frame(r)?).map_err(|_| invalid("non-utf8 diagnostics"));
            let mut diagnostics = text()?;
            let file = PathBuf::from(text()?);
            if diagnostics.is_empty() {
                diagnostics.push_str("no diagnostics");
            }
            let line = read_i32(r)?;
            let crashed = line == CRASHED;
            let line = if crashed { 0 } else { line };
            let line = usize::try_from(line).map_err(|_| invalid("negative line"))?;
            let position = (line != 0).then_some(SourcePosition { file, line });
            Ok(Err(Refusal {
                diagnostics,
                position,
                crashed,
            }))
        }
        _ => Err(invalid("unknown compilation status")),
    }
}

fn read_i32(r: &mut impl Read) -> std::io::Result<i32> {
    let mut bytes = [0u8; 4];
    r.read_exact(&mut bytes)?;
    Ok(i32::from_be_bytes(bytes))
}

fn read_u64(r: &mut impl Read) -> std::io::Result<u64> {
    let mut bytes = [0u8; 8];
    r.read_exact(&mut bytes)?;
    Ok(u64::from_be_bytes(bytes))
}

fn read_frame(r: &mut impl Read) -> std::io::Result<Vec<u8>> {
    let len = u64::try_from(read_i32(r)?).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, "negative frame length")
    })?;
    let mut bytes = Vec::new();
    // Memory grows with the bytes received, not with a length that may be wrong.
    if r.take(len).read_to_end(&mut bytes)? as u64 != len {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

fn read_observation(r: &mut impl Read) -> std::io::Result<Observation> {
    let status = read_i32(r)?;
    let stdout = read_output(r)?;
    let stderr = read_output(r)?;
    let detail = String::from_utf8(read_frame(r)?)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "non-utf8 detail"))?;
    let termination = match status {
        0 if detail.is_empty() => Termination::Returned,
        1 if !detail.is_empty() => Termination::Threw,
        2 if !detail.is_empty() => Termination::LoadFailed,
        3 if detail.is_empty() => Termination::TimedOut,
        4 if detail.is_empty() => Termination::Exited,
        0..=4 => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid detail for observer status",
            ));
        }
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "unknown observer status",
            ));
        }
    };
    Ok(Observation {
        termination,
        stdout,
        stderr,
        detail,
    })
}

fn read_output(r: &mut impl Read) -> std::io::Result<OutputEvidence> {
    let prefix = read_frame(r)?;
    let total_length = read_u64(r)?;
    let digest = read_frame(r)?;
    let sha256: [u8; 32] = digest.try_into().map_err(|digest: Vec<u8>| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "observer SHA-256 digest has {} bytes, expected 32",
                digest.len()
            ),
        )
    })?;
    let truncated = match read_i32(r)? {
        0 => false,
        1 => true,
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid observer truncation flag",
            ));
        }
    };
    let output = OutputEvidence {
        prefix,
        total_length,
        sha256,
        truncated,
    };
    validate_output(&output)?;
    Ok(output)
}

fn validate_output(output: &OutputEvidence) -> std::io::Result<()> {
    let prefix_length = output.prefix.len() as u64;
    if output.total_length < prefix_length
        || output.truncated != (output.total_length > prefix_length)
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "inconsistent observer output length/truncation metadata",
        ));
    }
    if !output.truncated && Sha256::digest(&output.prefix).as_slice() != output.sha256 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "observer full-stream digest does not match untruncated output",
        ));
    }
    Ok(())
}

pub fn observer_path() -> PathBuf {
    resolve_observer_path(std::env::var_os("NJAVAC_OBSERVER"))
}

fn resolve_observer_path(override_path: Option<OsString>) -> PathBuf {
    override_path
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("tools/Observe.java"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(bytes: &[u8], out: &mut Vec<u8>) {
        out.extend_from_slice(&(bytes.len() as i32).to_be_bytes());
        out.extend_from_slice(bytes);
    }

    fn encoded_output(prefix: &[u8], total: u64, digest: &[u8], truncated: i32) -> Vec<u8> {
        let mut out = Vec::new();
        frame(prefix, &mut out);
        out.extend_from_slice(&total.to_be_bytes());
        frame(digest, &mut out);
        out.extend_from_slice(&truncated.to_be_bytes());
        out
    }

    #[test]
    fn output_protocol_preserves_digest_length_and_truncation() {
        let digest: [u8; 32] = Sha256::digest(b"abcdef").into();
        let bytes = encoded_output(b"abc", 6, &digest, 1);
        let output = read_output(&mut bytes.as_slice()).unwrap();
        assert_eq!(output.prefix, b"abc");
        assert_eq!(output.total_length, 6);
        assert_eq!(output.sha256, digest);
        assert!(output.truncated);
    }

    #[test]
    fn output_protocol_rejects_inconsistent_metadata() {
        let digest: [u8; 32] = Sha256::digest(b"abc").into();
        for (bytes, expected) in [
            (
                encoded_output(b"abc", 2, &digest, 0),
                "inconsistent observer output length/truncation metadata",
            ),
            (
                encoded_output(b"abc", 3, &digest, 1),
                "inconsistent observer output length/truncation metadata",
            ),
            (
                encoded_output(b"abc", 3, &[0; 31], 0),
                "observer SHA-256 digest has 31 bytes, expected 32",
            ),
            (
                encoded_output(b"abc", 3, &[0; 32], 0),
                "observer full-stream digest does not match untruncated output",
            ),
            (
                encoded_output(b"abc", 3, &digest, 2),
                "invalid observer truncation flag",
            ),
        ] {
            let err = read_output(&mut bytes.as_slice()).unwrap_err().to_string();
            assert!(
                err.contains(expected),
                "expected error containing {expected:?}, got {err:?}"
            );
        }
    }

    #[test]
    fn class_set_protocol_round_trips_and_rejects_inconsistent_replies() {
        let classes: ClassSet = [("p.B", b"bb"), ("A", b"aa")].into_iter().collect();
        let mut set = Vec::new();
        write_class_set(&mut set, &classes).unwrap();
        let mut expected = 2i32.to_be_bytes().to_vec();
        for bytes in [b"A".as_slice(), b"aa", b"p.B", b"bb"] {
            frame(bytes, &mut expected);
        }
        assert_eq!(set, expected);

        let reply = |status: i32, body: &[u8]| [&status.to_be_bytes(), body].concat();
        let read = |bytes: Vec<u8>| read_compilation(&mut bytes.as_slice());
        assert_eq!(read(reply(1, &set)).unwrap(), Ok(classes));
        let refusal = |diagnostics: &str, file: &str, line: i32| {
            let mut body = Vec::new();
            frame(diagnostics.as_bytes(), &mut body);
            frame(file.as_bytes(), &mut body);
            body.extend(line.to_be_bytes());
            read(reply(0, &body)).map(Result::unwrap_err)
        };
        assert_eq!(
            refusal("error", "A.java", 7).unwrap(),
            Refusal {
                diagnostics: "error".to_string(),
                position: Some(SourcePosition {
                    file: "A.java".into(),
                    line: 7,
                }),
                crashed: false,
            }
        );
        assert_eq!(
            refusal("", "", 0).unwrap(),
            Refusal {
                diagnostics: "no diagnostics".to_string(),
                position: None,
                crashed: false,
            }
        );
        assert_eq!(
            refusal("trace", "", -1).unwrap(),
            Refusal {
                diagnostics: "trace".to_string(),
                position: None,
                crashed: true,
            }
        );
        assert!(refusal("error", "A.java", -2).is_err());
        let empty = 0i32.to_be_bytes();

        let mut duplicate = 2i32.to_be_bytes().to_vec();
        for bytes in [b"A", b"a", b"A", b"a"] {
            frame(bytes, &mut duplicate);
        }
        for (bytes, expected) in [
            (reply(1, &duplicate), "duplicate class in set"),
            (reply(1, &empty), "empty class set"),
            (reply(2, &set), "unknown compilation status"),
        ] {
            assert_eq!(read(bytes).unwrap_err().to_string(), expected);
        }
    }

    #[test]
    fn name_difference_reports_the_first_missing_or_extra_class() {
        let set = |names: &[&str]| -> ClassSet { names.iter().map(|&name| (name, [])).collect() };
        for (reference, candidate, expected) in [
            (["A", "B"].as_slice(), ["A", "B"].as_slice(), None),
            (&["A", "C"], &["A"], Some("missing class C")),
            (&["A"], &["A", "B"], Some("unexpected class B")),
            (&["A", "C"], &["A", "B"], Some("unexpected class B")),
            (&["A", "B"], &["A", "C"], Some("missing class B")),
        ] {
            let difference = set(reference).name_difference(&set(candidate));
            assert_eq!(difference.as_deref(), expected);
        }
    }

    fn observation(termination: Termination, detail: &str) -> Observation {
        Observation {
            termination,
            stdout: OutputEvidence {
                prefix: Vec::new(),
                total_length: 0,
                sha256: Sha256::digest([]).into(),
                truncated: false,
            },
            stderr: OutputEvidence {
                prefix: Vec::new(),
                total_length: 0,
                sha256: Sha256::digest([]).into(),
                truncated: false,
            },
            detail: detail.to_string(),
        }
    }

    #[test]
    fn conclusive_match_requires_a_result_without_truncation() {
        for (termination, detail) in [
            (Termination::Returned, ""),
            (Termination::Threw, "java.lang.Error: boom"),
            (Termination::Exited, "exit status 3"),
        ] {
            let observation = observation(termination, detail);
            let pair = ObservationPair {
                reference: observation.clone(),
                candidate: observation,
            };
            assert!(pair.is_conclusive_match());
        }

        for (termination, detail) in [
            (Termination::LoadFailed, "java.lang.VerifyError"),
            (Termination::TimedOut, ""),
        ] {
            let observation = observation(termination, detail);
            let pair = ObservationPair {
                reference: observation.clone(),
                candidate: observation,
            };
            assert!(!pair.is_conclusive_match(), "{termination:?}");
        }

        let mut truncated = observation(Termination::Returned, "");
        truncated.stdout.truncated = true;
        let pair = ObservationPair {
            reference: truncated.clone(),
            candidate: truncated,
        };
        assert!(!pair.is_conclusive_match());
    }

    #[test]
    fn observer_path_honors_nonempty_override_and_defaults_to_observe_java() {
        assert_eq!(
            resolve_observer_path(None),
            PathBuf::from("tools/Observe.java")
        );
        assert_eq!(
            resolve_observer_path(Some(OsString::new())),
            PathBuf::from("tools/Observe.java")
        );
        assert_eq!(
            resolve_observer_path(Some(OsString::from("/opt/njavac/tools"))),
            PathBuf::from("/opt/njavac/tools")
        );
    }

    #[test]
    fn worker_args_support_source_files_compiled_directories_and_optional_timeout() {
        let src = Path::new("/opt/njavac/tools/Observe.java");
        let dir = Path::new("/opt/njavac/tools");
        let strings = |args: Vec<OsString>| -> Vec<String> {
            args.into_iter()
                .map(|arg| arg.into_string().unwrap())
                .collect()
        };
        assert_eq!(
            strings(build_worker_args(src, false, None)),
            vec![
                "-Xverify:all",
                "-XX:-ShowCodeDetailsInExceptionMessages",
                "/opt/njavac/tools/Observe.java"
            ]
        );
        assert_eq!(
            strings(build_worker_args(src, false, Some(400))),
            vec![
                "-Xverify:all",
                "-XX:-ShowCodeDetailsInExceptionMessages",
                "/opt/njavac/tools/Observe.java",
                "--timeout-ms",
                "400"
            ]
        );
        assert_eq!(
            strings(build_worker_args(dir, true, None)),
            vec![
                "-Xverify:all",
                "-XX:-ShowCodeDetailsInExceptionMessages",
                "-cp",
                "/opt/njavac/tools",
                "Observe"
            ]
        );
        assert_eq!(
            strings(build_worker_args(dir, true, Some(400))),
            vec![
                "-Xverify:all",
                "-XX:-ShowCodeDetailsInExceptionMessages",
                "-cp",
                "/opt/njavac/tools",
                "Observe",
                "--timeout-ms",
                "400"
            ]
        );

        let temp_dir =
            std::env::temp_dir().join(format!("njavac-observe-args-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();
        let temp_file = temp_dir.join("Observe.java");
        std::fs::write(&temp_file, "// stub\n").unwrap();
        assert_eq!(
            strings(worker_args(&temp_dir)),
            vec![
                "-Xverify:all".to_string(),
                "-XX:-ShowCodeDetailsInExceptionMessages".to_string(),
                "-cp".to_string(),
                temp_dir.to_string_lossy().into_owned(),
                "Observe".to_string()
            ]
        );
        assert_eq!(
            strings(worker_args(&temp_file)),
            vec![
                "-Xverify:all".to_string(),
                "-XX:-ShowCodeDetailsInExceptionMessages".to_string(),
                temp_file.to_string_lossy().into_owned()
            ]
        );
        std::fs::remove_dir_all(&temp_dir).unwrap();

        for invalid_ms in [0u64, i64::MAX as u64 + 1] {
            let err = ObserveWorker::spawn_with_timeout("java", src, invalid_ms)
                .err()
                .expect("out-of-range timeout must fail");
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        }
    }
}
