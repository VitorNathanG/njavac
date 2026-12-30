//! Programs that the compilers must refuse, or that they must treat differently.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use njavac_observe::{ClassSet, Observation, Refusal, SourcePosition, Termination};

use super::Config;
use super::correctness::{
    ClassPath, LazyObserver, OwnedTempRoot, compile_candidate, observation_problem, run_chunked,
    with_library,
};
use super::fixture::{Fixture, discover};

pub(super) const ROOT: &str = "corpus";
const CODES: [&str; 7] = [
    "NJL0001", "NJP0001", "NJS0001", "NJC0001", "NJP1001", "NJS1001", "NJC1001",
];

/// A directory of the corpus, which states what the compilers do with its programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Both compilers refuse the program at one line.
    Refused,
    /// Only the reference compiler accepts the program, which is valid.
    Unsupported,
    /// The reference compiler has a bug.
    Divergence,
}

impl Kind {
    const ALL: [Self; 3] = [Self::Refused, Self::Unsupported, Self::Divergence];

    fn directory(self) -> &'static str {
        match self {
            Kind::Refused => "refused",
            Kind::Unsupported => "unsupported",
            Kind::Divergence => "divergences",
        }
    }
}

/// An error of `njavac`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CandidateError {
    code: String,
    position: SourcePosition,
}

#[derive(Debug, PartialEq, Eq)]
enum Expected {
    BothRefuse(CandidateError),
    ReferenceAccepts(CandidateError),
    /// Only `njavac` compiles the program so that it prints `output`. The reference
    /// compiler fails as `failure` states, or compiles it to something else.
    CandidatePrints {
        output: Vec<u8>,
        failure: Option<ReferenceFailure>,
    },
}

/// How the reference compiler fails on a valid program.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ReferenceFailure {
    Refusal(SourcePosition),
    Crash,
}

struct Case {
    fixture: Fixture,
    expected: Result<Expected, String>,
}

/// Check the cases of the corpus, or those at or below `selected`.
pub(super) fn verify_corpus(
    cfg: &Config,
    selected: Option<&Path>,
    verbose: bool,
    max_workers: usize,
) -> Result<String, String> {
    let mut cases = load(Path::new(ROOT))?;
    if let Some(selected) = selected {
        let selected = selected.strip_prefix(".").unwrap_or(selected);
        cases.retain(|case| case.fixture.path.starts_with(selected));
        if cases.is_empty() {
            return Err(format!("no case of the corpus at {}", selected.display()));
        }
    }
    let java = cfg
        .java
        .as_deref()
        .ok_or_else(|| "reference JVM path was not resolved".to_string())?;
    let temp = OwnedTempRoot::new("corpus")?;
    let numbered: Vec<_> = cases.iter().enumerate().collect();
    let results = run_chunked(
        max_workers,
        &numbered,
        || LazyObserver::new(java, cfg.observer.as_path()),
        |observer, (number, case)| {
            let directory = temp.path().join(number.to_string());
            check(&cfg.njavac, &directory, observer, case)
        },
    )?;

    let mut failures = Vec::new();
    for (case, result) in cases.iter().zip(results) {
        let path = case.fixture.path.display();
        let (label, detail) = match &result {
            Ok(detail) => ("PASS", detail),
            Err(detail) => ("FAIL", detail),
        };
        if verbose {
            println!("  {label}  {path}  ({detail})");
        }
        if result.is_err() {
            failures.push(format!("{path}: {detail}"));
        }
    }
    let total = cases.len();
    match failures.first() {
        None => {
            let summary = format!("all {total} programs have the stated results");
            if verbose {
                println!("corpus: {summary}");
            }
            Ok(summary)
        }
        Some(first) => Err(format!(
            "{}/{total} programs failed. First failure: {first}",
            failures.len()
        )),
    }
}

/// All cases below `root` in path order. Every file there must belong to one.
fn load(root: &Path) -> Result<Vec<Case>, String> {
    let mut cases = Vec::new();
    let mut owned = BTreeSet::new();
    for kind in Kind::ALL {
        let directory = root.join(kind.directory());
        let fixtures = discover(&directory)?;
        if fixtures.is_empty() {
            return Err(format!("no program under {}", directory.display()));
        }
        for fixture in fixtures {
            owned.extend(fixture.files.iter().chain(&fixture.class_path).cloned());
            let output = output_path(&fixture);
            let output = if kind == Kind::Divergence && output.exists() {
                let text = std::fs::read(&output)
                    .map_err(|error| format!("cannot read {}: {error}", output.display()))?;
                owned.insert(output);
                Some(text)
            } else {
                None
            };
            let expected =
                read_markers(&fixture)?.and_then(|markers| expected_result(kind, markers, output));
            cases.push(Case { fixture, expected });
        }
    }
    cases.sort_by(|left, right| left.fixture.path.cmp(&right.fixture.path));
    reject_unowned(root, &owned)?;
    Ok(cases)
}

/// The file beside the main source file that has the expected output.
fn output_path(fixture: &Fixture) -> PathBuf {
    if fixture.path.is_dir() {
        fixture.path.join(format!("{}.out", fixture.name))
    } else {
        fixture.path.with_extension("out")
    }
}

fn reject_unowned(directory: &Path, owned: &BTreeSet<PathBuf>) -> Result<(), String> {
    let context = |error| format!("cannot read {}: {error}", directory.display());
    for entry in std::fs::read_dir(directory).map_err(context)? {
        let entry = entry.map_err(context)?;
        let path = entry.path();
        if entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        if entry.file_type().map_err(context)?.is_dir() {
            reject_unowned(&path, owned)?;
        } else if !owned.contains(&path) {
            return Err(format!("{} belongs to no program", path.display()));
        }
    }
    Ok(())
}

#[derive(Default)]
struct Markers {
    candidate: Vec<CandidateError>,
    reference: Vec<ReferenceFailure>,
}

/// The markers in the files of `fixture`. The inner error is a malformed one.
fn read_markers(fixture: &Fixture) -> Result<Result<Markers, String>, String> {
    let mut markers = Markers::default();
    for file in &fixture.files {
        let text = std::fs::read_to_string(file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
        if let Err(detail) = markers.add(file, &text) {
            return Ok(Err(detail));
        }
    }
    Ok(Ok(markers))
}

impl Markers {
    fn add(&mut self, file: &Path, text: &str) -> Result<(), String> {
        for (index, line) in text.lines().enumerate() {
            let position = SourcePosition {
                file: file.to_path_buf(),
                line: index + 1,
            };
            let after = |marker| line.split_once(marker).map(|(_, text)| text);
            match (after("// error:"), after("// javac:")) {
                (None, None) => {}
                (Some(text), None) => {
                    let code = text.strip_prefix(' ').filter(|code| CODES.contains(code));
                    let code = code.ok_or_else(|| malformed(&position))?.to_owned();
                    self.candidate.push(CandidateError { code, position });
                }
                (None, Some(" error")) => {
                    self.reference.push(ReferenceFailure::Refusal(position));
                }
                (None, Some(" crash")) => self.reference.push(ReferenceFailure::Crash),
                (_, Some(_)) => return Err(malformed(&position)),
            }
        }
        Ok(())
    }
}

fn malformed(position: &SourcePosition) -> String {
    format!("malformed marker at {}", describe(position))
}

fn expected_result(
    kind: Kind,
    mut markers: Markers,
    output: Option<Vec<u8>>,
) -> Result<Expected, String> {
    let error = markers.candidate.pop();
    let failure = markers.reference.pop();
    if !markers.candidate.is_empty() || !markers.reference.is_empty() {
        return Err("more than one marker of a kind".to_owned());
    }
    match (kind, error, failure, output) {
        (Kind::Divergence, None, failure, Some(output)) => {
            Ok(Expected::CandidatePrints { output, failure })
        }
        (Kind::Unsupported, Some(error), None, None) => Ok(Expected::ReferenceAccepts(error)),
        (Kind::Refused | Kind::Divergence, Some(error), None, None) => {
            if !error.code.ends_with("0001") {
                return Err(format!("{} is no error of the program", error.code));
            }
            Ok(match kind {
                Kind::Refused => Expected::BothRefuse(error),
                _ => Expected::ReferenceAccepts(error),
            })
        }
        _ => Err(format!(
            "the markers and the output file fit no program of {}",
            kind.directory()
        )),
    }
}

/// Compile a case with both compilers, and run what must run. The inner result describes
/// the outcome. The outer error is a broken observer.
fn check(
    njavac: &str,
    directory: &Path,
    observer: &mut LazyObserver<'_>,
    case: &Case,
) -> Result<Result<String, String>, String> {
    let fixture = &case.fixture;
    let expected = match &case.expected {
        Ok(expected) => expected,
        Err(detail) => return Ok(Err(detail.clone())),
    };
    let class_path = match ClassPath::prepare(observer, directory, fixture)? {
        Ok(class_path) => class_path,
        Err(detail) => return Ok(Err(detail)),
    };
    let class_path = class_path.as_ref();
    let candidate = match run_candidate(njavac, directory, fixture, class_path) {
        Ok(candidate) => candidate,
        Err(detail) => return Ok(Err(detail)),
    };
    let sources: Vec<&Path> = fixture.files.iter().map(PathBuf::as_path).collect();
    let library = class_path.map(|it| it.directory.as_path());
    let reference = match observer.compile(&fixture.name, &sources, library)? {
        Ok(classes) => match with_library(&classes, class_path) {
            Ok(classes) => Ok(classes),
            Err(detail) => return Ok(Err(detail)),
        },
        Err(refusal) => Err(refusal),
    };
    if let Err(detail) = compilation_result(expected, &candidate, &reference) {
        return Ok(Err(detail));
    }
    let Expected::CandidatePrints { output, .. } = expected else {
        let refusal = candidate.err().map(|(_, text)| text);
        return Ok(Ok(refusal.unwrap_or_default()));
    };
    if let Ok(classes) = &candidate {
        let observation = observer.observe_candidate(&fixture.name, classes)?;
        if let Err(detail) = candidate_output(output, &observation) {
            return Ok(Err(detail));
        }
    }
    let detail = match &reference {
        Ok(classes) => {
            let observation = observer.observe_candidate(&fixture.name, classes)?;
            if let Err(detail) = reference_output(output, &observation) {
                return Ok(Err(detail));
            }
            let reason = observation.detail.lines().next().unwrap_or_default();
            format!("{:?} {reason}", observation.termination)
        }
        Err(refusal) => {
            let reason = refusal.diagnostics.lines().next().unwrap_or_default();
            let failure = if refusal.crashed {
                "crashed"
            } else {
                "refused"
            };
            format!("{failure}: {reason}")
        }
    };
    Ok(Ok(format!("reference compiler: {}", detail.trim_end())))
}

/// The classes of `njavac` with those of the library, or its error with the text.
type Candidate = Result<ClassSet, (CandidateError, String)>;

/// Compile `fixture`. The error is a behavior that no case permits.
fn run_candidate(
    njavac: &str,
    directory: &Path,
    fixture: &Fixture,
    class_path: Option<&ClassPath>,
) -> Result<Candidate, String> {
    let classes = directory.join("probe");
    let output = run_njavac(njavac, &classes, fixture, class_path)?;
    if output.status.success() {
        let classes = compile_candidate(njavac, directory, fixture, class_path)?;
        return with_library(&classes, class_path).map(Ok);
    }
    let text = String::from_utf8_lossy(&output.stderr);
    if output.status.code() != Some(1) {
        return Err(format!(
            "njavac ended with {}: {}",
            output.status,
            text.trim()
        ));
    }
    let left = std::fs::read_dir(&classes)
        .map_err(|error| format!("cannot read {}: {error}", classes.display()))?;
    if left.count() != 0 {
        return Err("njavac left output of a refused program".to_owned());
    }
    parse_refusal(&text)
        .map(Err)
        .ok_or_else(|| format!("njavac gave no single diagnostic: {}", text.trim()))
}

/// Run `njavac` for `fixture` with the new directory `classes` for its output.
pub(super) fn run_njavac(
    njavac: &str,
    classes: &Path,
    fixture: &Fixture,
    class_path: Option<&ClassPath>,
) -> Result<Output, String> {
    std::fs::create_dir_all(classes)
        .map_err(|error| format!("cannot create {}: {error}", classes.display()))?;
    let mut command = Command::new(njavac);
    command.arg("-d").arg(classes);
    if let Some(class_path) = class_path {
        command.arg("-cp").arg(&class_path.directory);
    }
    command
        .args(&fixture.files)
        .output()
        .map_err(|error| format!("{njavac} could not start: {error}"))
}

/// The only diagnostic in the messages of `njavac`: `njavac: FILE:LINE:COLUMN: error[CODE]: ...`.
fn parse_refusal(text: &str) -> Option<(CandidateError, String)> {
    let mut diagnostics = text
        .lines()
        .filter_map(|line| line.strip_prefix("njavac: "));
    let diagnostic = diagnostics.next()?;
    if diagnostics.next().is_some() {
        return None;
    }
    let (place, message) = diagnostic.split_once(": error[")?;
    let (code, message) = message.split_once("]: ")?;
    let mut parts = place.rsplitn(3, ':').skip(1);
    let line = parts.next()?.parse().ok()?;
    let file = PathBuf::from(parts.next()?);
    let error = CandidateError {
        code: code.to_owned(),
        position: SourcePosition { file, line },
    };
    Some((error, format!("{code}: {message}")))
}

/// Compare the results of both compilations with the expected ones.
fn compilation_result(
    expected: &Expected,
    candidate: &Candidate,
    reference: &Result<ClassSet, Refusal>,
) -> Result<(), String> {
    match (expected, candidate) {
        (
            Expected::BothRefuse(expected) | Expected::ReferenceAccepts(expected),
            Err((error, text)),
        ) => {
            if error != expected {
                return Err(format!(
                    "njavac reports {text} at {} instead of {} at {}",
                    describe(&error.position),
                    expected.code,
                    describe(&expected.position)
                ));
            }
        }
        (Expected::BothRefuse(_) | Expected::ReferenceAccepts(_), Ok(_)) => {
            return Err("njavac accepts the program".to_owned());
        }
        (Expected::CandidatePrints { .. }, Err((error, text))) => {
            return Err(format!(
                "njavac refuses the program at {}: {text}",
                describe(&error.position)
            ));
        }
        (Expected::CandidatePrints { .. }, Ok(_)) => {}
    }
    let failure = match expected {
        Expected::BothRefuse(error) => Some(ReferenceFailure::Refusal(error.position.clone())),
        Expected::ReferenceAccepts(_) => None,
        Expected::CandidatePrints { failure, .. } => failure.clone(),
    };
    match (failure, reference) {
        (None, Ok(_)) => Ok(()),
        (Some(_), Ok(_)) => Err("the reference compiler accepts the program".to_owned()),
        (Some(ReferenceFailure::Crash), Err(refusal)) if refusal.crashed => Ok(()),
        (Some(ReferenceFailure::Refusal(position)), Err(refusal))
            if refusal.position.as_ref() == Some(&position) =>
        {
            Ok(())
        }
        (failure, Err(refusal)) => Err(format!(
            "the reference compiler {} the program {}: {}",
            if refusal.crashed {
                "crashes on"
            } else {
                "refuses"
            },
            match failure {
                Some(ReferenceFailure::Refusal(position)) =>
                    format!("without a first error at {}", describe(&position)),
                Some(ReferenceFailure::Crash) => "instead of a crash".to_owned(),
                None => "unexpectedly".to_owned(),
            },
            refusal.diagnostics.trim()
        )),
    }
}

fn describe(position: &SourcePosition) -> String {
    format!("{}:{}", position.file.display(), position.line)
}

fn prints(output: &[u8], observation: &Observation) -> bool {
    observation.termination == Termination::Returned
        && observation.stderr.total_length == 0
        && observation.stdout.total_length == output.len() as u64
        && observation.stdout.prefix == output
}

fn candidate_output(output: &[u8], observation: &Observation) -> Result<(), String> {
    if let Some(problem) = observation_problem("candidate", observation) {
        return Err(problem);
    }
    if prints(output, observation) {
        return Ok(());
    }
    Err(format!(
        "njavac gives another result: {:?} {:?}, output {:?}",
        observation.termination,
        observation.detail,
        String::from_utf8_lossy(&observation.stdout.prefix)
    ))
}

/// Require another result than `output` from the classes of the reference compiler.
fn reference_output(output: &[u8], observation: &Observation) -> Result<(), String> {
    let is_inconclusive = observation.termination == Termination::TimedOut;
    if is_inconclusive || observation.stdout.truncated || observation.stderr.truncated {
        return Err(format!(
            "the reference program has no conclusive result: {:?}",
            observation.termination
        ));
    }
    if prints(output, observation) {
        return Err("the reference compiler gives the stated output, too".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use njavac_observe::OutputEvidence;

    fn at(line: usize) -> SourcePosition {
        SourcePosition {
            file: "A.java".into(),
            line,
        }
    }

    fn error(code: &str, line: usize) -> CandidateError {
        CandidateError {
            code: code.to_owned(),
            position: at(line),
        }
    }

    fn classes() -> ClassSet {
        ClassSet::from_iter([("A", b"class".as_slice())])
    }

    fn refusal(position: Option<SourcePosition>) -> Refusal {
        Refusal {
            diagnostics: "reason".to_owned(),
            position,
            crashed: false,
        }
    }

    fn crash() -> Refusal {
        Refusal {
            crashed: true,
            ..refusal(None)
        }
    }

    fn refused(line: usize) -> ReferenceFailure {
        ReferenceFailure::Refusal(at(line))
    }

    #[test]
    fn a_marker_ends_its_line_and_names_a_code() {
        let mut markers = Markers::default();
        let text = "class A {\n  String s = \"x; // error: NJL0001\r\n int y; // javac: error\n int z; // javac: crash\n}";
        markers.add(Path::new("A.java"), text).unwrap();
        assert_eq!(markers.candidate, [error("NJL0001", 2)]);
        assert_eq!(markers.reference, [refused(3), ReferenceFailure::Crash]);
        for line in [
            "x // error:NJS0001",
            "x // error: NJS0002",
            "x // error: NJS0001 ",
            "x // error: NJS0001 */",
            "x // error:",
            "x // error: NJS0001 // javac: error",
            "x // javac: crashes",
            "x // javac: error // error: NJS0001",
        ] {
            let result = Markers::default().add(Path::new("A.java"), line);
            assert_eq!(
                result.unwrap_err(),
                "malformed marker at A.java:1",
                "{line}"
            );
        }
    }

    #[test]
    fn the_directory_the_markers_and_the_output_give_the_expected_result() {
        let semantic = || vec![error("NJS0001", 1)];
        let unsupported = || vec![error("NJP1001", 1)];
        let result = |kind, candidate, reference, output: Option<&str>| {
            let markers = Markers {
                candidate,
                reference,
            };
            expected_result(kind, markers, output.map(|text| text.as_bytes().to_vec()))
        };
        let prints = |failure| {
            Ok(Expected::CandidatePrints {
                output: b"x".to_vec(),
                failure,
            })
        };
        let accepts = |code| Ok(Expected::ReferenceAccepts(error(code, 1)));
        assert_eq!(
            result(Kind::Refused, semantic(), vec![], None),
            Ok(Expected::BothRefuse(error("NJS0001", 1)))
        );
        assert_eq!(
            result(Kind::Unsupported, unsupported(), vec![], None),
            accepts("NJP1001")
        );
        for kind in [Kind::Unsupported, Kind::Divergence] {
            assert_eq!(result(kind, semantic(), vec![], None), accepts("NJS0001"));
        }
        assert_eq!(
            result(Kind::Divergence, vec![], vec![], Some("x")),
            prints(None)
        );
        assert_eq!(
            result(Kind::Divergence, vec![], vec![refused(2)], Some("x")),
            prints(Some(refused(2)))
        );
        let crash = || vec![ReferenceFailure::Crash];
        assert_eq!(
            result(Kind::Divergence, vec![], crash(), Some("x")),
            prints(Some(ReferenceFailure::Crash))
        );

        let two = || vec![error("NJS0001", 1), error("NJS0001", 2)];
        for (kind, candidate, reference, output) in [
            (Kind::Refused, vec![], vec![], None),
            (Kind::Refused, two(), vec![], None),
            (Kind::Refused, unsupported(), vec![], None),
            (Kind::Refused, semantic(), vec![refused(2)], None),
            (Kind::Refused, semantic(), crash(), None),
            (Kind::Unsupported, vec![], vec![], None),
            (Kind::Unsupported, semantic(), vec![refused(2)], None),
            (Kind::Divergence, vec![], vec![], None),
            (Kind::Divergence, vec![], vec![refused(2)], None),
            (
                Kind::Divergence,
                vec![],
                vec![refused(2), refused(3)],
                Some("x"),
            ),
            (Kind::Divergence, unsupported(), vec![], None),
            (Kind::Divergence, semantic(), vec![refused(2)], None),
            (Kind::Divergence, semantic(), vec![], Some("x")),
        ] {
            let description = format!("{kind:?} {candidate:?} {reference:?} {output:?}");
            assert!(
                result(kind, candidate, reference, output).is_err(),
                "{description}"
            );
        }
    }

    #[test]
    fn every_file_belongs_to_a_program_of_a_known_directory() {
        let temp = OwnedTempRoot::new("corpus-files").unwrap();
        let root = temp.path();
        let write = |file: &str, text: &str| {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("refused/a/Same.java", "x // error: NJS0001");
        write("unsupported/Same.java", "x // error: NJP1001");
        write("divergences/.hidden", "");
        let detail = load(root).err().unwrap();
        assert!(detail.starts_with("no program under"), "{detail}");
        write("divergences/Pair/Pair.java", "");
        write("divergences/Pair/p/B.java", "x // javac: error");
        write("divergences/Pair/Pair.out", "text\n");
        write("divergences/Pair/class-path/q/C.java", "x // javac: error");
        let cases = load(root).unwrap();
        let paths: Vec<_> = cases
            .iter()
            .map(|case| case.fixture.path.strip_prefix(root).unwrap())
            .collect();
        assert_eq!(
            paths,
            [
                "divergences/Pair",
                "refused/a/Same.java",
                "unsupported/Same.java"
            ]
            .map(Path::new)
        );
        assert_eq!(
            cases[0].expected,
            Ok(Expected::CandidatePrints {
                output: b"text\n".to_vec(),
                failure: Some(ReferenceFailure::Refusal(SourcePosition {
                    file: root.join("divergences/Pair/p/B.java"),
                    line: 1,
                })),
            })
        );
        for file in [
            "refused/a/Same.out",
            "divergences/Pair/p/B.out",
            "refused/notes.txt",
            "other/Lost.java",
            "Lost.java",
        ] {
            write(file, "");
            let detail = load(root).err().unwrap();
            assert!(detail.ends_with("belongs to no program"), "{detail}");
            std::fs::remove_file(root.join(file)).unwrap();
        }
    }

    #[test]
    fn a_refusal_has_one_diagnostic_with_a_position() {
        let line = "njavac: a:b/A.java:12:3: error[NJS0001]: no `x: y`";
        let (found, text) = parse_refusal(&format!("{line}\n    x\n    ^\n")).unwrap();
        assert_eq!(text, "NJS0001: no `x: y`");
        assert_eq!(found.code, "NJS0001");
        assert_eq!(found.position.file, Path::new("a:b/A.java"));
        assert_eq!(found.position.line, 12);
        for text in [
            "",
            "njavac: cannot read A.java",
            "thread 'main' panicked at x.rs:1:1:",
            &format!("{line}\n{line}\n"),
        ] {
            assert_eq!(parse_refusal(text), None, "{text}");
        }
    }

    #[test]
    fn both_compilations_must_have_the_stated_result() {
        let refuses = |code, line| Err((error(code, line), "text".to_owned()));
        let other_file = SourcePosition {
            file: "B.java".into(),
            line: 1,
        };
        let both = Expected::BothRefuse(error("NJS0001", 1));
        let candidate_only = Expected::ReferenceAccepts(error("NJS0001", 1));
        let prints = |failure| Expected::CandidatePrints {
            output: Vec::new(),
            failure,
        };
        let crashes = prints(Some(ReferenceFailure::Crash));
        for (expected, candidate, reference) in [
            (&both, refuses("NJS0001", 1), Err(refusal(Some(at(1))))),
            (&candidate_only, refuses("NJS0001", 1), Ok(classes())),
            (&prints(None), Ok(classes()), Ok(classes())),
            (
                &prints(Some(refused(2))),
                Ok(classes()),
                Err(refusal(Some(at(2)))),
            ),
            (&crashes, Ok(classes()), Err(crash())),
        ] {
            assert_eq!(compilation_result(expected, &candidate, &reference), Ok(()));
        }
        for (expected, candidate, reference) in [
            (&both, refuses("NJP0001", 1), Err(refusal(Some(at(1))))),
            (&both, refuses("NJS0001", 2), Err(refusal(Some(at(1))))),
            (&both, Ok(classes()), Err(refusal(Some(at(1))))),
            (&both, refuses("NJS0001", 1), Ok(classes())),
            (&both, refuses("NJS0001", 1), Err(refusal(Some(at(2))))),
            (&both, refuses("NJS0001", 1), Err(refusal(Some(other_file)))),
            (&both, refuses("NJS0001", 1), Err(refusal(None))),
            (&candidate_only, refuses("NJS1001", 1), Ok(classes())),
            (&candidate_only, Ok(classes()), Ok(classes())),
            (
                &candidate_only,
                refuses("NJS0001", 1),
                Err(refusal(Some(at(1)))),
            ),
            (&candidate_only, refuses("NJS0001", 1), Err(refusal(None))),
            (&prints(None), refuses("NJS0001", 1), Ok(classes())),
            (&prints(None), Ok(classes()), Err(refusal(Some(at(1))))),
            (&prints(None), Ok(classes()), Err(refusal(None))),
            (&prints(Some(refused(2))), Ok(classes()), Ok(classes())),
            (
                &prints(Some(refused(2))),
                Ok(classes()),
                Err(refusal(Some(at(1)))),
            ),
            (&prints(Some(refused(2))), Ok(classes()), Err(refusal(None))),
            (&prints(Some(refused(2))), Ok(classes()), Err(crash())),
            (&prints(None), Ok(classes()), Err(crash())),
            (&both, refuses("NJS0001", 1), Err(crash())),
            (&crashes, Ok(classes()), Ok(classes())),
            (&crashes, Ok(classes()), Err(refusal(None))),
            (&crashes, Ok(classes()), Err(refusal(Some(at(1))))),
        ] {
            assert!(
                compilation_result(expected, &candidate, &reference).is_err(),
                "{expected:?} {candidate:?} {reference:?}"
            );
        }
    }

    #[test]
    fn only_the_program_of_njavac_prints_the_output() {
        let stream = |text: &str, truncated| OutputEvidence {
            prefix: text.as_bytes().to_vec(),
            total_length: text.len() as u64,
            sha256: [0; 32],
            truncated,
        };
        let observation = |termination, stdout, stderr| Observation {
            termination,
            stdout: stream(stdout, false),
            stderr: stream(stderr, false),
            detail: String::new(),
        };
        let expected = observation(Termination::Returned, "x", "");
        assert_eq!(candidate_output(b"x", &expected), Ok(()));
        assert!(reference_output(b"x", &expected).is_err());
        for (termination, stdout, stderr) in [
            (Termination::Returned, "y", ""),
            (Termination::Returned, "xx", ""),
            (Termination::Returned, "x", "warning"),
            (Termination::Threw, "x", ""),
            (Termination::LoadFailed, "x", ""),
            (Termination::Exited, "x", ""),
        ] {
            let other = observation(termination, stdout, stderr);
            assert!(candidate_output(b"x", &other).is_err(), "{other:?}");
            assert_eq!(reference_output(b"x", &other), Ok(()), "{other:?}");
        }
        let truncated = Observation {
            stdout: stream("y", true),
            ..expected
        };
        for other in [truncated, observation(Termination::TimedOut, "", "")] {
            assert!(candidate_output(b"x", &other).is_err(), "{other:?}");
            assert!(reference_output(b"x", &other).is_err(), "{other:?}");
        }
    }
}
