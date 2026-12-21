#![forbid(unsafe_code)]

//! Persistent JVM observer for verifying and observing reference and candidate class behavior.
//!
//! The observer reuses a configured JVM worker across opcode-tagged framed
//! requests (`OP_OBSERVE_PAIR` for a reference/candidate pair, or
//! `OP_OBSERVE_CANDIDATE` for standalone candidate-only observation and
//! candidate retries after a reference timeout) and replaces the worker after
//! any timeout. Candidate classes undergo structural and bytecode verification
//! via `java.lang.classfile` before loading in fresh class loaders.

use std::ffi::OsString;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use sha2::{Digest, Sha256};

const READY: i32 = 0x4e4a4f42;
const OP_OBSERVE_PAIR: u8 = 0;
const OP_OBSERVE_CANDIDATE: u8 = 1;
const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Termination {
    Returned,
    Threw,
    LoadFailed,
    TimedOut,
    NotRun,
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
        let conclusive =
            |termination| matches!(termination, Termination::Returned | Termination::Threw);
        conclusive(self.reference.termination)
            && conclusive(self.candidate.termination)
            && self.reference == self.candidate
            && !self.has_truncated_output()
    }
}

pub struct ObserveWorker {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    java: String,
    worker_src: PathBuf,
}

impl ObserveWorker {
    pub fn spawn(java: &str, worker_src: &Path) -> std::io::Result<ObserveWorker> {
        let (child, stdin, stdout) = spawn_process(java, worker_src)?;
        Ok(ObserveWorker {
            child,
            stdin: Some(stdin),
            stdout,
            java: java.to_string(),
            worker_src: worker_src.to_path_buf(),
        })
    }

    pub fn observe_pair(
        &mut self,
        name: &str,
        reference: &[u8],
        candidate: &[u8],
    ) -> std::io::Result<ObservationPair> {
        let pair = self.request_pair(name, reference, candidate)?;
        if pair.reference.termination == Termination::TimedOut {
            self.restart()?;
            let candidate_obs = self.observe_candidate(name, candidate)?;
            return Ok(ObservationPair {
                reference: pair.reference,
                candidate: candidate_obs,
            });
        }
        if pair.candidate.termination == Termination::TimedOut {
            self.restart()?;
        }
        Ok(pair)
    }

    pub fn observe_candidate(
        &mut self,
        name: &str,
        candidate: &[u8],
    ) -> std::io::Result<Observation> {
        let observation = self.request_candidate(name, candidate)?;
        if observation.termination == Termination::TimedOut {
            self.restart()?;
        }
        Ok(observation)
    }

    fn stdin_mut(&mut self) -> std::io::Result<&mut ChildStdin> {
        self.stdin.as_mut().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "observer stdin already closed",
            )
        })
    }

    fn request_pair(
        &mut self,
        name: &str,
        reference: &[u8],
        candidate: &[u8],
    ) -> std::io::Result<ObservationPair> {
        let stdin = self.stdin_mut()?;
        stdin.write_all(&[OP_OBSERVE_PAIR])?;
        write_frame(stdin, name.as_bytes())?;
        write_frame(stdin, reference)?;
        write_frame(stdin, candidate)?;
        stdin.flush()?;

        let pair = ObservationPair {
            reference: read_observation(&mut self.stdout)?,
            candidate: read_observation(&mut self.stdout)?,
        };
        validate_pair(&pair)?;
        Ok(pair)
    }

    fn request_candidate(&mut self, name: &str, candidate: &[u8]) -> std::io::Result<Observation> {
        let stdin = self.stdin_mut()?;
        stdin.write_all(&[OP_OBSERVE_CANDIDATE])?;
        write_frame(stdin, name.as_bytes())?;
        write_frame(stdin, candidate)?;
        stdin.flush()?;

        let observation = read_observation(&mut self.stdout)?;
        if observation.termination == Termination::NotRun {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "candidate-only observer request returned NotRun",
            ));
        }
        Ok(observation)
    }

    fn restart(&mut self) -> std::io::Result<()> {
        self.stdin.take();
        self.child.wait()?;
        let (child, stdin, stdout) = spawn_process(&self.java, &self.worker_src)?;
        self.child = child;
        self.stdin = Some(stdin);
        self.stdout = stdout;
        Ok(())
    }
}

impl Drop for ObserveWorker {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.wait();
    }
}

fn spawn_process(
    java: &str,
    worker_src: &Path,
) -> std::io::Result<(Child, ChildStdin, BufReader<ChildStdout>)> {
    let mut child = Command::new(java)
        .arg("-Xverify:all")
        .arg(worker_src)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            std::io::Error::new(
                error.kind(),
                format!(
                    "cannot spawn observer worker `{java} -Xverify:all {}`: {error}",
                    worker_src.display()
                ),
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
    Ok((child, stdin, stdout))
}

fn write_frame(w: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    let len = i32::try_from(bytes.len())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "frame too large"))?;
    w.write_all(&len.to_be_bytes())?;
    w.write_all(bytes)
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
    let len = read_i32(r)?;
    if len < 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "negative frame length",
        ));
    }
    if len as usize > MAX_FRAME_LEN {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "observer frame too large",
        ));
    }
    let mut bytes = vec![0u8; len as usize];
    r.read_exact(&mut bytes)?;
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
        4 if detail.is_empty() => Termination::NotRun,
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

fn validate_pair(pair: &ObservationPair) -> std::io::Result<()> {
    let valid = match pair.reference.termination {
        Termination::NotRun => false,
        Termination::TimedOut => pair.candidate.termination == Termination::NotRun,
        _ => pair.candidate.termination != Termination::NotRun,
    };
    if !valid
        || (pair.candidate.termination == Termination::NotRun
            && (pair.candidate.stdout.total_length != 0 || pair.candidate.stderr.total_length != 0))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid observer pair statuses",
        ));
    }
    Ok(())
}

pub fn observer_src_path() -> PathBuf {
    resolve_observer_src_path(std::env::var_os("NJAVAC_OBSERVER"))
}

fn resolve_observer_src_path(override_path: Option<OsString>) -> PathBuf {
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
    fn conclusive_match_requires_return_or_throw_without_truncation() {
        for (termination, detail) in [
            (Termination::Returned, ""),
            (Termination::Threw, "java.lang.Error: boom"),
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
            (Termination::NotRun, ""),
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
    fn observer_src_path_honors_nonempty_override_and_defaults_to_observe_java() {
        assert_eq!(
            resolve_observer_src_path(None),
            PathBuf::from("tools/Observe.java")
        );
        assert_eq!(
            resolve_observer_src_path(Some(OsString::new())),
            PathBuf::from("tools/Observe.java")
        );
        assert_eq!(
            resolve_observer_src_path(Some(OsString::from("/opt/njavac/tools/Observe.java"))),
            PathBuf::from("/opt/njavac/tools/Observe.java")
        );
    }
}
