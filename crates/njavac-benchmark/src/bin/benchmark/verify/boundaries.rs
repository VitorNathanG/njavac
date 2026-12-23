use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::ops::RangeInclusive;
use std::path::Path;

use njavac_observe::{ClassSet, Termination};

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

struct BoundaryCase {
    class_name: &'static str,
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

    let candidates = run_chunked(
        max_workers,
        &cases,
        || (),
        |_, case| compile_candidate_case(case),
    )?;

    let pairs: Vec<(&BoundaryCase, &[u8])> = cases
        .iter()
        .zip(candidates.iter().map(Vec::as_slice))
        .collect();
    let pass_labels = run_chunked(
        max_workers,
        &pairs,
        || LazyObserver::new(java, cfg.observer.as_path()),
        |observer, &(case, candidate)| {
            observe_boundary_case(observer, temp.path(), case, candidate)
        },
    )?;

    if verbose {
        for ((case, candidate), pass_label) in cases.iter().zip(&candidates).zip(pass_labels) {
            println!(
                "  PASS  {}  ({} bytes; {pass_label})",
                case.class_name,
                candidate.len()
            );
        }
    }

    let summary = format!("all {} cases pass", cases.len());
    if verbose {
        println!("verify-boundaries done: {summary}");
    }
    Ok(summary)
}

/// Compile the one class of a boundary case.
fn compile_case(case: &BoundaryCase) -> Result<Vec<u8>, String> {
    let source_file = format!("{}.java", case.class_name);
    let classes = njavac::compile(&case.source, &source_file)
        .map_err(|diagnostic| diagnostic.render(&source_file, &case.source))?;
    match <[njavac::CompiledClass; 1]>::try_from(classes) {
        Ok([class]) => Ok(class.bytes),
        Err(classes) => Err(format!(
            "{}: expected one class, found {}",
            case.class_name,
            classes.len()
        )),
    }
}

fn compile_candidate_case(case: &BoundaryCase) -> Result<Vec<u8>, String> {
    let candidate = compile_case(case)?;
    let repeat = compile_case(case)?;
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
    Ok(candidate)
}

fn observe_boundary_case(
    observer: &mut LazyObserver<'_>,
    temp_root: &Path,
    case: &BoundaryCase,
    candidate: &[u8],
) -> Result<&'static str, String> {
    let (obs, pass_label) = match case.oracle {
        BoundaryOracle::JavacMatch => {
            let reference = compile_reference(observer, temp_root, case.class_name, &case.source)?;
            let candidate = ClassSet::from_iter([(case.class_name, candidate)]);
            let pair = observer.observe_pair(case.class_name, &reference, &candidate)?;
            if let Some(detail) = behavior_problem(&pair) {
                return Err(format!("{}: {detail}", case.class_name));
            }
            (pair.candidate, "verifier and behavior match")
        }
        BoundaryOracle::CandidateOnly => {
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
        "    static boolean same(String s) { return (false ? s : null).equals(s); }\n",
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
    use super::{BoundaryOracle, boundary_cases, compile_case};
    use crate::verify::{
        find_main_code, parse_bootstrap_arg_counts, parse_main_code_attrs, read_u8, read_u16,
        read_u32, skip,
    };

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum VType {
        Top,
        Integer,
        Float,
        Double,
        Long,
        Null,
        UninitializedThis,
        Object(String),
        Uninitialized(u16),
    }

    #[derive(Debug, Clone)]
    struct DecodedFrame {
        pc: usize,
        locals: Vec<VType>,
        stack: Vec<VType>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DecodedSwitch {
        default: i32,
        cases: Vec<(i32, i32)>,
    }

    #[derive(Debug, Clone)]
    struct DecodedInsn {
        pc: usize,
        opcode: u8,
        narrow_slot: Option<u8>,
        wide_op: Option<u8>,
        wide_slot: Option<u16>,
        indy_index: Option<u16>,
        class_index: Option<u16>,
        dimensions: Option<u8>,
        branch_i16: Option<i16>,
        branch_i32: Option<i32>,
        switch_info: Option<DecodedSwitch>,
    }

    struct DecodedClass<'a> {
        this_class: String,
        utf8s: Vec<Option<&'a [u8]>>,
        name_and_types: Vec<Option<(u16, u16)>>,
        invoke_dynamics: Vec<Option<(u16, u16)>>,
        class_name_indices: Vec<Option<u16>>,
        bootstrap_arg_counts: Option<Vec<usize>>,
        main_code: &'a [u8],
        main_max_stack: u16,
        main_lines: Option<Vec<(u16, u16)>>,
        main_frames: Vec<DecodedFrame>,
    }

    impl DecodedClass<'_> {
        /// Opcode, class operand, and dimension count of each array creation in `main`.
        fn array_creations(&self, insns: &[DecodedInsn]) -> Vec<(u8, String, Option<u8>)> {
            insns
                .iter()
                .filter(|insn| matches!(insn.opcode, 0xbd | 0xc5))
                .map(|insn| {
                    let class_index = usize::from(insn.class_index.unwrap());
                    let name_index = usize::from(self.class_name_indices[class_index].unwrap());
                    let name = self.utf8s[name_index].unwrap().to_vec();
                    let name = String::from_utf8(name).unwrap();
                    (insn.opcode, name, insn.dimensions)
                })
                .collect()
        }

        fn indy_descriptor(&self, cp_idx: u16) -> Result<&str, String> {
            let (_, nat_idx) = self
                .invoke_dynamics
                .get(usize::from(cp_idx))
                .copied()
                .flatten()
                .ok_or_else(|| format!("cp index {cp_idx} is not InvokeDynamic"))?;
            let (_, desc_idx) = self
                .name_and_types
                .get(usize::from(nat_idx))
                .copied()
                .flatten()
                .ok_or_else(|| format!("cp index {nat_idx} is not NameAndType"))?;
            let raw = self
                .utf8s
                .get(usize::from(desc_idx))
                .copied()
                .flatten()
                .ok_or_else(|| format!("cp index {desc_idx} is not Utf8"))?;
            std::str::from_utf8(raw).map_err(|_| "non-UTF-8 descriptor".to_string())
        }
    }

    fn aload_slot(insn: &DecodedInsn) -> Option<u16> {
        match insn.opcode {
            0x2a..=0x2d => Some(u16::from(insn.opcode - 0x2a)),
            0x19 => insn.narrow_slot.map(u16::from),
            0xc4 if insn.wide_op == Some(0x19) => insn.wide_slot,
            _ => None,
        }
    }

    fn decode_class(bytes: &[u8]) -> Result<DecodedClass<'_>, String> {
        let main = find_main_code(bytes)?;
        let utf8_at = |idx: usize| -> Option<&[u8]> { main.utf8s.get(idx).copied().flatten() };
        let class_name_at = |idx: usize| -> Result<String, String> {
            let name_index = main
                .class_name_indices
                .get(idx)
                .copied()
                .flatten()
                .map(usize::from)
                .ok_or_else(|| format!("cp index {idx} is not Class"))?;
            let raw =
                utf8_at(name_index).ok_or_else(|| format!("cp index {name_index} is not Utf8"))?;
            String::from_utf8(raw.to_vec()).map_err(|_| "non-UTF-8 class name".to_string())
        };
        let this_class = class_name_at(usize::from(main.this_class_index))?;
        let main_code = &bytes[main.code_offset..main.after_code_offset];
        // `max_stack`, `max_locals`, and `code_length` precede the code.
        let mut max_stack_pos = main.code_offset - 8;
        let main_max_stack = read_u16(bytes, &mut max_stack_pos)?;

        let attrs = parse_main_code_attrs(bytes, &main)?;
        let mut main_lines: Option<Vec<(u16, u16)>> = None;
        let mut main_frames: Option<Vec<DecodedFrame>> = None;
        for sub in attrs.sub_attrs {
            let sub_slice = &bytes[sub.payload_start..sub.payload_end];
            match sub.name {
                Some(b"LineNumberTable") => {
                    if main_lines.is_some() {
                        return Err("duplicate LineNumberTable in main Code".to_string());
                    }
                    let mut lpos = 0usize;
                    let count = usize::from(read_u16(sub_slice, &mut lpos)?);
                    let mut entries = Vec::with_capacity(count);
                    for _ in 0..count {
                        let start_pc = read_u16(sub_slice, &mut lpos)?;
                        let line = read_u16(sub_slice, &mut lpos)?;
                        entries.push((start_pc, line));
                    }
                    if lpos != sub_slice.len() {
                        return Err("trailing bytes in LineNumberTable".to_string());
                    }
                    main_lines = Some(entries);
                }
                Some(b"StackMapTable") => {
                    if main_frames.is_some() {
                        return Err("duplicate StackMapTable in main Code".to_string());
                    }
                    main_frames = Some(decode_stack_map(sub_slice, &class_name_at)?);
                }
                _ => {}
            }
        }

        let bootstrap_arg_counts = parse_bootstrap_arg_counts(bytes, main.cp_end, &main.utf8s)?;
        Ok(DecodedClass {
            this_class,
            utf8s: main.utf8s,
            name_and_types: main.name_and_types,
            invoke_dynamics: main.invoke_dynamics,
            class_name_indices: main.class_name_indices,
            main_max_stack,
            bootstrap_arg_counts,
            main_code,
            main_lines,
            main_frames: main_frames.unwrap_or_default(),
        })
    }

    fn decode_vtype(
        bytes: &[u8],
        pos: &mut usize,
        class_name_at: &impl Fn(usize) -> Result<String, String>,
    ) -> Result<VType, String> {
        let tag = read_u8(bytes, pos)?;
        match tag {
            0 => Ok(VType::Top),
            1 => Ok(VType::Integer),
            2 => Ok(VType::Float),
            3 => Ok(VType::Double),
            4 => Ok(VType::Long),
            5 => Ok(VType::Null),
            6 => Ok(VType::UninitializedThis),
            7 => {
                let cpool_index = usize::from(read_u16(bytes, pos)?);
                Ok(VType::Object(class_name_at(cpool_index)?))
            }
            8 => Ok(VType::Uninitialized(read_u16(bytes, pos)?)),
            _ => Err(format!("unknown verification type tag {tag}")),
        }
    }

    fn decode_stack_map(
        bytes: &[u8],
        class_name_at: &impl Fn(usize) -> Result<String, String>,
    ) -> Result<Vec<DecodedFrame>, String> {
        let mut pos = 0usize;
        let count = usize::from(read_u16(bytes, &mut pos)?);
        let mut frames = Vec::with_capacity(count);
        let mut prev_pc: Option<usize> = None;
        let mut current_locals = vec![VType::Object("[Ljava/lang/String;".to_string())];
        for _ in 0..count {
            let tag = read_u8(bytes, &mut pos)?;
            let (delta, stack) = match tag {
                0..=63 => (usize::from(tag), Vec::new()),
                64..=127 => (
                    usize::from(tag - 64),
                    vec![decode_vtype(bytes, &mut pos, class_name_at)?],
                ),
                247 => {
                    let delta = usize::from(read_u16(bytes, &mut pos)?);
                    (delta, vec![decode_vtype(bytes, &mut pos, class_name_at)?])
                }
                248..=250 => {
                    let delta = usize::from(read_u16(bytes, &mut pos)?);
                    let chop = usize::from(251 - tag);
                    let new_len = current_locals.len().checked_sub(chop).ok_or_else(|| {
                        format!(
                            "CHOP({chop}) underflows {} active locals",
                            current_locals.len()
                        )
                    })?;
                    current_locals.truncate(new_len);
                    (delta, Vec::new())
                }
                251 => (usize::from(read_u16(bytes, &mut pos)?), Vec::new()),
                252..=254 => {
                    let delta = usize::from(read_u16(bytes, &mut pos)?);
                    for _ in 0..(tag - 251) {
                        current_locals.push(decode_vtype(bytes, &mut pos, class_name_at)?);
                    }
                    (delta, Vec::new())
                }
                255 => {
                    let delta = usize::from(read_u16(bytes, &mut pos)?);
                    let locals_count = usize::from(read_u16(bytes, &mut pos)?);
                    current_locals.clear();
                    current_locals.reserve(locals_count);
                    for _ in 0..locals_count {
                        current_locals.push(decode_vtype(bytes, &mut pos, class_name_at)?);
                    }
                    let stack_count = usize::from(read_u16(bytes, &mut pos)?);
                    let mut stack = Vec::with_capacity(stack_count);
                    for _ in 0..stack_count {
                        stack.push(decode_vtype(bytes, &mut pos, class_name_at)?);
                    }
                    (delta, stack)
                }
                _ => return Err(format!("unknown StackMapTable frame tag {tag}")),
            };
            let pc = match prev_pc {
                None => delta,
                Some(prev) => prev + 1 + delta,
            };
            prev_pc = Some(pc);
            frames.push(DecodedFrame {
                pc,
                locals: current_locals.clone(),
                stack,
            });
        }
        if pos != bytes.len() {
            return Err("trailing bytes in StackMapTable".to_string());
        }
        Ok(frames)
    }

    fn read_switch_header(
        code: &[u8],
        pos: &mut usize,
        pc: usize,
        kind: &str,
    ) -> Result<i32, String> {
        let pad = 3 - (pc & 3);
        for _ in 0..pad {
            if read_u8(code, pos)? != 0 {
                return Err(format!("non-zero {kind} pad byte at pc {pc}"));
            }
        }
        debug_assert!(pos.is_multiple_of(4));
        Ok(read_u32(code, pos)? as i32)
    }

    fn decode_instructions(code: &[u8]) -> Result<Vec<DecodedInsn>, String> {
        let mut pos = 0usize;
        let mut insns = Vec::new();
        while pos < code.len() {
            let pc = pos;
            let opcode = read_u8(code, &mut pos)?;
            let mut narrow_slot = None;
            let mut wide_op = None;
            let mut wide_slot = None;
            let mut indy_index = None;
            let mut class_index = None;
            let mut dimensions = None;
            let mut branch_i16 = None;
            let mut branch_i32 = None;
            let mut switch_info = None;
            match opcode {
                0x00..=0x0f
                | 0x1a..=0x35
                | 0x3b..=0x56
                | 0x57..=0x83
                | 0x85..=0x98
                | 0xac..=0xb1
                | 0xbe
                | 0xbf => {}
                0x15..=0x19 | 0x36..=0x3a => {
                    narrow_slot = Some(read_u8(code, &mut pos)?);
                }
                0xbc => {
                    let element = read_u8(code, &mut pos)?;
                    if !(4..=11).contains(&element) {
                        return Err(format!("invalid newarray type {element} at pc {pc}"));
                    }
                }
                0xbd => {
                    class_index = Some(read_u16(code, &mut pos)?);
                }
                0xc5 => {
                    class_index = Some(read_u16(code, &mut pos)?);
                    let count = read_u8(code, &mut pos)?;
                    if count == 0 {
                        return Err(format!("multianewarray without dimensions at pc {pc}"));
                    }
                    dimensions = Some(count);
                }
                0x10 | 0x12 | 0xa9 => {
                    skip(code, &mut pos, 1)?;
                }
                0x11 | 0x13 | 0x14 | 0x84 | 0xb2..=0xb8 | 0xbb | 0xc0 | 0xc1 => {
                    skip(code, &mut pos, 2)?;
                }
                0xba => {
                    indy_index = Some(read_u16(code, &mut pos)?);
                    let z0 = read_u8(code, &mut pos)?;
                    let z1 = read_u8(code, &mut pos)?;
                    if z0 != 0 || z1 != 0 {
                        return Err(format!(
                            "non-zero invokedynamic trailing bytes [{z0}, {z1}] at pc {pc}"
                        ));
                    }
                }
                0x99..=0xa8 | 0xc6 | 0xc7 => {
                    branch_i16 = Some(read_u16(code, &mut pos)? as i16);
                }
                0xaa => {
                    let default = read_switch_header(code, &mut pos, pc, "tableswitch")?;
                    let low = read_u32(code, &mut pos)? as i32;
                    let high = read_u32(code, &mut pos)? as i32;
                    if low > high {
                        return Err(format!(
                            "tableswitch low ({low}) > high ({high}) at pc {pc}"
                        ));
                    }
                    let count_i64 = i64::from(high) - i64::from(low) + 1;
                    let byte_len = count_i64
                        .checked_mul(4)
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or_else(|| {
                            format!("tableswitch target count {count_i64} overflows at pc {pc}")
                        })?;
                    if byte_len > code.len() - pos {
                        return Err(format!(
                            "truncated tableswitch payload at pc {pc} (need {byte_len} bytes)"
                        ));
                    }
                    let count = usize::try_from(count_i64).unwrap();
                    let mut cases = Vec::with_capacity(count);
                    for idx in 0..count {
                        let key = i32::try_from(i64::from(low) + idx as i64).unwrap();
                        let off = read_u32(code, &mut pos)? as i32;
                        cases.push((key, off));
                    }
                    switch_info = Some(DecodedSwitch { default, cases });
                }
                0xab => {
                    let default = read_switch_header(code, &mut pos, pc, "lookupswitch")?;
                    let npairs = read_u32(code, &mut pos)? as i32;
                    if npairs < 0 {
                        return Err(format!("negative lookupswitch npairs {npairs} at pc {pc}"));
                    }
                    let byte_len = i64::from(npairs)
                        .checked_mul(8)
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or_else(|| {
                            format!("lookupswitch npairs {npairs} overflows at pc {pc}")
                        })?;
                    if byte_len > code.len() - pos {
                        return Err(format!(
                            "truncated lookupswitch payload at pc {pc} (need {byte_len} bytes)"
                        ));
                    }
                    let count = usize::try_from(npairs).unwrap();
                    let mut cases = Vec::with_capacity(count);
                    let mut prev_key: Option<i32> = None;
                    for _ in 0..count {
                        let key = read_u32(code, &mut pos)? as i32;
                        if prev_key.is_some_and(|prev| key <= prev) {
                            return Err(format!(
                                "lookupswitch keys not strictly ascending at pc {pc}"
                            ));
                        }
                        prev_key = Some(key);
                        let off = read_u32(code, &mut pos)? as i32;
                        cases.push((key, off));
                    }
                    switch_info = Some(DecodedSwitch { default, cases });
                }
                0xc8 | 0xc9 => {
                    branch_i32 = Some(read_u32(code, &mut pos)? as i32);
                }
                0xc4 => {
                    let sub = read_u8(code, &mut pos)?;
                    wide_op = Some(sub);
                    match sub {
                        0x84 => {
                            wide_slot = Some(read_u16(code, &mut pos)?);
                            skip(code, &mut pos, 2)?;
                        }
                        0x15..=0x19 | 0x36..=0x3a | 0xa9 => {
                            wide_slot = Some(read_u16(code, &mut pos)?);
                        }
                        _ => return Err(format!("unsupported wide sub-opcode {sub:#04x} at {pc}")),
                    }
                }
                _ => return Err(format!("unsupported opcode {opcode:#04x} at pc {pc}")),
            }
            insns.push(DecodedInsn {
                pc,
                opcode,
                narrow_slot,
                wide_op,
                wide_slot,
                indy_index,
                class_index,
                dimensions,
                branch_i16,
                branch_i32,
                switch_info,
            });
        }
        Ok(insns)
    }

    #[test]
    fn decode_stack_map_rejects_chop_underflow() {
        // 1 frame: CHOP(2) (tag 249) with offset_delta 0 on 1 entry local ([args]).
        let malformed = [0x00u8, 0x01, 249, 0x00, 0x00];
        let err = decode_stack_map(&malformed, &|_| Ok(String::new()))
            .expect_err("expected CHOP underflow error");
        assert!(err.contains("underflows"), "unexpected error: {err}");
    }

    #[test]
    fn decode_instructions_validates_switch_encodings() {
        // Valid 2-entry tableswitch at i32::MAX - 1 ..= i32::MAX (pc = 0 -> 3 zero pad bytes).
        let mut max_range = vec![0xaa, 0, 0, 0];
        max_range.extend_from_slice(&24i32.to_be_bytes());
        max_range.extend_from_slice(&(i32::MAX - 1).to_be_bytes());
        max_range.extend_from_slice(&i32::MAX.to_be_bytes());
        max_range.extend_from_slice(&24i32.to_be_bytes());
        max_range.extend_from_slice(&24i32.to_be_bytes());
        let decoded = decode_instructions(&max_range).expect("max-range tableswitch decodes");
        assert_eq!(decoded.len(), 1);
        assert_eq!(
            decoded[0].switch_info,
            Some(DecodedSwitch {
                default: 24,
                cases: vec![(2_147_483_646, 24), (2_147_483_647, 24)],
            })
        );

        let mut valid_lookup = vec![0xab, 0, 0, 0];
        valid_lookup.extend_from_slice(&28i32.to_be_bytes());
        valid_lookup.extend_from_slice(&2i32.to_be_bytes());
        valid_lookup.extend_from_slice(&i32::MIN.to_be_bytes());
        valid_lookup.extend_from_slice(&32i32.to_be_bytes());
        valid_lookup.extend_from_slice(&(-1i32).to_be_bytes());
        valid_lookup.extend_from_slice(&36i32.to_be_bytes());
        let decoded_lookup =
            decode_instructions(&valid_lookup).expect("negative-key lookupswitch decodes");
        assert_eq!(decoded_lookup.len(), 1);
        assert_eq!(
            decoded_lookup[0].switch_info,
            Some(DecodedSwitch {
                default: 28,
                cases: vec![(i32::MIN, 32), (-1, 36)],
            })
        );

        let mut non_zero_pad = vec![0xaa, 0, 1, 0];
        non_zero_pad.extend_from_slice(&20i32.to_be_bytes());
        non_zero_pad.extend_from_slice(&0i32.to_be_bytes());
        non_zero_pad.extend_from_slice(&0i32.to_be_bytes());
        non_zero_pad.extend_from_slice(&20i32.to_be_bytes());

        let mut low_gt_high = vec![0xaa, 0, 0, 0];
        low_gt_high.extend_from_slice(&16i32.to_be_bytes());
        low_gt_high.extend_from_slice(&5i32.to_be_bytes());
        low_gt_high.extend_from_slice(&4i32.to_be_bytes());

        let mut full_i32_span = vec![0xaa, 0, 0, 0];
        full_i32_span.extend_from_slice(&16i32.to_be_bytes());
        full_i32_span.extend_from_slice(&i32::MIN.to_be_bytes());
        full_i32_span.extend_from_slice(&i32::MAX.to_be_bytes());

        let mut neg_npairs = vec![0xab, 0, 0, 0];
        neg_npairs.extend_from_slice(&12i32.to_be_bytes());
        neg_npairs.extend_from_slice(&(-1i32).to_be_bytes());

        let mut max_npairs = vec![0xab, 0, 0, 0];
        max_npairs.extend_from_slice(&12i32.to_be_bytes());
        max_npairs.extend_from_slice(&i32::MAX.to_be_bytes());

        let mut dup_key = vec![0xab, 0, 0, 0];
        dup_key.extend_from_slice(&28i32.to_be_bytes());
        dup_key.extend_from_slice(&2i32.to_be_bytes());
        dup_key.extend_from_slice(&1i32.to_be_bytes());
        dup_key.extend_from_slice(&28i32.to_be_bytes());
        dup_key.extend_from_slice(&1i32.to_be_bytes());
        dup_key.extend_from_slice(&28i32.to_be_bytes());

        let mut desc_signed = vec![0xab, 0, 0, 0];
        desc_signed.extend_from_slice(&28i32.to_be_bytes());
        desc_signed.extend_from_slice(&2i32.to_be_bytes());
        desc_signed.extend_from_slice(&0i32.to_be_bytes());
        desc_signed.extend_from_slice(&28i32.to_be_bytes());
        desc_signed.extend_from_slice(&(-1i32).to_be_bytes());
        desc_signed.extend_from_slice(&28i32.to_be_bytes());

        for (label, bytes, expected_err) in [
            ("non-zero pad", non_zero_pad, "non-zero tableswitch pad"),
            (
                "truncated header",
                vec![0xaa, 0, 0, 0, 0, 0, 0, 16],
                "unexpected EOF",
            ),
            ("low > high", low_gt_high, "tableswitch low"),
            (
                "i32::MIN..=i32::MAX truncated",
                full_i32_span,
                "truncated tableswitch",
            ),
            ("npairs == -1", neg_npairs, "negative lookupswitch npairs"),
            (
                "npairs == i32::MAX truncated",
                max_npairs,
                "truncated lookupswitch",
            ),
            ("duplicate lookup key", dup_key, "not strictly ascending"),
            (
                "signed-descending lookup keys",
                desc_signed,
                "not strictly ascending",
            ),
            (
                "non-zero invokedynamic trailing byte 1",
                vec![0xba, 0, 1, 0, 1],
                "non-zero invokedynamic trailing bytes",
            ),
            (
                "non-zero invokedynamic trailing byte 0",
                vec![0xba, 0, 1, 1, 0],
                "non-zero invokedynamic trailing bytes",
            ),
            ("newarray type 3", vec![0xbc, 3], "invalid newarray type 3"),
            (
                "newarray type 12",
                vec![0xbc, 12],
                "invalid newarray type 12",
            ),
            (
                "multianewarray with zero dimensions",
                vec![0xc5, 0, 1, 0],
                "multianewarray without dimensions",
            ),
        ] {
            let err = decode_instructions(&bytes).expect_err(&format!(
                "expected Err for malformed instruction vector `{label}`"
            ));
            assert!(
                err.contains(expected_err),
                "malformed instruction vector `{label}` returned unexpected error `{err}`"
            );
        }
    }

    #[test]
    fn boundary_cases_compile_deterministically_with_expected_bytecode_and_metadata() {
        let cases = boundary_cases();
        assert_eq!(cases.len(), 48);
        let unique_names: std::collections::BTreeSet<&str> =
            cases.iter().map(|case| case.class_name).collect();
        assert_eq!(
            unique_names.len(),
            cases.len(),
            "boundary_cases() contains duplicate class names"
        );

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

            let first = compile_case(case).unwrap();
            let second = compile_case(case).unwrap();
            assert_eq!(first, second, "{} was non-deterministic", case.class_name);

            let decoded = decode_class(&first).unwrap();
            let insns = decode_instructions(decoded.main_code).unwrap();

            if let Some(range) = &case.expected_code_len {
                assert!(
                    range.contains(&decoded.main_code.len()),
                    "{}: code len {} outside {}..={}",
                    case.class_name,
                    decoded.main_code.len(),
                    range.start(),
                    range.end()
                );
            }

            match case.class_name {
                "WidenedBeforeCreation" | "WidenedCreationArguments" => {
                    let goto_w = insns
                        .iter()
                        .find(|insn| insn.opcode == 0xc8)
                        .expect("no widened branch");
                    let created: Vec<VType> = insns
                        .iter()
                        .filter(|insn| insn.opcode == 0xbb)
                        .map(|insn| VType::Uninitialized(u16::try_from(insn.pc).unwrap()))
                        .collect();
                    let pending = |frame: &DecodedFrame| -> Vec<VType> {
                        let mut stack = frame.stack.clone();
                        stack.retain(|value| matches!(value, VType::Uninitialized(_)));
                        stack
                    };
                    let mut stacks: Vec<Vec<VType>> =
                        decoded.main_frames.iter().map(pending).collect();
                    stacks.dedup();
                    // `new` pushes one value and `dup` another.
                    let twice = |value: &VType| [value.clone(), value.clone()];
                    let expected = match created.as_slice() {
                        [only] => vec![vec![], twice(only).to_vec()],
                        [outer, inner] => {
                            vec![twice(outer).to_vec(), [twice(outer), twice(inner)].concat()]
                        }
                        _ => panic!("unexpected number of created objects"),
                    };
                    assert_eq!(stacks, expected, "{}", case.class_name);
                    assert!(
                        created.iter().any(|value| matches!(value, VType::Uninitialized(pc) if usize::from(*pc) > goto_w.pc)),
                        "{}: no object is created after the widened branch",
                        case.class_name
                    );
                }
                "$Probe$0" => {
                    assert_eq!(decoded.this_class, "$Probe$0");
                }
                "LongConditionalNarrow" => {
                    assert!(
                        insns.iter().all(|insn| insn.opcode != 0xc8),
                        "LongConditionalNarrow unexpectedly emitted GOTO_W"
                    );
                    assert!(
                        insns.iter().any(|insn| {
                            insn.opcode == 0x9e && insn.branch_i16.is_some_and(|off| off > 32_000)
                        }),
                        "LongConditionalNarrow missing narrow IFLE with offset > 32,000"
                    );
                }
                "LongConditionalFat" => {
                    let goto_ws: Vec<_> = insns
                        .iter()
                        .enumerate()
                        .filter(|(_, insn)| insn.opcode == 0xc8)
                        .collect();
                    assert_eq!(
                        goto_ws.len(),
                        1,
                        "LongConditionalFat should widen only the single >32 KB if"
                    );
                    let (goto_idx, goto_insn) = goto_ws[0];
                    let cond = &insns[goto_idx - 1];
                    assert_eq!(cond.opcode, 0x9d, "expected inverted IFGT before GOTO_W");
                    assert_eq!(cond.branch_i16, Some(8));
                    let target_pc =
                        usize::try_from(goto_insn.pc as i32 + goto_insn.branch_i32.unwrap())
                            .unwrap();
                    let fallthrough_frame = decoded
                        .main_frames
                        .iter()
                        .find(|f| f.pc == cond.pc + 8 && f.stack.is_empty())
                        .unwrap_or_else(|| {
                            panic!("missing empty-stack fallthrough frame at {}", cond.pc + 8)
                        });
                    let target_frame = decoded
                        .main_frames
                        .iter()
                        .find(|f| f.pc == target_pc && f.stack.is_empty())
                        .unwrap_or_else(|| {
                            panic!("missing long if end_label frame at {target_pc}")
                        });
                    assert!(
                        fallthrough_frame.locals.len() > 1,
                        "expected non-empty widened locals in LongConditionalFat"
                    );
                    assert_eq!(
                        target_frame.locals, fallthrough_frame.locals,
                        "SAME_FRAME_EXTENDED target_pc did not preserve widened locals"
                    );
                    assert!(
                        insns.iter().any(|insn| insn.opcode == 0xa0),
                        "LongConditionalFat missing narrow IF_ICMPNE for v1 == 6"
                    );
                    assert_eq!(decoded.main_frames.len(), 9);
                }
                "LongGotoFat" => {
                    let goto_ws: Vec<_> = insns
                        .iter()
                        .enumerate()
                        .filter(|(_, insn)| insn.opcode == 0xc8)
                        .collect();
                    assert_eq!(
                        goto_ws.len(),
                        1,
                        "LongGotoFat should emit exactly one GOTO_W"
                    );
                    let (idx, insn) = goto_ws[0];
                    assert!(insn.branch_i32.is_some_and(|off| off > 32_767));
                    let target_pc =
                        usize::try_from(insn.pc as i32 + insn.branch_i32.unwrap()).unwrap();
                    let preceded_by_cond_plus_8 = idx > 0
                        && (0x99..=0xa6).contains(&insns[idx - 1].opcode)
                        && insns[idx - 1].branch_i16 == Some(8);
                    assert!(
                        !preceded_by_cond_plus_8,
                        "LongGotoFat GOTO_W should be unconditional"
                    );
                    assert!(
                        decoded
                            .main_frames
                            .iter()
                            .any(|f| f.pc == target_pc && f.stack.is_empty()),
                        "LongGotoFat missing empty-stack frame at GOTO_W target {target_pc}"
                    );
                    assert_eq!(decoded.main_frames.len(), 2);
                }
                "LocalizedRelaxBranches" => {
                    assert_eq!(decoded.main_code.len(), 61_846);
                    let goto_ws: Vec<_> = insns
                        .iter()
                        .enumerate()
                        .filter(|(_, insn)| insn.opcode == 0xc8)
                        .collect();
                    assert_eq!(goto_ws.len(), 1);
                    let (goto_idx, goto_insn) = goto_ws[0];
                    let cond = &insns[goto_idx - 1];
                    assert_eq!(cond.opcode, 0x9d);
                    assert_eq!(cond.branch_i16, Some(8));
                    let target_pc =
                        usize::try_from(goto_insn.pc as i32 + goto_insn.branch_i32.unwrap())
                            .unwrap();
                    assert!(
                        decoded
                            .main_frames
                            .iter()
                            .any(|f| f.pc == cond.pc + 8 && f.stack.is_empty()),
                        "missing empty-stack widened fallthrough frame"
                    );
                    assert!(
                        decoded
                            .main_frames
                            .iter()
                            .any(|f| f.pc == target_pc && f.stack.is_empty()),
                        "missing empty-stack long if end_label frame"
                    );
                    assert_eq!(decoded.main_frames.len(), 4_002);
                }
                "LiveStackWidenedConditional" => {
                    assert_eq!(decoded.main_code.len(), 33_012);
                    let expected_stack = vec![VType::Object("java/io/PrintStream".to_string())];
                    let false_label_pc = insns
                        .iter()
                        .find(|insn| insn.opcode == 0x03) // sole ICONST_0
                        .expect("missing false_label ICONST_0")
                        .pc;
                    let goto_ws: Vec<_> = insns
                        .iter()
                        .enumerate()
                        .filter(|(_, insn)| insn.opcode == 0xc8)
                        .collect();
                    assert_eq!(goto_ws.len(), 19);
                    for (idx, &(goto_idx, goto_insn)) in goto_ws.iter().enumerate() {
                        let cond = &insns[goto_idx - 1];
                        assert_eq!(cond.opcode, if idx.is_multiple_of(2) { 0x9d } else { 0x9a });
                        assert_eq!(cond.branch_i16, Some(8));
                        let target_pc =
                            usize::try_from(goto_insn.pc as i32 + goto_insn.branch_i32.unwrap())
                                .unwrap();
                        assert_eq!(target_pc, false_label_pc);
                        assert!(
                            decoded
                                .main_frames
                                .iter()
                                .any(|f| f.pc == cond.pc + 8 && f.stack == expected_stack),
                            "missing PrintStream fallthrough frame at {}",
                            cond.pc + 8
                        );
                    }
                    let narrow_to_false: Vec<_> = insns
                        .iter()
                        .filter(|insn| {
                            (0x99..=0xa6).contains(&insn.opcode)
                                && insn.branch_i16.is_some_and(|off| {
                                    usize::try_from(insn.pc as i32 + i32::from(off)).ok()
                                        == Some(false_label_pc)
                                })
                        })
                        .collect();
                    assert_eq!(narrow_to_false.len(), 4_681);
                    assert_eq!(narrow_to_false[0].branch_i16, Some(32_767));
                    assert_eq!(decoded.main_frames.len(), 21);
                }
                "NearLimitModifiedUtf8" => {
                    let mut expected_mutf8 = Vec::with_capacity(65_535);
                    for _ in 0..8_191 {
                        expected_mutf8
                            .extend_from_slice(&[0x41, 0xc0, 0x80, 0xc2, 0x80, 0xe0, 0xa0, 0x80]);
                    }
                    expected_mutf8.extend_from_slice(&[0x41; 7]);
                    assert_eq!(expected_mutf8.len(), 65_535);
                    assert!(
                        decoded.utf8s.contains(&Some(expected_mutf8.as_slice())),
                        "NearLimitModifiedUtf8 missing exact 65,535-byte CONSTANT_Utf8 entry"
                    );
                    assert_eq!(case.expected_stdout.len(), 57_345);
                }
                "AsciiString65535" => {
                    let expected_ascii = vec![b'a'; 65_535];
                    assert!(
                        decoded.utf8s.contains(&Some(expected_ascii.as_slice())),
                        "AsciiString65535 missing exact 65,535-byte ASCII CONSTANT_Utf8 entry"
                    );
                    assert_eq!(case.expected_stdout.len(), 65_536);
                }
                "Over65535SourceLines" => {
                    let lines = decoded
                        .main_lines
                        .as_ref()
                        .expect("Over65535SourceLines missing LineNumberTable");
                    assert_eq!(lines.as_slice(), &[(0, 3), (7, 65_535)]);
                    assert_eq!(case.source.bytes().filter(|&b| b == b'\n').count(), 65_539);
                }
                "AllOver65535SourceLines" => {
                    assert!(case.source.starts_with(&"\n".repeat(65_535)));
                    assert_eq!(case.source.as_bytes()[65_535], b'p');
                    assert!(
                        decoded.main_lines.is_none(),
                        "AllOver65535SourceLines should omit LineNumberTable"
                    );
                    assert!(
                        !decoded.utf8s.contains(&Some(b"LineNumberTable".as_slice())),
                        "AllOver65535SourceLines should not intern LineNumberTable"
                    );
                }
                "NearLimitCodeLength" => {}
                "JlsFirstConstFolding" => {
                    for forbidden in [0x6cu8, 0x6d, 0x70, 0x71, 0x7d] {
                        assert!(
                            insns.iter().all(|insn| insn.opcode != forbidden),
                            "JlsFirstConstFolding unexpectedly emitted opcode 0x{forbidden:02x}"
                        );
                    }
                    assert!(
                        insns.iter().all(
                            |insn| !(0x99..=0xa7).contains(&insn.opcode) && insn.opcode != 0xc8
                        ),
                        "JlsFirstConstFolding unexpectedly emitted a branch opcode"
                    );
                    assert!(
                        decoded.main_frames.is_empty(),
                        "JlsFirstConstFolding unexpectedly emitted StackMapTable frames: {:?}",
                        decoded.main_frames
                    );
                }
                "JlsFirstSwitchAndLoopFolding" => {
                    for forbidden in [0x6cu8, 0x6d, 0x70, 0x71, 0x7d, 0xba] {
                        assert!(
                            insns.iter().all(|insn| insn.opcode != forbidden),
                            "JlsFirstSwitchAndLoopFolding unexpectedly emitted opcode 0x{forbidden:02x}"
                        );
                    }
                    let cond_ops: Vec<u8> = insns
                        .iter()
                        .filter(|insn| {
                            (0x99..=0xa6).contains(&insn.opcode)
                                || matches!(insn.opcode, 0xc6 | 0xc7)
                        })
                        .map(|insn| insn.opcode)
                        .collect();
                    assert_eq!(
                        cond_ops,
                        vec![0x9a, 0x9a],
                        "JlsFirstSwitchAndLoopFolding unexpected conditional branches: {cond_ops:x?}"
                    );
                    let switches: Vec<_> = insns
                        .iter()
                        .filter_map(|insn| insn.switch_info.as_ref())
                        .collect();
                    assert_eq!(switches.len(), 2);
                    let keys0: Vec<i32> = switches[0].cases.iter().map(|&(k, _)| k).collect();
                    let keys1: Vec<i32> = switches[1].cases.iter().map(|&(k, _)| k).collect();
                    assert_eq!(keys0, vec![0, 1]);
                    assert_eq!(keys1, vec![48, 3_548]);
                }
                "LazyFrameLocalsMatrix" => {
                    assert!(
                        decoded.main_frames.iter().any(|f| f.stack.is_empty()),
                        "LazyFrameLocalsMatrix missing empty-stack merge frame"
                    );
                    assert!(
                        decoded
                            .main_frames
                            .iter()
                            .any(|f| f.stack == vec![VType::Integer]),
                        "LazyFrameLocalsMatrix missing single-Int stack frame"
                    );
                    assert!(
                        decoded
                            .main_frames
                            .iter()
                            .any(|f| f.stack == vec![VType::Integer, VType::Integer]),
                        "LazyFrameLocalsMatrix missing live two-Int merge frame"
                    );
                    assert!(
                        decoded
                            .main_frames
                            .iter()
                            .any(|f| f.stack
                                == vec![VType::Object("java/io/PrintStream".to_string())]),
                        "LazyFrameLocalsMatrix missing live PrintStream stack frame"
                    );
                    assert!(
                        decoded.main_frames.iter().any(|f| {
                            f.stack
                                == vec![
                                    VType::Object("java/io/PrintStream".to_string()),
                                    VType::Integer,
                                ]
                        }),
                        "LazyFrameLocalsMatrix missing live PrintStream + Int merge frame"
                    );
                }
                "WidenedMidConditionAssign" => {
                    let args = VType::Object("[Ljava/lang/String;".to_string());
                    let goto_ws: Vec<_> = insns
                        .iter()
                        .enumerate()
                        .filter(|(_, insn)| insn.opcode == 0xc8)
                        .collect();
                    assert_eq!(
                        goto_ws.len(),
                        2,
                        "WidenedMidConditionAssign should widen exactly two conditional branches"
                    );
                    let (goto1_idx, goto1_insn) = goto_ws[0];
                    let (goto2_idx, goto2_insn) = goto_ws[1];
                    let cond1 = &insns[goto1_idx - 1];
                    let cond2 = &insns[goto2_idx - 1];
                    assert_eq!(
                        cond1.opcode, 0xa1,
                        "outer widened Compare should emit inverted IF_ICMPLT (0xa1)"
                    );
                    assert_eq!(cond1.branch_i16, Some(8));
                    assert_eq!(
                        cond2.opcode, 0x9a,
                        "inner widened leaf Assign should emit inverted IFNE (0x9a)"
                    );
                    assert_eq!(cond2.branch_i16, Some(8));
                    let end1 =
                        usize::try_from(goto1_insn.pc as i32 + goto1_insn.branch_i32.unwrap())
                            .unwrap();
                    let end2 =
                        usize::try_from(goto2_insn.pc as i32 + goto2_insn.branch_i32.unwrap())
                            .unwrap();
                    assert_ne!(
                        end2, end1,
                        "inner and outer widened targets must be distinct"
                    );

                    let locals_2 = vec![args.clone(), VType::Integer];
                    let locals_5 = vec![
                        args.clone(),
                        VType::Integer,
                        VType::Integer,
                        VType::Integer,
                        VType::Integer,
                    ];
                    let locals_6 = vec![
                        args,
                        VType::Integer,
                        VType::Integer,
                        VType::Integer,
                        VType::Integer,
                        VType::Integer,
                    ];

                    let f_cond1 = decoded
                        .main_frames
                        .iter()
                        .find(|f| f.pc == cond1.pc + 8)
                        .expect("missing outer widened fallthrough frame");
                    assert_eq!(f_cond1.locals, locals_2);
                    assert!(f_cond1.stack.is_empty());

                    let f_cond2 = decoded
                        .main_frames
                        .iter()
                        .find(|f| f.pc == cond2.pc + 8)
                        .expect("missing inner widened fallthrough frame");
                    assert_eq!(f_cond2.locals, locals_5);
                    assert!(f_cond2.stack.is_empty());

                    let end2_pos = decoded
                        .main_frames
                        .iter()
                        .position(|f| f.pc == end2)
                        .expect("missing inner widened target frame");
                    assert!(end2_pos > 0, "expected a frame preceding end2");
                    assert_eq!(
                        decoded.main_frames[end2_pos - 1].locals,
                        locals_6,
                        "frame preceding end2 must include r2 so end2 exercises CHOP(1)"
                    );
                    assert_eq!(decoded.main_frames[end2_pos].locals, locals_5);
                    assert!(decoded.main_frames[end2_pos].stack.is_empty());

                    let f_end1 = decoded
                        .main_frames
                        .iter()
                        .find(|f| f.pc == end1)
                        .expect("missing outer widened target frame");
                    assert_eq!(f_end1.locals, locals_2);
                    assert!(f_end1.stack.is_empty());
                }
                "LongBackwardWhileGoto" => {
                    let goto_ws: Vec<_> = insns
                        .iter()
                        .enumerate()
                        .filter(|(_, insn)| insn.opcode == 0xc8)
                        .collect();
                    assert_eq!(
                        goto_ws.len(),
                        2,
                        "LongBackwardWhileGoto should emit one forward widened cond and one backward GOTO_W"
                    );
                    let (fwd_idx, fwd_goto) = goto_ws[0];
                    let cond = &insns[fwd_idx - 1];
                    assert!(
                        (0x99..=0xa6).contains(&cond.opcode) && cond.branch_i16 == Some(8),
                        "expected inverted conditional +8 before forward GOTO_W"
                    );
                    let exit_pc =
                        usize::try_from(fwd_goto.pc as i32 + fwd_goto.branch_i32.unwrap()).unwrap();
                    assert!(
                        decoded
                            .main_frames
                            .iter()
                            .any(|f| f.pc == cond.pc + 8 && f.stack.is_empty()),
                        "missing empty-stack fallthrough frame at {}",
                        cond.pc + 8
                    );
                    assert!(
                        decoded
                            .main_frames
                            .iter()
                            .any(|f| f.pc == exit_pc && f.stack.is_empty()),
                        "missing empty-stack while exit frame at {exit_pc}"
                    );

                    let (back_idx, back_goto) = goto_ws[1];
                    let back_off = back_goto.branch_i32.unwrap();
                    assert!(
                        back_off < -32_768,
                        "expected backward GOTO_W offset < -32768, got {back_off}"
                    );
                    let preceded_by_cond_plus_8 = back_idx > 0
                        && (0x99..=0xa6).contains(&insns[back_idx - 1].opcode)
                        && insns[back_idx - 1].branch_i16 == Some(8);
                    assert!(
                        !preceded_by_cond_plus_8,
                        "LongBackwardWhileGoto back-edge GOTO_W should be unconditional"
                    );
                    let loop_head_pc = usize::try_from(back_goto.pc as i32 + back_off).unwrap();
                    assert!(
                        decoded
                            .main_frames
                            .iter()
                            .any(|f| f.pc == loop_head_pc && f.stack.is_empty()),
                        "missing loop_head frame at {loop_head_pc}"
                    );
                }
                "LongBackwardDoCond" => {
                    let goto_ws: Vec<_> = insns
                        .iter()
                        .enumerate()
                        .filter(|(_, insn)| insn.opcode == 0xc8)
                        .collect();
                    assert_eq!(
                        goto_ws.len(),
                        1,
                        "LongBackwardDoCond should emit exactly one widened backward conditional"
                    );
                    let (goto_idx, goto_insn) = goto_ws[0];
                    let cond = &insns[goto_idx - 1];
                    assert_eq!(
                        cond.opcode, 0xa2,
                        "expected inverted IF_ICMPGE before GOTO_W"
                    );
                    assert_eq!(cond.branch_i16, Some(8));
                    let back_off = goto_insn.branch_i32.unwrap();
                    assert!(
                        back_off < -32_768,
                        "expected backward GOTO_W offset < -32768, got {back_off}"
                    );
                    let loop_head_pc = usize::try_from(goto_insn.pc as i32 + back_off).unwrap();
                    let head_frame = decoded
                        .main_frames
                        .iter()
                        .find(|f| f.pc == loop_head_pc && f.stack.is_empty())
                        .expect("missing do loop_head frame");
                    let fallthrough_frame = decoded
                        .main_frames
                        .iter()
                        .find(|f| f.pc == cond.pc + 8 && f.stack.is_empty())
                        .expect("missing widened do fallthrough frame");
                    assert_eq!(
                        head_frame.locals.get(1),
                        Some(&VType::Top),
                        "expected unassigned interior slot 1 (`t`) at loop_head"
                    );
                    assert_eq!(
                        fallthrough_frame.locals.get(1),
                        Some(&VType::Integer),
                        "expected assigned slot 1 (`t`) at widened fallthrough frame"
                    );
                }
                "SwitchPaddingAndWidening" => {
                    let goto_ws: Vec<_> = insns
                        .iter()
                        .enumerate()
                        .filter(|(_, insn)| insn.opcode == 0xc8)
                        .collect();
                    assert_eq!(
                        goto_ws.len(),
                        1,
                        "SwitchPaddingAndWidening should emit exactly one preceding widened conditional"
                    );
                    let (goto_idx, goto_insn) = goto_ws[0];
                    let cond = &insns[goto_idx - 1];
                    assert_eq!(cond.opcode, 0x9d, "expected inverted IFGT before GOTO_W");
                    assert_eq!(cond.branch_i16, Some(8));

                    let insn_pcs: std::collections::BTreeSet<usize> =
                        insns.iter().map(|insn| insn.pc).collect();
                    let frame_pcs: std::collections::BTreeSet<usize> =
                        decoded.main_frames.iter().map(|f| f.pc).collect();

                    let table_sw = insns
                        .iter()
                        .find(|insn| insn.opcode == 0xaa)
                        .expect("missing TABLESWITCH after widening");
                    let lookup_sw = insns
                        .iter()
                        .find(|insn| insn.opcode == 0xab)
                        .expect("missing LOOKUPSWITCH after widening");
                    assert!(table_sw.pc > goto_insn.pc);
                    assert!(lookup_sw.pc > table_sw.pc);

                    for (sw, expected_keys) in [
                        (table_sw, vec![0i32, 1, 2]),
                        (lookup_sw, vec![0i32, 2_000, 4_000]),
                    ] {
                        let info = sw
                            .switch_info
                            .as_ref()
                            .expect("missing decoded switch_info");
                        let keys: Vec<i32> = info.cases.iter().map(|&(k, _)| k).collect();
                        assert_eq!(keys, expected_keys);

                        let default_pc = usize::try_from(sw.pc as i32 + info.default).unwrap();
                        assert!(
                            insn_pcs.contains(&default_pc),
                            "switch default target {default_pc} not on instruction boundary"
                        );
                        assert!(
                            frame_pcs.contains(&default_pc),
                            "switch default target {default_pc} missing StackMapTable frame"
                        );
                        let mut distinct_targets = std::collections::BTreeSet::new();
                        distinct_targets.insert(default_pc);
                        for &(_, off) in &info.cases {
                            let target_pc = usize::try_from(sw.pc as i32 + off).unwrap();
                            assert!(
                                insn_pcs.contains(&target_pc),
                                "switch case target {target_pc} not on instruction boundary"
                            );
                            assert!(
                                frame_pcs.contains(&target_pc),
                                "switch case target {target_pc} missing StackMapTable frame"
                            );
                            distinct_targets.insert(target_pc);
                        }
                        assert_eq!(
                            distinct_targets.len(),
                            expected_keys.len() + 1,
                            "expected distinct group and default targets"
                        );
                    }
                }
                "MaxParamSlots" => {
                    assert!(insns.iter().any(|insn| insn.opcode == 0xb8));
                }
                "DeadClinitTail" => {
                    assert_eq!(
                        case.expected_termination,
                        super::ExpectedTermination::Threw(
                            "java.lang.ExceptionInInitializerError: java.lang.ArithmeticException: / by zero\nDeadClinitTail.<clinit>(DeadClinitTail.java:7)"
                        )
                    );
                    assert_eq!(decoded.main_code, &[0xb1]);
                }
                "JlsFirstStaticConstantValue" => {
                    assert_eq!(decoded.main_code, &[0xb1]);
                }
                "System" => {
                    assert!(insns.iter().any(|insn| insn.opcode == 0xb8));
                }
                "JlsFirstUnicodeSurrogateBackslash" => {
                    let expected_mutf8 = [0xed, 0xa0, 0x80, b'\\', b'u', b'0', b'0', b'6', b'e'];
                    assert!(
                        decoded.utf8s.contains(&Some(expected_mutf8.as_slice())),
                        "JlsFirstUnicodeSurrogateBackslash missing exact lone-surrogate + \\u006e UTF-8 entry"
                    );
                }
                "AsciiConstantValue65535" => {
                    let expected_ascii = vec![b'a'; 65_535];
                    assert!(
                        decoded.utf8s.contains(&Some(expected_ascii.as_slice())),
                        "AsciiConstantValue65535 missing exact 65,535-byte ASCII CONSTANT_Utf8 entry"
                    );
                    assert!(
                        decoded.utf8s.contains(&Some(b"ConstantValue".as_slice())),
                        "AsciiConstantValue65535 missing ConstantValue attribute"
                    );
                    assert!(
                        !decoded.utf8s.contains(&Some(b"<clinit>".as_slice())),
                        "AsciiConstantValue65535 unexpectedly emitted <clinit>"
                    );
                    assert_eq!(case.expected_stdout.len(), 65_536);
                }
                "WidenedRefBranchesAndLocals" => {
                    // Widened outer loop exit (inverted IF_ICMPLT) plus all four reference
                    // branches (inverted IFNULL, IFNONNULL, IF_ACMPEQ, IF_ACMPNE) and wide ALOAD/ASTORE.
                    let widened_cond_ops: Vec<u8> = insns
                        .windows(2)
                        .filter(|pair| pair[1].opcode == 0xc8 && pair[0].branch_i16 == Some(8))
                        .map(|pair| pair[0].opcode)
                        .collect();
                    assert_eq!(widened_cond_ops, vec![0xa1, 0xc6, 0xc7, 0xa5, 0xa6]);
                    assert!(
                        insns.iter().any(|insn| insn.wide_op == Some(0x19)
                            && insn.wide_slot.is_some_and(|slot| slot >= 256)),
                        "WidenedRefBranchesAndLocals missing wide ALOAD (0x19) at slot >= 256"
                    );
                    assert!(
                        insns.iter().any(|insn| insn.wide_op == Some(0x3a)
                            && insn.wide_slot.is_some_and(|slot| slot >= 256)),
                        "WidenedRefBranchesAndLocals missing wide ASTORE (0x3a) at slot >= 256"
                    );
                }
                "AsciiConcat65535" => {
                    let expected_ascii = vec![b'a'; 65_535];
                    assert!(
                        decoded.utf8s.contains(&Some(expected_ascii.as_slice())),
                        "AsciiConcat65535 missing exact 65,535-byte CONSTANT_Utf8"
                    );
                    assert!(decoded.utf8s.contains(&Some(b"ConstantValue".as_slice())));
                    assert!(!decoded.utf8s.contains(&Some(b"<clinit>".as_slice())));
                    assert_eq!(decoded.bootstrap_arg_counts.as_deref(), Some(&[2][..]));
                    assert_eq!(insns.iter().filter(|insn| insn.opcode == 0xba).count(), 1);
                }
                "ChunkedObjectCompoundConcat" => {
                    let indy_descs: Vec<&str> = insns
                        .iter()
                        .filter_map(|insn| insn.indy_index)
                        .map(|idx| decoded.indy_descriptor(idx).unwrap())
                        .collect();
                    assert_eq!(indy_descs.len(), 4);
                    assert!(
                        indy_descs
                            .iter()
                            .all(|desc| desc.ends_with(")Ljava/lang/String;")),
                        "every ChunkedObjectCompoundConcat chunk must return String, got {indy_descs:?}"
                    );
                    assert_eq!(
                        indy_descs[1],
                        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"
                    );
                    assert_eq!(indy_descs[3], "(Ljava/lang/String;J)Ljava/lang/String;");
                    assert_eq!(
                        decoded.bootstrap_arg_counts.as_deref(),
                        Some(&[1, 1, 1][..])
                    );
                }
                "ZeroArgLeadingConcat" => {
                    let indy_descs: Vec<&str> = insns
                        .iter()
                        .filter_map(|insn| insn.indy_index)
                        .map(|idx| decoded.indy_descriptor(idx).unwrap())
                        .collect();
                    assert_eq!(
                        indy_descs,
                        vec![
                            "()Ljava/lang/String;",
                            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                            "()Ljava/lang/String;",
                            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                        ]
                    );
                    assert_eq!(
                        decoded.bootstrap_arg_counts.as_deref(),
                        Some(&[2, 1, 201, 2][..])
                    );
                }
                "WidenedStringSwitchCollision" => {
                    let widened_ifeq: Vec<(usize, &DecodedInsn, &DecodedInsn)> = insns
                        .windows(2)
                        .enumerate()
                        .filter_map(|(idx, pair)| {
                            (pair[0].opcode == 0x99
                                && pair[0].branch_i16 == Some(8)
                                && pair[1].opcode == 0xc8)
                                .then_some((idx, &pair[0], &pair[1]))
                        })
                        .collect();
                    assert_eq!(
                        widened_ifeq.len(),
                        2,
                        "expected both colliding String.equals IFNE branches to widen"
                    );
                    let (_, cond, goto_w) = widened_ifeq[0];
                    let fallthrough_pc = cond.pc + 8;
                    let next_insn = insns
                        .iter()
                        .find(|insn| insn.pc == fallthrough_pc)
                        .expect("missing instruction at widened String.equals fallthrough");
                    let tmp_slot = aload_slot(next_insn).unwrap_or_else(|| {
                        panic!("expected aload tmp_slot at pc {fallthrough_pc}, got {next_insn:?}")
                    });
                    let fallthrough_frame = decoded
                        .main_frames
                        .iter()
                        .find(|f| f.pc == fallthrough_pc && f.stack.is_empty())
                        .expect("missing dispatch_frame at widened String.equals fallthrough");
                    assert_eq!(
                        fallthrough_frame.locals.get(usize::from(tmp_slot)),
                        Some(&VType::Object("java/lang/String".to_string())),
                        "fallthrough frame at {fallthrough_pc} missing String tmp_slot {tmp_slot}: {:?}",
                        fallthrough_frame.locals
                    );
                    let group_pc =
                        usize::try_from(goto_w.pc as i32 + goto_w.branch_i32.unwrap()).unwrap();
                    let group_frame = decoded
                        .main_frames
                        .iter()
                        .find(|f| f.pc == group_pc && f.stack.is_empty())
                        .expect("missing entry_frame at widened case group");
                    assert_eq!(
                        group_frame.locals.len(),
                        usize::from(tmp_slot),
                        "group entry_frame should chop tmp_slot {tmp_slot}: {:?}",
                        group_frame.locals
                    );
                }
                "ArrayDims255" => {
                    let brackets = "[".repeat(254);
                    assert_eq!(
                        decoded.array_creations(&insns),
                        [
                            (0xc5, format!("[{brackets}I"), Some(255)),
                            (0xbd, format!("{brackets}Ljava/lang/String;"), None),
                        ]
                    );
                }
                "WidenedArrayAssign" | "WidenedArrayCompound" | "WidenedArrayInitializer" => {
                    let widened: Vec<_> = insns
                        .windows(2)
                        .filter(|pair| pair[1].opcode == 0xc8)
                        .map(|pair| (pair[0].opcode, pair[0].branch_i16))
                        .collect();
                    assert_eq!(widened, [(0x9d, Some(8))], "{}", case.class_name);
                    let ints = || VType::Object("[I".to_string());
                    let live = match case.class_name {
                        "WidenedArrayAssign" => vec![ints(), VType::Integer],
                        "WidenedArrayCompound" => vec![ints(), VType::Integer, VType::Integer],
                        _ => vec![ints(), ints(), VType::Integer],
                    };
                    let mut joined = live.clone();
                    joined.push(VType::Integer);
                    let stacks: Vec<_> = decoded.main_frames.iter().map(|f| &f.stack).collect();
                    assert_eq!(stacks, [&live, &live, &joined], "{}", case.class_name);
                }
                "CollidingArrayLcaMerge" => {
                    let merged = vec![VType::Object("[Ljava/lang/Object;".to_string())];
                    let array_stacks: Vec<_> = decoded
                        .main_frames
                        .iter()
                        .map(|f| &f.stack)
                        .filter(|stack| matches!(stack[..], [VType::Object(_)]))
                        .collect();
                    assert_eq!(array_stacks, [&merged, &merged]);
                }
                "LargeArrayInitializerStack" => {
                    assert_eq!(
                        insns.iter().filter(|insn| insn.opcode == 0x4f).count(),
                        1_000
                    );
                    assert!(
                        decoded.main_max_stack <= 5,
                        "initializer stack grew to {}",
                        decoded.main_max_stack
                    );
                }
                "ChunkedStringArrayConcat" | "ChunkedObjectArrayConcat" => {
                    let statements = usize::from(case.class_name == "ChunkedObjectArrayConcat") + 1;
                    let chunks = insns
                        .iter()
                        .filter(|insn| insn.indy_index.is_some())
                        .count();
                    assert!(chunks >= 2 * statements, "only {chunks} concat chunks");
                    let count = |opcode| insns.iter().filter(|insn| insn.opcode == opcode).count();
                    assert_eq!(count(0x5c), statements, "one DUP2 per compound assignment");
                }
                // The Docker run observes the exception; there is no layout to check.
                "JlsFirstNullCondArrayLength"
                | "JlsFirstNullCondArrayClone"
                | "JlsFirstNullCondRefArrayIndex"
                | "JlsFirstNullCondField"
                | "JlsFirstNullCondFieldStore"
                | "JlsFirstNullCondFieldUpdate"
                | "JlsFirstNullCondCall"
                | "JlsFirstNullCondStringCall"
                | "JlsFirstNullCondStringToString" => {}
                other => panic!("unexpected boundary case {other}"),
            }
        }
    }
}
