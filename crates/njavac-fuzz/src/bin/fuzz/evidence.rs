use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use njavac::diagnostic::{Diagnostic, Severity};
use serde::{Deserialize, Serialize};

use crate::Config;
use crate::javac::{derive_java, worker_src_path};
use crate::model::{CasePolicy, Prog};
use crate::oracle::NjavacOutcome;
use crate::signature::sha256_hex;
use njavac_observe::observer_src_path;
use njavac_observe::{Observation, ObservationPair, OutputEvidence};

const SCHEMA_VERSION: u32 = 3;

#[derive(Clone, Debug)]
pub(super) struct ReferenceSnapshot {
    class: Option<Vec<u8>>,
}

impl ReferenceSnapshot {
    pub(super) fn new(class: Option<&[u8]>) -> Self {
        Self {
            class: class.map(<[u8]>::to_vec),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum CandidateSnapshot {
    Accepted(Vec<u8>),
    Unsupported(DiagnosticRecord),
    SyntaxError(DiagnosticRecord),
    InternalPanic(String),
}

impl CandidateSnapshot {
    pub(super) fn from_outcome(outcome: &NjavacOutcome) -> Self {
        match outcome {
            NjavacOutcome::Accepted(bytes) => Self::Accepted(bytes.clone()),
            NjavacOutcome::Unsupported(diagnostic) => {
                Self::Unsupported(DiagnosticRecord::from(diagnostic))
            }
            NjavacOutcome::SyntaxError(diagnostic) => {
                Self::SyntaxError(DiagnosticRecord::from(diagnostic))
            }
            NjavacOutcome::InternalPanic(detail) => Self::InternalPanic(detail.clone()),
        }
    }
}

pub(super) struct CaseEvidence<'a> {
    pub(super) cfg: &'a Config,
    pub(super) prog: &'a Prog,
    pub(super) source: &'a str,
    pub(super) case_index: u64,
    pub(super) reference: ReferenceSnapshot,
    pub(super) candidate: CandidateSnapshot,
}

pub(super) struct BundleRequest<'a> {
    pub(super) case: &'a CaseEvidence<'a>,
    pub(super) kind: &'a str,
    pub(super) detail: &'a str,
    pub(super) behavioral_signature: &'a str,
    pub(super) observations: Option<&'a ObservationPair>,
}

pub(super) fn publish_bundle(request: &BundleRequest<'_>) -> Result<PathBuf, PublishError> {
    let prepared = PreparedBundle::new(request)?;
    publish_prepared(&RealFs, &request.case.cfg.out_dir, &prepared)
}

pub(super) fn publication_failure_exit_code<T>(result: &Result<T, PublishError>) -> i32 {
    if result.is_err() { 2 } else { 0 }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct BundleManifest {
    schema_version: u32,
    bundle_identity_sha256: String,
    finding: FindingRecord,
    run: RunRecord,
    case: CaseRecord,
    source: ArtifactRecord,
    reference: OutcomeRecord,
    candidate: OutcomeRecord,
    signatures: SignatureRecord,
    observer_evidence: Option<ArtifactRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct FindingRecord {
    kind: String,
    detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct RunRecord {
    seed: u64,
    count: u64,
    batch: u64,
    mode: String,
    keep_going: bool,
    javac: String,
    java: String,
    javac_worker_source: String,
    observer_source: String,
    out_dir: String,
    invocation: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct CaseRecord {
    index: u64,
    class_name: String,
    java_file: String,
    source_arg: String,
    policy: String,
    expected_diagnostic_code: Option<String>,
    scenario: String,
    scenario_detail: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct OutcomeRecord {
    status: String,
    class: Option<ArtifactRecord>,
    diagnostic: Option<DiagnosticRecord>,
    panic_detail: Option<String>,
    detail: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct DiagnosticRecord {
    code: String,
    kind: String,
    severity: String,
    message: String,
    span_start: usize,
    span_end: usize,
}

impl From<&Diagnostic> for DiagnosticRecord {
    fn from(diagnostic: &Diagnostic) -> Self {
        Self {
            code: diagnostic.code.to_string(),
            kind: format!("{:?}", diagnostic.kind()),
            severity: match diagnostic.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            }
            .to_string(),
            message: diagnostic.message.clone(),
            span_start: diagnostic.span.start,
            span_end: diagnostic.span.end,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct SignatureRecord {
    behavioral: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ArtifactRecord {
    path: String,
    length: u64,
    sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ObserverDocument {
    schema_version: u32,
    reference: ObservationRecord,
    candidate: ObservationRecord,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ObservationRecord {
    termination: String,
    detail: String,
    stdout: OutputRecord,
    stderr: OutputRecord,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct OutputRecord {
    prefix: ArtifactRecord,
    total_length: u64,
    full_sha256: String,
    truncated: bool,
}

struct PreparedBundle {
    kind: String,
    base_name: String,
    artifacts: BTreeMap<PathBuf, Vec<u8>>,
    manifest: Vec<u8>,
}

impl PreparedBundle {
    fn new(request: &BundleRequest<'_>) -> Result<Self, PublishError> {
        let mut artifacts = BTreeMap::new();
        let source = insert_artifact(
            &mut artifacts,
            "source.java",
            request.case.source.as_bytes(),
        );
        let reference = reference_outcome(&mut artifacts, &request.case.reference);
        let candidate = candidate_outcome(&mut artifacts, &request.case.candidate);
        let observer_evidence = request
            .observations
            .map(|pair| observer_artifact(&mut artifacts, pair))
            .transpose()?;
        let (policy, expected_diagnostic_code) = policy_record(request.case.prog.policy());
        let scenario = request
            .case
            .prog
            .random_boundary
            .map(|boundary| boundary.label())
            .unwrap_or_else(|| request.case.prog.kind.label());
        let scenario_detail = request
            .case
            .prog
            .random_boundary
            .map(|boundary| format!("{boundary:?}"))
            .unwrap_or_else(|| format!("{:?}", request.case.prog.kind));

        let finding = FindingRecord {
            kind: request.kind.to_string(),
            detail: request.detail.to_string(),
        };
        let run = RunRecord {
            seed: request.case.cfg.seed,
            count: request.case.cfg.count,
            batch: request.case.cfg.batch,
            mode: if request.case.cfg.verify_generator {
                "generator-verify"
            } else if request.case.cfg.verify_semantic {
                "semantic-verify"
            } else {
                "fuzz"
            }
            .to_string(),
            keep_going: request.case.cfg.keep_going,
            javac: request.case.cfg.javac.clone(),
            java: derive_java(&request.case.cfg.javac),
            javac_worker_source: worker_src_path().display().to_string(),
            observer_source: observer_src_path().display().to_string(),
            out_dir: request.case.cfg.out_dir.display().to_string(),
            invocation: std::env::args().collect(),
        };
        let case = CaseRecord {
            index: request.case.case_index,
            class_name: request.case.prog.name.class.clone(),
            java_file: request.case.prog.name.java_file.clone(),
            source_arg: request.case.prog.name.source_arg.clone(),
            policy,
            expected_diagnostic_code,
            scenario: scenario.to_string(),
            scenario_detail,
        };
        let signatures = SignatureRecord {
            behavioral: request.behavioral_signature.to_string(),
        };
        let identity = serde_json::to_vec(&(
            SCHEMA_VERSION,
            &finding,
            &run,
            &case,
            &source,
            &reference,
            &candidate,
            &signatures,
            &observer_evidence,
        ))
        .map_err(|error| PublishError::new(format!("serialize bundle identity: {error}")))?;
        let manifest = BundleManifest {
            schema_version: SCHEMA_VERSION,
            bundle_identity_sha256: format!("sha256:{}", sha256_hex(&identity)),
            finding,
            run,
            case,
            source,
            reference,
            candidate,
            signatures,
            observer_evidence,
        };
        let manifest = serde_json::to_vec_pretty(&manifest)
            .map_err(|error| PublishError::new(format!("serialize bundle manifest: {error}")))?;

        Ok(Self {
            kind: safe_component(request.kind),
            base_name: format!(
                "case-{:010}-{}",
                request.case.case_index,
                &sha256_hex(request.case.source.as_bytes())[..16]
            ),
            artifacts,
            manifest,
        })
    }
}

fn reference_outcome(
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
    snapshot: &ReferenceSnapshot,
) -> OutcomeRecord {
    match &snapshot.class {
        Some(bytes) => OutcomeRecord {
            status: "accepted".to_string(),
            class: Some(insert_artifact(files, "reference.class", bytes)),
            diagnostic: None,
            panic_detail: None,
            detail: None,
        },
        None => OutcomeRecord {
            status: "rejected-or-missing-class".to_string(),
            class: None,
            diagnostic: None,
            panic_detail: None,
            detail: Some(
                "reference worker did not return the generated case's named class".to_string(),
            ),
        },
    }
}

fn candidate_outcome(
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
    snapshot: &CandidateSnapshot,
) -> OutcomeRecord {
    match snapshot {
        CandidateSnapshot::Accepted(bytes) => OutcomeRecord {
            status: "accepted".to_string(),
            class: Some(insert_artifact(files, "candidate.class", bytes)),
            diagnostic: None,
            panic_detail: None,
            detail: None,
        },
        CandidateSnapshot::Unsupported(diagnostic) => OutcomeRecord {
            status: "unsupported-diagnostic".to_string(),
            class: None,
            diagnostic: Some(diagnostic.clone()),
            panic_detail: None,
            detail: None,
        },
        CandidateSnapshot::SyntaxError(diagnostic) => OutcomeRecord {
            status: "syntax-diagnostic".to_string(),
            class: None,
            diagnostic: Some(diagnostic.clone()),
            panic_detail: None,
            detail: None,
        },
        CandidateSnapshot::InternalPanic(detail) => OutcomeRecord {
            status: "internal-panic".to_string(),
            class: None,
            diagnostic: None,
            panic_detail: Some(detail.clone()),
            detail: None,
        },
    }
}

fn observer_artifact(
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
    pair: &ObservationPair,
) -> Result<ArtifactRecord, PublishError> {
    let document = ObserverDocument {
        schema_version: SCHEMA_VERSION,
        reference: observation_record(files, "reference", &pair.reference),
        candidate: observation_record(files, "candidate", &pair.candidate),
    };
    let bytes = serde_json::to_vec_pretty(&document)
        .map_err(|error| PublishError::new(format!("serialize observer evidence: {error}")))?;
    Ok(insert_artifact(files, "observer.json", &bytes))
}

fn observation_record(
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
    side: &str,
    observation: &Observation,
) -> ObservationRecord {
    ObservationRecord {
        termination: format!("{:?}", observation.termination),
        detail: observation.detail.clone(),
        stdout: output_record(
            files,
            &format!("{side}.stdout-prefix.bin"),
            &observation.stdout,
        ),
        stderr: output_record(
            files,
            &format!("{side}.stderr-prefix.bin"),
            &observation.stderr,
        ),
    }
}

fn output_record(
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
    path: &str,
    output: &OutputEvidence,
) -> OutputRecord {
    OutputRecord {
        prefix: insert_artifact(files, path, &output.prefix),
        total_length: output.total_length,
        full_sha256: format!("sha256:{}", hex_digest(&output.sha256)),
        truncated: output.truncated,
    }
}

fn insert_artifact(
    files: &mut BTreeMap<PathBuf, Vec<u8>>,
    path: &str,
    bytes: &[u8],
) -> ArtifactRecord {
    files.insert(PathBuf::from(path), bytes.to_vec());
    ArtifactRecord {
        path: path.to_string(),
        length: bytes.len() as u64,
        sha256: format!("sha256:{}", sha256_hex(bytes)),
    }
}

fn policy_record(policy: CasePolicy) -> (String, Option<String>) {
    match policy {
        CasePolicy::CurrentAcceptance => ("current-acceptance".to_string(), None),
        CasePolicy::ExpectedUnsupported { code } => {
            ("expected-unsupported".to_string(), Some(code.to_string()))
        }
        CasePolicy::ReferenceNegative { code } => {
            ("reference-negative".to_string(), Some(code.to_string()))
        }
    }
}

fn hex_digest(digest: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        write!(&mut out, "{byte:02x}").expect("write to String");
    }
    out
}

fn safe_component(component: &str) -> String {
    component
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                ch
            } else {
                '-'
            }
        })
        .collect()
}

#[derive(Debug)]
pub(super) struct PublishError {
    detail: String,
}

impl PublishError {
    fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

impl fmt::Display for PublishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

trait ArtifactFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;
    fn create_dir(&self, path: &Path) -> io::Result<()>;
    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_dir_all(&self, path: &Path) -> io::Result<()>;
    fn sync_dir(&self, path: &Path) -> io::Result<()>;
}

struct RealFs;

impl ArtifactFs for RealFs {
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        fs::create_dir(path)
    }

    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut file = File::create(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir_all(path)
    }

    fn sync_dir(&self, path: &Path) -> io::Result<()> {
        File::open(path)?.sync_all()
    }
}

/// Reserve a unique destination directory atomically via `create_dir`, write and
/// sync all non-manifest artifacts, then atomically publish `manifest.json` last
/// via same-directory `rename`. A directory without `manifest.json` is incomplete.
fn publish_prepared<F: ArtifactFs>(
    fs: &F,
    out_dir: &Path,
    bundle: &PreparedBundle,
) -> Result<PathBuf, PublishError> {
    let parent = out_dir
        .join("findings")
        .join(format!("v{SCHEMA_VERSION}"))
        .join(&bundle.kind);
    fs.create_dir_all(&parent)
        .map_err(|error| operation_error("create bundle parent", &parent, error))?;

    let destination = claim_destination(fs, &parent, &bundle.base_name)?;
    let manifest_tmp = destination.join(format!(".manifest.json.tmp.{}", std::process::id()));
    let manifest_path = destination.join("manifest.json");

    if let Err(error) = stage_bundle_contents(
        fs,
        &destination,
        &bundle.artifacts,
        &manifest_tmp,
        &bundle.manifest,
    ) {
        return Err(cleanup_after_failure(fs, &destination, error));
    }
    if let Err(error) = fs.rename(&manifest_tmp, &manifest_path) {
        let failure = operation_error("publish manifest", &manifest_path, error);
        return Err(cleanup_after_failure(fs, &destination, failure));
    }
    // `manifest.json` is now visible; preserve the published bundle even if a
    // trailing directory sync fails, and report indeterminate durability.
    fs.sync_dir(&destination).map_err(|error| {
        PublishError::new(format!(
            "sync published bundle {} (manifest.json is already visible; durability indeterminate): {error}",
            destination.display()
        ))
    })?;
    fs.sync_dir(&parent).map_err(|error| {
        PublishError::new(format!(
            "sync bundle parent {} (manifest.json is already visible at {}; durability indeterminate): {error}",
            parent.display(),
            destination.display()
        ))
    })?;
    Ok(destination)
}

fn claim_destination<F: ArtifactFs>(
    fs: &F,
    parent: &Path,
    base_name: &str,
) -> Result<PathBuf, PublishError> {
    let mut collision = 0u32;
    loop {
        let name = if collision == 0 {
            base_name.to_string()
        } else {
            format!("{base_name}-collision-{collision:03}")
        };
        let destination = parent.join(&name);
        match fs.create_dir(&destination) {
            Ok(()) => return Ok(destination),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                collision = collision
                    .checked_add(1)
                    .ok_or_else(|| PublishError::new("bundle collision counter overflow"))?;
            }
            Err(error) => {
                return Err(operation_error(
                    "claim bundle destination",
                    &destination,
                    error,
                ));
            }
        }
    }
}

fn stage_bundle_contents<F: ArtifactFs>(
    fs: &F,
    destination: &Path,
    artifacts: &BTreeMap<PathBuf, Vec<u8>>,
    manifest_tmp: &Path,
    manifest: &[u8],
) -> Result<(), PublishError> {
    for (relative, bytes) in artifacts {
        let path = destination.join(relative);
        debug_assert_eq!(path.parent(), Some(destination));
        fs.write_file(&path, bytes)
            .map_err(|error| operation_error("write artifact", &path, error))?;
    }
    fs.write_file(manifest_tmp, manifest)
        .map_err(|error| operation_error("write temporary manifest", manifest_tmp, error))?;
    fs.sync_dir(destination)
        .map_err(|error| operation_error("sync staged bundle", destination, error))
}

fn cleanup_after_failure<F: ArtifactFs>(
    fs: &F,
    destination: &Path,
    failure: PublishError,
) -> PublishError {
    match fs.remove_dir_all(destination) {
        Ok(()) => failure,
        Err(error) if error.kind() == io::ErrorKind::NotFound => failure,
        Err(error) => PublishError::new(format!(
            "{failure}; cleanup incomplete bundle {}: {error}",
            destination.display()
        )),
    }
}

fn operation_error(operation: &str, path: &Path, error: io::Error) -> PublishError {
    PublishError::new(format!("{operation} {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use njavac::diagnostic::{Diagnostic, DiagnosticCode};
    use njavac::span::Span;

    use super::*;
    use crate::model::{CaseKind, Prog, ident};

    fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "njavac-fuzz-evidence-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ))
    }

    fn prepared(detail: &str) -> PreparedBundle {
        let mut artifacts = BTreeMap::new();
        artifacts.insert(PathBuf::from("source.java"), b"source".to_vec());
        PreparedBundle {
            kind: "test".to_string(),
            base_name: "case-0000000000-source".to_string(),
            artifacts,
            manifest: format!("manifest:{detail}").into_bytes(),
        }
    }

    fn sorted_entries(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn atomic_publication_never_clobbers_and_uses_deterministic_collision_suffix() {
        let root = temp_root("no-clobber");
        let _ = fs::remove_dir_all(&root);
        let first = publish_prepared(&RealFs, &root, &prepared("first")).unwrap();
        let second = publish_prepared(&RealFs, &root, &prepared("second")).unwrap();
        assert_eq!(
            second.file_name().unwrap(),
            "case-0000000000-source-collision-001"
        );
        assert_eq!(sorted_entries(&first), ["manifest.json", "source.java"]);
        assert_eq!(sorted_entries(&second), ["manifest.json", "source.java"]);
        assert_eq!(fs::read(first.join("source.java")).unwrap(), b"source");
        assert_eq!(
            fs::read(first.join("manifest.json")).unwrap(),
            b"manifest:first"
        );
        assert_eq!(
            fs::read(second.join("manifest.json")).unwrap(),
            b"manifest:second"
        );

        let parent = root.join("findings/v3/test");
        fs::write(parent.join("occupied"), b"do not replace").unwrap();
        let mut occupied = prepared("third");
        occupied.base_name = "occupied".to_string();
        let third = publish_prepared(&RealFs, &root, &occupied).unwrap();
        assert_eq!(third.file_name().unwrap(), "occupied-collision-001");
        assert_eq!(
            fs::read(parent.join("occupied")).unwrap(),
            b"do not replace"
        );
        fs::remove_dir_all(root).unwrap();
    }

    struct FaultFs {
        expected_parent: PathBuf,
        expected_destination: PathBuf,
        writes: Cell<usize>,
        fail_write_at: Option<usize>,
        fail_rename: bool,
        syncs: Cell<usize>,
        fail_sync_at: Option<usize>,
    }

    impl ArtifactFs for FaultFs {
        fn create_dir_all(&self, path: &Path) -> io::Result<()> {
            RealFs.create_dir_all(path)
        }
        fn create_dir(&self, path: &Path) -> io::Result<()> {
            RealFs.create_dir(path)
        }
        fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            assert_ne!(
                path.file_name().and_then(|name| name.to_str()),
                Some("manifest.json"),
                "manifest.json must be published via rename, never written directly"
            );
            let write = self.writes.get();
            self.writes.set(write + 1);
            if self.fail_write_at == Some(write) {
                Err(io::Error::other("injected write failure"))
            } else {
                RealFs.write_file(path, bytes)
            }
        }
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            if self.fail_rename {
                Err(io::Error::other("injected rename failure"))
            } else {
                RealFs.rename(from, to)
            }
        }
        fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
            RealFs.remove_dir_all(path)
        }
        fn sync_dir(&self, path: &Path) -> io::Result<()> {
            let sync = self.syncs.get();
            self.syncs.set(sync + 1);
            match sync {
                0 => {
                    assert_eq!(path, self.expected_destination);
                    assert_eq!(self.writes.get(), 2);
                    assert!(
                        !path.join("manifest.json").exists(),
                        "manifest.json must not exist before pre-rename sync completes"
                    );
                }
                1 => {
                    assert_eq!(path, self.expected_destination);
                    assert!(path.join("manifest.json").exists());
                }
                2 => {
                    assert_eq!(path, self.expected_parent);
                }
                other => panic!(
                    "unexpected extra sync_dir call {other} on {}",
                    path.display()
                ),
            }
            if self.fail_sync_at == Some(sync) {
                Err(io::Error::other("injected sync failure"))
            } else {
                RealFs.sync_dir(path)
            }
        }
    }

    #[test]
    fn injected_pre_publish_failure_leaves_no_partial_bundle() {
        for (label, fail_write_at, fail_rename, fail_sync_at, expected) in [
            (
                "write-artifact",
                Some(0),
                false,
                None,
                "injected write failure",
            ),
            (
                "write-manifest",
                Some(1),
                false,
                None,
                "injected write failure",
            ),
            ("sync-staged", None, false, Some(0), "injected sync failure"),
            (
                "rename-manifest",
                None,
                true,
                None,
                "injected rename failure",
            ),
        ] {
            let root = temp_root(label);
            let _ = fs::remove_dir_all(&root);
            let parent = root.join("findings/v3/test");
            let destination = parent.join("case-0000000000-source");
            let error = publish_prepared(
                &FaultFs {
                    expected_parent: parent.clone(),
                    expected_destination: destination,
                    writes: Cell::new(0),
                    fail_write_at,
                    fail_rename,
                    syncs: Cell::new(0),
                    fail_sync_at,
                },
                &root,
                &prepared("failure"),
            )
            .unwrap_err();
            assert!(error.to_string().contains(expected), "{label}: {error}");
            assert!(
                fs::read_dir(&parent).unwrap().next().is_none(),
                "{label} left entries behind"
            );
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn injected_post_rename_sync_failure_preserves_published_manifest() {
        for (label, fail_sync_at) in [("dest-sync", 1), ("parent-sync", 2)] {
            let root = temp_root(label);
            let _ = fs::remove_dir_all(&root);
            let parent = root.join("findings/v3/test");
            let destination = parent.join("case-0000000000-source");
            let error = publish_prepared(
                &FaultFs {
                    expected_parent: parent,
                    expected_destination: destination.clone(),
                    writes: Cell::new(0),
                    fail_write_at: None,
                    fail_rename: false,
                    syncs: Cell::new(0),
                    fail_sync_at: Some(fail_sync_at),
                },
                &root,
                &prepared("published"),
            )
            .unwrap_err();
            assert!(
                error.to_string().contains("durability indeterminate"),
                "{label}: {error}"
            );
            assert_eq!(
                sorted_entries(&destination),
                ["manifest.json", "source.java"]
            );
            assert_eq!(
                fs::read(destination.join("source.java")).unwrap(),
                b"source"
            );
            assert_eq!(
                fs::read(destination.join("manifest.json")).unwrap(),
                b"manifest:published"
            );
            fs::remove_dir_all(root).unwrap();
        }
    }

    struct BarrierCreateFs<'a> {
        barrier: &'a std::sync::Barrier,
        waited: Cell<bool>,
    }

    impl ArtifactFs for BarrierCreateFs<'_> {
        fn create_dir_all(&self, path: &Path) -> io::Result<()> {
            RealFs.create_dir_all(path)
        }
        fn create_dir(&self, path: &Path) -> io::Result<()> {
            if !self.waited.replace(true) {
                self.barrier.wait();
            }
            RealFs.create_dir(path)
        }
        fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            RealFs.write_file(path, bytes)
        }
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            RealFs.rename(from, to)
        }
        fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
            RealFs.remove_dir_all(path)
        }
        fn sync_dir(&self, path: &Path) -> io::Result<()> {
            RealFs.sync_dir(path)
        }
    }

    #[test]
    fn concurrent_publications_allocate_distinct_non_clobbered_bundles() {
        let root = temp_root("concurrent");
        let _ = fs::remove_dir_all(&root);
        let barrier = std::sync::Barrier::new(2);
        let (first, second) = std::thread::scope(|scope| {
            let a = scope.spawn(|| {
                let fs = BarrierCreateFs {
                    barrier: &barrier,
                    waited: Cell::new(false),
                };
                publish_prepared(&fs, &root, &prepared("a")).unwrap()
            });
            let b = scope.spawn(|| {
                let fs = BarrierCreateFs {
                    barrier: &barrier,
                    waited: Cell::new(false),
                };
                publish_prepared(&fs, &root, &prepared("b")).unwrap()
            });
            (a.join().unwrap(), b.join().unwrap())
        });
        assert_ne!(first, second);
        let mut manifests = [
            fs::read(first.join("manifest.json")).unwrap(),
            fs::read(second.join("manifest.json")).unwrap(),
        ];
        manifests.sort();
        assert_eq!(manifests, [b"manifest:a".to_vec(), b"manifest:b".to_vec()]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn publication_failures_are_infrastructure_status_two() {
        let result: Result<(), PublishError> = Err(PublishError::new("injected"));
        assert_eq!(publication_failure_exit_code(&result), 2);
        assert_eq!(publication_failure_exit_code(&Ok(())), 0);
    }

    #[test]
    fn prepared_bundles_preserve_all_class_presence_permutations() {
        let cfg = Config {
            seed: 1,
            seed_set: true,
            count: 1,
            batch: 1,
            javac: "javac".to_string(),
            out_dir: PathBuf::new(),
            keep_going: false,
            dump_sources: false,
            selftest: false,
            verify_worker: false,
            verify_observer: false,
            verify_generator: false,
            verify_semantic: false,
            verify_seed_windows: false,
            census_seeds: Vec::new(),
        };
        let prog = Prog::new(ident(0), CaseKind::Random, Vec::new(), Vec::new());
        for reference_present in [false, true] {
            for candidate_present in [false, true] {
                let reference = ReferenceSnapshot::new(reference_present.then_some(&[1][..]));
                let candidate = if candidate_present {
                    CandidateSnapshot::Accepted(vec![2])
                } else {
                    CandidateSnapshot::SyntaxError(DiagnosticRecord::from(&Diagnostic::error(
                        DiagnosticCode::ParseError,
                        Span::new(3, 4),
                        "rejected",
                    )))
                };
                let case = CaseEvidence {
                    cfg: &cfg,
                    prog: &prog,
                    source: "source",
                    case_index: 0,
                    reference,
                    candidate,
                };
                let prepared = PreparedBundle::new(&BundleRequest {
                    case: &case,
                    kind: "test",
                    detail: "detail",
                    behavioral_signature: "behavior",
                    observations: None,
                })
                .unwrap();
                assert!(!prepared.artifacts.contains_key(Path::new("manifest.json")));
                assert_eq!(
                    prepared
                        .artifacts
                        .contains_key(Path::new("reference.class")),
                    reference_present
                );
                assert_eq!(
                    prepared
                        .artifacts
                        .contains_key(Path::new("candidate.class")),
                    candidate_present
                );
                let manifest: BundleManifest = serde_json::from_slice(&prepared.manifest).unwrap();
                assert_eq!(manifest.schema_version, SCHEMA_VERSION);
                assert_eq!(manifest.reference.class.is_some(), reference_present);
                assert_eq!(manifest.candidate.class.is_some(), candidate_present);
            }
        }
    }
}
