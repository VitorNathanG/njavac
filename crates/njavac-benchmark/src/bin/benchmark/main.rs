//! Docker-backed correctness, performance, phase, and allocation benchmark.

mod compare;
mod corpus;
mod correctness;
mod fixture;
mod measurement;
mod model;
mod phase;
mod report;
mod resource;
mod speed;
mod verify;

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use correctness::correctness;
use fixture::Fixture;
use mimalloc::MiMalloc;
use model::ReportDocument;
use njavac::Library;

/// That of the command, so that a compilation in this process takes the same time.
#[global_allocator]
static ALLOCATOR: MiMalloc = MiMalloc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    PerformanceReport,
    Speed,
    Correctness,
    Corpus,
    Compare,
    VerifyAll,
    VerifyInstrumentation,
    VerifyObserver,
    VerifyBoundaries,
}

struct Config {
    library: Library,
    samples: usize,
    warmup: usize,
    rounds: usize,
    allocation_rounds: usize,
    javac: String,
    java: Option<String>,
    observer: PathBuf,
    njavac: String,
    /// The compiler with which `njavac` is compared.
    base: Option<String>,
    alloc_helper: String,
    fixtures_dir: String,
    out_dir: String,
    json_path: Option<PathBuf>,
    /// The lowest accepted speed, in thousands of lines per second.
    minimum_speed: Option<usize>,
    single: Option<PathBuf>,
    mode: Mode,
}

enum ParseOutcome {
    Run(Box<Config>),
    Help,
}

#[derive(Debug)]
enum AppError {
    Usage(String),
    Runtime(String),
}

impl Config {
    fn defaults() -> Self {
        let javac = std::env::var("JAVAC").unwrap_or_else(|_| "javac".into());
        Self {
            library: njavac::library_of(
                std::env::var_os("JAVA_HOME"),
                "no JDK is given: set JAVA_HOME",
            ),
            samples: 5,
            warmup: 2,
            rounds: 100,
            allocation_rounds: 1,
            javac,
            java: None,
            observer: njavac_observe::observer_path(),
            njavac: "target/release/njavac".into(),
            base: None,
            alloc_helper: "target/release/benchmark_alloc".into(),
            fixtures_dir: "fixtures".into(),
            out_dir: "/tmp/njavac-benchmark".into(),
            json_path: None,
            minimum_speed: None,
            single: None,
            mode: Mode::PerformanceReport,
        }
    }

    fn parse(args: impl IntoIterator<Item = String>) -> Result<ParseOutcome, AppError> {
        let mut config = Self::defaults();
        let mut args = args.into_iter();
        let mut explicit_performance_control = false;
        let mut explicit_report_control = false;
        let mut explicit_mode: Option<Mode> = None;
        while let Some(argument) = args.next() {
            match argument.as_str() {
                "--samples" => {
                    config.samples = positive(&next_value(&mut args, &argument)?, "samples")?;
                    explicit_performance_control = true;
                }
                "--warmup" => {
                    config.warmup = nonnegative(&next_value(&mut args, &argument)?, "warmup")?;
                    explicit_performance_control = true;
                }
                "--rounds" => {
                    config.rounds = positive(&next_value(&mut args, &argument)?, "rounds")?;
                    explicit_report_control = true;
                }
                "--allocation-rounds" => {
                    config.allocation_rounds =
                        positive(&next_value(&mut args, &argument)?, "allocation-rounds")?;
                    explicit_report_control = true;
                }
                "--minimum" => {
                    let minimum = positive(&next_value(&mut args, &argument)?, "minimum")?;
                    config.minimum_speed = Some(minimum);
                }
                "--javac" => config.javac = next_value(&mut args, &argument)?,
                "--java" => config.java = Some(next_value(&mut args, &argument)?),
                "--observer" => config.observer = PathBuf::from(next_value(&mut args, &argument)?),
                "--njavac" => config.njavac = next_value(&mut args, &argument)?,
                "--alloc-helper" => config.alloc_helper = next_value(&mut args, &argument)?,
                "--fixtures" => config.fixtures_dir = next_value(&mut args, &argument)?,
                "--out-dir" => config.out_dir = next_value(&mut args, &argument)?,
                "--json" => {
                    config.json_path = Some(PathBuf::from(next_value(&mut args, &argument)?));
                }
                "--speed" => select_mode(&mut explicit_mode, Mode::Speed)?,
                "--no-performance" => select_mode(&mut explicit_mode, Mode::Correctness)?,
                "--corpus" => select_mode(&mut explicit_mode, Mode::Corpus)?,
                "--compare" => {
                    select_mode(&mut explicit_mode, Mode::Compare)?;
                    config.base = Some(next_value(&mut args, &argument)?);
                }
                "--verify-all" => select_mode(&mut explicit_mode, Mode::VerifyAll)?,
                "--verify-instrumentation" => {
                    select_mode(&mut explicit_mode, Mode::VerifyInstrumentation)?;
                }
                "--verify-observer" => select_mode(&mut explicit_mode, Mode::VerifyObserver)?,
                "--verify-boundaries" => select_mode(&mut explicit_mode, Mode::VerifyBoundaries)?,
                "--help" | "-h" => return Ok(ParseOutcome::Help),
                path if !path.starts_with('-') => {
                    if config.single.replace(PathBuf::from(path)).is_some() {
                        return Err(AppError::Usage(
                            "only one positional fixture is allowed".to_string(),
                        ));
                    }
                }
                other => return Err(AppError::Usage(format!("unknown argument: {other}"))),
            }
        }

        config.mode = match explicit_mode {
            Some(mode) => mode,
            None if config.single.is_some() => Mode::Correctness,
            None => Mode::PerformanceReport,
        };
        if config.single.is_some()
            && !matches!(
                config.mode,
                Mode::Correctness | Mode::Corpus | Mode::Compare
            )
        {
            return Err(AppError::Usage(
                "a positional path is accepted only in correctness, corpus, and comparison mode"
                    .to_string(),
            ));
        }
        if config.json_path.is_some() && config.mode != Mode::PerformanceReport {
            return Err(AppError::Usage(
                "--json is valid only for a complete performance benchmark".to_string(),
            ));
        }
        if config.minimum_speed.is_some() && config.mode != Mode::Speed {
            return Err(AppError::Usage(
                "--minimum is valid only with --speed".to_string(),
            ));
        }
        if explicit_report_control && config.mode != Mode::PerformanceReport {
            return Err(AppError::Usage(
                "--rounds and --allocation-rounds are valid only for a complete performance benchmark"
                    .to_string(),
            ));
        }
        if explicit_performance_control
            && !matches!(config.mode, Mode::PerformanceReport | Mode::Speed)
        {
            return Err(AppError::Usage(
                "performance controls are invalid in correctness-only and verification modes"
                    .to_string(),
            ));
        }
        Ok(ParseOutcome::Run(Box::new(config)))
    }

    fn resolve_executables(&mut self) -> Result<(), String> {
        match self.mode {
            Mode::PerformanceReport => {
                self.njavac = resource::resolve_executable(&self.njavac)?;
                self.javac = resource::resolve_executable(&self.javac)?;
                self.alloc_helper = resource::resolve_executable(&self.alloc_helper)?;
            }
            Mode::Speed => self.njavac = resource::resolve_executable(&self.njavac)?,
            Mode::Correctness | Mode::Corpus | Mode::Compare => {
                self.njavac = resource::resolve_executable(&self.njavac)?;
                if let Some(base) = &mut self.base {
                    *base = resource::resolve_executable(base)?;
                }
                self.javac = resource::resolve_executable(&self.javac)?;
                self.resolve_observer_tools()?;
            }
            Mode::VerifyAll => {
                self.njavac = resource::resolve_executable(&self.njavac)?;
                self.javac = resource::resolve_executable(&self.javac)?;
                self.alloc_helper = resource::resolve_executable(&self.alloc_helper)?;
                self.resolve_observer_tools()?;
            }
            Mode::VerifyInstrumentation => {
                self.alloc_helper = resource::resolve_executable(&self.alloc_helper)?;
            }
            Mode::VerifyObserver | Mode::VerifyBoundaries => {
                self.javac = resource::resolve_executable(&self.javac)?;
                self.resolve_observer_tools()?;
            }
        }
        Ok(())
    }

    fn resolve_observer_tools(&mut self) -> Result<(), String> {
        let java = match &self.java {
            Some(java) => java.clone(),
            None => derive_java(&self.javac),
        };
        self.java = Some(resource::resolve_executable(&java)?);
        self.observer = resource::resolve_observer_path(&self.observer)?;
        Ok(())
    }
}

fn select_mode(slot: &mut Option<Mode>, mode: Mode) -> Result<(), AppError> {
    if slot.is_some_and(|existing| existing != mode) {
        return Err(AppError::Usage(
            "--speed, --no-performance, --corpus, --compare, --verify-all, --verify-instrumentation, --verify-observer, and --verify-boundaries are mutually exclusive"
                .to_string(),
        ));
    }
    *slot = Some(mode);
    Ok(())
}

fn next_value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, AppError> {
    args.next()
        .filter(|value| !value.starts_with("--"))
        .ok_or_else(|| AppError::Usage(format!("{flag} requires a value")))
}

fn positive(value: &str, name: &str) -> Result<usize, AppError> {
    value
        .parse()
        .ok()
        .filter(|&value| value > 0)
        .ok_or_else(|| AppError::Usage(format!("{name} must be a positive integer")))
}

fn nonnegative(value: &str, name: &str) -> Result<usize, AppError> {
    value
        .parse()
        .map_err(|_| AppError::Usage(format!("{name} must be a nonnegative integer")))
}

fn derive_java(javac: &str) -> String {
    std::env::var("JAVA").unwrap_or_else(|_| {
        javac
            .strip_suffix("javac")
            .map(|prefix| format!("{prefix}java"))
            .unwrap_or_else(|| "java".to_string())
    })
}

fn discover_fixtures(directory: &str) -> Result<Vec<Fixture>, String> {
    let fixtures = fixture::discover(Path::new(directory))?;
    if fixtures.is_empty() {
        return Err(format!("no .java fixtures under {directory}"));
    }
    reject_duplicate_names(&fixtures)?;
    Ok(fixtures)
}

fn reject_duplicate_names(fixtures: &[Fixture]) -> Result<(), String> {
    let mut names: HashMap<&str, &Path> = HashMap::new();
    for fixture in fixtures {
        if let Some(previous) = names.insert(&fixture.name, &fixture.path) {
            return Err(format!(
                "fixtures {} and {} have the same name",
                previous.display(),
                fixture.path.display(),
            ));
        }
    }
    Ok(())
}

fn main() {
    let raw_args: Vec<OsString> = std::env::args_os().collect();
    if raw_args
        .get(1)
        .is_some_and(|argument| argument == "--resource-child")
    {
        resource::child(raw_args.into_iter().skip(2).collect());
    }
    if raw_args
        .get(1)
        .is_some_and(|argument| argument == measurement::COMPILE_CHILD)
    {
        let files: Vec<PathBuf> = raw_args.into_iter().skip(2).map(PathBuf::from).collect();
        // The command searches the current directory, too, if it gets no class path.
        let library = Config::defaults().library;
        let library = library.with_class_path(vec![PathBuf::from(".")]);
        if let Err(error) = measurement::compile_child(&files, &library) {
            eprintln!("benchmark: {error}");
            std::process::exit(1);
        }
        return;
    }
    let args: Result<Vec<String>, AppError> = raw_args
        .iter()
        .skip(1)
        .cloned()
        .map(|argument| {
            argument
                .into_string()
                .map_err(|_| AppError::Usage("arguments must be valid UTF-8".to_string()))
        })
        .collect();
    let result = args.and_then(run);
    match result {
        Ok(()) => {}
        Err(AppError::Usage(error)) => {
            eprintln!("benchmark: {error}\ntry `benchmark --help`");
            std::process::exit(2);
        }
        Err(AppError::Runtime(error)) => {
            eprintln!("benchmark: {error}");
            std::process::exit(1);
        }
    }
}

fn run(args: impl IntoIterator<Item = String>) -> Result<(), AppError> {
    let mut config = match Config::parse(args)? {
        ParseOutcome::Help => {
            print_help();
            return Ok(());
        }
        ParseOutcome::Run(config) => *config,
    };
    config.resolve_executables().map_err(AppError::Runtime)?;

    match config.mode {
        Mode::VerifyObserver => {
            verify::verify_observer(&config, true, 4).map_err(AppError::Runtime)?;
            return Ok(());
        }
        Mode::VerifyBoundaries => {
            verify::verify_boundaries(&config, true, 4).map_err(AppError::Runtime)?;
            return Ok(());
        }
        Mode::Corpus => {
            corpus::verify_corpus(&config, config.single.as_deref(), true, 4)
                .map_err(AppError::Runtime)?;
            return Ok(());
        }
        Mode::Compare => {
            let base = config.base.as_deref().expect("the mode has a base");
            let roots = match &config.single {
                Some(path) => vec![path.clone()],
                None => vec![PathBuf::from(&config.fixtures_dir), corpus::ROOT.into()],
            };
            return compare::run(&config, base, &roots).map_err(AppError::Runtime);
        }
        Mode::PerformanceReport
        | Mode::Speed
        | Mode::Correctness
        | Mode::VerifyAll
        | Mode::VerifyInstrumentation => {}
    }

    let fixtures = match &config.single {
        Some(path) => vec![Fixture::at(path).map_err(AppError::Usage)?],
        None => discover_fixtures(&config.fixtures_dir).map_err(AppError::Runtime)?,
    };

    if config.mode == Mode::VerifyInstrumentation {
        verify_instrumentation(&config, &fixtures, true).map_err(AppError::Runtime)?;
        return Ok(());
    }

    if config.mode == Mode::VerifyAll {
        return run_verify_all(&config, &fixtures).map_err(AppError::Runtime);
    }
    if config.mode == Mode::Correctness {
        correctness(&config, &fixtures, true, 4).map_err(AppError::Runtime)?;
        println!("correctness only; no report generated");
        return Ok(());
    }
    if std::env::var_os("NJAVAC_IN_CONTAINER").is_none()
        && std::env::var_os("NJAVAC_BENCHMARK_ALLOW_HOST").is_none()
    {
        println!("performance skipped outside the controlled Docker harness; no report generated");
        return Ok(());
    }
    if let Some(path) = config.json_path.as_deref() {
        report::preflight_destination(path).map_err(AppError::Runtime)?;
    }
    let out_dir = Path::new(&config.out_dir);
    std::fs::create_dir_all(out_dir).map_err(|error| {
        AppError::Runtime(format!("cannot create {}: {error}", out_dir.display()))
    })?;
    let measured = without_library(&fixtures);
    if config.mode == Mode::Speed {
        return speed::run(&config, &measured, out_dir).map_err(AppError::Runtime);
    }
    let context = report::collect_context(&config).map_err(AppError::Runtime)?;
    println!("workload: {}", describe_selection(&measured, &fixtures));
    let workload = measurement::load_fixtures(&measured, &config.library)
        .and_then(measurement::Workload::new)
        .map_err(AppError::Runtime)?;
    let measurements = measurement::run(&config, &workload, out_dir).map_err(AppError::Runtime)?;
    let document = ReportDocument::new(
        context.metadata,
        context.provenance,
        workload.identity,
        context.configuration,
        measurements,
    )
    .map_err(AppError::Runtime)?;
    report::print_and_publish(&document, config.json_path.as_deref()).map_err(AppError::Runtime)
}

/// The fixtures that can be compiled in this process, or together with one command, where
/// there is no class path.
fn without_library(fixtures: &[Fixture]) -> Vec<Fixture> {
    let fixtures = fixtures.iter().filter(|it| it.class_path.is_empty());
    fixtures.cloned().collect()
}

fn describe_selection(selected: &[Fixture], all: &[Fixture]) -> String {
    let selected = selected.len();
    match all.len() - selected {
        0 => format!("{selected} fixtures"),
        others => format!("{selected} fixtures, without {others} with a library"),
    }
}

fn verify_instrumentation(
    config: &Config,
    fixtures: &[Fixture],
    verbose: bool,
) -> Result<String, String> {
    let verified = without_library(fixtures);
    let loaded = measurement::load_fixtures(&verified, &config.library)?;
    measurement::instrumented_preflight(&loaded, &config.library, verbose)?;
    let output = Command::new(&config.alloc_helper)
        .arg("--verify-only")
        .args(verified.iter().map(|fixture| &fixture.path))
        .output()
        .map_err(|error| format!("cannot run allocation instrumentation verification: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "allocation instrumentation verification failed with status {}; stderr: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim(),
        ));
    }
    let summary = format!("passed for {}", describe_selection(&verified, fixtures));
    if verbose {
        println!("instrumentation verification {summary}");
    }
    Ok(summary)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerifyAllSchedule {
    Sequential,
    TwoWave {
        correctness: usize,
        boundaries: usize,
        observer: usize,
    },
    Concurrent {
        correctness: usize,
        observer: usize,
        boundaries: usize,
    },
}

/// Allocate `--verify-all` JVM worker budgets so peak concurrent observer JVMs
/// never exceed available CPUs (and cap total workers at 9).
fn verify_all_schedule(cpus: usize) -> VerifyAllSchedule {
    let cpus = cpus.max(1);
    if cpus == 1 {
        return VerifyAllSchedule::Sequential;
    }
    if cpus == 2 {
        return VerifyAllSchedule::TwoWave {
            correctness: 1,
            boundaries: 1,
            observer: 2,
        };
    }
    let total = cpus.min(9);
    let observer = if total >= 6 {
        3
    } else if total >= 4 {
        2
    } else {
        1
    };
    let remaining = total - observer;
    let correctness = remaining.div_ceil(2);
    let boundaries = remaining - correctness;
    VerifyAllSchedule::Concurrent {
        correctness,
        observer,
        boundaries,
    }
}

fn run_verify_all(config: &Config, fixtures: &[Fixture]) -> Result<(), String> {
    let cpus = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1);
    // The corpus follows with the same workers, so that no more observers run at a time.
    let run_corr = |workers| {
        [
            correctness(config, fixtures, false, workers),
            corpus::verify_corpus(config, None, false, workers),
        ]
    };
    let run_obs = |workers| verify::verify_observer(config, false, workers);
    let run_bnd = |workers| verify::verify_boundaries(config, false, workers);
    let run_inst = || verify_instrumentation(config, fixtures, false);

    let ([correct, corpus], observer, boundaries, instrumentation) = match verify_all_schedule(cpus)
    {
        VerifyAllSchedule::Sequential => (run_corr(1), run_obs(1), run_bnd(1), run_inst()),
        VerifyAllSchedule::TwoWave {
            correctness: corr_workers,
            boundaries: bnd_workers,
            observer: obs_workers,
        } => {
            let (corr_res, bnd_res, inst_res) = std::thread::scope(|scope| {
                let corr = scope.spawn(|| run_corr(corr_workers));
                let bnd = scope.spawn(|| run_bnd(bnd_workers));
                let inst = scope.spawn(run_inst);
                (
                    corr.join()
                        .expect("correctness verification thread panicked"),
                    bnd.join().expect("boundary verification thread panicked"),
                    inst.join()
                        .expect("instrumentation verification thread panicked"),
                )
            });
            let obs_res = run_obs(obs_workers);
            (corr_res, obs_res, bnd_res, inst_res)
        }
        VerifyAllSchedule::Concurrent {
            correctness: corr_workers,
            observer: obs_workers,
            boundaries: bnd_workers,
        } => std::thread::scope(|scope| {
            let corr = scope.spawn(|| run_corr(corr_workers));
            let obs = scope.spawn(|| run_obs(obs_workers));
            let bnd = scope.spawn(|| run_bnd(bnd_workers));
            let inst = scope.spawn(run_inst);
            (
                corr.join()
                    .expect("correctness verification thread panicked"),
                obs.join().expect("observer verification thread panicked"),
                bnd.join().expect("boundary verification thread panicked"),
                inst.join()
                    .expect("instrumentation verification thread panicked"),
            )
        }),
    };

    let mut failed = Vec::new();
    for (name, result) in [
        ("correctness", correct),
        ("corpus", corpus),
        ("verify-observer", observer),
        ("verify-boundaries", boundaries),
        ("verify-instrumentation", instrumentation),
    ] {
        match result {
            Ok(summary) => println!("  PASS  {name}  ({summary})"),
            Err(error) => {
                println!("  FAIL  {name}");
                failed.push(format!("{name}: {error}"));
            }
        }
    }
    if failed.is_empty() {
        println!("verify-all passed");
        return Ok(());
    }
    Err(failed.join("\n"))
}

fn print_help() {
    println!(
        "benchmark - controlled performance report and internal verification harness\n\n\
         USAGE:\n  benchmark [OPTIONS] [FIXTURE]\n\n\
         MODES:\n  (default)                 controlled performance/resource report; no correctness gate\n  --speed                   lines per second of njavac for all fixtures without a library together, with files and in memory; no report\n  FIXTURE                   focused behavioral correctness only; no report\n  --no-performance          complete live behavioral correctness only; no report\n  --corpus [PATH]           programs that the compilers refuse or treat differently, from the directory corpus\n  --compare BASE [PATH]     compare the messages and class files of the compiler BASE with those of --njavac, for the programs of --fixtures and corpus or for the file or all programs of the directory at PATH; a difference fails\n  --verify-all              run correctness, corpus, observer, boundaries, and instrumentation in parallel\n  --verify-instrumentation  deterministic observer/helper equivalence check\n  --verify-observer         persistent JVM observer self-verification\n  --verify-boundaries       generated boundary-program verification (javac-matched and candidate-only)\n\n\
         PERFORMANCE CONTROLS (report mode; --samples and --warmup also with --speed):\n  --samples N             measured samples (default: 5; positive)\n  --warmup N              untimed warm-ups (default: 2; may be zero)\n  --rounds N              hot and phase corpus rounds/sample (default: 100; positive)\n  --allocation-rounds N   allocation corpus rounds (default: 1; positive)\n  --minimum N             with --speed: compare the fastest run in memory with N thousand lines per second; a slower one fails\n  --json PATH             atomically publish a no-clobber JSON report\n\n\
         PATHS:\n  --fixtures DIR          fixture root (default: fixtures)\n  --out-dir DIR           parent of the temporary class output of the performance report and --speed (default: /tmp/njavac-benchmark)\n  --javac PATH            reference compiler of the performance report, also compared with --java by --verify-observer\n  --java PATH             reference JVM and compiler for correctness and verification (default: JAVA, or the java beside --javac)\n  --observer PATH         behavior observer source or compiled class directory (default: NJAVAC_OBSERVER or tools/Observe.java)\n  --njavac PATH           candidate compiler\n  --alloc-helper PATH     allocation helper\n\n\
         INTERACTIONS AND STATUS:\n  --speed, --no-performance, --corpus, --compare, --verify-all, --verify-instrumentation, --verify-observer, and --verify-boundaries are mutually exclusive.\n  FIXTURE is a .java file, or a directory that contains a .java file with its own name and compiles as one program. A directory class-path in it has the sources of a library, which the reference compiler compiles first. FIXTURE selects one fixture for live behavioral correctness (with or without --no-performance) and cannot be combined with --speed or any --verify-* mode.\n  --json requires performance-report mode.\n  Usage errors exit 2; correctness, verification, measurement, and publication failures exit 1."
    );
}

#[cfg(test)]
mod tests {
    use super::{
        AppError, Config, Fixture, Mode, ParseOutcome, VerifyAllSchedule, reject_duplicate_names,
        verify_all_schedule,
    };
    use std::collections::BTreeMap;
    use std::path::Path;

    use crate::correctness::{OwnedTempRoot, claim_class_names};
    use crate::fixture::discover;

    fn parse(arguments: &[&str]) -> Result<ParseOutcome, AppError> {
        Config::parse(arguments.iter().map(|argument| argument.to_string()))
    }

    #[test]
    fn parser_rejects_bad_numbers_duplicate_positionals_and_incompatible_modes() {
        for arguments in [
            vec!["--samples", "0"],
            vec!["--rounds", "bad"],
            vec!["--allocation-rounds", "184467440737095516160"],
            vec!["--samples"],
            vec!["A.java", "B.java"],
            vec!["--no-performance", "--verify-all"],
            vec!["--verify-all", "--verify-instrumentation"],
            vec!["--verify-all", "--verify-observer"],
            vec!["--verify-all", "--verify-boundaries"],
            vec!["--verify-all", "A.java"],
            vec!["--corpus", "--no-performance"],
            vec!["--corpus", "--json", "x.json"],
            vec!["--verify-all", "--json", "x.json"],
            vec!["--verify-all", "--samples", "1"],
            vec!["--no-performance", "--verify-instrumentation"],
            vec!["--no-performance", "--verify-observer"],
            vec!["--no-performance", "--verify-boundaries"],
            vec!["--verify-instrumentation", "--verify-observer"],
            vec!["--verify-instrumentation", "--verify-boundaries"],
            vec!["--verify-observer", "--verify-boundaries"],
            vec!["--verify-instrumentation", "A.java"],
            vec!["--verify-observer", "A.java"],
            vec!["--verify-boundaries", "A.java"],
            vec!["--no-performance", "--json", "x.json"],
            vec!["--verify-instrumentation", "--json", "x.json"],
            vec!["--verify-observer", "--json", "x.json"],
            vec!["--verify-boundaries", "--json", "x.json"],
            vec!["A.java", "--samples", "1"],
            vec!["--verify-observer", "--samples", "1"],
            vec!["--verify-boundaries", "--warmup", "0"],
            vec!["--verify-all", "--rounds", "1"],
            vec!["--speed", "--no-performance"],
            vec!["--speed", "A.java"],
            vec!["--speed", "--json", "x.json"],
            vec!["--speed", "--rounds", "1"],
            vec!["--speed", "--allocation-rounds", "1"],
            vec!["--speed", "--minimum", "0"],
            vec!["--minimum", "1"],
            vec!["--compare"],
            vec!["--compare", "/x", "--corpus"],
            vec!["--unknown-flag"],
        ] {
            assert!(
                matches!(parse(&arguments), Err(AppError::Usage(_))),
                "{arguments:?}"
            );
        }
        assert!(matches!(
            parse(&["--warmup", "0"]),
            Ok(ParseOutcome::Run(cfg)) if cfg.mode == Mode::PerformanceReport
        ));
        assert!(matches!(
            parse(&["--speed", "--samples", "3", "--warmup", "0", "--minimum", "250"]),
            Ok(ParseOutcome::Run(cfg))
                if cfg.mode == Mode::Speed && cfg.samples == 3 && cfg.warmup == 0 && cfg.minimum_speed == Some(250)
        ));
        assert!(matches!(
            parse(&["--verify-all"]),
            Ok(ParseOutcome::Run(cfg)) if cfg.mode == Mode::VerifyAll
        ));
        assert!(matches!(
            parse(&["--verify-observer", "--njavac", "/x", "--alloc-helper", "/y"]),
            Ok(ParseOutcome::Run(cfg)) if cfg.mode == Mode::VerifyObserver
        ));
        assert!(matches!(
            parse(&["--verify-boundaries", "--njavac", "/x", "--alloc-helper", "/y"]),
            Ok(ParseOutcome::Run(cfg)) if cfg.mode == Mode::VerifyBoundaries
        ));
        assert!(matches!(
            parse(&["--corpus", "corpus/refused"]),
            Ok(ParseOutcome::Run(cfg)) if cfg.mode == Mode::Corpus && cfg.single.is_some()
        ));
        assert!(matches!(parse(&["--help"]), Ok(ParseOutcome::Help)));
    }

    #[test]
    fn a_directory_with_a_file_of_its_name_is_one_fixture() {
        let temp = OwnedTempRoot::new("fixture").unwrap();
        let root = temp.path();
        for file in [
            "group/One.java",
            "group/Pair/Pair.java",
            "group/Pair/Other.java",
            "group/Pair/a/b/Pair.java",
            "group/Pair/a/Third.java",
            "group/Pair/class-path/a/Lib.java",
            "group/Pair/class-path/base.java",
            "group/Pair/class-path/class-path/Pair.java",
            "group/Pair/notes.txt",
            "Two.java",
        ] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let pair = Fixture {
            path: root.join("group/Pair"),
            name: "Pair".into(),
            files: vec![
                root.join("group/Pair/Other.java"),
                root.join("group/Pair/Pair.java"),
                root.join("group/Pair/a/Third.java"),
                root.join("group/Pair/a/b/Pair.java"),
            ],
            class_path: vec![
                root.join("group/Pair/class-path/a/Lib.java"),
                root.join("group/Pair/class-path/base.java"),
                root.join("group/Pair/class-path/class-path/Pair.java"),
            ],
        };
        let one = Fixture {
            path: root.join("group/One.java"),
            name: "One".into(),
            files: vec![root.join("group/One.java")],
            class_path: Vec::new(),
        };
        let two = Fixture {
            path: root.join("Two.java"),
            name: "Two".into(),
            files: vec![root.join("Two.java")],
            class_path: Vec::new(),
        };
        assert_eq!(
            discover(root).unwrap(),
            [two.clone(), one.clone(), pair.clone()]
        );
        for fixture in [one, two, pair] {
            assert_eq!(Fixture::at(&fixture.path).unwrap(), fixture);
        }

        let refused = |path: &str| Fixture::at(&root.join(path)).unwrap_err();
        assert!(refused("group").contains("is not a fixture"));
        for file in ["group/Pair/Other.java", "group/Pair/a/b/Pair.java"] {
            assert!(refused(file).contains("belongs to the directory fixture"));
        }
        assert!(refused("group/Pair/notes.txt").contains("no such fixture"));
        for path in [
            "group/Pair/class-path",
            "group/Pair/class-path/a/Lib.java",
            "group/Pair/class-path/class-path/Pair.java",
        ] {
            let detail = refused(path);
            assert!(
                detail.contains("belongs to the class path of the fixture")
                    && detail.ends_with("group/Pair"),
                "{detail}"
            );
        }
        for misplaced in ["group/class-path", "group/Pair/a/class-path"] {
            let path = root.join(misplaced);
            std::fs::create_dir(&path).unwrap();
            let detail = discover(root).unwrap_err();
            assert!(detail.contains("is not directly in the directory of a fixture"));
            assert!(detail.contains(misplaced), "{detail}");
            assert!(refused(misplaced).ends_with("belongs to a class path without a fixture"));
            std::fs::remove_dir(path).unwrap();
        }
    }

    #[test]
    fn fixtures_share_no_class_and_no_package() {
        let claim = |programs: &[(&'static str, &[&str])]| {
            let mut declared = BTreeMap::new();
            programs.iter().try_for_each(|&(fixture, names)| {
                let classes = names.iter().map(|&name| (name, [])).collect();
                claim_class_names(&mut declared, Path::new(fixture), &classes)
            })
        };
        let first: (_, &[&str]) = ("First", &["First", "a.X", "a.b.X", "a"]);
        assert_eq!(claim(&[first, ("Second", &["Second", "b.X", "X"])]), Ok(()));
        for other in ["First", "a.Y", "a.c.X", "a"] {
            let error = claim(&[first, ("Second", &[other])]).unwrap_err();
            assert!(error.starts_with("First also declares "), "{error}");
        }
    }

    #[test]
    fn duplicate_fixture_names_are_rejected() {
        let fixture = |path: &str| Fixture {
            path: path.into(),
            name: "Same".into(),
            files: Vec::new(),
            class_path: Vec::new(),
        };
        let error =
            reject_duplicate_names(&[fixture("a/Same.java"), fixture("b/Same")]).unwrap_err();
        assert_eq!(error, "fixtures a/Same.java and b/Same have the same name");
    }

    #[test]
    fn verify_all_schedule_bounds_concurrent_jvm_workers_to_available_cpus() {
        assert_eq!(verify_all_schedule(0), VerifyAllSchedule::Sequential);
        assert_eq!(verify_all_schedule(1), VerifyAllSchedule::Sequential);
        assert_eq!(
            verify_all_schedule(2),
            VerifyAllSchedule::TwoWave {
                correctness: 1,
                boundaries: 1,
                observer: 2,
            }
        );
        for cpus in 3..=32 {
            match verify_all_schedule(cpus) {
                VerifyAllSchedule::Concurrent {
                    correctness,
                    observer,
                    boundaries,
                } => {
                    assert!(
                        correctness >= 1 && observer >= 1 && boundaries >= 1,
                        "{cpus}"
                    );
                    assert!(
                        correctness + observer + boundaries <= cpus,
                        "cpus={cpus}: {correctness}+{observer}+{boundaries}"
                    );
                    assert!(
                        correctness + observer + boundaries <= 9,
                        "cpus={cpus}: total exceeded cap"
                    );
                }
                other => panic!("expected Concurrent for cpus={cpus}, got {other:?}"),
            }
        }
    }
}
