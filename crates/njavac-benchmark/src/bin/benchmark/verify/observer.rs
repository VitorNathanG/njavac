use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use njavac_observe::Termination;

use super::class_sets::verify_class_sets;
use super::{
    compile_reference, find_main_code, parse_constant_pool, parse_main_code_attrs, read_u16,
    read_u32, skip, skip_attrs,
};
use crate::Config;
use crate::correctness::{LazyObserver, OwnedTempRoot, run_chunked};

pub(super) const SELF_TEST_TIMEOUT_MS: u64 = 1000;
const REF_NAME: &str = "ObserveRef";
const THROW_NAME: &str = "ObserveThrow";
const LOOP_NAME: &str = "ObserveLoop";
const TRUNC_NAME: &str = "ObserveTrunc";
const STRUCT_NAME: &str = "ObserveStruct";
const TABLE_NAME: &str = "ObserveTable";
const LOOKUP_NAME: &str = "ObserveLookup";
const MAIN_NON_VOID_NAME: &str = "ObserveMainNonVoid";
const MAIN_MISSING_NAME: &str = "ObserveMainMissing";
const MAIN_PKG_NAME: &str = "ObserveMainPkg";
const MAIN_INST_NAME: &str = "ObserveMainInst";
const MAIN_VARARGS_NAME: &str = "ObserveMainVarargs";
const CLINIT_SHAPE_NAME: &str = "ObserveClinitShape";
const MEMBERS_NAME: &str = "ObserveMembers";
const CLAUSE_NAME: &str = "ObserveClause";
const OVERLOAD_MAIN_NAME: &str = "ObserveOverloadMain";
const DIRECT_EIIE_NAME: &str = "ObserveDirectEiie";
const CLINIT_MISMATCH_NAME: &str = "ObserveClinitMismatch";
const CLINIT_VS_MAIN_NAME: &str = "ObserveClinitVsMain";
const CLINIT_VS_RETURN_NAME: &str = "ObserveClinitVsReturn";
const CLINIT_SOF_NAME: &str = "ObserveClinitSof";
const CLINIT_LINKAGE_NAME: &str = "ObserveClinitLinkage";
const JVM_NPE_NORM_NAME: &str = "ObserveJvmNpeNorm";
const HEAP_LIMIT_NAME: &str = "ObserveHeapLimit";
/// Shares its name with the observer's own class, which must not hide its frames.
const TRACE_LINES_NAME: &str = "Observe";
const ACCESSOR_NAME: &str = "Accessor";

#[derive(Clone, Copy)]
enum ObserverTrack {
    Core,
    DualTimeout,
    PairTimeouts,
    CandAndRetry,
    ClassSets,
}

/// Exercise the reference compilation, pair and standalone candidate-only
/// comparison, structural verification, and lifecycle boundaries of the
/// observer, including timeout restart.
pub(crate) fn verify_observer(
    cfg: &Config,
    verbose: bool,
    max_workers: usize,
) -> Result<String, String> {
    let java = cfg
        .java
        .as_deref()
        .ok_or_else(|| "reference JVM path was not resolved".to_string())?;
    let temp = OwnedTempRoot::new("observer")?;

    let ref_src = probe_source(REF_NAME, "System.out.println(\"reference\");");
    let cand_src = probe_source(REF_NAME, "System.out.println(\"candidate\");");
    let throw_src = probe_source(THROW_NAME, "throw new ArithmeticException(\"probe\");");
    let loop_src = probe_source(LOOP_NAME, "while (true) {}");
    let loop_return_src = probe_source(LOOP_NAME, "System.out.println(\"reference\");");
    let trunc_a_src = probe_source(
        TRUNC_NAME,
        "byte[] out = new byte[1048577]; out[1048576] = 1; System.out.write(out, 0, out.length);",
    );
    let trunc_b_src = probe_source(
        TRUNC_NAME,
        "byte[] out = new byte[1048577]; out[1048576] = 2; System.out.write(out, 0, out.length);",
    );
    let struct_src = probe_source(STRUCT_NAME, "int x = args.length; if (x > 0) { x = 2; }");
    let table_src = probe_source(
        TABLE_NAME,
        "int x = 2147483647; switch (x) { \
         case 2147483640: System.out.println(0); break; \
         case 2147483641: System.out.println(1); break; \
         case 2147483642: System.out.println(2); break; \
         case 2147483643: System.out.println(3); break; \
         case 2147483644: System.out.println(4); break; \
         case 2147483645: System.out.println(5); break; \
         case 2147483646: System.out.println(6); break; \
         case 2147483647: System.out.println(7); break; }",
    );
    let lookup_src = probe_source(
        LOOKUP_NAME,
        "int x = 1000; switch (x) { \
         case 0: System.out.println(0); break; \
         case 1000: System.out.println(1); break; }",
    );
    let main_non_void_src = format!(
        "public class {MAIN_NON_VOID_NAME} {{ public static int main(String[] args) {{ return 0; }} }}"
    );
    let main_missing_src =
        format!("public class {MAIN_MISSING_NAME} {{ public static void main(int x) {{}} }}");
    let main_pkg_src =
        format!("public class {MAIN_PKG_NAME} {{ static void main(String[] args) {{}} }}");
    let main_inst_src =
        format!("public class {MAIN_INST_NAME} {{ public void main(String[] args) {{}} }}");
    let main_varargs_src = format!(
        "public class {MAIN_VARARGS_NAME} {{ public static void main(String... args) {{}} }}"
    );
    let clinit_shape_src = format!(
        "public class {CLINIT_SHAPE_NAME} {{ static int x = 1; public static void main(String[] args) {{ System.out.println(x); }} }}"
    );
    let members_src = members_source("void m(int x) {}");
    let members_missing_src = members_source("");
    let clause_source = |clause: &str| {
        format!(
            "public class {CLAUSE_NAME} {{ void m() throws {clause} {{}} \
             public static void main(String[] args) {{}} }}"
        )
    };
    let clause_src = clause_source("Error, RuntimeException");
    let clause_swapped_src = clause_source("RuntimeException, Error");
    let overload_main_src = format!(
        "public class {OVERLOAD_MAIN_NAME} {{ static void main(int x) {{}} public static final void main(String[] args) {{ System.out.println(1); }} }}"
    );
    let direct_eiie_src = probe_source(
        DIRECT_EIIE_NAME,
        "throw new ExceptionInInitializerError(\"direct\");",
    );
    let clinit_mismatch_a_src = format!(
        "public class {CLINIT_MISMATCH_NAME} {{ static {{ int x = 1 / 0; }} public static void main(String[] args) {{}} }}"
    );
    let clinit_mismatch_b_src = format!(
        "public class {CLINIT_MISMATCH_NAME} {{ static {{ if (true) throw new NullPointerException(\"probe\"); }} public static void main(String[] args) {{}} }}"
    );
    let clinit_vs_main_a_src = format!(
        "public class {CLINIT_VS_MAIN_NAME} {{ static {{ int x = 1 / 0; }} public static void main(String[] args) {{}} }}"
    );
    let clinit_vs_main_b_src = format!(
        "public class {CLINIT_VS_MAIN_NAME} {{ public static void main(String[] args) {{ int x = 1 / 0; }} }}"
    );
    let clinit_vs_return_a_src = format!(
        "public class {CLINIT_VS_RETURN_NAME} {{ static {{ int x = 1 / 0; }} public static void main(String[] args) {{}} }}"
    );
    let clinit_vs_return_b_src = format!(
        "public class {CLINIT_VS_RETURN_NAME} {{ public static void main(String[] args) {{}} }}"
    );
    let clinit_sof_src = format!(
        "public class {CLINIT_SOF_NAME} {{ static int f() {{ return f(); }} static int x = f(); public static void main(String[] args) {{}} }}"
    );
    let clinit_linkage_src = format!(
        "public class {CLINIT_LINKAGE_NAME} {{ static {{ if (true) throw new NoClassDefFoundError(\"missing\"); }} public static void main(String[] args) {{}} }}"
    );
    let jvm_npe_a_src = probe_source(JVM_NPE_NORM_NAME, "String s = null; int h = s.hashCode();");
    let jvm_npe_b_src = probe_source(
        JVM_NPE_NORM_NAME,
        "int pad = 0; String t = null; int len = t.length();",
    );
    let jvm_npe_explicit_src = probe_source(
        JVM_NPE_NORM_NAME,
        "if (true) throw new NullPointerException(\"probe\");",
    );

    let heap_limit_src = probe_source(HEAP_LIMIT_NAME, "int[] x = new int[2147483647];");
    let trace_src = trace_lines_source("fail();\n\n", "return 1 / 0;\n");
    let trace_throw_src = trace_lines_source("fail();\n\n", "\nreturn 1 / 0;\n");
    let trace_call_src = trace_lines_source("\nfail();\n", "return 1 / 0;\n");

    let accessor_src = accessor_source("", "Accessor.super", "");
    let accessor_moved_src = accessor_source("\n", "Accessor.super", "");
    let accessor_missing_src = accessor_source("", "super", "");
    let accessor_beside_src = accessor_source("", "Accessor.super", "static void access$7() {}");

    let mut compiler = LazyObserver::new(java, cfg.observer.as_path());
    let batch_a = compile_probes(
        &mut compiler,
        temp.path(),
        &[
            (REF_NAME, &ref_src),
            (THROW_NAME, &throw_src),
            (LOOP_NAME, &loop_src),
            (TRUNC_NAME, &trunc_a_src),
            (STRUCT_NAME, &struct_src),
            (TABLE_NAME, &table_src),
            (LOOKUP_NAME, &lookup_src),
            (MAIN_NON_VOID_NAME, &main_non_void_src),
            (MAIN_MISSING_NAME, &main_missing_src),
            (MAIN_PKG_NAME, &main_pkg_src),
            (MAIN_INST_NAME, &main_inst_src),
            (MAIN_VARARGS_NAME, &main_varargs_src),
            (CLINIT_SHAPE_NAME, &clinit_shape_src),
            (MEMBERS_NAME, &members_src),
            (CLAUSE_NAME, &clause_src),
            (OVERLOAD_MAIN_NAME, &overload_main_src),
            (DIRECT_EIIE_NAME, &direct_eiie_src),
            (CLINIT_MISMATCH_NAME, &clinit_mismatch_a_src),
            (CLINIT_VS_MAIN_NAME, &clinit_vs_main_a_src),
            (CLINIT_VS_RETURN_NAME, &clinit_vs_return_a_src),
            (CLINIT_SOF_NAME, &clinit_sof_src),
            (CLINIT_LINKAGE_NAME, &clinit_linkage_src),
            (JVM_NPE_NORM_NAME, &jvm_npe_a_src),
            (HEAP_LIMIT_NAME, &heap_limit_src),
            (TRACE_LINES_NAME, &trace_src),
            (ACCESSOR_NAME, &accessor_src),
        ],
    )?;
    let batch_b = compile_probes(
        &mut compiler,
        temp.path(),
        &[
            (REF_NAME, &cand_src),
            (LOOP_NAME, &loop_return_src),
            (TRUNC_NAME, &trunc_b_src),
            (MEMBERS_NAME, &members_missing_src),
            (CLAUSE_NAME, &clause_swapped_src),
            (CLINIT_MISMATCH_NAME, &clinit_mismatch_b_src),
            (CLINIT_VS_MAIN_NAME, &clinit_vs_main_b_src),
            (CLINIT_VS_RETURN_NAME, &clinit_vs_return_b_src),
            (JVM_NPE_NORM_NAME, &jvm_npe_b_src),
            (TRACE_LINES_NAME, &trace_throw_src),
            (ACCESSOR_NAME, &accessor_moved_src),
        ],
    )?;
    let batch_c = compile_probes(
        &mut compiler,
        temp.path(),
        &[
            (JVM_NPE_NORM_NAME, &jvm_npe_explicit_src),
            (TRACE_LINES_NAME, &trace_call_src),
            (ACCESSOR_NAME, &accessor_missing_src),
        ],
    )?;
    let batch_d = compile_probes(
        &mut compiler,
        temp.path(),
        &[(ACCESSOR_NAME, &accessor_beside_src)],
    )?;
    drop(compiler);

    let probes = CoreProbes {
        reference: &batch_a[REF_NAME],
        candidate: &batch_b[REF_NAME],
        throwing: &batch_a[THROW_NAME],
        truncated_a: &batch_a[TRUNC_NAME],
        truncated_b: &batch_b[TRUNC_NAME],
        struct_base: &batch_a[STRUCT_NAME],
        table_base: &batch_a[TABLE_NAME],
        lookup_base: &batch_a[LOOKUP_NAME],
        main_non_void: &batch_a[MAIN_NON_VOID_NAME],
        main_missing: &batch_a[MAIN_MISSING_NAME],
        main_pkg: &batch_a[MAIN_PKG_NAME],
        main_inst: &batch_a[MAIN_INST_NAME],
        main_varargs: &batch_a[MAIN_VARARGS_NAME],
        clinit_shape: &batch_a[CLINIT_SHAPE_NAME],
        members: &batch_a[MEMBERS_NAME],
        members_missing: &batch_b[MEMBERS_NAME],
        clause: &batch_a[CLAUSE_NAME],
        clause_swapped: &batch_b[CLAUSE_NAME],
        overload_main: &batch_a[OVERLOAD_MAIN_NAME],
        direct_eiie: &batch_a[DIRECT_EIIE_NAME],
        clinit_mismatch_a: &batch_a[CLINIT_MISMATCH_NAME],
        clinit_mismatch_b: &batch_b[CLINIT_MISMATCH_NAME],
        clinit_vs_main_a: &batch_a[CLINIT_VS_MAIN_NAME],
        clinit_vs_main_b: &batch_b[CLINIT_VS_MAIN_NAME],
        clinit_vs_return_a: &batch_a[CLINIT_VS_RETURN_NAME],
        clinit_vs_return_b: &batch_b[CLINIT_VS_RETURN_NAME],
        clinit_sof: &batch_a[CLINIT_SOF_NAME],
        clinit_linkage: &batch_a[CLINIT_LINKAGE_NAME],
        jvm_npe_a: &batch_a[JVM_NPE_NORM_NAME],
        jvm_npe_b: &batch_b[JVM_NPE_NORM_NAME],
        jvm_npe_explicit: &batch_c[JVM_NPE_NORM_NAME],
        heap_limit: &batch_a[HEAP_LIMIT_NAME],
        trace: &batch_a[TRACE_LINES_NAME],
        trace_throw_moved: &batch_b[TRACE_LINES_NAME],
        trace_call_moved: &batch_c[TRACE_LINES_NAME],
        accessor: &batch_a[ACCESSOR_NAME],
        accessor_moved: &batch_b[ACCESSOR_NAME],
        accessor_missing: &batch_c[ACCESSOR_NAME],
        accessor_beside: &batch_d[ACCESSOR_NAME],
    };
    let looping = &batch_a[LOOP_NAME];
    let loop_return = &batch_b[LOOP_NAME];
    let loop_major_68 = mutate_major_version(loop_return, 68)?;
    let observer_path = cfg.observer.as_path();

    let tracks = [
        ObserverTrack::Core,
        ObserverTrack::DualTimeout,
        ObserverTrack::PairTimeouts,
        ObserverTrack::CandAndRetry,
        ObserverTrack::ClassSets,
    ];
    run_chunked(
        max_workers,
        &tracks,
        || (),
        |_, &track| match track {
            ObserverTrack::Core => {
                verify_invalid_timeout_rejected(java, observer_path)?;
                let mut observer = LazyObserver::new(java, observer_path);
                verify_core_and_structural(&mut observer, &probes)
            }
            ObserverTrack::DualTimeout => {
                let mut observer =
                    LazyObserver::with_timeout(java, observer_path, SELF_TEST_TIMEOUT_MS);
                let timeout = observer.observe_class_pair(LOOP_NAME, looping, looping)?;
                require(
                    timeout.reference.termination == Termination::TimedOut
                        && timeout.candidate.termination == Termination::TimedOut,
                    || {
                        format!(
                            "dual timeout probe unexpected result: ref={:?}, cand={:?}",
                            timeout.reference, timeout.candidate
                        )
                    },
                )?;
                require(!timeout.is_conclusive_match(), || {
                    "dual timeout probe reported conclusive match".to_string()
                })
            }
            ObserverTrack::PairTimeouts => {
                let mut observer =
                    LazyObserver::with_timeout(java, observer_path, SELF_TEST_TIMEOUT_MS);
                let reference_timeout =
                    observer.observe_class_pair(LOOP_NAME, looping, loop_return)?;
                require(
                    reference_timeout.reference.termination == Termination::TimedOut
                        && reference_timeout.candidate.termination == Termination::Returned,
                    || {
                        format!(
                            "reference-timeout probe unexpected result: ref={:?}, cand={:?}",
                            reference_timeout.reference, reference_timeout.candidate
                        )
                    },
                )?;
                require(!reference_timeout.is_conclusive_match(), || {
                    "reference-timeout probe reported conclusive match".to_string()
                })?;
                let candidate_timeout =
                    observer.observe_class_pair(LOOP_NAME, loop_return, looping)?;
                require(
                    candidate_timeout.reference.termination == Termination::Returned
                        && candidate_timeout.candidate.termination == Termination::TimedOut,
                    || {
                        format!(
                            "candidate-timeout probe unexpected result: ref={:?}, cand={:?}",
                            candidate_timeout.reference, candidate_timeout.candidate
                        )
                    },
                )?;
                require(!candidate_timeout.is_conclusive_match(), || {
                    "candidate-timeout probe reported conclusive match".to_string()
                })?;
                let restarted = observer.observe_class_pair(LOOP_NAME, loop_return, loop_return)?;
                require(
                    restarted.reference.termination == Termination::Returned,
                    || {
                        format!(
                            "restarted observer reference did not return: {:?}",
                            restarted.reference
                        )
                    },
                )?;
                require(restarted.reference == restarted.candidate, || {
                    format!(
                        "observer failed after timeout restart: ref={:?}, cand={:?}",
                        restarted.reference, restarted.candidate
                    )
                })?;
                require(restarted.is_conclusive_match(), || {
                    format!("post-timeout restart was not a conclusive match: {restarted:?}")
                })
            }
            ObserverTrack::CandAndRetry => {
                let mut observer =
                    LazyObserver::with_timeout(java, observer_path, SELF_TEST_TIMEOUT_MS);
                let timed_out = observer.observe_class(LOOP_NAME, looping)?;
                require(timed_out.termination == Termination::TimedOut, || {
                    format!("candidate-timeout: expected TimedOut, got {timed_out:?}")
                })?;
                assert_reference_candidate_returned(
                    &mut observer,
                    LOOP_NAME,
                    loop_return,
                    "candidate-post-timeout",
                )?;
                let retry_major_68 =
                    observer.observe_class_pair(LOOP_NAME, looping, &loop_major_68)?;
                if retry_major_68.reference.termination != Termination::TimedOut
                    || retry_major_68.candidate.termination != Termination::LoadFailed
                    || !retry_major_68
                        .candidate
                        .detail
                        .starts_with("structural: ObserveLoop: expected major version 69, got 68")
                {
                    return Err(format!(
                        "timeout retry failed structural check: ref={:?}, cand={:?}",
                        retry_major_68.reference, retry_major_68.candidate
                    ));
                }
                Ok(())
            }
            ObserverTrack::ClassSets => verify_class_sets(cfg, java, temp.path()),
        },
    )?;

    let summary = "return/difference/load-failure/throw/timeout/restart/digest/truncation/candidate/structural/trace-lines/class-sets all pass".to_string();
    if verbose {
        println!("verify-observer done: {summary}");
    }
    Ok(summary)
}

/// Compile programs of one class each, and return the class of each by name.
fn compile_probes(
    observer: &mut LazyObserver<'_>,
    directory: &Path,
    sources: &[(&str, &str)],
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut classes = BTreeMap::new();
    for &(name, source) in sources {
        let compiled = compile_reference(observer, directory, name, source)?;
        let bytes = compiled
            .get(name)
            .ok_or_else(|| format!("{name}: reference compilation gave no such class"))?;
        classes.insert(name.to_string(), bytes.to_vec());
    }
    Ok(classes)
}

fn verify_invalid_timeout_rejected(java: &str, observer_path: &Path) -> Result<(), String> {
    let output = Command::new(java)
        .args(njavac_observe::worker_args(observer_path))
        .args(["--timeout-ms", "0"])
        .output()
        .map_err(|error| format!("cannot run invalid-timeout observer probe: {error}"))?;
    if output.status.success() {
        return Err("observer accepted --timeout-ms 0".to_string());
    }
    if !output.stdout.is_empty() {
        return Err(format!(
            "observer wrote {} bytes to stdout on invalid --timeout-ms 0",
            output.stdout.len()
        ));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stderr.contains("--timeout-ms must be positive: 0") {
        return Err(format!(
            "observer rejected --timeout-ms 0 with unexpected stderr: {}",
            stderr.trim()
        ));
    }
    Ok(())
}

struct CoreProbes<'a> {
    reference: &'a [u8],
    candidate: &'a [u8],
    throwing: &'a [u8],
    truncated_a: &'a [u8],
    truncated_b: &'a [u8],
    struct_base: &'a [u8],
    table_base: &'a [u8],
    lookup_base: &'a [u8],
    main_non_void: &'a [u8],
    main_missing: &'a [u8],
    main_pkg: &'a [u8],
    main_inst: &'a [u8],
    main_varargs: &'a [u8],
    clinit_shape: &'a [u8],
    members: &'a [u8],
    members_missing: &'a [u8],
    clause: &'a [u8],
    clause_swapped: &'a [u8],
    overload_main: &'a [u8],
    direct_eiie: &'a [u8],
    clinit_mismatch_a: &'a [u8],
    clinit_mismatch_b: &'a [u8],
    clinit_vs_main_a: &'a [u8],
    clinit_vs_main_b: &'a [u8],
    clinit_vs_return_a: &'a [u8],
    clinit_vs_return_b: &'a [u8],
    clinit_sof: &'a [u8],
    clinit_linkage: &'a [u8],
    jvm_npe_a: &'a [u8],
    jvm_npe_b: &'a [u8],
    jvm_npe_explicit: &'a [u8],
    heap_limit: &'a [u8],
    trace: &'a [u8],
    trace_throw_moved: &'a [u8],
    trace_call_moved: &'a [u8],
    accessor: &'a [u8],
    accessor_moved: &'a [u8],
    accessor_missing: &'a [u8],
    accessor_beside: &'a [u8],
}

fn verify_core_and_structural(
    observer: &mut LazyObserver<'_>,
    probes: &CoreProbes<'_>,
) -> Result<(), String> {
    let CoreProbes {
        reference,
        candidate,
        throwing,
        truncated_a,
        truncated_b,
        struct_base,
        table_base,
        lookup_base,
        ..
    } = *probes;
    let same = observer.observe_class_pair(REF_NAME, reference, reference)?;
    require(same.reference.termination == Termination::Returned, || {
        format!("identical probe did not return: {:?}", same.reference)
    })?;
    require(same.reference == same.candidate, || {
        format!(
            "observer disagreed on identical classes: ref={:?}, cand={:?}",
            same.reference, same.candidate
        )
    })?;
    require(same.is_conclusive_match(), || {
        format!("identical probe was not a conclusive match: {same:?}")
    })?;
    require(same.reference.stdout.prefix == b"reference\n", || {
        format!(
            "unexpected identical probe stdout prefix: {:?}",
            same.reference.stdout.prefix
        )
    })?;
    require(same.reference.stdout.total_length == 10, || {
        format!(
            "unexpected identical probe stdout length: {}",
            same.reference.stdout.total_length
        )
    })?;
    require(!same.reference.stdout.truncated, || {
        "identical probe stdout unexpectedly truncated".to_string()
    })?;

    let different = observer.observe_class_pair(REF_NAME, reference, candidate)?;
    require(
        different.reference.termination == Termination::Returned,
        || {
            format!(
                "divergent probe reference did not return: {:?}",
                different.reference
            )
        },
    )?;
    require(
        different.candidate.termination == Termination::Returned,
        || {
            format!(
                "divergent probe candidate did not return: {:?}",
                different.candidate
            )
        },
    )?;
    require(different.reference != different.candidate, || {
        "observer missed stdout divergence".to_string()
    })?;
    require(!different.is_conclusive_match(), || {
        "divergent stdout probe reported conclusive match".to_string()
    })?;

    let mut invalid = candidate.to_vec();
    *invalid
        .first_mut()
        .ok_or_else(|| "candidate probe classfile is empty".to_string())? ^= 0xff;
    assert_structural_rejection(
        observer,
        REF_NAME,
        reference,
        &invalid,
        "bad-magic",
        "bad class magic",
    )?;

    let throws = observer.observe_class_pair(THROW_NAME, throwing, throwing)?;
    require(throws.reference == throws.candidate, || {
        format!(
            "throwing probe disagreed: ref={:?}, cand={:?}",
            throws.reference, throws.candidate
        )
    })?;
    require(throws.reference.termination == Termination::Threw, || {
        format!("throwing probe did not throw: {:?}", throws.reference)
    })?;
    require(
        throws.reference.detail.contains("ArithmeticException"),
        || {
            format!(
                "throwing probe reported unexpected exception detail: {:?}",
                throws.reference.detail
            )
        },
    )?;
    require(throws.is_conclusive_match(), || {
        format!("throwing probe was not a conclusive match: {throws:?}")
    })?;

    let truncated = observer.observe_class_pair(TRUNC_NAME, truncated_a, truncated_b)?;
    require(
        truncated.reference.termination == Termination::Returned,
        || {
            format!(
                "truncated probe reference did not return: {:?}",
                truncated.reference
            )
        },
    )?;
    require(
        truncated.candidate.termination == Termination::Returned,
        || {
            format!(
                "truncated probe candidate did not return: {:?}",
                truncated.candidate
            )
        },
    )?;
    require(truncated.reference.stdout.prefix.len() == (1 << 20), || {
        format!(
            "unexpected truncated prefix length: {}",
            truncated.reference.stdout.prefix.len()
        )
    })?;
    require(
        truncated.reference.stdout.prefix == truncated.candidate.stdout.prefix,
        || "truncated probes should share an identical 1 MiB prefix".to_string(),
    )?;
    require(truncated.reference.stdout.total_length == 1_048_577, || {
        format!(
            "unexpected reference truncated total_length: {}",
            truncated.reference.stdout.total_length
        )
    })?;
    require(truncated.candidate.stdout.total_length == 1_048_577, || {
        format!(
            "unexpected candidate truncated total_length: {}",
            truncated.candidate.stdout.total_length
        )
    })?;
    require(
        truncated.reference.stdout.truncated && truncated.candidate.stdout.truncated,
        || "truncated probes did not report truncation flags".to_string(),
    )?;
    require(
        truncated.reference.stdout.sha256 != truncated.candidate.stdout.sha256,
        || "truncated probes failed to distinguish full-stream SHA-256 digests".to_string(),
    )?;
    require(truncated.reference != truncated.candidate, || {
        "truncated probes unexpectedly compared equal".to_string()
    })?;
    require(!truncated.is_conclusive_match(), || {
        "truncated probes reported conclusive match".to_string()
    })?;

    assert_reference_candidate_returned(observer, REF_NAME, reference, "candidate-valid")?;
    let major_68 = mutate_major_version(reference, 68)?;
    let structural = observer.observe_class(REF_NAME, &major_68)?;
    require(
        structural.termination == Termination::LoadFailed
            && structural
                .detail
                .starts_with("structural: ObserveRef: expected major version 69, got 68"),
        || {
            format!(
                "candidate-major-68: expected structural major-version failure, got {structural:?}"
            )
        },
    )?;

    verify_structural_mutations(observer, struct_base, table_base, lookup_base)?;
    verify_class_shape_and_clinit_probes(observer, probes)?;
    verify_trace_line_probes(observer, probes)?;
    verify_accessor_probes(observer, probes)
}

fn assert_candidate_structural_rejection(
    observer: &mut LazyObserver<'_>,
    name: &str,
    candidate: &[u8],
    label: &str,
    expected_detail: &str,
) -> Result<(), String> {
    let obs = observer.observe_class(name, candidate)?;
    if obs.termination != Termination::LoadFailed {
        return Err(format!("{label}: candidate was not rejected: {obs:?}"));
    }
    if !obs.detail.starts_with("structural: ") || !obs.detail.contains(expected_detail) {
        return Err(format!(
            "{label}: expected structural detail containing {expected_detail:?}, got {:?}",
            obs.detail
        ));
    }
    Ok(())
}

/// `main` calls `fail`, which throws. Both bodies take whole lines, so a leading
/// line break moves one of them; `call` must always span two lines.
fn trace_lines_source(call: &str, throwing: &str) -> String {
    format!(
        "public class {TRACE_LINES_NAME} {{\npublic static void main(String[] args) {{\n{call}}}\n\
         static int fail() {{\n{throwing}}}\n}}\n"
    )
}

/// `m` calls a method of the superclass, which throws. The reference compiler calls it through
/// an accessor if `qualifier` names the class.
fn accessor_source(before: &str, qualifier: &str, member: &str) -> String {
    format!(
        "{before}public class {ACCESSOR_NAME} {{ {member}\n\n\
         void m() throws Exception {{ {qualifier}.wait(-1L); }}\n\
         public static void main(String[] args) throws Exception {{ new {ACCESSOR_NAME}().m(); }} }}\n"
    )
}

/// Neither constructor is public or free of parameters.
fn members_source(method: &str) -> String {
    format!(
        "public class {MEMBERS_NAME} {{ int f; long g; {method} int n(int x) {{ return x; }} {MEMBERS_NAME}(int x) {{}} \
         private {MEMBERS_NAME}(long x) {{ f = 7; }} \
         public static void main(String[] args) {{ System.out.println(new {MEMBERS_NAME}(1L).f); }} }}"
    )
}

/// Check the accepted constructor shapes and the comparison of declared members.
fn verify_member_probes(
    observer: &mut LazyObserver<'_>,
    probes: &CoreProbes<'_>,
) -> Result<(), String> {
    let same = observer.observe_class_pair(MEMBERS_NAME, probes.members, probes.members)?;
    require(
        same.reference.termination == Termination::Returned
            && same.reference.stdout.prefix == b"7\n"
            && same.is_conclusive_match(),
        || format!("member positive control failed: {same:?}"),
    )?;

    let main_name = utf8_index(probes.reference, "main")?;
    let int_constructor = utf8_index(probes.members, "(I)V")?;
    let int_result = utf8_index(probes.members, "(I)I")?;
    let long_type = utf8_index(probes.members, "J")?;
    let no_parameters = utf8_index(probes.members, "()V")?;
    let without_code = |class: &[u8]| {
        let mut class = class.to_vec();
        let code_name = class
            .windows(7)
            .position(|bytes| bytes == b"\x01\0\x04Code")
            .ok_or("classfile missing Utf8 Code")?;
        class[code_name + 3..code_name + 7].copy_from_slice(b"None");
        Ok::<_, String>(class)
    };
    let final_method = mutate_member_flags(probes.members, "m", "(I)V", |flags| flags | 0x0010)?;
    let abstract_method = mutate_member_flags(probes.members, "m", "(I)V", |flags| flags | 0x0400)?;
    let abstract_method_with_code =
        mutate_class_access_flags(&abstract_method, |flags| flags | 0x0400)?;
    for (name, reference, candidate, label, expected_detail) in [
        (
            MAIN_VARARGS_NAME,
            probes.main_varargs,
            mutate_member_flags(
                probes.main_varargs,
                "main",
                "([Ljava/lang/String;)V",
                |flags| flags & !0x0080,
            )?,
            "main-without-varargs",
            "(expected flags=0x0089, got flags=0x0009)",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            abstract_method_with_code,
            "abstract-method-with-code",
            "invalid abstract method m(I)V (flags=0x0400, hasCode=true)",
        ),
        (
            REF_NAME,
            probes.reference,
            mutate_member_flags(probes.reference, "<init>", "()V", |flags| flags & !0x0001)?,
            "init-non-public",
            "declaration mismatch: method <init>()V (expected flags=0x0001, got flags=0x0000)",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            probes.members_missing.to_vec(),
            "method-missing",
            "declaration mismatch: method m(I)V (expected flags=0x0000, got flags=none)",
        ),
        (
            MEMBERS_NAME,
            probes.members_missing,
            probes.members.to_vec(),
            "method-extra",
            "declaration mismatch: method m(I)V (expected flags=none, got flags=0x0000)",
        ),
        (
            CLAUSE_NAME,
            probes.clause,
            probes.clause_swapped.to_vec(),
            "method-exceptions",
            "declaration mismatch: method m()V throws java/lang/Error, java/lang/RuntimeException \
             (expected flags=0x0000, got flags=none)",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            mutate_member_flags(probes.members, "f", "I", |flags| flags | 0x0008)?,
            "field-static",
            "declaration mismatch: field f I (expected flags=0x0000, got flags=0x0008)",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            mutate_member(probes.members, "f", "I", |header| {
                header.descriptor = long_type;
            })?,
            "field-type",
            "declaration mismatch: field f I (expected flags=0x0000, got flags=none)",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            mutate_member(probes.members, "m", "(I)V", |header| {
                header.descriptor = no_parameters;
            })?,
            "method-descriptor",
            "declaration mismatch: method m()V (expected flags=none, got flags=0x0000)",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            mutate_member_flags(&final_method, "g", "J", |flags| flags | 0x0001)?,
            "first-of-two-members",
            "declaration mismatch: field g J (expected flags=0x0000, got flags=0x0001)",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            final_method,
            "method-final",
            "declaration mismatch: method m(I)V (expected flags=0x0000, got flags=0x0010)",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            mutate_member_flags(probes.members, "<init>", "(I)V", |flags| flags | 0x1000)?,
            "init-synthetic",
            "invalid <init>(I)V constructor shape (flags=0x1000, hasCode=true)",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            mutate_member(probes.members, "<init>", "(I)V", |header| {
                header.descriptor = int_result;
            })?,
            "init-non-void",
            "invalid <init>(I)I constructor shape (flags=0x0000, hasCode=true)",
        ),
        (
            REF_NAME,
            probes.reference,
            without_code(probes.reference)?,
            "init-without-code",
            "invalid <init>()V constructor shape (flags=0x0001, hasCode=false)",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            without_code(probes.members)?,
            "method-without-code",
            "method m(I)V has no code",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            mutate_member_flags(probes.members, "<init>", "(J)V", |flags| flags | 0x0001)?,
            "init-two-access-flags",
            "invalid <init>(J)V constructor shape",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            mutate_member_flags(probes.members, "<init>", "(J)V", |flags| flags | 0x0080)?,
            "varargs-without-array",
            "variable arity method <init>(J)V without an array parameter",
        ),
        (
            REF_NAME,
            probes.reference,
            mutate_member(probes.reference, "<init>", "()V", |header| {
                header.name = main_name;
            })?,
            "init-missing",
            "missing <init> constructor",
        ),
        (
            MEMBERS_NAME,
            probes.members,
            mutate_member(probes.members, "<init>", "(J)V", |header| {
                header.descriptor = int_constructor;
            })?,
            "init-duplicate",
            "duplicate <init>(I)V constructor",
        ),
    ] {
        assert_structural_rejection(
            observer,
            name,
            reference,
            &candidate,
            label,
            expected_detail,
        )?;
    }
    Ok(())
}

fn verify_class_shape_and_clinit_probes(
    observer: &mut LazyObserver<'_>,
    probes: &CoreProbes<'_>,
) -> Result<(), String> {
    assert_candidate_structural_rejection(
        observer,
        MAIN_NON_VOID_NAME,
        probes.main_non_void,
        "main-non-void",
        "non-void main method descriptor",
    )?;
    assert_candidate_structural_rejection(
        observer,
        MAIN_MISSING_NAME,
        probes.main_missing,
        "main-missing",
        "missing public static void main",
    )?;
    for (name, bytes, label) in [
        (MAIN_PKG_NAME, probes.main_pkg, "main-package-private"),
        (MAIN_INST_NAME, probes.main_inst, "main-non-static"),
    ] {
        assert_candidate_structural_rejection(
            observer,
            name,
            bytes,
            label,
            "invalid main([Ljava/lang/String;)V method shape",
        )?;
    }

    verify_member_probes(observer, probes)?;

    let non_public_class = mutate_class_access_flags(probes.reference, |flags| flags & !0x0001)?;
    assert_structural_rejection(
        observer,
        REF_NAME,
        probes.reference,
        &non_public_class,
        "class-non-public",
        "declaration mismatch: class extends java/lang/Object (expected flags=0x0021, got flags=0x0020)",
    )?;

    let final_abstract_class = mutate_class_access_flags(probes.reference, |flags| flags | 0x0410)?;
    assert_structural_rejection(
        observer,
        REF_NAME,
        probes.reference,
        &final_abstract_class,
        "class-abstract-final",
        "abstract class must not be final (flags=0x0431)",
    )?;

    let clinit_ok =
        observer.observe_class_pair(CLINIT_SHAPE_NAME, probes.clinit_shape, probes.clinit_shape)?;
    require(
        clinit_ok.reference.termination == Termination::Returned
            && clinit_ok.reference.stdout.prefix == b"1\n"
            && clinit_ok.is_conclusive_match(),
        || format!("clinit positive shape control failed: {clinit_ok:?}"),
    )?;

    let non_static_clinit = mutate_member_flags(probes.clinit_shape, "<clinit>", "()V", |flags| {
        flags & !0x0008
    })?;
    assert_structural_rejection(
        observer,
        CLINIT_SHAPE_NAME,
        probes.clinit_shape,
        &non_static_clinit,
        "clinit-non-static",
        "invalid <clinit> method shape",
    )?;

    let overload_ok = observer.observe_class_pair(
        OVERLOAD_MAIN_NAME,
        probes.overload_main,
        probes.overload_main,
    )?;
    require(
        overload_ok.reference.termination == Termination::Returned
            && overload_ok.reference.stdout.prefix == b"1\n"
            && overload_ok.is_conclusive_match(),
        || format!("overloaded final main probe failed: {overload_ok:?}"),
    )?;

    let clinit_div_detail = |class: &str| {
        format!(
            "java.lang.ExceptionInInitializerError: java.lang.ArithmeticException: / by zero\n{class}.<clinit>({class}.java:1)"
        )
    };
    let div_pair = observer.observe_class_pair(
        CLINIT_MISMATCH_NAME,
        probes.clinit_mismatch_a,
        probes.clinit_mismatch_a,
    )?;
    require(
        div_pair.reference.termination == Termination::Threw
            && div_pair.reference.detail == clinit_div_detail(CLINIT_MISMATCH_NAME)
            && div_pair.is_conclusive_match(),
        || format!("clinit ArithmeticException match failed: {div_pair:?}"),
    )?;

    let eiie_pair =
        observer.observe_class_pair(DIRECT_EIIE_NAME, probes.direct_eiie, probes.direct_eiie)?;
    require(
        eiie_pair.reference.termination == Termination::Threw
            && eiie_pair.reference.detail
                == "java.lang.ExceptionInInitializerError: direct\nObserveDirectEiie.main(ObserveDirectEiie.java:1)"
            && eiie_pair.is_conclusive_match(),
        || format!("direct ExceptionInInitializerError probe failed: {eiie_pair:?}"),
    )?;

    let mismatch_pair = observer.observe_class_pair(
        CLINIT_MISMATCH_NAME,
        probes.clinit_mismatch_a,
        probes.clinit_mismatch_b,
    )?;
    require(
        mismatch_pair.reference.termination == Termination::Threw
            && mismatch_pair.reference.detail == clinit_div_detail(CLINIT_MISMATCH_NAME)
            && mismatch_pair.candidate.termination == Termination::Threw
            && mismatch_pair.candidate.detail
                == "java.lang.ExceptionInInitializerError: java.lang.NullPointerException: probe\nObserveClinitMismatch.<clinit>(ObserveClinitMismatch.java:1)"
            && !mismatch_pair.is_conclusive_match(),
        || format!("clinit cause mismatch probe failed: {mismatch_pair:?}"),
    )?;

    let vs_main_pair = observer.observe_class_pair(
        CLINIT_VS_MAIN_NAME,
        probes.clinit_vs_main_a,
        probes.clinit_vs_main_b,
    )?;
    require(
        vs_main_pair.reference.termination == Termination::Threw
            && vs_main_pair.reference.detail == clinit_div_detail(CLINIT_VS_MAIN_NAME)
            && vs_main_pair.candidate.termination == Termination::Threw
            && vs_main_pair.candidate.detail
                == "java.lang.ArithmeticException: / by zero\nObserveClinitVsMain.main(ObserveClinitVsMain.java:1)"
            && !vs_main_pair.is_conclusive_match(),
        || format!("clinit vs main ArithmeticException probe failed: {vs_main_pair:?}"),
    )?;

    let vs_return_pair = observer.observe_class_pair(
        CLINIT_VS_RETURN_NAME,
        probes.clinit_vs_return_a,
        probes.clinit_vs_return_b,
    )?;
    require(
        vs_return_pair.reference.termination == Termination::Threw
            && vs_return_pair.reference.detail == clinit_div_detail(CLINIT_VS_RETURN_NAME)
            && vs_return_pair.candidate.termination == Termination::Returned
            && !vs_return_pair.is_conclusive_match(),
        || format!("clinit throw vs return probe failed: {vs_return_pair:?}"),
    )?;

    let sof_pair =
        observer.observe_class_pair(CLINIT_SOF_NAME, probes.clinit_sof, probes.clinit_sof)?;
    require(
        sof_pair.reference.termination == Termination::Threw
            && sof_pair.reference.detail == "java.lang.StackOverflowError"
            && sof_pair.is_conclusive_match(),
        || format!("clinit StackOverflowError probe failed: {sof_pair:?}"),
    )?;

    let linkage = observer.observe_class(CLINIT_LINKAGE_NAME, probes.clinit_linkage)?;
    require(
        linkage.termination == Termination::LoadFailed
            && linkage.detail
                == "java.lang.NoClassDefFoundError: missing\nObserveClinitLinkage.<clinit>(ObserveClinitLinkage.java:1)",
        || format!("clinit NoClassDefFoundError should remain LoadFailed, got {linkage:?}"),
    )?;

    // With `-XX:-ShowCodeDetailsInExceptionMessages`, JVM-generated NPEs
    // normalize to `java.lang.NullPointerException` regardless of slot/opcode
    // while explicit NPE messages remain distinct.
    let npe_norm =
        observer.observe_class_pair(JVM_NPE_NORM_NAME, probes.jvm_npe_a, probes.jvm_npe_b)?;
    require(
        npe_norm.reference.termination == Termination::Threw
            && npe_norm.reference.detail
                == "java.lang.NullPointerException\nObserveJvmNpeNorm.main(ObserveJvmNpeNorm.java:1)"
            && npe_norm.candidate.detail
                == "java.lang.NullPointerException\nObserveJvmNpeNorm.main(ObserveJvmNpeNorm.java:1)"
            && npe_norm.is_conclusive_match(),
        || format!("JVM NPE normalization match failed: {npe_norm:?}"),
    )?;
    let npe_explicit = observer.observe_class_pair(
        JVM_NPE_NORM_NAME,
        probes.jvm_npe_a,
        probes.jvm_npe_explicit,
    )?;
    require(
        npe_explicit.reference.termination == Termination::Threw
            && npe_explicit.reference.detail
                == "java.lang.NullPointerException\nObserveJvmNpeNorm.main(ObserveJvmNpeNorm.java:1)"
            && npe_explicit.candidate.termination == Termination::Threw
            && npe_explicit.candidate.detail
                == "java.lang.NullPointerException: probe\nObserveJvmNpeNorm.main(ObserveJvmNpeNorm.java:1)"
            && !npe_explicit.is_conclusive_match(),
        || format!("JVM NPE vs explicit message mismatch failed: {npe_explicit:?}"),
    )
}

/// Check that the line of every frame of the observed class takes part in the
/// comparison, and that errors without a repeatable trace report no frames.
fn verify_trace_line_probes(
    observer: &mut LazyObserver<'_>,
    probes: &CoreProbes<'_>,
) -> Result<(), String> {
    let same = observer.observe_class_pair(TRACE_LINES_NAME, probes.trace, probes.trace)?;
    require(
        same.reference.termination == Termination::Threw
            && same.reference.detail
                == "java.lang.ArithmeticException: / by zero\nObserve.fail(Observe.java:7)\nObserve.main(Observe.java:3)"
            && same.is_conclusive_match(),
        || format!("trace line match failed: {same:?}"),
    )?;
    for (label, moved, detail) in [
        (
            "throwing line",
            probes.trace_throw_moved,
            "java.lang.ArithmeticException: / by zero\nObserve.fail(Observe.java:8)\nObserve.main(Observe.java:3)",
        ),
        (
            "calling line",
            probes.trace_call_moved,
            "java.lang.ArithmeticException: / by zero\nObserve.fail(Observe.java:7)\nObserve.main(Observe.java:4)",
        ),
    ] {
        let pair = observer.observe_class_pair(TRACE_LINES_NAME, probes.trace, moved)?;
        require(
            pair.candidate.termination == Termination::Threw
                && pair.candidate.detail == detail
                && !pair.is_conclusive_match(),
            || format!("different {label} was not reported: {pair:?}"),
        )?;
    }

    for _ in 0..5 {
        let heap = observer.observe_class(HEAP_LIMIT_NAME, probes.heap_limit)?;
        require(
            heap.termination == Termination::Threw
                && heap.detail
                    == "java.lang.OutOfMemoryError: Requested array size exceeds VM limit",
            || format!("OutOfMemoryError detail is not repeatable: {heap:?}"),
        )?;
    }
    Ok(())
}

/// Check that the name of an accessor does not count, but its flags, its frame,
/// and the line of the frame do.
fn verify_accessor_probes(
    observer: &mut LazyObserver<'_>,
    probes: &CoreProbes<'_>,
) -> Result<(), String> {
    let renamed = |class: &[u8]| {
        let mut class = class.to_vec();
        let name = class
            .windows(10)
            .position(|bytes| bytes == b"access$001")
            .ok_or("the reference has no accessor")?;
        class[name..name + 10].copy_from_slice(b"access-000");
        Ok::<_, String>(class)
    };
    let trace = |frame: &str| {
        format!(
            "java.lang.IllegalArgumentException: timeout value is negative{frame}\n\
             Accessor.m(Accessor.java:3)\nAccessor.main(Accessor.java:4)"
        )
    };
    let same =
        observer.observe_class_pair(ACCESSOR_NAME, probes.accessor, &renamed(probes.accessor)?)?;
    require(
        same.is_conclusive_match()
            && same.candidate.detail == trace("\nAccessor.access$(Accessor.java:1)"),
        || format!("the name of an accessor counts: {same:?}"),
    )?;
    let missing =
        observer.observe_class_pair(ACCESSOR_NAME, probes.accessor, probes.accessor_missing)?;
    require(
        !missing.is_conclusive_match() && missing.candidate.detail == trace(""),
        || format!("a missing frame of an accessor was not reported: {missing:?}"),
    )?;
    let moved =
        observer.observe_class_pair(ACCESSOR_NAME, probes.accessor, probes.accessor_moved)?;
    require(
        !moved.is_conclusive_match()
            && moved
                .candidate
                .detail
                .contains("Accessor.access$(Accessor.java:2)"),
        || format!("another line of an accessor was not reported: {moved:?}"),
    )?;
    let beside = observer.observe_class_pair(
        ACCESSOR_NAME,
        probes.accessor_beside,
        &renamed(probes.accessor_beside)?,
    )?;
    require(
        !beside.is_conclusive_match()
            && beside
                .candidate
                .detail
                .contains("Accessor.access-000(Accessor.java:1)"),
        || format!("the name of an accessor does not count beside a declared method: {beside:?}"),
    )?;
    let package_access =
        mutate_member_flags(probes.accessor, "access$001", "(LAccessor;J)V", |flags| {
            flags & !0x1000
        })?;
    let visible = observer.observe_class_pair(ACCESSOR_NAME, probes.accessor, &package_access)?;
    let mismatch = "declaration mismatch: method access$001(LAccessor;J)V throws java/lang/InterruptedException (expected flags=none, got flags=0x0008)";
    require(visible.candidate.detail.contains(mismatch), || {
        format!("an accessor that is not synthetic was not reported: {visible:?}")
    })
}

fn assert_reference_candidate_returned(
    observer: &mut LazyObserver<'_>,
    name: &str,
    reference: &[u8],
    label: &str,
) -> Result<(), String> {
    let obs = observer.observe_class(name, reference)?;
    require(obs.termination == Termination::Returned, || {
        format!("{label}: expected Returned, got {obs:?}")
    })?;
    require(obs.stdout.prefix == b"reference\n", || {
        format!("{label}: unexpected stdout prefix {:?}", obs.stdout.prefix)
    })?;
    require(obs.stdout.total_length == 10, || {
        format!(
            "{label}: unexpected stdout total_length {}",
            obs.stdout.total_length
        )
    })?;
    require(!obs.stdout.truncated, || {
        format!("{label}: stdout unexpectedly marked truncated")
    })?;
    require(
        obs.stderr.total_length == 0 && !obs.stderr.truncated,
        || format!("{label}: unexpected stderr {:?}", obs.stderr),
    )?;
    require(obs.detail.is_empty(), || {
        format!("{label}: unexpected detail {:?}", obs.detail)
    })?;
    Ok(())
}

fn verify_structural_mutations(
    observer: &mut LazyObserver<'_>,
    base: &[u8],
    table_base: &[u8],
    lookup_base: &[u8],
) -> Result<(), String> {
    let baseline = observer.observe_class_pair(STRUCT_NAME, base, base)?;
    require(baseline.is_conclusive_match(), || {
        format!("structural mutation baseline failed: {baseline:?}")
    })?;

    let layout = ClassLayout::parse(base)?;
    let branch_pc = layout.first_cond_branch_pc(base)?;
    let last_pc = layout
        .code_len
        .checked_sub(1)
        .ok_or_else(|| "probe main Code is empty".to_string())?;
    let mid_insn_pc = u16::try_from(
        branch_pc
            .checked_add(1)
            .ok_or_else(|| "branch pc overflow".to_string())?,
    )
    .map_err(|_| "mid-instruction pc exceeds u16".to_string())?;
    let return_pc = u16::try_from(last_pc).map_err(|_| "return pc exceeds u16".to_string())?;
    let out_of_range_offset = i16::try_from(
        layout
            .code_len
            .checked_add(5)
            .ok_or_else(|| "out-of-range branch offset overflow".to_string())?,
    )
    .map_err(|_| "out-of-range branch offset exceeds i16".to_string())?;
    let mid_frame_tag = u8::try_from(mid_insn_pc)
        .ok()
        .filter(|&value| value <= 63)
        .ok_or_else(|| format!("mid_insn_pc {mid_insn_pc} exceeds same_frame tag range"))?;
    let return_frame_tag = u8::try_from(return_pc)
        .ok()
        .filter(|&value| value <= 63)
        .map(|value| 64 + value)
        .ok_or_else(|| {
            format!("return_pc {return_pc} exceeds same_locals_1_stack_item_frame tag range")
        })?;

    let major_68 = mutate_major_version(base, 68)?;
    assert_structural_rejection(
        observer,
        STRUCT_NAME,
        base,
        &major_68,
        "major-68",
        "expected major version 69, got 68",
    )?;

    let cases: [(&str, Vec<u8>, &str); 11] = [
        (
            "trailing-byte",
            {
                let mut bytes = base.to_vec();
                bytes.push(0);
                bytes
            },
            "trailing bytes at offset",
        ),
        (
            "missing-phantom-long",
            mutate_missing_phantom_long(base, &layout)?,
            "has no phantom slot",
        ),
        (
            "misaligned-line-table",
            mutate_first_line_start_pc(base, &layout, mid_insn_pc)?,
            "LineNumberTable start_pc",
        ),
        (
            "second-misaligned-line-table",
            mutate_append_line_table(base, &layout, mid_insn_pc)?,
            "LineNumberTable start_pc",
        ),
        (
            "branch-into-operand",
            mutate_branch_offset(base, &layout, branch_pc, 1)?,
            "branch target",
        ),
        (
            "branch-out-of-range",
            mutate_branch_offset(base, &layout, branch_pc, out_of_range_offset)?,
            "out of range",
        ),
        (
            "unknown-opcode",
            mutate_code_byte(base, &layout, last_pc, 0xff)?,
            "unknown instruction: 255",
        ),
        (
            "truncated-wide",
            mutate_code_byte(base, &layout, last_pc, 0xc4)?,
            "unknown wide instruction",
        ),
        (
            "misaligned-stack-map",
            mutate_replace_stack_map(base, &layout, &[0, 1, mid_frame_tag])?,
            "StackMapTable frame",
        ),
        (
            "invalid-verification-type",
            mutate_replace_stack_map(base, &layout, &[0, 1, return_frame_tag, 9])?,
            "verification type",
        ),
        (
            "verify-type-mismatch",
            mutate_code_byte(base, &layout, 0, 0x03)?,
            "java.lang.VerifyError",
        ),
    ];

    for (label, mutated, expected_detail) in cases {
        assert_structural_rejection(
            observer,
            STRUCT_NAME,
            base,
            &mutated,
            label,
            expected_detail,
        )?;
    }

    verify_switch_structural_mutations(observer, table_base, lookup_base)
}

fn verify_switch_structural_mutations(
    observer: &mut LazyObserver<'_>,
    table_base: &[u8],
    lookup_base: &[u8],
) -> Result<(), String> {
    // Valid tableswitch ending at Integer.MAX_VALUE: must pass without hitting
    // JDK 25's BoundTableSwitchInstruction.cases() int overflow, while failing
    // closed on corrupted padding or mid-instruction jump offsets.
    let table_ok = observer.observe_class_pair(TABLE_NAME, table_base, table_base)?;
    require(table_ok.is_conclusive_match(), || {
        format!("max-int tableswitch baseline failed: {table_ok:?}")
    })?;
    let table_layout = ClassLayout::parse(table_base)?;
    let table_code =
        &table_base[table_layout.code_offset..table_layout.code_offset + table_layout.code_len];
    if table_code.len() < 24
        || table_code[0] != 0x12
        || table_code[2] != 0x3c
        || table_code[3] != 0x1b
        || table_code[4] != 0xaa
    {
        return Err(format!(
            "unexpected tableswitch probe prefix: {:02x?}",
            &table_code[..table_code.len().min(8)]
        ));
    }
    let bad_table_pad = mutate_code_byte(table_base, &table_layout, 5, 1)?;
    assert_structural_rejection(
        observer,
        TABLE_NAME,
        table_base,
        &bad_table_pad,
        "tableswitch-nonzero-pad",
        "non-zero tableswitch pad byte",
    )?;
    let target0_off = table_layout.code_offset + 20;
    let orig_target0 = read_u32_at(table_base, target0_off)?;
    let mut bad_table_default = table_base.to_vec();
    write_u32(
        &mut bad_table_default,
        table_layout.code_offset + 8,
        orig_target0 + 1,
    )?;
    assert_structural_rejection(
        observer,
        TABLE_NAME,
        table_base,
        &bad_table_default,
        "tableswitch-mid-default",
        "tableswitch default",
    )?;
    for (label, entry_off) in [
        ("tableswitch-mid-first-target", target0_off),
        ("tableswitch-mid-last-target", table_layout.code_offset + 48),
    ] {
        let mut bad_table_target = table_base.to_vec();
        let orig = read_u32_at(&bad_table_target, entry_off)?;
        write_u32(&mut bad_table_target, entry_off, orig + 1)?;
        assert_structural_rejection(
            observer,
            TABLE_NAME,
            table_base,
            &bad_table_target,
            label,
            "tableswitch case",
        )?;
    }

    let lookup_ok = observer.observe_class_pair(LOOKUP_NAME, lookup_base, lookup_base)?;
    require(lookup_ok.is_conclusive_match(), || {
        format!("lookupswitch baseline failed: {lookup_ok:?}")
    })?;
    let lookup_layout = ClassLayout::parse(lookup_base)?;
    let lookup_code =
        &lookup_base[lookup_layout.code_offset..lookup_layout.code_offset + lookup_layout.code_len];
    if lookup_code.len() < 32
        || lookup_code[0] != 0x11
        || lookup_code[3] != 0x3c
        || lookup_code[4] != 0x1b
        || lookup_code[5] != 0xab
    {
        return Err(format!(
            "unexpected lookupswitch probe prefix: {:02x?}",
            &lookup_code[..lookup_code.len().min(8)]
        ));
    }
    let bad_lookup_pad = mutate_code_byte(lookup_base, &lookup_layout, 7, 1)?;
    assert_structural_rejection(
        observer,
        LOOKUP_NAME,
        lookup_base,
        &bad_lookup_pad,
        "lookupswitch-nonzero-pad",
        "non-zero lookupswitch pad byte",
    )?;
    let ltarget0_off = lookup_layout.code_offset + 20;
    let orig_ltarget0 = read_u32_at(lookup_base, ltarget0_off)?;
    let mut bad_lookup_default = lookup_base.to_vec();
    write_u32(
        &mut bad_lookup_default,
        lookup_layout.code_offset + 8,
        orig_ltarget0 + 1,
    )?;
    assert_structural_rejection(
        observer,
        LOOKUP_NAME,
        lookup_base,
        &bad_lookup_default,
        "lookupswitch-mid-default",
        "lookupswitch default",
    )?;
    let mut bad_lookup_dup = lookup_base.to_vec();
    write_u32(&mut bad_lookup_dup, lookup_layout.code_offset + 24, 0)?;
    assert_structural_rejection(
        observer,
        LOOKUP_NAME,
        lookup_base,
        &bad_lookup_dup,
        "lookupswitch-dup-key",
        "lookupswitch keys not strictly ascending",
    )?;
    let mut bad_lookup_signed = lookup_base.to_vec();
    write_u32(
        &mut bad_lookup_signed,
        lookup_layout.code_offset + 24,
        (-1i32) as u32,
    )?;
    assert_structural_rejection(
        observer,
        LOOKUP_NAME,
        lookup_base,
        &bad_lookup_signed,
        "lookupswitch-signed-desc-keys",
        "lookupswitch keys not strictly ascending",
    )?;
    for (label, entry_off) in [
        ("lookupswitch-mid-first-target", ltarget0_off),
        (
            "lookupswitch-mid-last-target",
            lookup_layout.code_offset + 28,
        ),
    ] {
        let mut bad_lookup_target = lookup_base.to_vec();
        let orig = read_u32_at(&bad_lookup_target, entry_off)?;
        write_u32(&mut bad_lookup_target, entry_off, orig + 1)?;
        assert_structural_rejection(
            observer,
            LOOKUP_NAME,
            lookup_base,
            &bad_lookup_target,
            label,
            "lookupswitch case",
        )?;
    }
    Ok(())
}

pub(super) fn require(condition: bool, detail: impl FnOnce() -> String) -> Result<(), String> {
    if condition { Ok(()) } else { Err(detail()) }
}

fn assert_structural_rejection(
    observer: &mut LazyObserver<'_>,
    name: &str,
    reference: &[u8],
    candidate: &[u8],
    label: &str,
    expected_detail: &str,
) -> Result<(), String> {
    let pair = observer.observe_class_pair(name, reference, candidate)?;
    if pair.reference.termination != Termination::Returned {
        return Err(format!("{label}: reference failed: {:?}", pair.reference));
    }
    if pair.candidate.termination != Termination::LoadFailed {
        return Err(format!(
            "{label}: candidate was not rejected: {:?}",
            pair.candidate
        ));
    }
    if !pair.candidate.detail.starts_with("structural: ")
        || !pair.candidate.detail.contains(expected_detail)
    {
        return Err(format!(
            "{label}: expected structural detail containing {expected_detail:?}, got {:?}",
            pair.candidate.detail
        ));
    }
    if pair.is_conclusive_match() {
        return Err(format!("{label}: pair reported conclusive match"));
    }
    Ok(())
}

fn probe_source(name: &str, body: &str) -> String {
    format!("public class {name} {{ public static void main(String[] args) {{ {body} }} }}")
}

pub(super) struct ClassLayout {
    cp_end: usize,
    lnt_name_index: u16,
    code_attr_len_offset: usize,
    code_offset: usize,
    code_len: usize,
    code_attrs_count_offset: usize,
    code_attrs_end: usize,
    lnt_first_start_pc_offset: usize,
    smt_attr_len_offset: usize,
    smt_payload_start: usize,
    smt_payload_end: usize,
}

impl ClassLayout {
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, String> {
        let main = find_main_code(bytes)?;
        let lnt_name_index = main
            .utf8s
            .iter()
            .enumerate()
            .find_map(|(idx, payload)| {
                (*payload == Some(b"LineNumberTable"))
                    .then(|| u16::try_from(idx).ok())
                    .flatten()
            })
            .ok_or("probe missing LineNumberTable Utf8")?;

        let attrs = parse_main_code_attrs(bytes, &main)?;
        let mut lnt_first_start_pc_offset = None;
        let mut smt = None;
        for sub in attrs.sub_attrs {
            match sub.name {
                Some(b"LineNumberTable") if lnt_first_start_pc_offset.is_none() => {
                    if sub.payload_end - sub.payload_start < 6 {
                        return Err(
                            "probe LineNumberTable is too short for a first entry".to_string()
                        );
                    }
                    lnt_first_start_pc_offset = Some(sub.payload_start + 2);
                }
                Some(b"StackMapTable") if smt.is_none() => {
                    smt = Some((sub.len_offset, sub.payload_start, sub.payload_end));
                }
                _ => {}
            }
        }
        let (smt_attr_len_offset, smt_payload_start, smt_payload_end) =
            smt.ok_or("probe main Code missing StackMapTable")?;
        Ok(Self {
            cp_end: main.cp_end,
            lnt_name_index,
            code_attr_len_offset: main.code_attr_len_offset,
            code_offset: main.code_offset,
            code_len: main.code_len,
            code_attrs_count_offset: attrs.attrs_count_offset,
            code_attrs_end: main.code_attr_end,
            lnt_first_start_pc_offset: lnt_first_start_pc_offset
                .ok_or("probe main Code missing LineNumberTable")?,
            smt_attr_len_offset,
            smt_payload_start,
            smt_payload_end,
        })
    }

    fn first_cond_branch_pc(&self, bytes: &[u8]) -> Result<usize, String> {
        let code_end = self
            .code_offset
            .checked_add(self.code_len)
            .ok_or_else(|| "probe code range overflow".to_string())?;
        let code = bytes
            .get(self.code_offset..code_end)
            .ok_or_else(|| "truncated probe bytecode".to_string())?;
        // Expected probe prefix: aload_0 (0x2a), arraylength (0xbe), istore_1 (0x3c),
        // iload_1 (0x1b), ifle (0x9e). Verify the 1-byte prefix so offset 4 is guaranteed
        // to be an instruction start rather than an operand byte.
        if code.len() < 7
            || code[0] != 0x2a
            || code[1] != 0xbe
            || code[2] != 0x3c
            || code[3] != 0x1b
            || !(0x99..=0xa6).contains(&code[4])
        {
            return Err(format!(
                "unexpected probe bytecode prefix: {:02x?}",
                &code[..code.len().min(8)]
            ));
        }
        Ok(4)
    }
}

fn read_u16_at(bytes: &[u8], mut offset: usize) -> Result<u16, String> {
    read_u16(bytes, &mut offset)
}

fn read_u32_at(bytes: &[u8], mut offset: usize) -> Result<u32, String> {
    read_u32(bytes, &mut offset)
}

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) -> Result<(), String> {
    let end = offset
        .checked_add(2)
        .ok_or_else(|| "u16 write offset overflow".to_string())?;
    let slice = bytes
        .get_mut(offset..end)
        .ok_or_else(|| "u16 write out of bounds".to_string())?;
    slice.copy_from_slice(&value.to_be_bytes());
    Ok(())
}

fn write_u32(bytes: &mut [u8], offset: usize, value: u32) -> Result<(), String> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| "u32 write offset overflow".to_string())?;
    let slice = bytes
        .get_mut(offset..end)
        .ok_or_else(|| "u32 write out of bounds".to_string())?;
    slice.copy_from_slice(&value.to_be_bytes());
    Ok(())
}

pub(super) fn mutate_major_version(base: &[u8], major: u16) -> Result<Vec<u8>, String> {
    let mut out = base.to_vec();
    write_u16(&mut out, 6, major)?;
    Ok(out)
}

pub(super) fn mutate_class_access_flags(
    base: &[u8],
    transform: impl FnOnce(u16) -> u16,
) -> Result<Vec<u8>, String> {
    let cp = parse_constant_pool(base)?;
    let flags = read_u16_at(base, cp.cp_end)?;
    let mut out = base.to_vec();
    write_u16(&mut out, cp.cp_end, transform(flags))?;
    Ok(out)
}

/// The fixed-size start of a `field_info` or `method_info` structure.
pub(super) struct MemberHeader {
    flags: u16,
    pub(super) name: u16,
    pub(super) descriptor: u16,
}

/// Change the header of the field or method with this name and descriptor.
pub(super) fn mutate_member(
    base: &[u8],
    name: &str,
    descriptor: &str,
    transform: impl FnOnce(&mut MemberHeader),
) -> Result<Vec<u8>, String> {
    let cp = parse_constant_pool(base)?;
    let mut pos = cp.cp_end;
    skip(base, &mut pos, 6)?; // access_flags, this_class, super_class
    let interfaces = usize::from(read_u16(base, &mut pos)?);
    skip(base, &mut pos, 2 * interfaces)?;
    // The field table, then the method table.
    for _ in 0..2 {
        for _ in 0..read_u16(base, &mut pos)? {
            let start = pos;
            let mut header = MemberHeader {
                flags: read_u16(base, &mut pos)?,
                name: read_u16(base, &mut pos)?,
                descriptor: read_u16(base, &mut pos)?,
            };
            let utf8 = |index: u16| cp.utf8s.get(usize::from(index)).copied().flatten();
            if utf8(header.name) == Some(name.as_bytes())
                && utf8(header.descriptor) == Some(descriptor.as_bytes())
            {
                transform(&mut header);
                let mut out = base.to_vec();
                write_u16(&mut out, start, header.flags)?;
                write_u16(&mut out, start + 2, header.name)?;
                write_u16(&mut out, start + 4, header.descriptor)?;
                return Ok(out);
            }
            skip_attrs(base, &mut pos)?;
        }
    }
    Err(format!("classfile missing member {name} {descriptor}"))
}

pub(super) fn mutate_member_flags(
    base: &[u8],
    name: &str,
    descriptor: &str,
    transform: impl FnOnce(u16) -> u16,
) -> Result<Vec<u8>, String> {
    mutate_member(base, name, descriptor, |header| {
        header.flags = transform(header.flags);
    })
}

pub(super) fn utf8_index(base: &[u8], text: &str) -> Result<u16, String> {
    parse_constant_pool(base)?
        .utf8s
        .iter()
        .position(|utf8| *utf8 == Some(text.as_bytes()))
        .and_then(|index| u16::try_from(index).ok())
        .ok_or_else(|| format!("classfile missing Utf8 {text}"))
}

fn mutate_missing_phantom_long(base: &[u8], layout: &ClassLayout) -> Result<Vec<u8>, String> {
    let mut out = base.to_vec();
    let cp_count = read_u16_at(&out, 8)?;
    let next_cp_count = cp_count
        .checked_add(1)
        .ok_or_else(|| "constant_pool_count overflow".to_string())?;
    if layout.cp_end > out.len() {
        return Err("constant pool end exceeds classfile length".to_string());
    }
    write_u16(&mut out, 8, next_cp_count)?;
    let long_entry = [5u8, 0, 0, 0, 0, 0, 0, 0, 0];
    out.splice(layout.cp_end..layout.cp_end, long_entry);
    Ok(out)
}

pub(super) fn mutate_first_line_start_pc(
    base: &[u8],
    layout: &ClassLayout,
    start_pc: u16,
) -> Result<Vec<u8>, String> {
    let mut out = base.to_vec();
    write_u16(&mut out, layout.lnt_first_start_pc_offset, start_pc)?;
    Ok(out)
}

fn mutate_append_line_table(
    base: &[u8],
    layout: &ClassLayout,
    start_pc: u16,
) -> Result<Vec<u8>, String> {
    let mut out = base.to_vec();
    let mut extra = Vec::with_capacity(12);
    extra.extend_from_slice(&layout.lnt_name_index.to_be_bytes());
    extra.extend_from_slice(&6u32.to_be_bytes());
    extra.extend_from_slice(&1u16.to_be_bytes());
    extra.extend_from_slice(&start_pc.to_be_bytes());
    extra.extend_from_slice(&1u16.to_be_bytes());

    let extra_len = u32::try_from(extra.len())
        .map_err(|_| "appended LineNumberTable length overflow".to_string())?;
    let code_len = read_u32_at(&out, layout.code_attr_len_offset)?;
    let new_code_len = code_len
        .checked_add(extra_len)
        .ok_or_else(|| "Code attribute length overflow".to_string())?;
    let attrs_count = read_u16_at(&out, layout.code_attrs_count_offset)?;
    let new_attrs_count = attrs_count
        .checked_add(1)
        .ok_or_else(|| "Code attributes_count overflow".to_string())?;
    if layout.code_attrs_end > out.len() {
        return Err("Code attribute end exceeds classfile length".to_string());
    }
    write_u32(&mut out, layout.code_attr_len_offset, new_code_len)?;
    write_u16(&mut out, layout.code_attrs_count_offset, new_attrs_count)?;
    out.splice(layout.code_attrs_end..layout.code_attrs_end, extra);
    Ok(out)
}

fn mutate_branch_offset(
    base: &[u8],
    layout: &ClassLayout,
    branch_pc: usize,
    offset: i16,
) -> Result<Vec<u8>, String> {
    let mut out = base.to_vec();
    let at = layout
        .code_offset
        .checked_add(branch_pc)
        .and_then(|value| value.checked_add(1))
        .ok_or_else(|| "branch offset position overflow".to_string())?;
    let end = at
        .checked_add(2)
        .ok_or_else(|| "branch offset range overflow".to_string())?;
    let slice = out
        .get_mut(at..end)
        .ok_or_else(|| "branch offset out of bounds".to_string())?;
    slice.copy_from_slice(&offset.to_be_bytes());
    Ok(out)
}

fn mutate_code_byte(
    base: &[u8],
    layout: &ClassLayout,
    pc: usize,
    byte: u8,
) -> Result<Vec<u8>, String> {
    let mut out = base.to_vec();
    let at = layout
        .code_offset
        .checked_add(pc)
        .ok_or_else(|| "code byte position overflow".to_string())?;
    let slot = out
        .get_mut(at)
        .ok_or_else(|| "code byte offset out of bounds".to_string())?;
    *slot = byte;
    Ok(out)
}

fn mutate_replace_stack_map(
    base: &[u8],
    layout: &ClassLayout,
    new_payload: &[u8],
) -> Result<Vec<u8>, String> {
    let mut out = base.to_vec();
    if layout.smt_payload_start > layout.smt_payload_end || layout.smt_payload_end > out.len() {
        return Err("StackMapTable splice bounds out of range".to_string());
    }
    let old_len = u32::try_from(layout.smt_payload_end - layout.smt_payload_start)
        .map_err(|_| "existing StackMapTable length overflow".to_string())?;
    let new_len = u32::try_from(new_payload.len())
        .map_err(|_| "replacement StackMapTable length overflow".to_string())?;
    let code_len = read_u32_at(&out, layout.code_attr_len_offset)?;
    let adjusted = code_len
        .checked_sub(old_len)
        .and_then(|value| value.checked_add(new_len))
        .ok_or_else(|| "Code attribute length underflow/overflow".to_string())?;
    write_u32(&mut out, layout.code_attr_len_offset, adjusted)?;
    write_u32(&mut out, layout.smt_attr_len_offset, new_len)?;
    out.splice(
        layout.smt_payload_start..layout.smt_payload_end,
        new_payload.iter().copied(),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{
        ClassLayout, mutate_append_line_table, mutate_missing_phantom_long, write_u16, write_u32,
    };

    fn sample_class() -> Vec<u8> {
        let source = "public class Probe { public static void main(String[] args) { int x = 1; if (x > 0) { x = 2; } } }\n";
        njavac::compile(
            source,
            "Probe.java",
            &njavac::library_of(
                Some(std::env::var_os("JAVA_HOME").expect("the tests need JAVA_HOME")),
                "no JDK",
            ),
        )
        .unwrap()
        .remove(0)
        .bytes
    }

    #[test]
    fn parser_rejects_truncated_headers_short_code_and_oversized_stack_map_without_panicking() {
        for truncated in [&[][..], &[0xca, 0xfe, 0xba, 0xbe][..], &[0u8; 8][..]] {
            assert!(ClassLayout::parse(truncated).is_err());
        }

        let valid = sample_class();
        let layout = ClassLayout::parse(&valid).unwrap();

        let mut short_code = valid.clone();
        write_u32(&mut short_code, layout.code_attr_len_offset, 4).unwrap();
        let err = ClassLayout::parse(&short_code).err().unwrap();
        assert!(err.contains("unexpected EOF in classfile"), "got {err}");

        let mut oversized_smt = valid.clone();
        oversized_smt.extend_from_slice(&[0u8; 64]);
        let smt_len_offset = layout.smt_attr_len_offset;
        let overshoot = (layout.code_attrs_end - layout.smt_payload_start + 16) as u32;
        write_u32(&mut oversized_smt, smt_len_offset, overshoot).unwrap();
        let err = ClassLayout::parse(&oversized_smt).err().unwrap();
        assert!(err.contains("unexpected EOF in classfile"), "got {err}");
    }

    #[test]
    fn mutators_reject_u16_counter_overflow_without_panicking() {
        let valid = sample_class();
        let layout = ClassLayout::parse(&valid).unwrap();

        let mut max_cp = valid.clone();
        write_u16(&mut max_cp, 8, u16::MAX).unwrap();
        let err = mutate_missing_phantom_long(&max_cp, &layout).unwrap_err();
        assert!(err.contains("constant_pool_count overflow"), "got {err}");

        let mut max_attrs = valid;
        write_u16(&mut max_attrs, layout.code_attrs_count_offset, u16::MAX).unwrap();
        let err = mutate_append_line_table(&max_attrs, &layout, 0).unwrap_err();
        assert!(err.contains("Code attributes_count overflow"), "got {err}");
    }
}
