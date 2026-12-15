use sha2::{Digest, Sha256};

use crate::observe::{Observation, ObservationPair, OutputEvidence};

/// Normalize only decimal indices delimited by brackets. Numeric names and
/// values outside path-index syntax remain semantic signature material.
pub(super) fn structural_signature(report: Option<&str>) -> String {
    let Some(report) = report else {
        return "bytes-differ".to_string();
    };
    for line in report.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("path")
            && let Some((_, path)) = rest.split_once(':')
        {
            return normalize_bracketed_indices(path.trim());
        }
    }
    "bytes-differ".to_string()
}

/// Include every behavior-bearing field in a canonical hash. The readable
/// prefix preserves the old field-difference summary while the hash prevents
/// different stdout or stderr contents from collapsing into one signature.
pub(super) fn behavior_signature(pair: &ObservationPair) -> String {
    let mut fields = Vec::new();
    if pair.reference.termination != pair.candidate.termination {
        fields.push("termination");
    }
    if pair.reference.detail != pair.candidate.detail {
        fields.push("detail");
    }
    if pair.reference.stdout != pair.candidate.stdout {
        fields.push("stdout");
    }
    if pair.reference.stderr != pair.candidate.stderr {
        fields.push("stderr");
    }
    if pair.has_truncated_output() {
        fields.push("truncation");
    }
    if fields.is_empty() {
        fields.push("observations-match");
    }

    let mut canonical = Vec::new();
    append_observation(&mut canonical, &pair.reference);
    append_observation(&mut canonical, &pair.candidate);
    format!("{}@sha256:{}", fields.join("+"), sha256_hex(&canonical))
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        write!(&mut out, "{byte:02x}").expect("write to String");
    }
    out
}

fn normalize_bracketed_indices(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = String::with_capacity(path.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'[' {
            let start = index;
            index += 1;
            let digits = index;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                index += 1;
            }
            if index > digits && index < bytes.len() && bytes[index] == b']' {
                out.push_str("[N]");
                index += 1;
                continue;
            }
            out.push_str(&path[start..index]);
            continue;
        }
        let ch = path[index..].chars().next().expect("valid UTF-8 boundary");
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

fn append_observation(out: &mut Vec<u8>, observation: &Observation) {
    append_bytes(out, format!("{:?}", observation.termination).as_bytes());
    append_bytes(out, observation.detail.as_bytes());
    append_output(out, &observation.stdout);
    append_output(out, &observation.stderr);
}

fn append_output(out: &mut Vec<u8>, output: &OutputEvidence) {
    out.extend_from_slice(&output.total_length.to_be_bytes());
    out.extend_from_slice(&output.sha256);
    out.push(u8::from(output.truncated));
}

fn append_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    out.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observe::{Observation, ObservationPair, OutputEvidence, Termination};

    fn output(bytes: &[u8]) -> OutputEvidence {
        OutputEvidence {
            prefix: bytes.to_vec(),
            total_length: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
            truncated: false,
        }
    }

    fn observation(stdout: &[u8], stderr: &[u8]) -> Observation {
        Observation {
            termination: Termination::Returned,
            stdout: output(stdout),
            stderr: output(stderr),
            detail: String::new(),
        }
    }

    #[test]
    fn structural_signature_normalizes_only_bracketed_indices() {
        let report = "first structural divergence:\n  path   : cp[17].Integer42.value7\n";
        assert_eq!(structural_signature(Some(report)), "cp[N].Integer42.value7");
        assert_eq!(normalize_bracketed_indices("items[2x].v9"), "items[2x].v9");
    }

    #[test]
    fn distinct_stdout_and_stderr_contents_have_distinct_signatures() {
        let reference = observation(b"same", b"same");
        let stdout = ObservationPair {
            reference: reference.clone(),
            candidate: observation(b"left", b"same"),
        };
        let other_stdout = ObservationPair {
            reference: reference.clone(),
            candidate: observation(b"right", b"same"),
        };
        let stderr = ObservationPair {
            reference,
            candidate: observation(b"same", b"different"),
        };
        assert_ne!(
            behavior_signature(&stdout),
            behavior_signature(&other_stdout)
        );
        assert_ne!(behavior_signature(&stdout), behavior_signature(&stderr));
    }
}
