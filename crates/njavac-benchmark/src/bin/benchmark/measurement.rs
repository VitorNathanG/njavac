use std::ffi::OsString;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use njavac::Library;
use njavac_compiler::{CompileObserver, CompilePhase, CompiledClass, CompiledUnit, SourceUnit};

use super::Config;
use super::correctness::OwnedTempRoot;
use super::fixture::{Fixture, Sources};
use super::model::{
    AllocationMetric, AllocationProfile, Measurements, PerformanceMeasurements, PhaseProfile,
    PhaseSample, ProcessScenario, ResourceSeries, ScalarSeries, WorkloadIdentity,
};
use super::phase::{PhaseName, PhaseValues, SequenceValidator};
use super::resource::{self, InvocationContext};

/// A fixture with its sources and the classes that `njavac` gives for them.
pub(super) struct LoadedFixture {
    fixture: Fixture,
    sources: Sources,
    baseline_output: Vec<CompiledUnit>,
}

impl LoadedFixture {
    fn baseline_classes(&self) -> impl Iterator<Item = &CompiledClass> {
        self.baseline_output.iter().flat_map(|unit| &unit.classes)
    }

    fn output_bytes(&self) -> u64 {
        self.baseline_classes()
            .map(|class| class.bytes.len() as u64)
            .sum()
    }
}

pub(super) struct Workload {
    pub identity: WorkloadIdentity,
    fixtures: Vec<LoadedFixture>,
    startup_index: usize,
}

/// The size of the sources of some fixtures.
#[derive(Default)]
pub(super) struct SourceSize {
    pub files: u64,
    bytes: u64,
    pub physical_lines: u64,
}

impl SourceSize {
    pub(super) fn of<'a>(fixtures: impl IntoIterator<Item = &'a LoadedFixture>) -> Self {
        let mut size = Self::default();
        for unit in fixtures
            .into_iter()
            .flat_map(|fixture| fixture.sources.units())
        {
            size.files += 1;
            size.bytes += unit.source.len() as u64;
            size.physical_lines += line_count(unit.source) as u64;
        }
        size
    }
}

pub(super) fn load_fixtures(
    fixtures: &[Fixture],
    library: &Library,
) -> Result<Vec<LoadedFixture>, String> {
    let load = |fixture: &Fixture| {
        let sources = Sources::load(&fixture.files)?;
        let units = sources.units();
        let baseline_output =
            njavac::compile_units(&units, library).map_err(|error| error.render(&units))?;
        Ok(LoadedFixture {
            fixture: fixture.clone(),
            sources,
            baseline_output,
        })
    };
    fixtures.iter().map(load).collect()
}

impl Workload {
    /// The workload of a report, which needs a fixture of one file and has none with a library.
    pub(super) fn new(fixtures: Vec<LoadedFixture>) -> Result<Self, String> {
        let has_one_file = |loaded: &LoadedFixture| loaded.fixture.files.len() == 1;
        let startup_index = fixtures
            .iter()
            .position(|loaded| {
                has_one_file(loaded) && loaded.fixture.path.ends_with("basics/Empty.java")
            })
            .or_else(|| fixtures.iter().position(has_one_file))
            .ok_or("no fixture of one file for the minimal input")?;

        let mut nonblank_lines = 0_u64;
        let mut hash = 0xcbf29ce484222325_u64;
        for loaded in &fixtures {
            for (path, unit) in loaded.fixture.files.iter().zip(loaded.sources.units()) {
                nonblank_lines += unit
                    .source
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .count() as u64;
                hash_bytes(&mut hash, path.to_string_lossy().as_bytes());
                hash_bytes(&mut hash, &[0]);
                hash_bytes(&mut hash, unit.source.as_bytes());
                hash_bytes(&mut hash, &[0xff]);
            }
        }

        let startup = &fixtures[startup_index];
        let size = SourceSize::of(&fixtures);
        let minimal = SourceSize::of([startup]);
        Ok(Self {
            identity: WorkloadIdentity {
                fingerprint: format!("fnv1a64:{hash:016x}"),
                files: size.files,
                source_bytes: size.bytes,
                physical_lines: size.physical_lines,
                nonblank_lines,
                output_class_bytes: fixtures.iter().map(LoadedFixture::output_bytes).sum(),
                minimal_input_fixture: startup.fixture.path.display().to_string(),
                minimal_input_source_bytes: minimal.bytes,
                minimal_input_physical_lines: minimal.physical_lines,
                minimal_input_output_bytes: startup.output_bytes(),
            },
            fixtures,
            startup_index,
        })
    }

    /// The input of each compilation, built before any measurement.
    fn programs(&self) -> Vec<Vec<SourceUnit<'_>>> {
        self.fixtures
            .iter()
            .map(|loaded| loaded.sources.units())
            .collect()
    }
}

pub(super) fn run(
    cfg: &Config,
    workload: &Workload,
    out_dir: &Path,
) -> Result<Measurements, String> {
    println!("performance measurement (uninstrumented)");
    let performance = performance_measurements(cfg, workload, out_dir)?;

    println!("\nphase attribution (instrumented production pipeline)");
    let phase_profile = phase_profile(cfg, workload)?;

    println!("\nallocation attribution (separate instrumented helper)");
    let allocations = allocation_profile(cfg, workload)?;

    Ok(Measurements {
        performance,
        phase_profile,
        allocations,
    })
}

pub(super) fn instrumented_preflight(
    fixtures: &[LoadedFixture],
    library: &Library,
    verbose: bool,
) -> Result<(), String> {
    for loaded in fixtures {
        let units = loaded.sources.units();
        let ordinary =
            njavac::compile_units(&units, library).map_err(|error| error.render(&units))?;
        if ordinary != loaded.baseline_output {
            return Err(format!(
                "ordinary compile preflight differs from the loaded baseline for {}",
                loaded.fixture.path.display(),
            ));
        }
        let mut observer = TimingObserver::new();
        let observed = njavac_compiler::compile_observed(&units, library, &mut observer)
            .map_err(|error| error.render(&units))?;
        observer.complete_compile()?;
        if observed != ordinary {
            return Err(format!(
                "timing-observed compile differs from ordinary compile for {}",
                loaded.fixture.path.display(),
            ));
        }
        observer.drop_result(observed);
    }
    if verbose {
        println!(
            "  ordinary and timing-observed output match {} fixtures",
            fixtures.len()
        );
    }
    Ok(())
}

fn performance_measurements(
    cfg: &Config,
    workload: &Workload,
    out_dir: &Path,
) -> Result<PerformanceMeasurements, String> {
    let minimal_input_fresh_process_compile = process_scenario(
        cfg,
        "minimal-input fresh-process compile",
        std::slice::from_ref(&workload.fixtures[workload.startup_index]),
        out_dir,
    )?;
    let whole_corpus_cli_compile =
        process_scenario(cfg, "whole-corpus CLI compile", &workload.fixtures, out_dir)?;
    let hot_in_process_corpus_compile = hot_series(cfg, workload)?;
    Ok(PerformanceMeasurements {
        minimal_input_fresh_process_compile,
        whole_corpus_cli_compile,
        hot_in_process_corpus_compile,
    })
}

fn process_scenario(
    cfg: &Config,
    scenario: &str,
    fixtures: &[LoadedFixture],
    out_dir: &Path,
) -> Result<ProcessScenario, String> {
    let size = SourceSize::of(fixtures);
    println!("  {scenario} ({} files)", size.files);

    for warmup in 0..cfg.warmup {
        let iteration = format!("warm-up {}/{}", warmup + 1, cfg.warmup);
        if warmup % 2 == 0 {
            measure_compiler(
                &cfg.javac,
                out_dir,
                fixtures,
                &InvocationContext {
                    compiler: "javac".into(),
                    scenario: scenario.into(),
                    iteration: iteration.clone(),
                },
            )?;
            measure_compiler(
                &cfg.njavac,
                out_dir,
                fixtures,
                &InvocationContext {
                    compiler: "njavac".into(),
                    scenario: scenario.into(),
                    iteration,
                },
            )?;
        } else {
            measure_compiler(
                &cfg.njavac,
                out_dir,
                fixtures,
                &InvocationContext {
                    compiler: "njavac".into(),
                    scenario: scenario.into(),
                    iteration: iteration.clone(),
                },
            )?;
            measure_compiler(
                &cfg.javac,
                out_dir,
                fixtures,
                &InvocationContext {
                    compiler: "javac".into(),
                    scenario: scenario.into(),
                    iteration,
                },
            )?;
        }
    }

    let mut javac_samples = Vec::with_capacity(cfg.samples);
    let mut njavac_samples = Vec::with_capacity(cfg.samples);
    for sample in 0..cfg.samples {
        let iteration = format!("sample {}/{}", sample + 1, cfg.samples);
        if sample % 2 == 0 {
            javac_samples.push(measure_compiler(
                &cfg.javac,
                out_dir,
                fixtures,
                &InvocationContext {
                    compiler: "javac".into(),
                    scenario: scenario.into(),
                    iteration: iteration.clone(),
                },
            )?);
            njavac_samples.push(measure_compiler(
                &cfg.njavac,
                out_dir,
                fixtures,
                &InvocationContext {
                    compiler: "njavac".into(),
                    scenario: scenario.into(),
                    iteration,
                },
            )?);
        } else {
            njavac_samples.push(measure_compiler(
                &cfg.njavac,
                out_dir,
                fixtures,
                &InvocationContext {
                    compiler: "njavac".into(),
                    scenario: scenario.into(),
                    iteration: iteration.clone(),
                },
            )?);
            javac_samples.push(measure_compiler(
                &cfg.javac,
                out_dir,
                fixtures,
                &InvocationContext {
                    compiler: "javac".into(),
                    scenario: scenario.into(),
                    iteration,
                },
            )?);
        }
    }

    Ok(ProcessScenario {
        files: size.files,
        source_bytes: size.bytes,
        physical_lines: size.physical_lines,
        output_bytes: fixtures.iter().map(LoadedFixture::output_bytes).sum(),
        javac: ResourceSeries {
            samples: javac_samples,
        },
        njavac: ResourceSeries {
            samples: njavac_samples,
        },
    })
}

fn compiler_command(compiler: &str, out_dir: &Path, fixtures: &[LoadedFixture]) -> Vec<OsString> {
    let mut command = vec![
        OsString::from(compiler),
        OsString::from("-d"),
        out_dir.as_os_str().into(),
    ];
    command.extend(
        fixtures
            .iter()
            .flat_map(|loaded| &loaded.fixture.files)
            .map(OsString::from),
    );
    command
}

/// Whether a class is anonymous or in an anonymous one. The compilers can number these
/// differently.
fn is_numbered(binary_name: &str) -> bool {
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|it| it.is_ascii_digit());
    binary_name.split('$').any(is_number)
}

fn measure_compiler(
    compiler: &str,
    out_dir: &Path,
    fixtures: &[LoadedFixture],
    context: &InvocationContext,
) -> Result<super::model::ResourceSample, String> {
    let output = OwnedTempRoot::create_in(out_dir, "measure")?;
    let command = compiler_command(compiler, output.path(), fixtures);
    let sample = resource::measure(&command, context)?;
    for class in fixtures.iter().flat_map(LoadedFixture::baseline_classes) {
        if is_numbered(&class.binary_name) {
            continue;
        }
        let name = class.binary_name.replace('.', "/");
        let path = output.path().join(format!("{name}.class"));
        std::fs::read(&path).map_err(|error| {
            format!(
                "{} {} {} omitted {}: {error}; command: {}",
                context.compiler,
                context.scenario,
                context.iteration,
                path.display(),
                resource::format_command(&command),
            )
        })?;
    }
    Ok(sample)
}

/// The times in nanoseconds of the compilations of all fixtures together.
#[derive(Default)]
pub(super) struct CorpusTimes {
    /// Those of the command, which starts a process, reads the sources and writes the class files.
    pub with_files: Vec<u64>,
    /// Those in a new process that has read the sources and writes nothing. It reads the classes
    /// of the JDK.
    pub in_memory: Vec<u64>,
}

/// Measure both compilations in turn, so that a change of the machine affects both.
pub(super) fn corpus_times(
    cfg: &Config,
    fixtures: &[LoadedFixture],
    out_dir: &Path,
) -> Result<CorpusTimes, String> {
    let measure = |iteration: String| {
        let context = InvocationContext {
            compiler: "njavac".into(),
            scenario: "compile of all fixtures".into(),
            iteration,
        };
        let with_files = measure_compiler(&cfg.njavac, out_dir, fixtures, &context)?.wall_ns;
        Ok::<_, String>((with_files, time_in_memory(fixtures)?))
    };
    for warmup in 0..cfg.warmup {
        measure(format!("warm-up {}/{}", warmup + 1, cfg.warmup))?;
    }
    let mut times = CorpusTimes::default();
    for sample in 0..cfg.samples {
        let (with_files, in_memory) = measure(format!("sample {}/{}", sample + 1, cfg.samples))?;
        times.with_files.push(with_files);
        times.in_memory.push(in_memory);
    }
    Ok(times)
}

/// The first argument of a process that runs `compile_child`.
pub(super) const COMPILE_CHILD: &str = "--compile-child";

/// The time of a compilation in a new process, which has to get its memory from the system like
/// the command.
fn time_in_memory(fixtures: &[LoadedFixture]) -> Result<u64, String> {
    let benchmark = std::env::current_exe()
        .map_err(|error| format!("cannot locate benchmark binary: {error}"))?;
    let output = Command::new(benchmark)
        .arg(COMPILE_CHILD)
        .args(fixtures.iter().flat_map(|loaded| &loaded.fixture.files))
        .output()
        .map_err(|error| format!("cannot compile in a new process: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "compile in a new process failed with status {}; stderr: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim(),
        ));
    }
    let time = String::from_utf8_lossy(&output.stdout);
    time.trim()
        .parse()
        .map_err(|_| format!("a compile in a new process gave the invalid time {time:?}"))
}

/// Read the source files, compile them together, and print the nanoseconds of the compilation.
pub(super) fn compile_child(files: &[PathBuf], library: &Library) -> Result<(), String> {
    let sources = Sources::load(files)?;
    let program = [sources.units()];
    let start = Instant::now();
    compile_round(&program, library)?;
    println!("{}", duration_ns(start.elapsed()));
    Ok(())
}

fn hot_series(cfg: &Config, workload: &Workload) -> Result<ScalarSeries, String> {
    let programs = workload.programs();
    for _ in 0..cfg.warmup {
        compile_round(&programs, &cfg.library)?;
    }
    let mut samples_ns = Vec::with_capacity(cfg.samples);
    for sample in 0..cfg.samples {
        let start = Instant::now();
        for _ in 0..cfg.rounds {
            compile_round(&programs, &cfg.library)?;
        }
        samples_ns.push(duration_ns(start.elapsed()));
        println!("  hot sample {}/{} complete", sample + 1, cfg.samples);
    }
    Ok(ScalarSeries { samples_ns })
}

fn compile_round(programs: &[Vec<SourceUnit<'_>>], library: &Library) -> Result<(), String> {
    for units in programs {
        let compiled =
            njavac::compile_units(units, library).map_err(|error| error.render(units))?;
        black_box(compiled);
    }
    Ok(())
}

struct TimingObserver {
    starts: PhaseValues<Option<Instant>>,
    elapsed: PhaseValues<Duration>,
    sequence: SequenceValidator,
}

impl TimingObserver {
    fn new() -> Self {
        Self {
            starts: PhaseValues::default(),
            elapsed: PhaseValues::default(),
            sequence: SequenceValidator::default(),
        }
    }

    fn complete_compile(&mut self) -> Result<(), String> {
        self.sequence
            .complete_success()
            .map_err(|error| error.to_string())
    }

    fn drop_result(&mut self, compiled: Vec<CompiledUnit>) {
        black_box(&compiled);
        let start = Instant::now();
        drop(compiled);
        self.elapsed.result_bytes_drop += start.elapsed();
    }

    fn durations_ns(&self) -> PhaseValues<u64> {
        PhaseValues {
            lex: duration_ns(self.elapsed.lex),
            parse: duration_ns(self.elapsed.parse),
            semantic_analysis: duration_ns(self.elapsed.semantic_analysis),
            desugaring: duration_ns(self.elapsed.desugaring),
            codegen_planning: duration_ns(self.elapsed.codegen_planning),
            classfile_serialization_and_plan_drop: duration_ns(
                self.elapsed.classfile_serialization_and_plan_drop,
            ),
            analysis_and_syntax_drop: duration_ns(self.elapsed.analysis_and_syntax_drop),
            result_bytes_drop: duration_ns(self.elapsed.result_bytes_drop),
        }
    }
}

impl CompileObserver for TimingObserver {
    fn phase_started(&mut self, phase: CompilePhase) {
        self.sequence.started(phase);
        let start = self.starts.get_mut(PhaseName::from(phase));
        if start.is_none() {
            *start = Some(Instant::now());
        }
    }

    fn phase_finished(&mut self, phase: CompilePhase) {
        self.sequence.finished(phase);
        let phase = PhaseName::from(phase);
        if let Some(start) = self.starts.get_mut(phase).take() {
            *self.elapsed.get_mut(phase) += start.elapsed();
        }
    }
}

fn phase_profile(cfg: &Config, workload: &Workload) -> Result<PhaseProfile, String> {
    let programs = workload.programs();
    let mut samples = Vec::with_capacity(cfg.samples);
    for sample in 0..cfg.samples {
        let mut observer = TimingObserver::new();
        let start = Instant::now();
        for _ in 0..cfg.rounds {
            for units in &programs {
                let compiled =
                    njavac_compiler::compile_observed(units, &cfg.library, &mut observer)
                        .map_err(|error| error.render(units))?;
                observer.complete_compile()?;
                observer.drop_result(compiled);
            }
        }
        let phases_ns = observer.durations_ns();
        let wall_ns = duration_ns(start.elapsed());
        let attributed = PhaseName::ALL
            .into_iter()
            .try_fold(0_u64, |total, phase| {
                total.checked_add(*phases_ns.get(phase))
            })
            .ok_or("phase duration sum overflow")?;
        let unattributed_wall_ns = wall_ns.checked_sub(attributed).ok_or_else(|| {
            format!("attributed phase time {attributed}ns exceeded profile wall time {wall_ns}ns")
        })?;
        println!("  phase sample {}/{} complete", sample + 1, cfg.samples);
        samples.push(PhaseSample {
            wall_ns,
            phases_ns,
            unattributed_wall_ns,
        });
    }
    Ok(PhaseProfile { samples })
}

fn allocation_profile(cfg: &Config, workload: &Workload) -> Result<AllocationProfile, String> {
    let mut command = Command::new(&cfg.alloc_helper);
    command.arg(cfg.allocation_rounds.to_string());
    command.args(workload.fixtures.iter().map(|loaded| &loaded.fixture.path));
    let output = command.output().map_err(|error| {
        format!(
            "cannot run allocation helper {}: {error}; command: {:?}",
            cfg.alloc_helper, command,
        )
    })?;
    if !output.status.success() {
        return Err(format!(
            "allocation helper failed with status {}; command: {:?}; stderr: {}",
            output.status,
            command,
            String::from_utf8_lossy(&output.stderr).trim(),
        ));
    }
    parse_allocation_profile(&String::from_utf8_lossy(&output.stdout))
}

fn parse_allocation_profile(output: &str) -> Result<AllocationProfile, String> {
    let mut phases: PhaseValues<Option<AllocationMetric>> = PhaseValues::default();
    let mut baseline_live_bytes = None;
    let mut peak_live_growth_bytes = None;
    let mut final_live_bytes = None;
    let mut total = None;
    for line in output.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["phase", name, calls, requested, released] => {
                let phase = PhaseName::from_protocol(name)
                    .ok_or_else(|| format!("unknown allocation phase: {name}"))?;
                let slot = phases.get_mut(phase);
                if slot.is_some() {
                    return Err(format!("duplicate allocation phase: {name}"));
                }
                *slot = Some(AllocationMetric {
                    allocation_calls: parse_u64(calls, line)?,
                    requested_bytes: parse_u64(requested, line)?,
                    released_bytes: parse_u64(released, line)?,
                });
            }
            ["baseline_live", bytes] => set_once(
                &mut baseline_live_bytes,
                parse_u64(bytes, line)?,
                "baseline_live",
            )?,
            ["peak_live_growth", bytes] => set_once(
                &mut peak_live_growth_bytes,
                parse_u64(bytes, line)?,
                "peak_live_growth",
            )?,
            ["final_live", bytes] => {
                set_once(&mut final_live_bytes, parse_u64(bytes, line)?, "final_live")?
            }
            ["total", requested, released] => set_once(
                &mut total,
                (parse_u64(requested, line)?, parse_u64(released, line)?),
                "total",
            )?,
            _ => return Err(format!("invalid allocation-helper output: {line}")),
        }
    }
    let phases =
        phases.try_map(|metric| metric.ok_or("allocation helper omitted a named phase"))?;
    let baseline_live_bytes =
        baseline_live_bytes.ok_or("allocation helper omitted baseline_live")?;
    let final_live_bytes = final_live_bytes.ok_or("allocation helper omitted final_live")?;
    if final_live_bytes != baseline_live_bytes {
        return Err(format!(
            "allocation helper final live bytes {final_live_bytes} differ from baseline {baseline_live_bytes}"
        ));
    }
    let (total_requested_bytes, total_released_bytes) =
        total.ok_or("allocation helper omitted total")?;
    if total_requested_bytes != total_released_bytes {
        return Err(format!(
            "allocation requested total {total_requested_bytes} differs from released total {total_released_bytes}"
        ));
    }
    let phase_requested = PhaseName::ALL.into_iter().try_fold(0_u64, |sum, phase| {
        sum.checked_add(phases.get(phase).requested_bytes)
    });
    let phase_released = PhaseName::ALL.into_iter().try_fold(0_u64, |sum, phase| {
        sum.checked_add(phases.get(phase).released_bytes)
    });
    if phase_requested != Some(total_requested_bytes)
        || phase_released != Some(total_released_bytes)
    {
        return Err(
            "allocation named-phase totals differ from complete workload totals".to_string(),
        );
    }
    Ok(AllocationProfile {
        phases,
        baseline_live_bytes,
        peak_live_growth_bytes: peak_live_growth_bytes
            .ok_or("allocation helper omitted peak_live_growth")?,
        final_live_bytes,
        total_requested_bytes,
        total_released_bytes,
    })
}

fn parse_u64(value: &str, line: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|_| format!("invalid numeric allocation field: {line}"))
}

fn set_once<T>(slot: &mut Option<T>, value: T, name: &str) -> Result<(), String> {
    if slot.replace(value).is_some() {
        Err(format!("allocation helper emitted duplicate {name}"))
    } else {
        Ok(())
    }
}

fn line_count(source: &str) -> usize {
    if source.is_empty() {
        0
    } else {
        source.bytes().filter(|&byte| byte == b'\n').count() + usize::from(!source.ends_with('\n'))
    }
}

fn hash_bytes(hash: &mut u64, bytes: &[u8]) {
    for &byte in bytes {
        *hash ^= byte as u64;
        *hash = hash.wrapping_mul(0x100000001b3);
    }
}

fn duration_ns(duration: Duration) -> u64 {
    duration.as_nanos().min(u64::MAX as u128) as u64
}

#[cfg(test)]
mod tests {
    use super::{
        Fixture, OwnedTempRoot, instrumented_preflight, load_fixtures, parse_allocation_profile,
    };

    const PHASES: &str = "phase\tlex\t1\t2\t2\nphase\tparse\t1\t2\t2\nphase\tsemantic_analysis\t1\t2\t2\nphase\tdesugaring\t1\t2\t2\nphase\tcodegen_planning\t1\t2\t2\nphase\tclassfile_serialization_and_plan_drop\t1\t2\t2\nphase\tanalysis_and_syntax_drop\t1\t2\t2\nphase\tresult_bytes_drop\t1\t2\t2\n";

    #[test]
    fn allocation_protocol_requires_named_complete_balanced_output() {
        let valid = format!(
            "{PHASES}baseline_live\t10\npeak_live_growth\t20\nfinal_live\t10\ntotal\t16\t16\n"
        );
        assert!(parse_allocation_profile(&valid).is_ok());
        assert!(
            parse_allocation_profile(&valid.replace("final_live\t10", "final_live\t11")).is_err()
        );
        assert!(parse_allocation_profile(&valid.replace("phase\tlex", "phase\tunknown")).is_err());
        assert!(parse_allocation_profile(&valid.replace("phase\tparse\t1\t2\t2\n", "")).is_err());
        assert!(parse_allocation_profile(&(valid.clone() + "baseline_live\t10\n")).is_err());
        assert!(
            parse_allocation_profile(&valid.replace("total\t16\t16", "total\t16\t15")).is_err()
        );
    }

    #[test]
    fn timing_observer_preflight_matches_ordinary_output() {
        let library = njavac::library_of(
            Some(std::env::var_os("JAVA_HOME").expect("the tests need JAVA_HOME")),
            "no JDK",
        );
        let temp = OwnedTempRoot::new("preflight").unwrap();
        let path = temp.path().join("X.java");
        std::fs::write(&path, "public class X {}\n").unwrap();
        let fixtures = load_fixtures(&[Fixture::at(&path).unwrap()], &library).unwrap();
        assert!(instrumented_preflight(&fixtures, &library, false).is_ok());
    }
}
