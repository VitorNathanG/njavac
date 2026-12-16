use crate::Config;
use crate::generate::{Gen, Rng};
use crate::javac::{JavacOutcome, derive_java, run_javac_one};
use crate::oracle::{NjavacOutcome, njavac_compile};
use crate::render::render;
use crate::validate::validate;
use njavac_observe::{ObserveWorker, observer_src_path};

use super::OwnedTempRoot;

/// Exercise one deterministic round-trip on case 0: validate and render an
/// ordinary program, compile with `javac` and twice with `njavac` (checking
/// candidate byte determinism), and confirm conclusive observer parity.
pub(crate) fn selftest_roundtrip(cfg: &Config) -> Result<(), String> {
    let temp = OwnedTempRoot::create("selftest")?;
    let mut generator = Gen {
        rng: Rng::new(cfg.seed),
    };
    let prog = generator.gen_ordinary_prog(0);
    validate(&prog).map_err(|error| format!("generator model validation failure: {error}"))?;
    let source = render(&prog);

    let out = temp.path().join("out");
    std::fs::create_dir(&out)
        .map_err(|error| format!("cannot create {}: {error}", out.display()))?;
    let src_file = temp.path().join(&prog.name.java_file);
    std::fs::write(&src_file, &source).map_err(|error| {
        format!(
            "cannot write selftest source {}: {error}",
            src_file.display()
        )
    })?;
    match run_javac_one(&cfg.javac, &out, &src_file) {
        JavacOutcome::Accepted(()) => {}
        JavacOutcome::Rejected(()) => {
            return Err(format!(
                "reference javac rejected deterministic selftest case {}",
                prog.name.class
            ));
        }
        JavacOutcome::InfrastructureFailure { error, .. } => return Err(error.to_string()),
    }
    let class_path = out.join(format!("{}.class", prog.name.class));
    let reference = std::fs::read(&class_path).map_err(|error| {
        format!(
            "accepted selftest javac task did not yield readable {}: {error}",
            class_path.display()
        )
    })?;

    let first_candidate = require_njavac_accepted(
        njavac_compile(&source, &prog.name.source_arg),
        &prog.name.source_arg,
    )?;
    let second_candidate = require_njavac_accepted(
        njavac_compile(&source, &prog.name.source_arg),
        &prog.name.source_arg,
    )?;
    if second_candidate != first_candidate {
        return Err(format!(
            "recompiling {} did not reproduce candidate bytes",
            prog.name.class
        ));
    }

    let mut observer = ObserveWorker::spawn(&derive_java(&cfg.javac), &observer_src_path())
        .map_err(|error| format!("observer infrastructure: {error}"))?;
    let observations = observer
        .observe_pair(&prog.name.class, &reference, &second_candidate)
        .map_err(|error| format!("observe {}: {error}", src_file.display()))?;
    if !observations.is_conclusive_match() {
        return Err(format!(
            "reference and candidate observations did not match for {}: {observations:?}",
            prog.name.class
        ));
    }
    Ok(())
}

fn require_njavac_accepted(outcome: NjavacOutcome, source_arg: &str) -> Result<Vec<u8>, String> {
    match outcome {
        NjavacOutcome::Accepted(bytes) => Ok(bytes),
        NjavacOutcome::Unsupported(diagnostic) => Err(format!(
            "candidate returned unsupported diagnostic for {source_arg}: {diagnostic:?}"
        )),
        NjavacOutcome::SyntaxError(diagnostic) => Err(format!(
            "candidate returned syntax diagnostic for {source_arg}: {diagnostic:?}"
        )),
        NjavacOutcome::InternalPanic(detail) => {
            Err(format!("candidate panicked on {source_arg}: {detail}"))
        }
    }
}
