use std::collections::BTreeMap;
use std::ffi::CString;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use njavac::diagnostic::{Diagnostic, Severity};
use serde::{Deserialize, Serialize};

use crate::Config;
use crate::javac::{derive_java, worker_src_path};
use crate::model::{CasePolicy, Prog};
use crate::observe::observer_src_path;
use crate::observe::{Observation, ObservationPair, OutputEvidence};
use crate::oracle::NjavacOutcome;
use crate::signature::sha256_hex;

const SCHEMA_VERSION: u32 = 1;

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

impl CaseEvidence<'_> {
    pub(super) fn class_presence_signature(&self) -> String {
        format!(
            "class-presence:reference={},candidate={}",
            if self.reference.class.is_some() {
                "present"
            } else {
                "absent"
            },
            if matches!(self.candidate, CandidateSnapshot::Accepted(_)) {
                "present"
            } else {
                "absent"
            }
        )
    }
}

pub(super) struct BundleRequest<'a> {
    pub(super) case: &'a CaseEvidence<'a>,
    pub(super) kind: &'a str,
    pub(super) hard: bool,
    pub(super) detail: &'a str,
    pub(super) structural_signature: &'a str,
    pub(super) behavioral_signature: &'a str,
    pub(super) structural_report: Option<&'a str>,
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
    structural_report: Option<ArtifactRecord>,
    observer_evidence: Option<ArtifactRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct FindingRecord {
    kind: String,
    hard: bool,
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
    jobs: u32,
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
    structural: String,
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
    files: BTreeMap<PathBuf, Vec<u8>>,
}

impl PreparedBundle {
    fn new(request: &BundleRequest<'_>) -> Result<Self, PublishError> {
        let mut files = BTreeMap::new();
        let source = insert_artifact(&mut files, "source.java", request.case.source.as_bytes());
        let reference = reference_outcome(&mut files, &request.case.reference);
        let candidate = candidate_outcome(&mut files, &request.case.candidate);
        let structural_report = request
            .structural_report
            .map(|report| insert_artifact(&mut files, "structural.diff", report.as_bytes()));
        let observer_evidence = request
            .observations
            .map(|pair| observer_artifact(&mut files, pair))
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
            hard: request.hard,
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
            jobs: 1,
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
            structural: request.structural_signature.to_string(),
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
            &structural_report,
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
            structural_report,
            observer_evidence,
        };
        let manifest = serde_json::to_vec_pretty(&manifest)
            .map_err(|error| PublishError::new(format!("serialize bundle manifest: {error}")))?;
        files.insert(PathBuf::from("manifest.json"), manifest);

        Ok(Self {
            kind: safe_component(request.kind),
            base_name: format!(
                "case-{:010}-{}",
                request.case.case_index,
                &sha256_hex(request.case.source.as_bytes())[..16]
            ),
            files,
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
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    fn exists(&self, path: &Path) -> io::Result<bool>;
    fn remove_dir_all(&self, path: &Path) -> io::Result<()>;
    fn rename_no_replace(&self, from: &Path, to: &Path) -> io::Result<()>;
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

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn exists(&self, path: &Path) -> io::Result<bool> {
        match fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir_all(path)
    }

    fn rename_no_replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        rename_no_replace(from, to)
    }

    fn sync_dir(&self, path: &Path) -> io::Result<()> {
        File::open(path)?.sync_all()
    }
}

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

    let mut collision = 0u32;
    loop {
        let name = if collision == 0 {
            bundle.base_name.clone()
        } else {
            format!("{}-collision-{collision:03}", bundle.base_name)
        };
        let destination = parent.join(&name);
        if fs
            .exists(&destination)
            .map_err(|error| operation_error("inspect bundle destination", &destination, error))?
        {
            if bundle_matches(fs, &destination, &bundle.files)? {
                return Ok(destination);
            }
            collision = collision
                .checked_add(1)
                .ok_or_else(|| PublishError::new("bundle collision counter overflow"))?;
            continue;
        }

        let temporary = create_temporary(fs, &parent, &name)?;
        let staged = stage_files(fs, &temporary, &bundle.files);
        if let Err(error) = staged {
            return Err(cleanup_after_failure(fs, &temporary, error));
        }
        match fs.rename_no_replace(&temporary, &destination) {
            Ok(()) => {
                fs.sync_dir(&parent)
                    .map_err(|error| operation_error("sync bundle parent", &parent, error))?;
                return Ok(destination);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                fs.remove_dir_all(&temporary).map_err(|cleanup| {
                    PublishError::new(format!(
                        "bundle destination collision and cleanup failed for {}: {error}; cleanup: {cleanup}",
                        temporary.display()
                    ))
                })?;
                if bundle_matches(fs, &destination, &bundle.files)? {
                    return Ok(destination);
                }
                collision = collision
                    .checked_add(1)
                    .ok_or_else(|| PublishError::new("bundle collision counter overflow"))?;
            }
            Err(error) => {
                let failure = operation_error("publish bundle", &destination, error);
                return Err(cleanup_after_failure(fs, &temporary, failure));
            }
        }
    }
}

fn create_temporary<F: ArtifactFs>(
    fs: &F,
    parent: &Path,
    name: &str,
) -> Result<PathBuf, PublishError> {
    for attempt in 0..1000u32 {
        let temporary = parent.join(format!(".{name}.tmp.{}.{attempt:03}", std::process::id()));
        match fs.create_dir(&temporary) {
            Ok(()) => return Ok(temporary),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(operation_error(
                    "create temporary bundle",
                    &temporary,
                    error,
                ));
            }
        }
    }
    Err(PublishError::new(format!(
        "cannot allocate temporary bundle below {}",
        parent.display()
    )))
}

fn stage_files<F: ArtifactFs>(
    fs: &F,
    temporary: &Path,
    files: &BTreeMap<PathBuf, Vec<u8>>,
) -> Result<(), PublishError> {
    for (relative, bytes) in files {
        let path = temporary.join(relative);
        if let Some(parent) = path.parent() {
            fs.create_dir_all(parent)
                .map_err(|error| operation_error("create artifact directory", parent, error))?;
        }
        fs.write_file(&path, bytes)
            .map_err(|error| operation_error("write artifact", &path, error))?;
    }
    fs.sync_dir(temporary)
        .map_err(|error| operation_error("sync temporary bundle", temporary, error))
}

fn bundle_matches<F: ArtifactFs>(
    fs: &F,
    directory: &Path,
    files: &BTreeMap<PathBuf, Vec<u8>>,
) -> Result<bool, PublishError> {
    for (relative, expected) in files {
        let path = directory.join(relative);
        match fs.read(&path) {
            Ok(actual) if actual == *expected => {}
            Ok(_) => return Ok(false),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(false);
            }
            Err(error) => return Err(operation_error("verify existing bundle", &path, error)),
        }
    }
    Ok(true)
}

fn cleanup_after_failure<F: ArtifactFs>(
    fs: &F,
    temporary: &Path,
    failure: PublishError,
) -> PublishError {
    match fs.remove_dir_all(temporary) {
        Ok(()) => failure,
        Err(error) if error.kind() == io::ErrorKind::NotFound => failure,
        Err(error) => PublishError::new(format!(
            "{failure}; cleanup temporary bundle {}: {error}",
            temporary.display()
        )),
    }
}

fn operation_error(operation: &str, path: &Path, error: io::Error) -> PublishError {
    PublishError::new(format!("{operation} {}: {error}", path.display()))
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;

    const AT_FDCWD: i32 = -100;
    const RENAME_NOREPLACE: u32 = 1;
    unsafe extern "C" {
        fn renameat2(
            olddirfd: i32,
            oldpath: *const std::ffi::c_char,
            newdirfd: i32,
            newpath: *const std::ffi::c_char,
            flags: u32,
        ) -> i32;
    }
    let from = CString::new(from.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "source path contains NUL"))?;
    let to = CString::new(to.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "target path contains NUL"))?;
    // SAFETY: both C strings remain alive for the call and point to NUL-terminated paths.
    let status = unsafe {
        renameat2(
            AT_FDCWD,
            from.as_ptr(),
            AT_FDCWD,
            to.as_ptr(),
            RENAME_NOREPLACE,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;

    const RENAME_EXCL: u32 = 0x0000_0004;
    unsafe extern "C" {
        fn renamex_np(
            from: *const std::ffi::c_char,
            to: *const std::ffi::c_char,
            flags: u32,
        ) -> i32;
    }
    let from = CString::new(from.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "source path contains NUL"))?;
    let to = CString::new(to.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "target path contains NUL"))?;
    // SAFETY: both C strings remain alive for the call and point to NUL-terminated paths.
    let status = unsafe { renamex_np(from.as_ptr(), to.as_ptr(), RENAME_EXCL) };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
fn rename_no_replace(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "atomic no-replace directory rename is unsupported on this platform",
    ))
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
        let mut files = BTreeMap::new();
        files.insert(PathBuf::from("source.java"), b"source".to_vec());
        files.insert(
            PathBuf::from("manifest.json"),
            format!("manifest:{detail}").into_bytes(),
        );
        PreparedBundle {
            kind: "test".to_string(),
            base_name: "case-0000000000-source".to_string(),
            files,
        }
    }

    #[test]
    fn atomic_publication_never_clobbers_and_uses_deterministic_collision_suffix() {
        let root = temp_root("no-clobber");
        let _ = fs::remove_dir_all(&root);
        let first = publish_prepared(&RealFs, &root, &prepared("first")).unwrap();
        let same = publish_prepared(&RealFs, &root, &prepared("first")).unwrap();
        assert_eq!(same, first);

        let second = publish_prepared(&RealFs, &root, &prepared("second")).unwrap();
        assert_eq!(
            second.file_name().unwrap(),
            "case-0000000000-source-collision-001"
        );
        assert_eq!(
            fs::read(first.join("manifest.json")).unwrap(),
            b"manifest:first"
        );
        assert_eq!(
            fs::read(second.join("manifest.json")).unwrap(),
            b"manifest:second"
        );

        let parent = root.join("findings/v1/test");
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

    struct FailingWriteFs {
        writes: Cell<usize>,
        fail_at: usize,
    }

    impl ArtifactFs for FailingWriteFs {
        fn create_dir_all(&self, path: &Path) -> io::Result<()> {
            RealFs.create_dir_all(path)
        }
        fn create_dir(&self, path: &Path) -> io::Result<()> {
            RealFs.create_dir(path)
        }
        fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            let write = self.writes.get();
            self.writes.set(write + 1);
            if write == self.fail_at {
                Err(io::Error::other("injected write failure"))
            } else {
                RealFs.write_file(path, bytes)
            }
        }
        fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
            RealFs.read(path)
        }
        fn exists(&self, path: &Path) -> io::Result<bool> {
            RealFs.exists(path)
        }
        fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
            RealFs.remove_dir_all(path)
        }
        fn rename_no_replace(&self, from: &Path, to: &Path) -> io::Result<()> {
            RealFs.rename_no_replace(from, to)
        }
        fn sync_dir(&self, path: &Path) -> io::Result<()> {
            RealFs.sync_dir(path)
        }
    }

    #[test]
    fn injected_write_failure_leaves_no_partial_or_temporary_bundle() {
        let root = temp_root("write-failure");
        let _ = fs::remove_dir_all(&root);
        let error = publish_prepared(
            &FailingWriteFs {
                writes: Cell::new(0),
                fail_at: 1,
            },
            &root,
            &prepared("failure"),
        )
        .unwrap_err();
        assert!(error.to_string().contains("injected write failure"));
        let parent = root.join("findings/v1/test");
        assert!(fs::read_dir(&parent).unwrap().next().is_none());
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
                    hard: true,
                    detail: "detail",
                    structural_signature: "structure",
                    behavioral_signature: "behavior",
                    structural_report: None,
                    observations: None,
                })
                .unwrap();
                assert_eq!(
                    prepared.files.contains_key(Path::new("reference.class")),
                    reference_present
                );
                assert_eq!(
                    prepared.files.contains_key(Path::new("candidate.class")),
                    candidate_present
                );
            }
        }
    }
}
