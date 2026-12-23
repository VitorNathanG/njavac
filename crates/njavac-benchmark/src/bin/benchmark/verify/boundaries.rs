use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::ops::RangeInclusive;
use std::path::Path;

use njavac::{Library, SourceUnit};
use njavac_observe::{ClassSet, Termination};

use super::bytecode::check_bytecode;
use super::library_names::verify_library_names;
use super::output_paths::verify_output_paths;
use super::separate_programs::verify_separate_programs;
use super::{compile_reference, main_code_len};
use crate::Config;
use crate::correctness::{
    LazyObserver, OwnedTempRoot, behavior_problem, first_byte_diff, observation_problem,
    run_chunked,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoundaryOracle {
    JavacMatch,
    CandidateOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExpectedTermination {
    Returned,
    Threw(&'static str),
}

pub(super) struct BoundaryCase {
    pub(super) class_name: &'static str,
    oracle: BoundaryOracle,
    expected_termination: ExpectedTermination,
    source: String,
    expected_code_len: Option<RangeInclusive<usize>>,
    expected_stdout: Vec<u8>,
}

impl BoundaryCase {
    fn returned(
        class_name: &'static str,
        oracle: BoundaryOracle,
        source: String,
        expected_code_len: Option<RangeInclusive<usize>>,
        expected_stdout: Vec<u8>,
    ) -> Self {
        Self {
            class_name,
            oracle,
            expected_termination: ExpectedTermination::Returned,
            source,
            expected_code_len,
            expected_stdout,
        }
    }
}

/// Compile and verify generated boundary programs (both `javac`-matched and
/// candidate-only cases) under the persistent JVM observer with `-Xverify:all`.
pub(crate) fn verify_boundaries(
    cfg: &Config,
    verbose: bool,
    max_workers: usize,
) -> Result<String, String> {
    let java = cfg
        .java
        .as_deref()
        .ok_or_else(|| "reference JVM path was not resolved".to_string())?;
    let temp = OwnedTempRoot::new("boundaries")?;
    let cases = boundary_cases();

    let mut seen_names = BTreeSet::new();
    for case in &cases {
        if !seen_names.insert(case.class_name) {
            return Err(format!("duplicate boundary class_name {}", case.class_name));
        }
    }

    if verbose {
        println!("boundary verification ({} generated cases):", cases.len());
    }

    let results = run_chunked(
        max_workers,
        &cases,
        || LazyObserver::new(java, cfg.observer.as_path()),
        |observer, case| verify_case(observer, &cfg.library, temp.path(), case),
    )?;

    if verbose {
        for (case, (length, pass_label)) in cases.iter().zip(results) {
            println!(
                "  PASS  {}  ({length} bytes; {pass_label})",
                case.class_name
            );
        }
    }

    verify_library_names(&cfg.library)?;
    verify_output_paths(&cfg.njavac)?;
    verify_separate_programs(java, &cfg.njavac)?;

    let summary = format!("all {} cases pass", cases.len());
    if verbose {
        println!("verify-boundaries done: {summary}");
    }
    Ok(summary)
}

/// Compile the one class of a boundary case.
fn compile_case(case: &BoundaryCase, library: &Library) -> Result<Vec<u8>, String> {
    let source_file = format!("{}.java", case.class_name);
    let unit = SourceUnit {
        source: &case.source,
        source_file: &source_file,
    };
    let classes = njavac::compile(unit.source, unit.source_file, library)
        .map_err(|error| error.render(&[unit]))?;
    match <[njavac::CompiledClass; 1]>::try_from(classes) {
        Ok([class]) => Ok(class.bytes),
        Err(classes) => Err(format!(
            "{}: expected one class, found {}",
            case.class_name,
            classes.len()
        )),
    }
}

fn compile_candidate_case(case: &BoundaryCase, library: &Library) -> Result<Vec<u8>, String> {
    let candidate = compile_case(case, library)?;
    let repeat = compile_case(case, library)?;
    if let Some(offset) = first_byte_diff(&candidate, &repeat) {
        return Err(format!(
            "{}: non-deterministic njavac output (first diff at byte {offset}; lengths {} vs {})",
            case.class_name,
            candidate.len(),
            repeat.len()
        ));
    }
    if let Some(range) = &case.expected_code_len {
        let code_len = main_code_len(&candidate)?;
        if !range.contains(&code_len) {
            return Err(format!(
                "{}: main Code length {code_len} outside expected {}..={}",
                case.class_name,
                range.start(),
                range.end()
            ));
        }
    }
    check_bytecode(case, &candidate).map_err(|error| format!("{}: {error}", case.class_name))?;
    Ok(candidate)
}

/// Compile and observe one case. Return the length of its class file and a label. A
/// program that the reference compiler refuses is reported before anything else.
fn verify_case(
    observer: &mut LazyObserver<'_>,
    library: &Library,
    temp_root: &Path,
    case: &BoundaryCase,
) -> Result<(usize, &'static str), String> {
    let reference = match case.oracle {
        BoundaryOracle::JavacMatch => Some(compile_reference(
            observer,
            temp_root,
            case.class_name,
            &case.source,
        )?),
        BoundaryOracle::CandidateOnly => None,
    };
    let candidate = compile_candidate_case(case, library)?;
    let label = observe_boundary_case(observer, reference, case, &candidate)?;
    Ok((candidate.len(), label))
}

fn observe_boundary_case(
    observer: &mut LazyObserver<'_>,
    reference: Option<ClassSet>,
    case: &BoundaryCase,
    candidate: &[u8],
) -> Result<&'static str, String> {
    let (obs, pass_label) = match reference {
        Some(reference) => {
            let candidate = ClassSet::from_iter([(case.class_name, candidate)]);
            let pair = observer.observe_pair(case.class_name, &reference, &candidate)?;
            if let Some(detail) = behavior_problem(&pair) {
                return Err(format!("{}: {detail}", case.class_name));
            }
            (pair.candidate, "verifier and behavior match")
        }
        None => {
            let obs = observer.observe_class(case.class_name, candidate)?;
            if let Some(detail) = observation_problem("candidate", &obs) {
                return Err(format!("{}: {detail}", case.class_name));
            }
            (obs, "candidate-only verifier and behavior match")
        }
    };
    match case.expected_termination {
        ExpectedTermination::Returned => {
            if obs.termination != Termination::Returned {
                return Err(format!(
                    "{}: expected normal return, got {:?} (detail: {:?})",
                    case.class_name, obs.termination, obs.detail
                ));
            }
        }
        ExpectedTermination::Threw(expected_detail) => {
            if obs.termination != Termination::Threw || obs.detail != expected_detail {
                return Err(format!(
                    "{}: expected Threw({expected_detail:?}), got {:?} (detail: {:?})",
                    case.class_name, obs.termination, obs.detail
                ));
            }
        }
    }
    if obs.stderr.total_length != 0 {
        return Err(format!(
            "{}: expected empty stderr, got {} bytes",
            case.class_name, obs.stderr.total_length
        ));
    }
    if obs.stdout.prefix != case.expected_stdout
        || obs.stdout.total_length != case.expected_stdout.len() as u64
    {
        return Err(format!(
            "{}: stdout mismatch (expected {} bytes, got {} prefix bytes / {} total bytes)",
            case.class_name,
            case.expected_stdout.len(),
            obs.stdout.prefix.len(),
            obs.stdout.total_length
        ));
    }
    Ok(pass_label)
}

fn boundary_cases() -> Vec<BoundaryCase> {
    vec![
        BoundaryCase::returned(
            "$Probe$0",
            BoundaryOracle::JavacMatch,
            "public class $Probe$0 {\n    public static void main(String[] args) {\n        System.out.println(42);\n    }\n}\n".to_string(),
            None,
            b"42\n".to_vec(),
        ),
        long_conditional_narrow(),
        long_conditional_fat(),
        long_goto_fat(),
        localized_relax_branches(),
        live_stack_widened_conditional(),
        near_limit_modified_utf8(),
        ascii_string_65535(),
        over_65535_source_lines(),
        all_over_65535_source_lines(),
        near_limit_code_length(),
        jls_first_const_folding(),
        jls_first_switch_and_loop_folding(),
        lazy_frame_locals_matrix(),
        widened_mid_condition_assign(),
        long_backward_while_goto(),
        long_backward_do_cond(),
        switch_padding_and_widening(),
        max_param_slots(),
        dead_clinit_tail(),
        jls_first_static_constant_value(),
        class_named_system(),
        class_named_math(),
        variables_named_as_classes(),
        jls_first_unicode_surrogate_backslash(),
        ascii_constant_value_65535(),
        widened_ref_branches_and_locals(),
        ascii_concat_65535(),
        chunked_object_compound_concat(),
        zero_arg_leading_concat(),
        widened_string_switch_collision(),
        array_dims_255(),
        widened_array_assign(),
        widened_array_compound(),
        widened_array_initializer(),
        colliding_array_lca_merge(),
        large_array_initializer_stack(),
        chunked_string_array_concat(),
        chunked_object_array_concat(),
        jls_first_null_cond_array_length(),
        jls_first_null_cond_array_clone(),
        jls_first_null_cond_ref_array_index(),
        jls_first_null_cond_field(),
        jls_first_null_cond_field_store(),
        jls_first_null_cond_field_update(),
        jls_first_null_cond_call(),
        jls_first_null_cond_string_call(),
        jls_first_null_cond_string_to_string(),
        widened_before_creation(),
        widened_creation_arguments(),
    ]
}

fn write_wide_slot_preamble(out: &mut String, class_name: &str, init_x: i32, extra: Option<&str>) {
    let _ = writeln!(out, "public class {class_name} {{");
    let _ = writeln!(out, "    public static void main(String[] args) {{");
    for idx in 0..127 {
        let _ = writeln!(out, "        long p{idx:03};");
    }
    let _ = writeln!(out, "        int p255;");
    let _ = writeln!(out, "        int x = {init_x};");
    if let Some(extra) = extra {
        let _ = writeln!(out, "        {extra}");
    }
}

fn write_wide_adds_by(out: &mut String, indent: &str, var: &str, addend: &str, count: usize) {
    for chunk_start in (0..count).step_by(16) {
        let chunk_len = (count - chunk_start).min(16);
        out.push_str(indent);
        for i in 0..chunk_len {
            if i > 0 {
                out.push(' ');
            }
            let _ = write!(out, "{var} += {addend};");
        }
        out.push('\n');
    }
    let _ = writeln!(out, "{indent}{var} = -{var};");
}

fn write_wide_adds_for(out: &mut String, indent: &str, var: &str, count: usize) {
    write_wide_adds_by(out, indent, var, var, count);
}

fn write_wide_adds(out: &mut String, count: usize) {
    write_wide_adds_for(out, "            ", "x", count);
}

fn long_conditional_narrow() -> BoundaryCase {
    let mut source = String::with_capacity(24_000);
    write_wide_slot_preamble(&mut source, "LongConditionalNarrow", -1, None);
    source.push_str("        if (x > 0) {\n");
    write_wide_adds(&mut source, 2_500);
    source.push_str("        }\n");
    source.push_str("        System.out.println(x);\n    }\n}\n");
    BoundaryCase::returned(
        "LongConditionalNarrow",
        BoundaryOracle::JavacMatch,
        source,
        Some(32_000..=32_767),
        b"-1\n".to_vec(),
    )
}

fn long_conditional_fat() -> BoundaryCase {
    let mut source = String::with_capacity(26_000);
    write_wide_slot_preamble(&mut source, "LongConditionalFat", -1, Some("int v1 = 5;"));
    source.push_str("        if (x > 0) {\n");
    write_wide_adds(&mut source, 2_600);
    source.push_str("        }\n");
    source.push_str("        if (v1 > 0) {\n            v1++;\n        }\n");
    source.push_str("        System.out.println(x);\n");
    source.push_str("        System.out.println(v1);\n");
    source.push_str("        System.out.println(v1 > 0);\n");
    source.push_str("        System.out.println(v1 < 0);\n");
    source.push_str("        System.out.println(v1 == 6);\n");
    source.push_str("    }\n}\n");
    BoundaryCase::returned(
        "LongConditionalFat",
        BoundaryOracle::JavacMatch,
        source,
        Some(33_000..=65_535),
        b"-1\n6\ntrue\nfalse\ntrue\n".to_vec(),
    )
}

fn long_goto_fat() -> BoundaryCase {
    let mut source = String::with_capacity(26_000);
    write_wide_slot_preamble(&mut source, "LongGotoFat", 1, None);
    source.push_str("        if (x > 0) {\n            x++;\n        } else {\n");
    write_wide_adds(&mut source, 2_600);
    source.push_str("        }\n");
    source.push_str("        System.out.println(x);\n    }\n}\n");
    BoundaryCase::returned(
        "LongGotoFat",
        BoundaryOracle::JavacMatch,
        source,
        Some(33_000..=65_535),
        b"2\n".to_vec(),
    )
}

fn localized_relax_branches() -> BoundaryCase {
    // Declare `v1` in narrow slot 1 before the 127 wide-slot padding `long`s so
    // each short `if` encodes in 7 bytes narrow (61,846 bytes total <= 65,535),
    // whereas global fat expansion (as in `javac 25.0.2`) requires 81,846 bytes.
    let mut source = String::with_capacity(140_000);
    source.push_str(
        "public class LocalizedRelaxBranches {\n    public static void main(String[] args) {\n        int v1 = 1;\n",
    );
    for idx in 0..127 {
        let _ = writeln!(source, "        long p{idx:03};");
    }
    source.push_str("        int x = -1;\n        if (x > 0) {\n");
    write_wide_adds(&mut source, 2_600);
    source.push_str("        }\n");
    for _ in 0..2_000 {
        source.push_str("        if (v1 > 0) { v1++; }\n");
    }
    for _ in 0..2_000 {
        source.push_str("        if (v1 < 0) { v1--; }\n");
    }
    source.push_str("        System.out.println(v1);\n        System.out.println(x);\n    }\n}\n");
    BoundaryCase::returned(
        "LocalizedRelaxBranches",
        BoundaryOracle::CandidateOnly,
        source,
        Some(60_000..=65_535),
        b"2001\n-1\n".to_vec(),
    )
}

fn write_balanced_and(out: &mut String, count: usize, start_idx: usize) {
    if count == 1 {
        if start_idx.is_multiple_of(2) {
            out.push_str("x > 0");
        } else {
            out.push_str("x != 0");
        }
        return;
    }
    let left = count / 2;
    out.push('(');
    write_balanced_and(out, left, start_idx);
    out.push_str(" && ");
    write_balanced_and(out, count - left, start_idx + left);
    out.push(')');
}

fn live_stack_widened_conditional() -> BoundaryCase {
    let mut source = String::with_capacity(72_000);
    write_wide_slot_preamble(&mut source, "LiveStackWidenedConditional", 1, None);
    source.push_str("        System.out.println(");
    write_balanced_and(&mut source, 4_700, 0);
    source.push_str(");\n    }\n}\n");
    BoundaryCase::returned(
        "LiveStackWidenedConditional",
        BoundaryOracle::JavacMatch,
        source,
        Some(32_900..=33_500),
        b"true\n".to_vec(),
    )
}

fn near_limit_modified_utf8() -> BoundaryCase {
    const UNITS: usize = 8_191;
    const TAIL_A: usize = 7;

    let mut literal = String::with_capacity(UNITS * 15 + TAIL_A);
    for _ in 0..UNITS {
        literal.push_str("A\\0\\u0080\\u0800");
    }
    for _ in 0..TAIL_A {
        literal.push('A');
    }

    let mut expected_stdout = Vec::with_capacity(UNITS * 7 + TAIL_A + 1);
    for _ in 0..UNITS {
        expected_stdout.extend_from_slice(&[0x41, 0x00, 0xc2, 0x80, 0xe0, 0xa0, 0x80]);
    }
    expected_stdout.extend_from_slice(&[0x41; TAIL_A]);
    expected_stdout.push(b'\n');

    let source = format!(
        "public class NearLimitModifiedUtf8 {{\n    public static void main(String[] args) {{\n        System.out.println(\"{literal}\");\n    }}\n}}\n"
    );
    BoundaryCase::returned(
        "NearLimitModifiedUtf8",
        BoundaryOracle::JavacMatch,
        source,
        None,
        expected_stdout,
    )
}

fn ascii_string_65535() -> BoundaryCase {
    let literal = "a".repeat(65_535);
    let mut expected_stdout = Vec::with_capacity(65_536);
    expected_stdout.extend_from_slice(literal.as_bytes());
    expected_stdout.push(b'\n');
    let source = format!(
        "public class AsciiString65535 {{\n    public static void main(String[] args) {{\n        System.out.println(\"{literal}\");\n    }}\n}}\n"
    );
    BoundaryCase::returned(
        "AsciiString65535",
        BoundaryOracle::CandidateOnly,
        source,
        None,
        expected_stdout,
    )
}

fn over_65535_source_lines() -> BoundaryCase {
    let mut source = String::with_capacity(66_000);
    source.push_str(
        "public class Over65535SourceLines {\n    public static void main(String[] args) {\n        System.out.println(1);\n",
    );
    for _ in 0..65_531 {
        source.push('\n');
    }
    source.push_str(
        "        System.out.println(2);\n        System.out.println(3);\n        System.out.println(4);\n    }\n}\n",
    );
    BoundaryCase::returned(
        "Over65535SourceLines",
        BoundaryOracle::JavacMatch,
        source,
        None,
        b"1\n2\n3\n4\n".to_vec(),
    )
}

fn all_over_65535_source_lines() -> BoundaryCase {
    let mut source = String::with_capacity(66_000);
    for _ in 0..65_535 {
        source.push('\n');
    }
    source.push_str(
        "public class AllOver65535SourceLines {\n    public static void main(String[] args) {\n        System.out.println(1);\n    }\n}\n",
    );
    BoundaryCase::returned(
        "AllOver65535SourceLines",
        BoundaryOracle::JavacMatch,
        source,
        None,
        b"1\n".to_vec(),
    )
}

fn near_limit_code_length() -> BoundaryCase {
    const INCREMENTS: usize = 21_820;
    let mut source = String::with_capacity(INCREMENTS * 6 + 128);
    source.push_str("public class NearLimitCodeLength {\n    public static void main(String[] args) {\n        int v0 = 0; ");
    for _ in 0..INCREMENTS {
        source.push_str("v0++; ");
    }
    source.push_str("System.out.println(v0);\n    }\n}\n");
    BoundaryCase::returned(
        "NearLimitCodeLength",
        BoundaryOracle::JavacMatch,
        source,
        Some(65_000..=65_535),
        format!("{INCREMENTS}\n").into_bytes(),
    )
}

fn jls_first_const_folding() -> BoundaryCase {
    let source = "\
public class JlsFirstConstFolding {
    public static void main(String[] args) {
        System.out.println(-1L >>> 1L);
        byte b0 = (int) (1L >>> 1L);
        byte b1 = (int) (-9223372036854775808L >>> 63L);
        byte b2 = (int) (-1L >>> 57L);
        byte b3 = (int) (-1L >>> 122L);
        byte b4 = (int) (-1L >>> -5L);
        byte b5 = (int) (1L >>> 64L);
        byte b6 = (int) (-1L >>> 4294967356L);
        System.out.println(b0);
        System.out.println(b1);
        System.out.println(b2);
        System.out.println(b3);
        System.out.println(b4);
        System.out.println(b5);
        System.out.println(b6);
        int d0;
        if ((1L >>> 1L) == 0L) { d0 = 10; }
        System.out.println(d0);
        int d1;
        if ((boolean) (true || 1 / 0 == 0)) { d1 = 11; }
        System.out.println(d1);
        int d2;
        if ((true || 1 % 0 == 0) == true) { d2 = 12; }
        System.out.println(d2);
        int d3;
        if ((false && 1L / 0L == 0L) == false) { d3 = 13; }
        System.out.println(d3);
        int d4;
        if (!((boolean) (false && 1L % 0L == 0L))) { d4 = 14; }
        System.out.println(d4);
        System.out.println((true || 1 / 0 == 0) == true);
        System.out.println((false && 1L % 0L == 0L) == false);
        System.out.println((boolean) (true || 1 / 0 == 0));
        System.out.println((boolean) (false && 1L % 0L == 0L));
        byte c0 = true ? 1 : 1 / 0;
        byte c1 = false ? 1L % 0L == 0L ? 1 : 2 : 3;
        final int FC = true ? 1 : 1 / 0;
        byte c2 = FC;
        final long FL = -1L;
        byte c3 = (int) (FL >>> 57L);
        System.out.println(c0);
        System.out.println(c1);
        System.out.println(c2);
        System.out.println(c3);
        final int d5;
        do { d5 = 15; } while ((1L >>> 1L) != 0L);
        System.out.println(d5);
        final int d6;
        do { d6 = 16; } while (false && 1 / 0 == 0);
        System.out.println(d6);
    }
}
"
    .to_string();
    let expected_stdout =
        b"9223372036854775807\n0\n1\n127\n63\n31\n1\n15\n10\n11\n12\n13\n14\ntrue\ntrue\ntrue\nfalse\n1\n3\n1\n127\n15\n16\n"
            .to_vec();
    BoundaryCase::returned(
        "JlsFirstConstFolding",
        BoundaryOracle::CandidateOnly,
        source,
        None,
        expected_stdout,
    )
}

fn jls_first_switch_and_loop_folding() -> BoundaryCase {
    let source = "\
public class JlsFirstSwitchAndLoopFolding {
    public static void main(String[] args) {
        OUT:
        for (int s = 0; ; s++) {
            String k;
            switch (s) {
                case (int) (1L >>> 1L):
                    System.out.println(100);
                    k = \"0\";
                    break;
                case (true ? 1 : 1 / 0):
                    System.out.println(201);
                    k = \"ok\";
                    break;
                default:
                    System.out.println(302);
                    k = \"other\";
                    break;
            }
            switch (k) {
                case \"\" + (1L >>> 1L):
                    System.out.println(400);
                    break;
                case true ? \"ok\" : \"\" + 1 / 0:
                    System.out.println(501);
                    break;
                default:
                    System.out.println(602);
                    break OUT;
            }
        }
        int w0;
        while ((1L >>> 1L) == 0L) {
            w0 = 1;
            break;
        }
        int w1;
        while (true || 1 / 0 == 0) {
            w1 = 2;
            break;
        }
        int f0;
        for (; (1L >>> 1L) == 0L; ) {
            f0 = 3;
            break;
        }
        int f1;
        for (; true || 1 / 0 == 0; ) {
            f1 = 4;
            break;
        }
        System.out.println(w0);
        System.out.println(w1);
        System.out.println(f0);
        System.out.println(f1);
    }
}
"
    .to_string();
    BoundaryCase::returned(
        "JlsFirstSwitchAndLoopFolding",
        BoundaryOracle::CandidateOnly,
        source,
        None,
        b"100\n400\n201\n501\n302\n602\n1\n2\n3\n4\n".to_vec(),
    )
}

/// Generated `JavacMatch` matrix covering lazy `frame_locals` materialization
/// across all value-position branching forms, live operand stacks, `Always`
/// taken-arm updates, strict intermediate `if` intersections with arm-local
/// branches, and multi-word category-1/category-2 locals with interior `Top`
/// holes read after branches.
fn lazy_frame_locals_matrix() -> BoundaryCase {
    let mut source = String::from(
        "public class LazyFrameLocalsMatrix {
    public static void main(String[] args) {
        int i0 = 1;
        int i1 = 2;
        int i2 = 3;
        int i3 = 4;
        boolean flag = true;
        boolean p = true;
        boolean q = false;
        boolean c0 = i0 < i1;
        boolean c1;
        c1 = i0 < i1;
        flag &= i0 > i1;
        System.out.println(c0);
        System.out.println(c1);
        System.out.println(flag);
        boolean flag1 = true;
        int fresh_flag1 = 6;
        flag1 &= (i0 < i1) && false;
        System.out.println(flag1);
        System.out.println(fresh_flag1);
        int fresh_call = 7;
        System.out.println(i0 < i1);
        System.out.println(fresh_call);
        int fresh_b0 = 9;
        boolean b0 = p & (i0 > i1);
        boolean b1 = (i0 > i1) & p;
        boolean b2 = (i0 < i1) ^ (i2 > i3);
        boolean b3 = (boolean) (i0 < i1);
        boolean b4 = !p;
        boolean b5 = p && q;
        boolean b6 = p || q;
        boolean b7 = (i0 < i1) && false;
        boolean b8 = (i0 < i1) || true;
        boolean b9 = true && (i0 < i1);
        boolean b10 = false || (i0 < i1);
        System.out.println(fresh_b0);
        System.out.println(b0);
        System.out.println(b1);
        System.out.println(b2);
        System.out.println(b3);
        System.out.println(b4);
        System.out.println(b5);
        System.out.println(b6);
        System.out.println(b7);
        System.out.println(b8);
        System.out.println(b9);
        System.out.println(b10);
        System.out.println(i0 + i1 + i2 + i3);
        int a0 = 10;
        int at;
        if ((i0 < i1) || true) {
            at = a0 + 1;
        }
        System.out.println(i0 < i2);
        System.out.println(at);
        int a1 = 20;
        int af;
        if ((i0 < i1) && false) {
        } else {
            af = a1 + 2;
        }
        System.out.println(i0 < i2);
        System.out.println(af);
        int m0 = 5;
        int my;
        int mz;
        int mw;
        if (i0 < i1) {
            mz = 100;
            my = m0 + mz;
            System.out.println(mz > m0);
        } else {
            mw = 200;
            my = m0 + mw;
            System.out.println(mw > m0);
        }
        System.out.println(my);
        int rt;
        if (i0 < i1) {
            rt = 30;
            System.out.println(rt > i0);
        } else {
            System.out.println(i0 < i2);
        }
",
    );
    // 50 additional method-scope locals push simultaneously active locals past
    // 64 with category-1/2 types and interior unassigned holes on both sides of 64.
    let mut int_names = Vec::new();
    let mut long_names = Vec::new();
    let mut double_names = Vec::new();
    let mut float_names = Vec::new();
    let mut sum_i = 0i32;
    let mut sum_l = 0i64;
    let mut sum_d = 0.0f64;
    let mut sum_f = 0.0f32;
    for i in 0..50usize {
        if i == 10 {
            let _ = writeln!(source, "        int hole_i{i};");
        } else if i == 40 {
            let _ = writeln!(source, "        long hole_l{i};");
        } else {
            match i % 4 {
                0 => {
                    let v = (i + 1) as i32;
                    let _ = writeln!(source, "        int w{i} = {v};");
                    int_names.push(format!("w{i}"));
                    sum_i += v;
                }
                1 => {
                    let v = i as i64;
                    let _ = writeln!(source, "        long w{i} = {v}L;");
                    long_names.push(format!("w{i}"));
                    sum_l += v;
                }
                2 => {
                    let v = i as f64 + 0.5;
                    let _ = writeln!(source, "        double w{i} = {i}.5;");
                    double_names.push(format!("w{i}"));
                    sum_d += v;
                }
                _ => {
                    let v = i as f32 + 0.25;
                    let _ = writeln!(source, "        float w{i} = {i}.25f;");
                    float_names.push(format!("w{i}"));
                    sum_f += v;
                }
            }
        }
    }
    // Keep the arm-local branching println last in both arms (here and in the
    // earlier merge above) so both arm snapshots remain populated at merge time.
    let _ = writeln!(source, "        int after;");
    let _ = writeln!(source, "        int arm_t;");
    let _ = writeln!(source, "        int arm_e;");
    let _ = writeln!(source, "        if (w0 < w4) {{");
    let _ = writeln!(source, "            arm_t = 10;");
    let _ = writeln!(source, "            after = arm_t + 1;");
    let _ = writeln!(source, "            System.out.println(arm_t > w0);");
    let _ = writeln!(source, "        }} else {{");
    let _ = writeln!(source, "            arm_e = 20;");
    let _ = writeln!(source, "            after = arm_e + 2;");
    let _ = writeln!(source, "            System.out.println(arm_e > w0);");
    let _ = writeln!(source, "        }}");
    let _ = writeln!(source, "        int sum_i = {};", int_names.join(" + "));
    let _ = writeln!(source, "        long sum_l = {};", long_names.join(" + "));
    let _ = writeln!(
        source,
        "        double sum_d = {};",
        double_names.join(" + ")
    );
    let _ = writeln!(source, "        float sum_f = {};", float_names.join(" + "));
    source.push_str(
        "        System.out.println(sum_i);
        System.out.println(sum_l);
        System.out.println(sum_d);
        System.out.println(sum_f);
        System.out.println(after);
    }
}
",
    );
    let expected_stdout = format!(
        concat!(
            "true\ntrue\nfalse\n",
            "false\n6\ntrue\n7\n",
            "9\nfalse\nfalse\ntrue\ntrue\nfalse\nfalse\ntrue\nfalse\ntrue\ntrue\ntrue\n10\n",
            "true\n11\n",
            "true\n22\n",
            "true\n105\n",
            "true\n",
            "true\n",
            "{sum_i}\n{sum_l}\n{sum_d:.1}\n{sum_f:.1}\n11\n",
        ),
        sum_i = sum_i,
        sum_l = sum_l,
        sum_d = sum_d,
        sum_f = sum_f,
    )
    .into_bytes();
    BoundaryCase::returned(
        "LazyFrameLocalsMatrix",
        BoundaryOracle::JavacMatch,
        source,
        None,
        expected_stdout,
    )
}

/// Generated `JavacMatch` boundary case nesting both a widened `Compare`
/// conditional (`if ((x = 1) < 2)`) and a widened leaf-assignment conditional
/// (`if (b = ((y = 1) > 0))`) around one shared ~33 KB inner body so total code
/// length stays well below 65,535 bytes while exercising widened fallthrough
/// locals, `APPEND`, `SAME_LOCALS_1`, `FULL`, `CHOP(1)`, and `CHOP(3)`.
fn widened_mid_condition_assign() -> BoundaryCase {
    let mut source = String::with_capacity(28_000);
    source.push_str(
        "public class WidenedMidConditionAssign {
    public static void main(String[] args) {
        int x;
        if ((x = 1) < 2) {
            int r1 = x;
            boolean b;
            int y;
            if (b = ((y = 1) > 0)) {
                int r2 = y;
                if (b) {
                    r1 += r2;
                }
                {
",
    );
    for idx in 0..125 {
        let _ = writeln!(source, "                    long p{idx:03};");
    }
    source.push_str("                    int p = 1;\n");
    source.push_str("                    int step = 1;\n");
    write_wide_adds_by(&mut source, "                    ", "p", "step", 2_600);
    source.push_str(
        "                    System.out.println(p);
                }
            }
            System.out.println(r1);
            System.out.println(b);
            System.out.println(y);
        }
        System.out.println(x);
    }
}
",
    );
    BoundaryCase::returned(
        "WidenedMidConditionAssign",
        BoundaryOracle::JavacMatch,
        source,
        Some(33_000..=65_535),
        b"-2601\n2\ntrue\n1\n1\n".to_vec(),
    )
}

fn long_backward_while_goto() -> BoundaryCase {
    let mut source = String::with_capacity(26_000);
    write_wide_slot_preamble(
        &mut source,
        "LongBackwardWhileGoto",
        1,
        Some("int i = 0;\n        int acc = 0;"),
    );
    source.push_str("        while (i < 3) {\n");
    source.push_str("            acc = acc * 31 + i + 7;\n");
    write_wide_adds_by(&mut source, "            ", "x", "acc", 2_600);
    source.push_str("            i++;\n        }\n");
    source.push_str("        System.out.println(acc);\n");
    source.push_str("        System.out.println(i);\n");
    source.push_str("        System.out.println(x);\n    }\n}\n");
    BoundaryCase::returned(
        "LongBackwardWhileGoto",
        BoundaryOracle::JavacMatch,
        source,
        Some(33_000..=65_535),
        b"6984\n3\n-17591601\n".to_vec(),
    )
}

fn long_backward_do_cond() -> BoundaryCase {
    // Declare `t` at slot 1 before `i` and the wide-slot padding locals so
    // the widened backward conditional exercises an interior `Top -> Integer` slot
    // transition between `loop_head` and the fallthrough frame at `cond.pc + 8`.
    let mut source = String::with_capacity(26_000);
    source.push_str("public class LongBackwardDoCond {\n");
    source.push_str("    public static void main(String[] args) {\n");
    source.push_str("        int t;\n");
    source.push_str("        int i = 0;\n");
    for idx in 0..127 {
        let _ = writeln!(source, "        long p{idx:03};");
    }
    source.push_str("        int x = 1;\n");
    source.push_str("        int acc = 0;\n");
    source.push_str("        do {\n");
    source.push_str("            acc = acc * 31 + i + 7;\n");
    write_wide_adds_by(&mut source, "            ", "x", "acc", 2_600);
    source.push_str("            i++;\n");
    source.push_str("        } while ((t = i) < 3);\n");
    source.push_str("        System.out.println(acc);\n");
    source.push_str("        System.out.println(t);\n");
    source.push_str("        System.out.println(x);\n    }\n}\n");
    BoundaryCase::returned(
        "LongBackwardDoCond",
        BoundaryOracle::JavacMatch,
        source,
        Some(33_000..=65_535),
        b"6984\n3\n-17591601\n".to_vec(),
    )
}

fn switch_padding_and_widening() -> BoundaryCase {
    // One >32 KB widened conditional (+5 bytes, never +2 GOTO_W) precedes a loop
    // containing both a dense tableswitch and a sparse lookupswitch so relaxation
    // shifts the first switch's alignment padding and relocates every downstream
    // switch target and StackMapTable frame by +4 or +8 bytes.
    let mut source = String::with_capacity(28_000);
    write_wide_slot_preamble(&mut source, "SwitchPaddingAndWidening", -1, None);
    source.push_str("        if (x > 0) {\n");
    write_wide_adds(&mut source, 2_600);
    source.push_str("        }\n");
    source.push_str(
        "        for (int k = 0; k <= 4; k++) {
            switch (k) {
                case 0:
                    System.out.println(10);
                    break;
                case 1:
                    System.out.println(11);
                    break;
                case 2:
                    System.out.println(12);
                    break;
                default:
                    System.out.println(19);
                    break;
            }
            switch (k * 1000) {
                case 0:
                    System.out.println(20);
                    break;
                case 2000:
                    System.out.println(22);
                    break;
                case 4000:
                    System.out.println(24);
                    break;
                default:
                    System.out.println(29);
                    break;
            }
        }
        System.out.println(x);
    }
}
",
    );
    BoundaryCase::returned(
        "SwitchPaddingAndWidening",
        BoundaryOracle::JavacMatch,
        source,
        Some(33_000..=65_535),
        b"10\n20\n11\n29\n12\n22\n19\n29\n19\n24\n-1\n".to_vec(),
    )
}

fn max_param_slots() -> BoundaryCase {
    let mut source = String::with_capacity(16_000);
    source.push_str("public class MaxParamSlots {\n");

    // 127 longs + 1 int = 255 parameter slots (0..=254); locals occupy slots 255 and 256.
    source.push_str("    static long sumWide(long p0");
    for i in 1..127 {
        let _ = write!(source, ", long p{i}");
    }
    source.push_str(", int tail) {\n");
    source.push_str("        int s255 = tail + 1;\n");
    source.push_str("        int s256;\n");
    source.push_str("        if (s255 > 0) {\n            s256 = s255 + 10;\n        } else {\n            s256 = -1;\n        }\n");
    source.push_str("        long acc = s255 + s256;\n");
    for i in 0..127 {
        let _ = writeln!(source, "        acc += p{i};");
    }
    source.push_str("        return acc;\n    }\n");

    // 255 ints = 255 parameter slots (0..=254); locals occupy slots 255 and 256.
    source.push_str("    static int sumInts(int p0");
    for i in 1..255 {
        let _ = write!(source, ", int p{i}");
    }
    source.push_str(") {\n");
    source.push_str("        int s255 = p254 + 2;\n");
    source.push_str("        int s256;\n");
    source.push_str("        if (s255 > 0) {\n            s256 = s255 * 2;\n        } else {\n            s256 = 0;\n        }\n");
    source.push_str("        int acc = s255 + s256;\n");
    for i in 0..255 {
        let _ = writeln!(source, "        acc += p{i};");
    }
    source.push_str("        return acc;\n    }\n");

    source.push_str("    public static void main(String[] args) {\n");
    source.push_str("        System.out.println(sumWide(1L");
    let mut sum_wide: i64 = 1;
    for i in 1..127i64 {
        let v = i + 1;
        let _ = write!(source, ", {v}L");
        sum_wide += v;
    }
    source.push_str(", 5));\n");
    // s255 = 6, s256 = 16 -> +22
    sum_wide += 22;

    source.push_str("        System.out.println(sumInts(1");
    let mut sum_ints: i32 = 1;
    for i in 1..255i32 {
        let v = i + 1;
        let _ = write!(source, ", {v}");
        sum_ints += v;
    }
    source.push_str("));\n    }\n}\n");
    // p254 = 255 -> s255 = 257, s256 = 514 -> +771
    sum_ints += 771;

    BoundaryCase::returned(
        "MaxParamSlots",
        BoundaryOracle::JavacMatch,
        source,
        None,
        format!("{sum_wide}\n{sum_ints}\n").into_bytes(),
    )
}

fn dead_clinit_tail() -> BoundaryCase {
    let source = "\
public class DeadClinitTail {
    static int flag = 1;
    static {
        System.out.println(10);
        if (true) {
            if (flag == 1) {
                int boom = 1 / 0;
            }
            while (true) {}
        }
    }
    static int dead = 999999;
    static {
        System.out.println(888888);
    }
    public static void main(String[] args) {}
}
"
    .to_string();
    BoundaryCase {
        class_name: "DeadClinitTail",
        oracle: BoundaryOracle::JavacMatch,
        expected_termination: ExpectedTermination::Threw(
            "java.lang.ExceptionInInitializerError: java.lang.ArithmeticException: / by zero\nDeadClinitTail.<clinit>(DeadClinitTail.java:7)",
        ),
        source,
        expected_code_len: None,
        expected_stdout: b"10\n".to_vec(),
    }
}

fn jls_first_static_constant_value() -> BoundaryCase {
    let source = "\
public class JlsFirstStaticConstantValue {
    static {
        System.out.println(JlsFirstStaticConstantValue.L);
        System.out.println(JlsFirstStaticConstantValue.X);
        System.out.println(JlsFirstStaticConstantValue.B);
        System.out.println(JlsFirstStaticConstantValue.S_SHIFT);
        System.out.println(JlsFirstStaticConstantValue.S_COND);
    }
    static final long L = 8L >>> 1L;
    static final int X = true ? 1 : 1 / 0;
    static final boolean B = true || 1 / 0 == 0;
    static final String S_SHIFT = \"\" + (8L >>> 1L);
    static final String S_COND = true ? \"ok\" : \"\" + 1 / 0;
    public static void main(String[] args) {}
}
"
    .to_string();
    BoundaryCase::returned(
        "JlsFirstStaticConstantValue",
        BoundaryOracle::CandidateOnly,
        source,
        None,
        b"4\n1\ntrue\n4\nok\n".to_vec(),
    )
}

fn class_named_system() -> BoundaryCase {
    let source = "\
public class System {
    static final int V = 30;
    static int helper() {
        return 12;
    }
    public static void main(String[] args) {
        if (System.helper() + System.V != 42) {
            int x = 1 / 0;
        }
    }
}
"
    .to_string();
    BoundaryCase::returned(
        "System",
        BoundaryOracle::CandidateOnly,
        source,
        None,
        Vec::new(),
    )
}

fn class_named_math() -> BoundaryCase {
    let source = "\
public class Math {
    static int abs(int x) {
        return 42;
    }
    public static void main(String[] args) {
        System.out.println(Math.abs(-1));
    }
}
";
    BoundaryCase::returned(
        "Math",
        BoundaryOracle::JavacMatch,
        source.to_string(),
        None,
        b"42\n".to_vec(),
    )
}

fn variables_named_as_classes() -> BoundaryCase {
    let source = "\
public class VariablesNamedAsClasses {
    static int[] Integer = {7, 8, 9};
    public static void main(String[] args) {
        String Long = \"abcd\";
        System.out.println(Integer.length);
        System.out.println(Long.length());
    }
}
";
    BoundaryCase::returned(
        "VariablesNamedAsClasses",
        BoundaryOracle::JavacMatch,
        source.to_string(),
        None,
        b"3\n4\n".to_vec(),
    )
}

fn jls_first_unicode_surrogate_backslash() -> BoundaryCase {
    let source = "\
public class JlsFirstUnicodeSurrogateBackslash {
    static String id(String s) {
        return s;
    }
    public static void main(String[] args) {
        // \\uD800\\\\u000a class Bad {
        System.out.println(\"\\uD800\\\\u006e\" == \"\\uD800\\134u006e\");
        System.out.println(\"\\uD800\\\\u006e\" == \"\\uD800\\n\");
        String runtimeVal = id(\"\\uD800\\\\u006e\");
        String expectedOctal = id(\"\\uD800\\134u006e\");
        String wrongNewline = id(\"\\uD800\\n\");
        System.out.println(runtimeVal == expectedOctal);
        System.out.println(runtimeVal == wrongNewline);
        System.out.println(runtimeVal);
    }
}
"
    .to_string();
    BoundaryCase::returned(
        "JlsFirstUnicodeSurrogateBackslash",
        BoundaryOracle::CandidateOnly,
        source,
        None,
        b"true\nfalse\ntrue\nfalse\n?\\u006e\n".to_vec(),
    )
}

fn ascii_constant_value_65535() -> BoundaryCase {
    let literal = "a".repeat(65_535);
    let mut expected_stdout = Vec::with_capacity(65_536);
    expected_stdout.extend_from_slice(literal.as_bytes());
    expected_stdout.push(b'\n');
    let source = format!(
        "public class AsciiConstantValue65535 {{\n    static final String S = \"{literal}\";\n    public static void main(String[] args) {{\n        System.out.println(S);\n    }}\n}}\n"
    );
    BoundaryCase::returned(
        "AsciiConstantValue65535",
        BoundaryOracle::CandidateOnly,
        source,
        None,
        expected_stdout,
    )
}

fn widened_ref_branches_and_locals() -> BoundaryCase {
    let mut source = String::with_capacity(32_000);
    write_wide_slot_preamble(
        &mut source,
        "WidenedRefBranchesAndLocals",
        0,
        Some(
            "int hits = 0;\n        Object r1 = null, r2 = null, r3 = null, r4 = null, r5 = null, r6 = null;",
        ),
    );
    source.push_str(
        "        for (int i = 0; i < 6; i++) {\n\
         \x20           if (i == 0) { r1 = \"a\"; r2 = \"a\"; r3 = \"a\"; r4 = \"a\"; r5 = \"a\"; r6 = \"b\"; }\n\
         \x20           else if (i == 1) { r1 = null; r2 = null; r3 = \"a\"; r4 = \"a\"; r5 = \"a\"; r6 = \"b\"; }\n\
         \x20           else if (i == 2) { r1 = null; r2 = \"a\"; r3 = \"a\"; r4 = \"b\"; r5 = \"a\"; r6 = \"b\"; }\n\
         \x20           else if (i == 3) { r1 = null; r2 = \"a\"; r3 = \"a\"; r4 = \"a\"; r5 = \"a\"; r6 = \"a\"; }\n\
         \x20           else if (i == 4) { r1 = null; r2 = \"a\"; r3 = \"a\"; r4 = \"a\"; r5 = \"a\"; r6 = \"b\"; }\n\
         \x20           else { r1 = null; r2 = args; r3 = args; r4 = args; r5 = args; r6 = null; }\n\
         \x20           if (r1 == null && r2 != null && r3 == r4 && r5 != r6) {\n",
    );
    write_wide_adds(&mut source, 2_600);
    source.push_str(
        "                hits |= 1 << i;\n\
         \x20           }\n\
         \x20       }\n\
         \x20       System.out.println(hits);\n\
         \x20       System.out.println(x);\n\
         \x20   }\n\
         }\n",
    );
    BoundaryCase::returned(
        "WidenedRefBranchesAndLocals",
        BoundaryOracle::JavacMatch,
        source,
        Some(32_768..=65_535),
        b"48\n0\n".to_vec(),
    )
}

fn ascii_concat_65535() -> BoundaryCase {
    let prefix = "a".repeat(65_534);
    let source = format!(
        "public class AsciiConcat65535 {{\n\
         \x20   static final String S = \"{prefix}\" + \"a\";\n\
         \x20   public static void main(String[] args) {{\n\
         \x20       String dyn = \"z\";\n\
         \x20       System.out.println(S);\n\
         \x20       System.out.println(S + dyn);\n\
         \x20   }}\n\
         }}\n"
    );
    let mut expected = Vec::with_capacity(65_535 * 2 + 3);
    expected.extend_from_slice(&[b'a'; 65_535]);
    expected.push(b'\n');
    expected.extend_from_slice(&[b'a'; 65_535]);
    expected.extend_from_slice(b"z\n");
    BoundaryCase::returned(
        "AsciiConcat65535",
        BoundaryOracle::CandidateOnly,
        source,
        None,
        expected,
    )
}

fn chunked_object_compound_concat() -> BoundaryCase {
    let mut source = String::with_capacity(4_096);
    source.push_str(
        "public class ChunkedObjectCompoundConcat {\n\
         \x20   public static void main(String[] args) {\n\
         \x20       String s = \"x\";\n\
         \x20       Object o = \"a\";\n\
         \x20       o += s",
    );
    for _ in 1..200 {
        source.push_str(" + s");
    }
    source.push_str(
        ";\n\
         \x20       long l = 1L;\n\
         \x20       Object o2 = \"b\";\n\
         \x20       o2 += \"!\"",
    );
    for _ in 0..100 {
        source.push_str(" + l");
    }
    source.push_str(
        ";\n\
         \x20       System.out.println(o);\n\
         \x20       System.out.println(o2);\n\
         \x20   }\n\
         }\n",
    );
    let mut expected = Vec::with_capacity(320);
    expected.push(b'a');
    expected.extend_from_slice(&[b'x'; 200]);
    expected.extend_from_slice(b"\nb!");
    expected.extend_from_slice(&[b'1'; 100]);
    expected.push(b'\n');
    BoundaryCase::returned(
        "ChunkedObjectCompoundConcat",
        BoundaryOracle::CandidateOnly,
        source,
        None,
        expected,
    )
}

fn zero_arg_leading_concat() -> BoundaryCase {
    let a = "a".repeat(65_534);
    let b = "b".repeat(65_534);
    let c40k = "c".repeat(40_000);
    let mut nested = String::from("x");
    for _ in 0..202 {
        nested = format!("C40K + ({nested})");
    }
    let source = format!(
        "public class ZeroArgLeadingConcat {{\n\
         \x20   static final String A = \"{a}\";\n\
         \x20   static final String B = \"{b}\";\n\
         \x20   static final String C40K = \"{c40k}\";\n\
         \x20   public static void main(String[] args) {{\n\
         \x20       String x = \"!\";\n\
         \x20       String r1 = A + (B + x);\n\
         \x20       System.out.println(r1);\n\
         \x20       String r2 = {nested};\n\
         \x20       System.out.println(r2 != null);\n\
         \x20       System.out.println(r2 != x);\n\
         \x20       System.out.println(r2 != \"\");\n\
         \x20       System.out.println(r2 != C40K);\n\
         \x20   }}\n\
         }}\n"
    );
    let mut expected = Vec::with_capacity(65_534 * 2 + 32);
    expected.extend_from_slice(&[b'a'; 65_534]);
    expected.extend_from_slice(&[b'b'; 65_534]);
    expected.extend_from_slice(b"!\ntrue\ntrue\ntrue\ntrue\n");
    BoundaryCase::returned(
        "ZeroArgLeadingConcat",
        BoundaryOracle::CandidateOnly,
        source,
        None,
        expected,
    )
}

fn widened_string_switch_collision() -> BoundaryCase {
    let mut source = String::with_capacity(32_000);
    source.push_str(
        "public class WidenedStringSwitchCollision {\n\
         \x20   public static void main(String[] args) {\n\
         \x20       for (int i = 0; i < 5; i++) {\n\
         \x20           String key;\n\
         \x20           if (i == 0) {\n\
         \x20               key = \"AaAa\";\n\
         \x20           } else if (i == 1) {\n\
         \x20               key = \"BBBB\";\n\
         \x20           } else if (i == 2) {\n\
         \x20               key = \"AaBB\";\n\
         \x20           } else if (i == 3) {\n\
         \x20               key = \"other\";\n\
         \x20           } else {\n\
         \x20               key = \"sled\";\n\
         \x20           }\n\
         \x20           switch (key) {\n\
         \x20               case \"sled\": {\n",
    );
    for idx in 0..128 {
        let _ = writeln!(source, "                    long p{idx:03};");
    }
    source.push_str("                    int x = 1;\n");
    source.push_str("                    int step = 1;\n");
    write_wide_adds_by(&mut source, "                    ", "x", "step", 2_600);
    source.push_str(
        "                    System.out.println(x);\n\
         \x20                   break;\n\
         \x20               }\n\
         \x20               case \"AaAa\":\n\
         \x20                   System.out.println(1);\n\
         \x20                   break;\n\
         \x20               case \"BBBB\":\n\
         \x20                   System.out.println(2);\n\
         \x20                   break;\n\
         \x20               default:\n\
         \x20                   System.out.println(0);\n\
         \x20                   break;\n\
         \x20           }\n\
         \x20       }\n\
         \x20   }\n\
         }\n",
    );
    BoundaryCase::returned(
        "WidenedStringSwitchCollision",
        BoundaryOracle::JavacMatch,
        source,
        Some(32_768..=65_535),
        b"1\n2\n0\n0\n-2601\n".to_vec(),
    )
}

fn array_dims_255() -> BoundaryCase {
    let all = "[]".repeat(255);
    let ones = "[1]".repeat(255);
    let zeros = "[0]".repeat(255);
    let rest = "[]".repeat(254);
    let source = format!(
        "public class ArrayDims255 {{\n\
         \x20   static int{all} ints;\n\
         \x20   static String{all} strings;\n\
         \x20   public static void main(String[] args) {{\n\
         \x20       ints = new int{ones};\n\
         \x20       strings = new String[3]{rest};\n\
         \x20       ints{zeros} = 7;\n\
         \x20       System.out.println(ints{zeros});\n\
         \x20       System.out.println(ints.length);\n\
         \x20       System.out.println(strings.length);\n\
         \x20       System.out.println(strings[2] == null);\n\
         \x20       System.out.println(ints.clone(){zeros});\n\
         \x20       System.out.println(strings.clone().length);\n\
         \x20   }}\n\
         }}\n"
    );
    BoundaryCase::returned(
        "ArrayDims255",
        BoundaryOracle::JavacMatch,
        source,
        None,
        b"7\n1\n3\ntrue\n7\n3\n".to_vec(),
    )
}

/// Leaves of the balanced sum that pushes one conditional arm past 32 KB.
const WIDENED_SUM_LEAVES: usize = 7_000;

fn write_balanced_sum(out: &mut String, count: usize) {
    if count == 1 {
        out.push('x');
        return;
    }
    let left = count / 2;
    out.push('(');
    write_balanced_sum(out, left);
    out.push_str(" + ");
    write_balanced_sum(out, count - left);
    out.push(')');
}

/// `before (x > 0 ? <sum of x over 32 KB> : 5) after`, then print `a[1]`.
fn widened_array_case(
    class_name: &'static str,
    extra: Option<&str>,
    before: &str,
    after: &str,
    expected_stdout: &[u8],
) -> BoundaryCase {
    let mut source = String::with_capacity(48_000);
    write_wide_slot_preamble(&mut source, class_name, 1, extra);
    let _ = write!(source, "        {before}(x > 0 ? ");
    write_balanced_sum(&mut source, WIDENED_SUM_LEAVES);
    let _ = writeln!(source, " : 5){after}");
    source.push_str("        System.out.println(a[1]);\n    }\n}\n");
    BoundaryCase::returned(
        class_name,
        BoundaryOracle::JavacMatch,
        source,
        Some(35_000..=35_200),
        expected_stdout.to_vec(),
    )
}

fn widened_array_assign() -> BoundaryCase {
    widened_array_case(
        "WidenedArrayAssign",
        Some("int[] a = {10, 20};"),
        "a[x] = ",
        ";",
        b"7000\n",
    )
}

fn widened_array_compound() -> BoundaryCase {
    widened_array_case(
        "WidenedArrayCompound",
        Some("int[] a = {10, 20};"),
        "a[x] += ",
        ";",
        b"7020\n",
    )
}

fn widened_array_initializer() -> BoundaryCase {
    widened_array_case(
        "WidenedArrayInitializer",
        None,
        "int[] a = {10, ",
        "};",
        b"7000\n",
    )
}

fn colliding_array_lca_merge() -> BoundaryCase {
    BoundaryCase::returned(
        "CollidingArrayLcaMerge",
        BoundaryOracle::JavacMatch,
        "public class CollidingArrayLcaMerge {\n\
         \x20   public static void main(String[] args) {\n\
         \x20       Object[] oa = {\"o\"};\n\
         \x20       String[] sa1 = {\"s1\"};\n\
         \x20       String[] sa2 = {\"s2\"};\n\
         \x20       int[][] int2d = {{1}};\n\
         \x20       String[][] str2d = {{\"a\"}};\n\
         \x20       String[][] str2d2 = {{\"b\"}};\n\
         \x20       for (int i = 0; i < 3; i++) {\n\
         \x20           boolean c1 = i == 0;\n\
         \x20           boolean c2 = i == 1;\n\
         \x20           Object e = (c1 ? oa : (c2 ? sa1 : sa2))[0];\n\
         \x20           Object f = (c1 ? int2d : (c2 ? str2d : str2d2))[0];\n\
         \x20           System.out.println(e);\n\
         \x20           if (f == int2d[0]) System.out.println(\"int2d\");\n\
         \x20           if (f == str2d[0]) System.out.println(\"str2d\");\n\
         \x20           if (f == str2d2[0]) System.out.println(\"str2d2\");\n\
         \x20       }\n\
         \x20   }\n\
         }\n"
        .to_string(),
        None,
        b"o\nint2d\ns1\nstr2d\ns2\nstr2d2\n".to_vec(),
    )
}

fn large_array_initializer_stack() -> BoundaryCase {
    let elements: Vec<String> = (0..1_000).map(|i| (i * 7 + 1).to_string()).collect();
    let mut source = format!(
        "public class LargeArrayInitializerStack {{\n\
         \x20   public static void main(String[] args) {{\n\
         \x20       int[] a = {{{}}};\n",
        elements.join(", ")
    );
    let mut expected = String::new();
    for index in [0, 127, 128, 255, 256, 999] {
        let _ = writeln!(source, "        System.out.println(a[{index}]);");
        let _ = writeln!(expected, "{}", elements[index]);
    }
    source.push_str("    }\n}\n");
    BoundaryCase::returned(
        "LargeArrayInitializerStack",
        BoundaryOracle::JavacMatch,
        source,
        None,
        expected.into_bytes(),
    )
}

fn chunked_string_array_concat() -> BoundaryCase {
    let source = format!(
        "public class ChunkedStringArrayConcat {{\n\
         \x20   public static void main(String[] args) {{\n\
         \x20       String s = \"x\";\n\
         \x20       int i = 0;\n\
         \x20       String[] a = {{\"p\", \"a\"}};\n\
         \x20       a[++i] += s{};\n\
         \x20       System.out.println(i);\n\
         \x20       System.out.println(a[0]);\n\
         \x20       System.out.println(a[1]);\n\
         \x20   }}\n\
         }}\n",
        " + s".repeat(249)
    );
    BoundaryCase::returned(
        "ChunkedStringArrayConcat",
        BoundaryOracle::JavacMatch,
        source,
        None,
        format!("1\np\na{}\n", "x".repeat(250)).into_bytes(),
    )
}

fn chunked_object_array_concat() -> BoundaryCase {
    let operands = " + s".repeat(249);
    let source = format!(
        "public class ChunkedObjectArrayConcat {{\n\
         \x20   public static void main(String[] args) {{\n\
         \x20       String s = \"x\";\n\
         \x20       int i = 0;\n\
         \x20       Object[] a = {{\"p\", \"a\"}};\n\
         \x20       a[++i] += s{operands};\n\
         \x20       String[] strings = {{\"b\"}};\n\
         \x20       int[][] ints = {{{{1}}}};\n\
         \x20       (args == null ? ints : strings)[0] += s{operands};\n\
         \x20       System.out.println(i);\n\
         \x20       System.out.println(a[0]);\n\
         \x20       System.out.println(a[1]);\n\
         \x20       System.out.println(strings[0]);\n\
         \x20   }}\n\
         }}\n"
    );
    let tail = "x".repeat(250);
    BoundaryCase::returned(
        "ChunkedObjectArrayConcat",
        BoundaryOracle::CandidateOnly,
        source,
        None,
        format!("1\np\na{tail}\nb{tail}\n").into_bytes(),
    )
}

/// A class whose `main` prints `before` and then throws a `NullPointerException`;
/// its remaining methods are only verified.
/// `expected_detail` ends in the frame of the statement that throws.
fn null_receiver_case(
    class_name: &'static str,
    expected_detail: &'static str,
    main_body: &str,
    helpers: &str,
) -> BoundaryCase {
    BoundaryCase {
        class_name,
        oracle: BoundaryOracle::CandidateOnly,
        expected_termination: ExpectedTermination::Threw(expected_detail),
        source: format!(
            "public class {class_name} {{\n\
             {helpers}\
             \x20   public static void main(String[] args) {{\n\
             \x20       System.out.println(\"before\");\n\
             {main_body}\
             \x20       System.out.println(\"after\");\n\
             \x20   }}\n\
             }}\n"
        ),
        expected_code_len: None,
        expected_stdout: b"before\n".to_vec(),
    }
}

fn jls_first_null_cond_array_length() -> BoundaryCase {
    null_receiver_case(
        "JlsFirstNullCondArrayLength",
        "java.lang.NullPointerException\nJlsFirstNullCondArrayLength.main(JlsFirstNullCondArrayLength.java:6)",
        "        int[] a = {1};\n        int n = (true ? null : a).length;\n",
        "    static int falseArm(int[] a) { return (false ? a : null).length; }\n",
    )
}

fn jls_first_null_cond_array_clone() -> BoundaryCase {
    null_receiver_case(
        "JlsFirstNullCondArrayClone",
        "java.lang.NullPointerException\nJlsFirstNullCondArrayClone.main(JlsFirstNullCondArrayClone.java:6)",
        "        int[] a = {1};\n        (true ? null : a).clone();\n",
        "    static String[] strings(String[] a) { return (true ? null : a).clone(); }\n",
    )
}

fn jls_first_null_cond_ref_array_index() -> BoundaryCase {
    null_receiver_case(
        "JlsFirstNullCondRefArrayIndex",
        "java.lang.NullPointerException\nJlsFirstNullCondRefArrayIndex.main(JlsFirstNullCondRefArrayIndex.java:11)",
        "        int[][] a = {{1}};\n        int n = ((true ? null : a)[0]).length;\n",
        "    static int[] cloned(int[][] a) { return ((true ? null : a)[0]).clone(); }\n\
         \x20   static String concat(String[] a) { return ((true ? null : a)[0]) + \"x\"; }\n\
         \x20   static void switched(String[] a) { switch ((true ? null : a)[0]) { case \"a\": break; } }\n\
         \x20   static void compound(String[] a) { (true ? null : a)[0] += \"x\"; }\n\
         \x20   static void branchIndex(int[] a, boolean c) { (true ? null : a)[c ? 0 : 1] = 2; }\n\
         \x20   static void nested(int[][] a) { (true ? null : a)[0][0] = 5; }\n",
    )
}

fn jls_first_null_cond_field() -> BoundaryCase {
    BoundaryCase {
        expected_stdout: b"before\n2\n".to_vec(),
        ..null_receiver_case(
            "JlsFirstNullCondField",
            "java.lang.NullPointerException\nJlsFirstNullCondField.main(JlsFirstNullCondField.java:8)",
            "        JlsFirstNullCondField c = new JlsFirstNullCondField();\n\
             \x20       (true ? null : c).s = 1;\n\
             \x20       System.out.println((true ? null : c).s + (true ? null : c).K);\n\
             \x20       int n = (true ? null : c).f;\n",
            "    int f; static int s; static final int K = 1;\n",
        )
    }
}

fn jls_first_null_cond_field_store() -> BoundaryCase {
    null_receiver_case(
        "JlsFirstNullCondFieldStore",
        "java.lang.NullPointerException\nJlsFirstNullCondFieldStore.main(JlsFirstNullCondFieldStore.java:6)",
        "        JlsFirstNullCondFieldStore c = new JlsFirstNullCondFieldStore();\n\
         \x20       (true ? null : c).f = 1;\n",
        "    int f;\n",
    )
}

/// The null check comes with the read, before the right side is evaluated.
fn jls_first_null_cond_field_update() -> BoundaryCase {
    null_receiver_case(
        "JlsFirstNullCondFieldUpdate",
        "java.lang.NullPointerException\nJlsFirstNullCondFieldUpdate.main(JlsFirstNullCondFieldUpdate.java:8)",
        "        JlsFirstNullCondFieldUpdate c = new JlsFirstNullCondFieldUpdate();\n\
         \x20       (true ? null : c).f += one();\n",
        "    int f;\n\
         \x20   static int step(JlsFirstNullCondFieldUpdate c) { return (false ? c : null).f++; }\n\
         \x20   static int one() { System.out.println(\"one\"); return 1; }\n",
    )
}

fn jls_first_null_cond_call() -> BoundaryCase {
    null_receiver_case(
        "JlsFirstNullCondCall",
        "java.lang.NullPointerException\nJlsFirstNullCondCall.main(JlsFirstNullCondCall.java:8)",
        "        JlsFirstNullCondCall c = new JlsFirstNullCondCall();\n\
         \x20       (true ? null : c).anywhere();\n\
         \x20       (true ? null : c).instance(1L);\n",
        "    void instance(long x) {} static void anywhere() {}\n\
         \x20   static String text(JlsFirstNullCondCall c) { return (true ? null : c).toString(); }\n",
    )
}

fn jls_first_null_cond_string_call() -> BoundaryCase {
    null_receiver_case(
        "JlsFirstNullCondStringCall",
        "java.lang.NullPointerException\nJlsFirstNullCondStringCall.main(JlsFirstNullCondStringCall.java:6)",
        "        String s = \"s\";\n        int h = (true ? null : s).hashCode();\n",
        "    static boolean same(String s) { return (false ? s : null).equals(s); } \
         static int length(String s) { return (true ? null : s).length(); }\n",
    )
}

fn jls_first_null_cond_string_to_string() -> BoundaryCase {
    null_receiver_case(
        "JlsFirstNullCondStringToString",
        "java.lang.NullPointerException\nJlsFirstNullCondStringToString.main(JlsFirstNullCondStringToString.java:5)",
        "        String s = \"s\";\n        String t = (true ? null : s).toString();\n",
        "",
    )
}

/// Close `main` and the class around the members that `new` uses.
fn write_created_members(out: &mut String, class_name: &str) {
    let _ = write!(
        out,
        "    }}\n    int v;\n    {class_name}(int v, {class_name} inner) {{\n\
         \x20       this.v = v + (inner == null ? 0 : inner.v);\n    }}\n}}\n"
    );
}

/// The widened branch moves the `new` that later frames refer to.
fn widened_before_creation() -> BoundaryCase {
    let name = "WidenedBeforeCreation";
    let mut source = String::with_capacity(26_000);
    write_wide_slot_preamble(&mut source, name, -1, None);
    source.push_str("        if (x > 0) {\n");
    write_wide_adds(&mut source, 2_600);
    let _ = writeln!(
        source,
        "        }}\n        System.out.println(new {name}(x > 0 ? 1 : 2, null).v);"
    );
    write_created_members(&mut source, name);
    BoundaryCase::returned(
        name,
        BoundaryOracle::JavacMatch,
        source,
        Some(33_000..=65_535),
        b"2\n".to_vec(),
    )
}

/// The widened branch is inside the arguments of one `new` and before another.
fn widened_creation_arguments() -> BoundaryCase {
    let name = "WidenedCreationArguments";
    let mut source = String::with_capacity(48_000);
    write_wide_slot_preamble(&mut source, name, 1, None);
    let _ = write!(source, "        System.out.println(new {name}(x > 0 ? ");
    write_balanced_sum(&mut source, WIDENED_SUM_LEAVES);
    let _ = writeln!(source, " : 5, new {name}(x != 0 ? 1 : 2, null)).v);");
    write_created_members(&mut source, name);
    BoundaryCase::returned(
        name,
        BoundaryOracle::JavacMatch,
        source,
        Some(35_000..=35_200),
        b"7001\n".to_vec(),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{BoundaryOracle, boundary_cases};

    #[test]
    fn boundary_cases_have_distinct_names_and_stated_oracles() {
        let cases = boundary_cases();
        assert_eq!(cases.len(), 50);
        let names: BTreeSet<&str> = cases.iter().map(|case| case.class_name).collect();
        assert_eq!(names.len(), cases.len());
        for case in &cases {
            let expected_oracle = match case.class_name {
                "JlsFirstConstFolding"
                | "JlsFirstSwitchAndLoopFolding"
                | "JlsFirstStaticConstantValue"
                | "JlsFirstUnicodeSurrogateBackslash"
                | "System"
                | "AsciiString65535"
                | "AsciiConstantValue65535"
                | "AsciiConcat65535"
                | "ChunkedObjectCompoundConcat"
                | "ZeroArgLeadingConcat"
                | "ChunkedObjectArrayConcat"
                | "JlsFirstNullCondArrayLength"
                | "JlsFirstNullCondArrayClone"
                | "JlsFirstNullCondRefArrayIndex"
                | "JlsFirstNullCondField"
                | "JlsFirstNullCondFieldStore"
                | "JlsFirstNullCondFieldUpdate"
                | "JlsFirstNullCondCall"
                | "JlsFirstNullCondStringCall"
                | "JlsFirstNullCondStringToString"
                | "LocalizedRelaxBranches" => BoundaryOracle::CandidateOnly,
                _ => BoundaryOracle::JavacMatch,
            };
            assert_eq!(
                case.oracle, expected_oracle,
                "unexpected oracle for {}",
                case.class_name
            );
        }
    }
}
