use sha2::{Digest, Sha256};

use njavac_observe::{Observation, ObservationPair, OutputEvidence, Termination};

/// Include every behavior-bearing field in a canonical hash. The readable
/// prefix names the differing observation fields while the hash prevents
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
    let inconclusive =
        |termination| !matches!(termination, Termination::Returned | Termination::Threw);
    if inconclusive(pair.reference.termination) || inconclusive(pair.candidate.termination) {
        fields.push("inconclusive");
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
    use njavac_observe::{Observation, ObservationPair, OutputEvidence, Termination};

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

    #[test]
    fn inconclusive_terminations_do_not_have_a_match_signature() {
        let mut timeout = observation(b"", b"");
        timeout.termination = Termination::TimedOut;
        let pair = ObservationPair {
            reference: timeout.clone(),
            candidate: timeout,
        };
        assert!(behavior_signature(&pair).starts_with("inconclusive@sha256:"));
    }
}
