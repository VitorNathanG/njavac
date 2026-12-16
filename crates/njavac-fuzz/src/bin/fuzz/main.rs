#![forbid(unsafe_code)]

//! njavac's differential fuzzer.
//!
//! Generates random **in-scope** Java (`main` bodies over the supported numeric +
//! branch + short-circuit subset), compiles each program with both the reference
//! `javac` and njavac (in-process), and compares observed behavior. A persistent
//! JVM observer loads both classes in fresh class loaders, invokes `main`, and
//! compares stdout, stderr, termination, and exception detail. Seed-reproducible
//! (`fuzz <seed>`); generation and its PRNG use only `std`.
//!
//! ## Behavioral oracle
//!
//! For accepted classes, only an observation difference is a hard finding.
//! Invalid njavac rejections and internal panics are also findings.
//!
//! | outcome                          | meaning                       | action              |
//! | -------------------------------- | ----------------------------- | ------------------- |
//! | both accept, observations match | behavioral pass               | pass                |
//! | both accept, observations differ | behavioral bug               | FINDING             |
//! | `CurrentAcceptance`, javac rejects or njavac returns Unsupported | current contract failed | compiler finding |
//! | `ExpectedUnsupported`, javac accepts and njavac returns the exact code | deliberate boundary retained | pass |
//! | `ReferenceNegative`, javac rejects and njavac returns the exact code | negative boundary retained | pass |
//! | either compiler violates an exact policy | policy mismatch | compiler finding |
//! | javac accepts, njavac returns SyntaxError | invalid njavac rejection | compiler finding    |
//! | javac accepts, njavac panics     | njavac invariant failure      | compiler finding    |
//!
//! Every case has one closed policy. Random cases use strict `CurrentAcceptance`.
//! Exact-diagnostic policies classify compiler results without observing classes.
//!
//! The observation layer deliberately provides empirical semantic confidence, not
//! proof: unobserved state can hide a wrong compilation. The generator therefore
//! prints every mutation and branch choice to maximize the visible execution trace.
//!
//! ## Performance
//!
//! njavac runs in-process. The reference compiler runs in a persistent in-memory
//! worker (`tools/FuzzJavac.java`, driven by `JavacWorker`): one hot JVM for the
//! entire run, with sources and class bytes transferred over a framed pipe. The
//! worker's acceptance and emitted classes are checked against the CLI by
//! `--verify-worker`; the CLI remains the ground truth.

mod coverage;
mod evidence;
mod finding;
mod generate;
mod javac;
mod javac_tasks;
mod legality;
mod model;
mod obligation;
mod oracle;
mod render;
mod run;
mod signature;
mod validate;
mod verify;

use std::path::PathBuf;

use generate::{Gen, Rng};
use render::render;

pub(crate) struct Config {
    pub(crate) seed: u64,
    /// Whether the seed was pinned on the command line (positional or `--seed`).
    pub(crate) seed_set: bool,
    pub(crate) count: u64,
    pub(crate) batch: u64,
    pub(crate) javac: String,
    pub(crate) out_dir: PathBuf,
    pub(crate) keep_going: bool,
    pub(crate) dump_sources: bool,
    pub(crate) selftest: bool,
    pub(crate) verify_worker: bool,
    pub(crate) verify_observer: bool,
    pub(crate) verify_generator: bool,
    pub(crate) verify_semantic: bool,
    pub(crate) verify_seed_windows: bool,
    pub(crate) census_seeds: Vec<u64>,
}

impl Config {
    fn from_args() -> Config {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args
            .iter()
            .any(|arg| matches!(arg.as_str(), "-h" | "--help"))
        {
            print_help();
            std::process::exit(0);
        }
        Self::from_iter(args).unwrap_or_else(|detail| {
            eprintln!("fuzz: {detail}");
            std::process::exit(2)
        })
    }

    fn from_iter(args: impl IntoIterator<Item = String>) -> Result<Config, String> {
        let mut cfg = Config {
            seed: 0,
            seed_set: false,
            count: 5000,
            batch: 1000,
            javac: std::env::var("JAVAC").unwrap_or_else(|_| "javac".to_string()),
            out_dir: PathBuf::from("fuzz-out"),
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
        let mut positional = 0;
        let mut args = args.into_iter();
        while let Some(a) = args.next() {
            match a.as_str() {
                "--seed" => {
                    cfg.seed = args
                        .next()
                        .ok_or_else(|| "--seed needs a u64".to_string())?
                        .parse()
                        .map_err(|_| "--seed needs a u64".to_string())?;
                    cfg.seed_set = true;
                }
                "--count" => {
                    cfg.count = args
                        .next()
                        .ok_or_else(|| "--count needs a positive u64".to_string())?
                        .parse()
                        .map_err(|_| "--count needs a positive u64".to_string())?
                }
                "--batch" => {
                    cfg.batch = args
                        .next()
                        .ok_or_else(|| "--batch needs a positive u64".to_string())?
                        .parse()
                        .map_err(|_| "--batch needs a positive u64".to_string())?
                }
                "--out-dir" => {
                    cfg.out_dir = PathBuf::from(
                        args.next()
                            .ok_or_else(|| "--out-dir needs a path".to_string())?,
                    )
                }
                "--javac" => {
                    cfg.javac = args
                        .next()
                        .ok_or_else(|| "--javac needs a path".to_string())?
                }
                "--keep-going" => cfg.keep_going = true,
                "--dump-sources" => cfg.dump_sources = true,
                "--selftest" => cfg.selftest = true,
                "--verify-worker" => cfg.verify_worker = true,
                "--verify-observer" => cfg.verify_observer = true,
                "--verify-generator" => cfg.verify_generator = true,
                "--verify-semantic" => cfg.verify_semantic = true,
                "--verify-seed-windows" => cfg.verify_seed_windows = true,
                "--census-seed" => cfg.census_seeds.push(
                    args.next()
                        .ok_or_else(|| "--census-seed needs a u64".to_string())?
                        .parse()
                        .map_err(|_| "--census-seed needs a u64".to_string())?,
                ),
                s if s.starts_with('-') => {
                    return Err(format!("unknown flag {s}"));
                }
                s => {
                    let v: u64 = s.parse().map_err(|_| format!("bad positional {s}"))?;
                    if positional == 0 {
                        cfg.seed = v;
                        cfg.seed_set = true;
                    } else if positional == 1 {
                        cfg.count = v;
                    } else {
                        return Err(format!("unexpected positional {s}"));
                    }
                    positional += 1;
                }
            }
        }
        if cfg.count == 0 {
            return Err("count must be positive".to_string());
        }
        if cfg.batch == 0 {
            return Err("batch must be positive".to_string());
        }
        let operation_modes = u8::from(cfg.dump_sources)
            + u8::from(cfg.selftest)
            + u8::from(cfg.verify_worker)
            + u8::from(cfg.verify_observer)
            + u8::from(cfg.verify_generator)
            + u8::from(cfg.verify_semantic)
            + u8::from(cfg.verify_seed_windows);
        if operation_modes > 1 {
            return Err("fuzzer operation modes are mutually exclusive".to_string());
        }
        if cfg.verify_generator || cfg.verify_semantic {
            cfg.keep_going = true;
        }
        if cfg.verify_semantic {
            cfg.seed = 0;
            cfg.seed_set = true;
            cfg.count = 0;
        }
        if cfg.verify_seed_windows && cfg.census_seeds.len() < 2 {
            return Err(
                "--verify-seed-windows needs at least two --census-seed values".to_string(),
            );
        }
        if !cfg.verify_seed_windows && !cfg.census_seeds.is_empty() {
            return Err("--census-seed requires --verify-seed-windows".to_string());
        }
        Ok(cfg)
    }
}

fn print_help() {
    println!(
        "usage: fuzz [<seed>] [<count>] [--seed N] [--count N] [--batch N] \
         [--keep-going] [--out-dir DIR] [--dump-sources] \
         [--selftest] [--verify-worker] [--verify-observer] [--verify-generator] \
         [--verify-semantic] \
         [--verify-seed-windows --census-seed N ...] \
         [--javac PATH]\n\
         \n  <seed> / --seed  pin the seed; OMIT for a fresh random seed each run\
         \n                   (printed so a finding reproduces with `make fuzz SEED=<n>`)\
         \n  --batch N        outer generated batch size; case policies partition each batch\
         \n                   into one or more javac tasks\
         \n  --keep-going     don't stop at the first finding; enumerate distinct ones\
         \n  --selftest       run outcome capture, round-trip determinism/observer,\
         \n                   and javac task-isolation checks\
         \n  --verify-worker  prove the in-memory javac worker agrees with the javac CLI on\
         \n                   acceptance and emitted classes over <count> generated programs\
         \n  --verify-observer exercise return, throw, invalid-class, difference, and timeout paths\
         \n  --verify-generator require the fixed random corpus and feature coverage\
         \n  --verify-semantic require both witnesses for every semantic interaction key\
         \n  --verify-seed-windows reject overlapping <count>-case census seed windows"
    );
}

fn main() {
    // Candidate panics are captured and reported with their payload as compiler
    // findings; suppress the hook's duplicate panic report.
    std::panic::set_hook(Box::new(|_| {}));
    let mut cfg = Config::from_args();

    if cfg.dump_sources {
        dump_sources(&cfg);
        return;
    }
    if cfg.selftest {
        std::process::exit(run_selftests(&cfg));
    }
    if cfg.verify_observer {
        std::process::exit(verify::verify_observer(&cfg));
    }
    if cfg.verify_seed_windows {
        match generate::verify_seed_windows(&cfg.census_seeds, cfg.count) {
            Ok(()) => {
                println!(
                    "census seed windows: {} seeds x {} cases are disjoint",
                    cfg.census_seeds.len(),
                    cfg.count
                );
                return;
            }
            Err(detail) => {
                eprintln!("fuzz: census seed windows overlap: {detail}");
                std::process::exit(1);
            }
        }
    }

    // Randomize only after deterministic dump/selftest modes have taken the fixed
    // default, and before worker verification.
    if !cfg.seed_set {
        cfg.seed = run::random_seed();
    }

    if cfg.verify_worker {
        std::process::exit(verify::verify_worker(&cfg));
    }

    run::run(&cfg);
}

fn run_selftests(cfg: &Config) -> i32 {
    let (status, messages) = run_selftests_with(
        oracle::selftest_outcome_capture,
        || verify::selftest_roundtrip(cfg),
        || verify::verify_task_isolation(cfg),
    );
    for message in messages {
        println!("{message}");
    }
    status
}

fn run_selftests_with(
    outcome_capture: impl FnOnce() -> Result<(), String>,
    roundtrip: impl FnOnce() -> Result<(), String>,
    isolation: impl FnOnce() -> Result<(), String>,
) -> (i32, Vec<String>) {
    let outcome = run_one_selftest("outcome-capture self-test", outcome_capture);
    let roundtrip = run_one_selftest("round-trip self-test", roundtrip);
    let isolation = run_one_selftest("javac task-isolation self-test", isolation);
    let status = if outcome.0 && roundtrip.0 && isolation.0 {
        0
    } else {
        1
    };
    (status, vec![outcome.1, roundtrip.1, isolation.1])
}

fn run_one_selftest(name: &str, test: impl FnOnce() -> Result<(), String>) -> (bool, String) {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(test)) {
        Ok(Ok(())) => (true, format!("{name}: pass")),
        Ok(Err(detail)) => (false, format!("{name}: {detail}")),
        Err(payload) => (
            false,
            format!("{name}: panic: {}", panic_payload(payload.as_ref())),
        ),
    }
}

fn panic_payload(payload: &(dyn std::any::Any + Send)) -> &str {
    if let Some(detail) = payload.downcast_ref::<&str>() {
        detail
    } else if let Some(detail) = payload.downcast_ref::<String>() {
        detail.as_str()
    } else {
        "non-string panic payload"
    }
}

/// Print each generated source with no compiler interaction.
fn dump_sources(cfg: &Config) {
    let mut g = Gen {
        rng: Rng::new(cfg.seed),
    };
    for k in 0..cfg.count {
        let prog = g.gen_prog(k);
        if let Err(error) = validate::validate(&prog) {
            eprintln!("fuzz: generator model validation failure at case {k}: {error}");
            std::process::exit(2);
        }
        println!("// ===== {} =====", prog.name.class);
        print!("{}", render(&prog));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{Config, run_selftests_with};

    fn parse(args: &[&str]) -> Result<Config, String> {
        Config::from_iter(args.iter().map(|arg| (*arg).to_string()))
    }

    #[test]
    fn numeric_controls_are_positive_and_operation_modes_are_exclusive() {
        assert!(parse(&["--count", "0"]).is_err());
        assert!(parse(&["--batch", "0"]).is_err());
        assert!(parse(&["--jobs", "1"]).is_err());
        assert!(parse(&["--count", "bad"]).is_err());
        assert!(parse(&["--batch", "bad"]).is_err());
        assert!(parse(&["--count"]).is_err());
        assert!(parse(&["--verify-worker", "--verify-generator"]).is_err());
        assert!(parse(&["--verify-generator", "--verify-semantic"]).is_err());
        assert!(parse(&["--verify-observer", "--verify-generator"]).is_err());
        assert!(parse(&["--selftest", "--verify-generator"]).is_err());
        assert!(parse(&["--verify-seed-windows"]).is_err());
        assert!(parse(&["--census-seed", "1"]).is_err());
        assert!(
            parse(&[
                "--verify-seed-windows",
                "--census-seed",
                "1",
                "--census-seed",
                "2",
            ])
            .is_ok()
        );
        let cfg = parse(&["--seed", "7", "--count", "11", "--batch", "3"]).unwrap();
        assert_eq!((cfg.seed, cfg.count, cfg.batch), (7, 11, 3));
    }

    #[test]
    fn generator_verification_always_visits_the_complete_corpus() {
        let cfg = parse(&["--verify-generator"]).unwrap();
        assert!(cfg.verify_generator);
        assert!(!cfg.verify_semantic);
        assert!(cfg.keep_going);

        let cfg = parse(&["--verify-semantic"]).unwrap();
        assert!(!cfg.verify_generator);
        assert!(cfg.verify_semantic);
        assert!(cfg.keep_going);
        assert_eq!((cfg.seed, cfg.count), (0, 0));
    }

    #[test]
    fn all_selftests_must_run_and_pass() {
        let roundtrip_ran = Cell::new(false);
        let isolation_ran = Cell::new(false);
        let (status, _) = run_selftests_with(
            || Ok(()),
            || {
                roundtrip_ran.set(true);
                Ok(())
            },
            || {
                isolation_ran.set(true);
                Ok(())
            },
        );
        assert_eq!(status, 0);
        assert!(roundtrip_ran.get());
        assert!(isolation_ran.get());

        let roundtrip_ran = Cell::new(false);
        let isolation_ran = Cell::new(false);
        let (status, _) = run_selftests_with(
            || Err("outcome failed".to_string()),
            || {
                roundtrip_ran.set(true);
                Ok(())
            },
            || {
                isolation_ran.set(true);
                Ok(())
            },
        );
        assert_eq!(status, 1);
        assert!(roundtrip_ran.get());
        assert!(isolation_ran.get());

        let isolation_ran = Cell::new(false);
        let (status, _) = run_selftests_with(
            || Ok(()),
            || Err("roundtrip failed".to_string()),
            || {
                isolation_ran.set(true);
                Ok(())
            },
        );
        assert_eq!(status, 1);
        assert!(isolation_ran.get());

        assert_eq!(
            run_selftests_with(|| Ok(()), || Ok(()), || Err("isolation failed".to_string())).0,
            1
        );
    }

    #[test]
    fn selftest_panics_are_independent_and_preserve_payloads() {
        let roundtrip_ran = Cell::new(false);
        let isolation_ran = Cell::new(false);
        let (status, messages) = run_selftests_with(
            || panic!("borrowed panic"),
            || {
                roundtrip_ran.set(true);
                Ok(())
            },
            || {
                isolation_ran.set(true);
                Ok(())
            },
        );
        assert_eq!(status, 1);
        assert!(roundtrip_ran.get());
        assert!(isolation_ran.get());
        assert!(messages[0].contains("borrowed panic"));

        let isolation_ran = Cell::new(false);
        let (status, messages) = run_selftests_with(
            || Ok(()),
            || std::panic::panic_any(String::from("owned panic")),
            || {
                isolation_ran.set(true);
                Ok(())
            },
        );
        assert_eq!(status, 1);
        assert!(isolation_ran.get());
        assert!(messages[1].contains("owned panic"));

        let (status, messages) = run_selftests_with(
            || Ok(()),
            || Ok(()),
            || std::panic::panic_any(String::from("isolation panic")),
        );
        assert_eq!(status, 1);
        assert!(messages[2].contains("isolation panic"));

        let (status, messages) =
            run_selftests_with(|| std::panic::panic_any(7u32), || Ok(()), || Ok(()));
        assert_eq!(status, 1);
        assert!(messages[0].contains("non-string panic payload"));
    }
}
