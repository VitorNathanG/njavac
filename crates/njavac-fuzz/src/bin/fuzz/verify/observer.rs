use crate::Config;
use crate::javac::{JavacOutcome, JavacWorker, derive_java, worker_src_path};
use crate::signature::behavior_signature;
use njavac_observe::{ObserveWorker, Termination, observer_src_path};

/// Exercise the observer's semantic comparison and lifecycle boundaries with
/// reference-javac classes, including a timeout followed by a successful restart.
pub(crate) fn verify_observer(cfg: &Config) -> i32 {
    match verify_observer_inner(cfg) {
        Ok(()) => 0,
        Err(detail) => {
            eprintln!("verify-observer: infrastructure failure: {detail}");
            2
        }
    }
}

fn verify_observer_inner(cfg: &Config) -> Result<(), String> {
    const NAME: &str = "FuzzObserveProbe";

    let java = derive_java(&cfg.javac);
    let javac_src = worker_src_path();
    let observer_src = observer_src_path();
    let mut javac = JavacWorker::spawn(&java, &javac_src).map_err(|error| error.to_string())?;
    let mut observer =
        ObserveWorker::spawn(&java, &observer_src).map_err(|error| error.to_string())?;

    let reference = compile_probe(&mut javac, NAME, "System.out.println(\"reference\");")?;
    let candidate = compile_probe(&mut javac, NAME, "System.out.println(\"candidate\");")?;
    let same = observer
        .observe_pair(NAME, &reference, &reference)
        .map_err(|error| error.to_string())?;
    assert_eq!(
        same.reference, same.candidate,
        "observer disagreed on identical classes"
    );
    assert!(same.is_conclusive_match());
    assert_eq!(same.reference.termination, Termination::Returned);
    assert_eq!(same.reference.stdout.prefix, b"reference\n");
    assert_eq!(same.reference.stdout.total_length, 10);
    assert!(!same.reference.stdout.truncated);

    let different = observer
        .observe_pair(NAME, &reference, &candidate)
        .map_err(|error| error.to_string())?;
    assert_ne!(
        different.reference, different.candidate,
        "observer missed stdout divergence"
    );
    assert!(!different.is_conclusive_match());

    let mut invalid = candidate.clone();
    invalid[0] ^= 0xff;
    let invalid_pair = observer
        .observe_pair(NAME, &reference, &invalid)
        .map_err(|error| error.to_string())?;
    assert_eq!(invalid_pair.reference.termination, Termination::Returned);
    assert_eq!(invalid_pair.candidate.termination, Termination::LoadFailed);
    assert!(!invalid_pair.is_conclusive_match());

    let throwing = compile_probe(
        &mut javac,
        NAME,
        "throw new ArithmeticException(\"probe\");",
    )?;
    let throws = observer
        .observe_pair(NAME, &throwing, &throwing)
        .map_err(|error| error.to_string())?;
    assert_eq!(throws.reference, throws.candidate);
    assert_eq!(throws.reference.termination, Termination::Threw);
    assert!(throws.is_conclusive_match());

    let looping = compile_probe(&mut javac, NAME, "while (true) {}")?;
    let timeout = observer
        .observe_pair(NAME, &looping, &looping)
        .map_err(|error| error.to_string())?;
    assert_eq!(timeout.reference.termination, Termination::TimedOut);
    assert_eq!(timeout.candidate.termination, Termination::TimedOut);
    assert!(!timeout.is_conclusive_match());

    let reference_timeout = observer
        .observe_pair(NAME, &looping, &reference)
        .map_err(|error| error.to_string())?;
    assert_eq!(
        reference_timeout.reference.termination,
        Termination::TimedOut
    );
    assert_eq!(
        reference_timeout.candidate.termination,
        Termination::Returned
    );
    assert!(!reference_timeout.is_conclusive_match());

    let candidate_timeout = observer
        .observe_pair(NAME, &reference, &looping)
        .map_err(|error| error.to_string())?;
    assert_eq!(
        candidate_timeout.reference.termination,
        Termination::Returned
    );
    assert_eq!(
        candidate_timeout.candidate.termination,
        Termination::TimedOut
    );
    assert!(!candidate_timeout.is_conclusive_match());

    let restarted = observer
        .observe_pair(NAME, &reference, &reference)
        .map_err(|error| error.to_string())?;
    assert_eq!(
        restarted.reference, restarted.candidate,
        "observer failed after timeout restart"
    );

    let truncated_a = compile_probe(
        &mut javac,
        NAME,
        "byte[] out = new byte[1048577]; out[1048576] = 1; System.out.write(out, 0, out.length);",
    )?;
    let truncated_b = compile_probe(
        &mut javac,
        NAME,
        "byte[] out = new byte[1048577]; out[1048576] = 2; System.out.write(out, 0, out.length);",
    )?;
    let truncated = observer
        .observe_pair(NAME, &truncated_a, &truncated_b)
        .map_err(|error| error.to_string())?;
    assert_eq!(truncated.reference.stdout.prefix.len(), 1 << 20);
    assert_eq!(
        truncated.reference.stdout.prefix,
        truncated.candidate.stdout.prefix
    );
    assert_eq!(truncated.reference.stdout.total_length, 1_048_577);
    assert!(truncated.reference.stdout.truncated);
    assert!(truncated.candidate.stdout.truncated);
    assert_ne!(
        truncated.reference.stdout.sha256,
        truncated.candidate.stdout.sha256
    );
    assert_ne!(truncated.reference, truncated.candidate);
    assert!(!truncated.is_conclusive_match());
    assert!(behavior_signature(&truncated).starts_with("stdout+truncation@sha256:"));

    println!(
        "verify-observer done: return/difference/load-failure/throw/timeout/restart/digest/truncation all pass"
    );
    Ok(())
}

fn compile_probe(worker: &mut JavacWorker, name: &str, body: &str) -> Result<Vec<u8>, String> {
    let source =
        format!("public class {name} {{ public static void main(String[] args) {{ {body} }} }}");
    let classes = match worker.compile_batch(&[(name, &source)]) {
        JavacOutcome::Accepted(classes) => classes,
        JavacOutcome::Rejected(_) => return Err("observer probe was rejected by javac".to_string()),
        JavacOutcome::InfrastructureFailure { error, .. } => return Err(error.to_string()),
    };
    if classes.len() != 1 {
        return Err(format!(
            "observer probe javac emitted {} classes, expected one",
            classes.len()
        ));
    }
    classes
        .get(name)
        .cloned()
        .ok_or_else(|| format!("observer probe javac omitted class {name}"))
}
