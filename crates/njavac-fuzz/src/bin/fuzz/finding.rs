use std::collections::HashMap;
use std::path::PathBuf;

use crate::evidence::{BundleRequest, CaseEvidence, PublishError, publish_bundle};
use njavac_observe::{Observation, ObservationPair, OutputEvidence};

/// One distinct finding class: how many programs hit it, and one example.
pub(super) struct SigInfo {
    pub(super) count: u64,
    pub(super) example: String,
}

pub(super) fn print_sig_breakdown(kind: &str, sigs: &HashMap<String, SigInfo>) {
    if sigs.is_empty() {
        return;
    }
    println!("\ndistinct {kind} signatures ({}):", sigs.len());
    let mut signatures: Vec<(&String, &SigInfo)> = sigs.iter().collect();
    signatures.sort_by(|a, b| b.1.count.cmp(&a.1.count).then(a.0.cmp(b.0)));
    for (signature, info) in signatures {
        println!(
            "  {:>6} x  {}   (e.g. {})",
            info.count, signature, info.example
        );
    }
}

/// Every behavioral finding occurrence is published with the observer evidence.
pub(super) fn report_behavior_finding(
    case: &CaseEvidence<'_>,
    observations: &ObservationPair,
    behavioral_signature: &str,
) -> Result<PathBuf, PublishError> {
    let detail = format!(
        "reference:\n{}\n\ncandidate:\n{}",
        describe_observation(&observations.reference),
        describe_observation(&observations.candidate),
    );
    publish_bundle(&BundleRequest {
        case,
        kind: "behavioral-finding",
        hard: true,
        detail: &detail,
        behavioral_signature,
        observations: Some(observations),
    })
}

pub(super) fn report_compiler_finding(
    case: &CaseEvidence<'_>,
    kind: &str,
    detail: &str,
) -> Result<PathBuf, PublishError> {
    let heading = if kind.starts_with("scheduled-") {
        "SCHEDULED COVERAGE FAILURE"
    } else {
        "NJAVAC COMPILER FINDING"
    };
    println!(
        "\n{heading} [{kind}]: {} ({})\n{detail}",
        case.prog.name.class, case.prog.name.source_arg,
    );
    publish_bundle(&BundleRequest {
        case,
        kind,
        hard: true,
        detail,
        behavioral_signature: "not-observed",
        observations: None,
    })
}

fn describe_observation(observation: &Observation) -> String {
    format!(
        "  termination: {:?}\n  detail: {:?}\n  stdout: {}\n  stderr: {}",
        observation.termination,
        observation.detail,
        describe_output(&observation.stdout),
        describe_output(&observation.stderr),
    )
}

fn describe_output(output: &OutputEvidence) -> String {
    format!(
        "prefix={:?}, total_length={}, sha256={}, truncated={}",
        String::from_utf8_lossy(&output.prefix),
        output.total_length,
        digest_hex(&output.sha256),
        output.truncated,
    )
}

fn digest_hex(digest: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        write!(&mut out, "{byte:02x}").expect("write to String");
    }
    out
}
