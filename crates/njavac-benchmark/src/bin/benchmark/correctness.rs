use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use njavac::Library;
use njavac_observe::{
    ClassSet, Observation, ObservationPair, ObserveWorker, OutputEvidence, Refusal, Termination,
};

use super::fixture::Fixture;
use super::resource::format_command;
use super::{Config, Mode};

const PREVIEW_LIMIT: usize = 200;

static TEMP_SERIAL: AtomicUsize = AtomicUsize::new(0);

/// A new temporary directory, deleted with its content when dropped.
pub(super) struct OwnedTempRoot {
    path: PathBuf,
}

impl OwnedTempRoot {
    pub(super) fn new(label: &str) -> Result<Self, String> {
        Self::create_in(&std::env::temp_dir(), label)
    }

    pub(super) fn create_in(parent: &Path, label: &str) -> Result<Self, String> {
        loop {
            let serial = TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(
                "njavac-verify-{label}-{}-{serial}",
                std::process::id(),
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    return Err(format!(
                        "cannot create temporary directory {}: {error}",
                        path.display()
                    ));
                }
            }
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for OwnedTempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub(super) fn worker_budget(max_workers: usize, items: usize) -> usize {
    let cpus = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1);
    items.min(cpus).min(max_workers).max(1)
}

fn split_balanced<T>(items: &[T], chunks: usize) -> Vec<&[T]> {
    let base = items.len() / chunks;
    let rem = items.len() % chunks;
    let mut slices = Vec::with_capacity(chunks);
    let mut start = 0;
    for i in 0..chunks {
        let len = base + usize::from(i < rem);
        slices.push(&items[start..start + len]);
        start += len;
    }
    slices
}

/// Process `items` in balanced contiguous chunks across at most `max_workers`
/// scoped threads, preserving item order and deterministic first-error precedence.
pub(super) fn run_chunked<T, S, R, Init, F>(
    max_workers: usize,
    items: &[T],
    init_worker: Init,
    process: F,
) -> Result<Vec<R>, String>
where
    T: Sync,
    R: Send,
    Init: Fn() -> S + Sync,
    F: Fn(&mut S, &T) -> Result<R, String> + Sync,
{
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let workers = worker_budget(max_workers, items.len());
    run_chunked_with_workers(workers, items, init_worker, process)
}

fn run_chunked_with_workers<T, S, R, Init, F>(
    workers: usize,
    items: &[T],
    init_worker: Init,
    process: F,
) -> Result<Vec<R>, String>
where
    T: Sync,
    R: Send,
    Init: Fn() -> S + Sync,
    F: Fn(&mut S, &T) -> Result<R, String> + Sync,
{
    let workers = workers.clamp(1, items.len());
    let chunks: Vec<Result<Vec<R>, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = split_balanced(items, workers)
            .into_iter()
            .map(|chunk| {
                let init_worker = &init_worker;
                let process = &process;
                scope.spawn(move || {
                    let mut state = init_worker();
                    let mut out = Vec::with_capacity(chunk.len());
                    for item in chunk {
                        out.push(process(&mut state, item)?);
                    }
                    Ok(out)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("parallel worker panicked"))
            .collect()
    });
    let mut results = Vec::with_capacity(items.len());
    for chunk in chunks {
        results.extend(chunk?);
    }
    Ok(results)
}

pub(super) struct LazyObserver<'a> {
    java: &'a str,
    observer_path: &'a Path,
    timeout_ms: Option<u64>,
    worker: Option<ObserveWorker>,
}

impl<'a> LazyObserver<'a> {
    pub(super) fn new(java: &'a str, observer_path: &'a Path) -> Self {
        Self {
            java,
            observer_path,
            timeout_ms: None,
            worker: None,
        }
    }

    pub(super) fn with_timeout(java: &'a str, observer_path: &'a Path, timeout_ms: u64) -> Self {
        Self {
            java,
            observer_path,
            timeout_ms: Some(timeout_ms),
            worker: None,
        }
    }

    fn worker_mut(&mut self, name: &str) -> Result<&mut ObserveWorker, String> {
        if self.worker.is_none() {
            let worker = match self.timeout_ms {
                Some(ms) => ObserveWorker::spawn_with_timeout(self.java, self.observer_path, ms),
                None => ObserveWorker::spawn(self.java, self.observer_path),
            }
            .map_err(|error| format!("cannot start behavior observer for {name}: {error}"))?;
            self.worker = Some(worker);
        }
        Ok(self.worker.as_mut().expect("observer initialized"))
    }

    /// Compile `sources` together with the reference compiler, which finds other classes only
    /// in the JDK and in the directory `class_path`.
    pub(super) fn compile(
        &mut self,
        name: &str,
        sources: &[&Path],
        class_path: Option<&Path>,
    ) -> Result<Result<ClassSet, Refusal>, String> {
        self.worker_mut(name)?
            .compile(sources, class_path)
            .map_err(|error| format!("reference compiler failed for {name}: {error}"))
    }

    pub(super) fn observe_pair(
        &mut self,
        entry: &str,
        reference: &ClassSet,
        candidate: &ClassSet,
    ) -> Result<ObservationPair, String> {
        self.worker_mut(entry)?
            .observe_pair(entry, reference, candidate)
            .map_err(|error| format!("behavior observer failed for {entry}: {error}"))
    }

    pub(super) fn observe_candidate(
        &mut self,
        entry: &str,
        candidate: &ClassSet,
    ) -> Result<Observation, String> {
        self.worker_mut(entry)?
            .observe_candidate(entry, None, candidate)
            .map_err(|error| format!("behavior observer failed for {entry}: {error}"))
    }

    /// Observe a pair of programs of one class each.
    pub(super) fn observe_class_pair(
        &mut self,
        name: &str,
        reference: &[u8],
        candidate: &[u8],
    ) -> Result<ObservationPair, String> {
        self.observe_pair(
            name,
            &ClassSet::from_iter([(name, reference)]),
            &ClassSet::from_iter([(name, candidate)]),
        )
    }

    /// Observe a candidate program of one class.
    pub(super) fn observe_class(
        &mut self,
        name: &str,
        candidate: &[u8],
    ) -> Result<Observation, String> {
        self.observe_candidate(name, &ClassSet::from_iter([(name, candidate)]))
    }
}

/// The compiled library of a fixture.
pub(super) struct ClassPath {
    pub directory: PathBuf,
    classes: ClassSet,
}

impl ClassPath {
    /// Compile the library of `fixture`, if it has one, with the reference compiler, and
    /// write its classes to a directory below `root`. The inner error is a failure of this
    /// fixture. The outer one is a broken observer.
    pub(super) fn prepare(
        observer: &mut LazyObserver<'_>,
        root: &Path,
        fixture: &Fixture,
    ) -> Result<Result<Option<Self>, String>, String> {
        if fixture.class_path.is_empty() {
            return Ok(Ok(None));
        }
        let sources: Vec<&Path> = fixture.class_path.iter().map(PathBuf::as_path).collect();
        let classes = match observer.compile(&fixture.name, &sources, None)? {
            Ok(classes) => classes,
            Err(refusal) => {
                return Ok(Err(format!(
                    "reference compilation of the library refused: {}",
                    refusal.diagnostics.trim()
                )));
            }
        };
        let directory = root.join("class-path").join(&fixture.name);
        for (name, bytes) in classes.iter() {
            let path = directory.join(format!("{}.class", name.replace('.', "/")));
            path.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, bytes))
                .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        }
        Ok(Ok(Some(Self { directory, classes })))
    }
}

/// The classes that a program needs at run time: those that a compiler emitted, and those of
/// its library. No class may be in both.
pub(super) fn with_library(
    emitted: &ClassSet,
    class_path: Option<&ClassPath>,
) -> Result<ClassSet, String> {
    let library = class_path.map(|it| &it.classes);
    let library = || library.into_iter().flat_map(ClassSet::iter);
    if let Some((name, _)) = library().find(|(name, _)| emitted.get(name).is_some()) {
        return Err(format!("class {name} is in the program and in its library"));
    }
    Ok(emitted.iter().chain(library()).collect())
}

pub(super) fn correctness(
    cfg: &Config,
    fixtures: &[Fixture],
    verbose: bool,
    max_workers: usize,
) -> Result<String, String> {
    if verbose {
        println!(
            "correctness ({} fixtures, javac vs njavac behavior):",
            fixtures.len()
        );
    }
    let java = cfg
        .java
        .as_deref()
        .ok_or_else(|| "reference JVM path was not resolved".to_string())?;
    let temp = OwnedTempRoot::new("correctness")?;
    let outcomes = run_chunked(
        max_workers,
        fixtures,
        || LazyObserver::new(java, cfg.observer.as_path()),
        |observer, fixture| check_fixture(&cfg.njavac, temp.path(), observer, fixture),
    )?;

    let mut failures = 0;
    let mut first_failure = None;
    let mut declared = BTreeMap::new();
    for (fixture, outcome) in fixtures.iter().zip(outcomes) {
        let base = &fixture.name;
        let outcome = outcome.and_then(|classes| {
            claim_class_names(&mut declared, &fixture.path, &classes)?;
            if cfg.mode == Mode::VerifyAll {
                reject_library_names(&cfg.library, classes.iter().map(|(name, _)| name))?;
            }
            Ok(classes)
        });
        match outcome {
            Ok(classes) => {
                if verbose {
                    let size: usize = classes.iter().map(|(_, bytes)| bytes.len()).sum();
                    println!("  PASS  {base}  ({size} bytes; verifier and behavior match)");
                }
            }
            Err(detail) => {
                if verbose {
                    println!("  FAIL  {base}  ({detail})");
                }
                failures += 1;
                first_failure.get_or_insert_with(|| format!("{base}: {detail}"));
            }
        }
    }

    let Some(first_failure) = first_failure else {
        let summary = format!(
            "all {} fixtures deterministic and behaviorally equivalent",
            fixtures.len()
        );
        if verbose {
            println!("  -> {summary}\n");
        }
        return Ok(summary);
    };
    Err(format!(
        "{failures}/{} fixtures failed correctness. First failure: {first_failure}",
        fixtures.len()
    ))
}

/// Refuse a class that hides one of `java.lang` from the other fixtures. One command of the
/// performance measurements compiles all fixtures without a library together.
pub(crate) fn reject_library_names<'n>(
    library: &Library,
    names: impl IntoIterator<Item = &'n str>,
) -> Result<(), String> {
    for name in names {
        if library
            .has_implicit_import(name)
            .map_err(|error| error.to_string())?
        {
            return Err(format!(
                "class {name} hides java.lang.{name} in other fixtures"
            ));
        }
    }
    Ok(())
}

/// Record the classes of `fixture` and the first names of their packages. The performance
/// measurements compile all fixtures without a library with one command, where two classes
/// cannot have the same name, where the classes of a package see each other, where a class can
/// obscure a package, and where a class with a name of `java.lang` hides it from every fixture.
pub(super) fn claim_class_names<'a>(
    declared: &mut BTreeMap<String, &'a Path>,
    fixture: &'a Path,
    classes: &ClassSet,
) -> Result<(), String> {
    for (name, _) in classes.iter() {
        if matches!(name, "Object" | "String" | "System") {
            return Err(format!(
                "class {name} hides java.lang.{name} in other fixtures"
            ));
        }
        let (first, kind) = match name.split_once('.') {
            Some((package, _)) => (package, "package"),
            None => (name, "class"),
        };
        let owner = declared.entry(first.to_owned()).or_insert(fixture);
        if *owner != fixture {
            return Err(format!("{} also declares {kind} {first}", owner.display()));
        }
    }
    Ok(())
}

/// Compile and observe one fixture. The inner result is the candidate classes, or
/// the first failure of this fixture. The outer error is a broken observer.
fn check_fixture(
    njavac: &str,
    temp_root: &Path,
    observer: &mut LazyObserver<'_>,
    fixture: &Fixture,
) -> Result<Result<ClassSet, String>, String> {
    let base = &fixture.name;
    let class_path = match ClassPath::prepare(observer, temp_root, fixture)? {
        Ok(class_path) => class_path,
        Err(detail) => return Ok(Err(detail)),
    };
    let class_path = class_path.as_ref();
    let candidate = match compile_candidate(njavac, temp_root, fixture, class_path) {
        Ok(candidate) => candidate,
        Err(detail) => return Ok(Err(detail)),
    };
    let sources: Vec<&Path> = fixture.files.iter().map(PathBuf::as_path).collect();
    let reference =
        match observer.compile(base, &sources, class_path.map(|it| it.directory.as_path()))? {
            Ok(reference) => reference,
            Err(refusal) => {
                return Ok(Err(format!(
                    "reference compilation refused: {}",
                    refusal.diagnostics.trim()
                )));
            }
        };
    let complete = |classes| with_library(classes, class_path);
    let pair = match (complete(&reference), complete(&candidate)) {
        (Ok(reference), Ok(candidate)) => observer.observe_pair(base, &reference, &candidate)?,
        (Err(detail), _) | (_, Err(detail)) => return Ok(Err(detail)),
    };
    Ok(match behavior_problem(&pair) {
        Some(detail) => Err(detail),
        None => Ok(candidate),
    })
}

/// Compile a fixture twice, in separate processes and directories, the second time
/// with its files in reverse order, and require equal classes.
pub(super) fn compile_candidate(
    njavac: &str,
    temp_root: &Path,
    fixture: &Fixture,
    class_path: Option<&ClassPath>,
) -> Result<ClassSet, String> {
    let compile = |run: &str, files: &mut dyn Iterator<Item = &PathBuf>| {
        let directory = temp_root.join(run).join(&fixture.name);
        std::fs::create_dir_all(&directory)
            .map_err(|error| format!("cannot create {}: {error}", directory.display()))?;
        let mut command = vec![
            OsString::from(njavac),
            OsString::from("-d"),
            directory.as_os_str().into(),
        ];
        if let Some(class_path) = class_path {
            command.extend(["-cp".into(), class_path.directory.as_os_str().into()]);
        }
        command.extend(files.map(OsString::from));
        run_checked(&command, "njavac compilation")?;
        read_classes(&directory)
    };
    let first = compile("njavac", &mut fixture.files.iter())?;
    let repeat = compile("njavac-repeat", &mut fixture.files.iter().rev())?;
    if let Some(difference) = first.name_difference(&repeat) {
        return Err(format!("non-deterministic njavac output: {difference}"));
    }
    for ((name, bytes), (_, repeated)) in first.iter().zip(repeat.iter()) {
        if let Some(offset) = first_byte_diff(bytes, repeated) {
            return Err(format!(
                "non-deterministic njavac output: class {name} (first diff at byte {offset}; lengths {} vs {})",
                bytes.len(),
                repeated.len()
            ));
        }
    }
    Ok(first)
}

/// Read every class file under `directory`; nothing else may be there. A dot in
/// a name would give one class two places.
pub(super) fn read_classes(directory: &Path) -> Result<ClassSet, String> {
    let mut classes = Vec::new();
    collect_classes(directory, "", &mut classes)?;
    Ok(classes.into_iter().collect())
}

fn collect_classes(
    directory: &Path,
    package: &str,
    classes: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let context = |error| format!("cannot read {}: {error}", directory.display());
    for entry in std::fs::read_dir(directory).map_err(context)? {
        let entry = entry.map_err(context)?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(context)?;
        let file_name = entry.file_name();
        let name = file_name
            .to_str()
            .ok_or_else(|| format!("{} is not UTF-8", path.display()))?;
        if file_type.is_dir() && !name.contains('.') {
            collect_classes(&path, &format!("{package}{name}."), classes)?;
        } else if let Some(stem) = name
            .strip_suffix(".class")
            .filter(|stem| file_type.is_file() && !stem.contains('.'))
        {
            let bytes = std::fs::read(&path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            classes.push((format!("{package}{stem}"), bytes));
        } else {
            return Err(format!("output {} is not a class file", path.display()));
        }
    }
    Ok(())
}

pub(super) fn first_byte_diff(left: &[u8], right: &[u8]) -> Option<usize> {
    let common = left.len().min(right.len());
    (0..common)
        .find(|&index| left[index] != right[index])
        .or_else(|| (left.len() != right.len()).then_some(common))
}

fn termination_problem(side: &str, observation: &Observation) -> Option<String> {
    if observation.termination == Termination::LoadFailed {
        return Some(format!(
            "{side} class failed verification or loading: {}",
            describe_observation(observation)
        ));
    }
    if observation.termination == Termination::TimedOut {
        return Some(format!(
            "{side} observation was inconclusive: {}",
            describe_observation(observation)
        ));
    }
    None
}

pub(super) fn observation_problem(side: &str, observation: &Observation) -> Option<String> {
    if let Some(problem) = termination_problem(side, observation) {
        return Some(problem);
    }
    if observation.stdout.truncated || observation.stderr.truncated {
        return Some(format!(
            "{side} output was truncated: {}",
            describe_observation(observation)
        ));
    }
    None
}

pub(super) fn behavior_problem(pair: &ObservationPair) -> Option<String> {
    for (side, observation) in [
        ("reference", &pair.reference),
        ("candidate", &pair.candidate),
    ] {
        if let Some(problem) = termination_problem(side, observation) {
            return Some(problem);
        }
    }
    if pair.has_truncated_output() {
        return Some(format!(
            "observed output was truncated\n  reference: {}\n  candidate: {}",
            describe_observation(&pair.reference),
            describe_observation(&pair.candidate)
        ));
    }
    if pair.reference != pair.candidate {
        return Some(format!(
            "observed behavior differs\n  reference: {}\n  candidate: {}",
            describe_observation(&pair.reference),
            describe_observation(&pair.candidate)
        ));
    }
    None
}

fn describe_observation(observation: &Observation) -> String {
    format!(
        "termination={:?}, detail={:?}, stdout={}, stderr={}",
        observation.termination,
        observation.detail,
        describe_stream(&observation.stdout),
        describe_stream(&observation.stderr),
    )
}

fn describe_stream(stream: &OutputEvidence) -> String {
    if stream.total_length == 0 {
        return "0 bytes".to_string();
    }
    let slice_len = stream.prefix.len().min(PREVIEW_LIMIT);
    let preview = String::from_utf8_lossy(&stream.prefix[..slice_len]);
    let clipped = if stream.truncated || stream.prefix.len() > PREVIEW_LIMIT {
        ", preview-clipped"
    } else {
        ""
    };
    format!(
        "{} bytes (truncated={}{clipped}, prefix={preview:?})",
        stream.total_length, stream.truncated
    )
}

fn run_checked(command: &[OsString], context: &str) -> Result<(), String> {
    let output = Command::new(&command[0])
        .args(&command[1..])
        .output()
        .map_err(|error| {
            format!(
                "{context} could not start: {error}; command: {}",
                format_command(command),
            )
        })?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "{context} failed with status {}; command: {}; stderr: {}",
        output.status,
        format_command(command),
        String::from_utf8_lossy(&output.stderr).trim(),
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        ClassPath, behavior_problem, first_byte_diff, observation_problem, run_chunked,
        run_chunked_with_workers, split_balanced, with_library,
    };
    use njavac_observe::{ClassSet, Observation, ObservationPair, OutputEvidence, Termination};

    fn output(bytes: &[u8]) -> OutputEvidence {
        OutputEvidence {
            prefix: bytes.to_vec(),
            total_length: bytes.len() as u64,
            sha256: [0; 32],
            truncated: false,
        }
    }

    fn observation(termination: Termination, stdout: &[u8], detail: &str) -> Observation {
        Observation {
            termination,
            stdout: output(stdout),
            stderr: output(b""),
            detail: detail.to_string(),
        }
    }

    #[test]
    fn a_program_and_its_library_share_no_class() {
        let classes: ClassSet = [("a.B", b"library".as_slice())].into_iter().collect();
        let library = ClassPath {
            directory: "unused".into(),
            classes: classes.clone(),
        };
        let error = with_library(&classes, Some(&library)).unwrap_err();
        assert_eq!(error, "class a.B is in the program and in its library");
    }

    #[test]
    fn behavior_comparison_requires_conclusive_verification_and_equality() {
        let reference = observation(Termination::Returned, b"ok\n", "");
        assert!(
            behavior_problem(&ObservationPair {
                reference: reference.clone(),
                candidate: reference.clone(),
            })
            .is_none()
        );

        let threw = observation(Termination::Threw, b"", "java.lang.Error: x");
        assert!(
            behavior_problem(&ObservationPair {
                reference: threw.clone(),
                candidate: threw.clone(),
            })
            .is_none()
        );

        let mismatch = behavior_problem(&ObservationPair {
            reference: reference.clone(),
            candidate: observation(Termination::Returned, b"different\n", ""),
        })
        .unwrap();
        assert!(mismatch.contains("ok\\n") && mismatch.contains("different\\n"));

        assert!(
            behavior_problem(&ObservationPair {
                reference: reference.clone(),
                candidate: threw,
            })
            .unwrap()
            .contains("observed behavior differs")
        );

        let load_failed = observation(Termination::LoadFailed, b"", "structural: bad major");
        assert!(
            behavior_problem(&ObservationPair {
                reference: load_failed.clone(),
                candidate: load_failed,
            })
            .unwrap()
            .contains("failed verification or loading")
        );

        let timed_out = observation(Termination::TimedOut, b"", "");
        assert!(
            behavior_problem(&ObservationPair {
                reference: timed_out.clone(),
                candidate: timed_out,
            })
            .unwrap()
            .contains("inconclusive")
        );

        let mut truncated = reference;
        truncated.stdout.truncated = true;
        assert!(
            behavior_problem(&ObservationPair {
                reference: truncated.clone(),
                candidate: truncated.clone(),
            })
            .unwrap()
            .contains("truncated")
        );

        let candidate_load_failed =
            observation(Termination::LoadFailed, b"", "structural: bad major");
        let precedence = behavior_problem(&ObservationPair {
            reference: truncated,
            candidate: candidate_load_failed,
        })
        .unwrap();
        assert!(
            precedence.contains("candidate class failed verification or loading"),
            "reference truncation masked candidate load failure: {precedence}"
        );
    }

    #[test]
    fn single_observation_validation_preserves_termination_precedence() {
        let returned = observation(Termination::Returned, b"ok\n", "");
        assert!(observation_problem("candidate", &returned).is_none());

        let threw = observation(Termination::Threw, b"", "java.lang.ArithmeticException");
        assert!(observation_problem("candidate", &threw).is_none());

        let load_failed = observation(Termination::LoadFailed, b"", "structural: bad major");
        assert!(
            observation_problem("candidate", &load_failed)
                .unwrap()
                .contains("failed verification or loading")
        );

        let timed_out = observation(Termination::TimedOut, b"", "");
        assert!(
            observation_problem("candidate", &timed_out)
                .unwrap()
                .contains("inconclusive")
        );

        let exited = observation(Termination::Exited, b"", "exit status 3");
        assert!(observation_problem("candidate", &exited).is_none());

        let mut stdout_truncated = returned.clone();
        stdout_truncated.stdout.truncated = true;
        assert!(
            observation_problem("candidate", &stdout_truncated)
                .unwrap()
                .contains("truncated")
        );

        let mut stderr_truncated = returned;
        stderr_truncated.stderr.truncated = true;
        assert!(
            observation_problem("candidate", &stderr_truncated)
                .unwrap()
                .contains("truncated")
        );

        let mut load_failed_truncated = load_failed;
        load_failed_truncated.stdout.truncated = true;
        assert!(
            observation_problem("candidate", &load_failed_truncated)
                .unwrap()
                .contains("failed verification or loading")
        );

        let mut timed_out_truncated = timed_out;
        timed_out_truncated.stdout.truncated = true;
        assert!(
            observation_problem("candidate", &timed_out_truncated)
                .unwrap()
                .contains("inconclusive")
        );
    }

    #[test]
    fn first_byte_diff_locates_value_and_length_divergences() {
        assert_eq!(first_byte_diff(b"abc", b"abc"), None);
        assert_eq!(first_byte_diff(b"abc", b"axc"), Some(1));
        assert_eq!(first_byte_diff(b"abc", b"abcd"), Some(3));
    }

    #[test]
    fn run_chunked_preserves_order_skips_empty_and_prefers_first_error() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::mpsc;

        let lengths = |n: usize, chunks: usize| -> Vec<usize> {
            let items: Vec<usize> = (0..n).collect();
            split_balanced(&items, chunks)
                .into_iter()
                .map(<[usize]>::len)
                .collect()
        };
        assert_eq!(lengths(4, 3), vec![2, 1, 1]);
        assert_eq!(lengths(5, 4), vec![2, 1, 1, 1]);
        assert_eq!(lengths(7, 3), vec![3, 2, 2]);

        let inits = AtomicUsize::new(0);
        let empty: Vec<usize> = run_chunked(
            4,
            &[] as &[usize],
            || {
                inits.fetch_add(1, Ordering::Relaxed);
            },
            |_, &item| Ok(item),
        )
        .unwrap();
        assert!(empty.is_empty());
        assert_eq!(inits.load(Ordering::Relaxed), 0);

        let zero_workers = run_chunked(0, &[0, 1, 2, 3, 4], || (), |_, &item| Ok(item)).unwrap();
        assert_eq!(zero_workers, vec![0, 1, 2, 3, 4]);

        let items = [0, 1, 2, 3, 4, 5, 6];
        let ordered = run_chunked_with_workers(
            3,
            &items,
            || 0usize,
            |seen, &item| {
                *seen += 1;
                Ok((item, *seen))
            },
        )
        .unwrap();
        assert_eq!(
            ordered,
            vec![(0, 1), (1, 2), (2, 3), (3, 1), (4, 2), (5, 1), (6, 2)]
        );

        let (tx, rx) = mpsc::channel();
        let rx = std::sync::Mutex::new(rx);
        let err = run_chunked_with_workers(
            2,
            &[0, 1, 2, 3],
            || (),
            |_, &item| {
                if item == 2 {
                    tx.send(()).unwrap();
                    return Err("later-chunk-error".to_string());
                }
                if item == 0 {
                    rx.lock().unwrap().recv().unwrap();
                    return Err("earlier-chunk-error".to_string());
                }
                Ok(item)
            },
        )
        .unwrap_err();
        assert_eq!(err, "earlier-chunk-error");
    }
}
