use std::fmt::Write as _;
use std::ops::RangeInclusive;

use njavac_observe::Termination;

use super::{OwnedTempRoot, compile_javac_isolated, main_code_len};
use crate::Config;
use crate::correctness::{LazyObserver, behavior_problem, first_byte_diff, observation_problem};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoundaryOracle {
    JavacMatch,
    CandidateOnly,
}

struct BoundaryCase {
    class_name: &'static str,
    oracle: BoundaryOracle,
    source: String,
    expected_code_len: Option<RangeInclusive<usize>>,
    expected_stdout: Vec<u8>,
}

/// Compile and verify generated boundary programs (both `javac`-matched and
/// JLS-first candidate-only cases) under the persistent JVM observer with
/// `-Xverify:all`.
pub(crate) fn verify_boundaries(cfg: &Config) -> Result<(), String> {
    let java = cfg
        .java
        .as_deref()
        .ok_or_else(|| "reference JVM path was not resolved".to_string())?;
    let temp = OwnedTempRoot::new("boundaries")?;
    let mut observer = LazyObserver::new(java, &cfg.observer);
    let cases = boundary_cases();

    println!("boundary verification ({} generated cases):", cases.len());
    for (idx, case) in cases.iter().enumerate() {
        let source_file = format!("{}.java", case.class_name);
        let candidate = njavac::compile(&case.source, &source_file)
            .map_err(|diagnostic| diagnostic.render(&source_file, &case.source))?;
        let repeat = njavac::compile(&case.source, &source_file)
            .map_err(|diagnostic| diagnostic.render(&source_file, &case.source))?;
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

        let (obs, pass_label) = match case.oracle {
            BoundaryOracle::JavacMatch => {
                let reference = compile_javac_isolated(
                    &cfg.javac,
                    temp.path(),
                    &format!("case-{idx}"),
                    case.class_name,
                    &case.source,
                )?;
                let pair = observer.observe_pair(case.class_name, &reference, &candidate)?;
                if let Some(detail) = behavior_problem(&pair) {
                    return Err(format!("{}: {detail}", case.class_name));
                }
                (pair.candidate, "verifier and behavior match")
            }
            BoundaryOracle::CandidateOnly => {
                let obs = observer.observe_candidate(case.class_name, &candidate)?;
                if let Some(detail) = observation_problem("candidate", &obs) {
                    return Err(format!("{}: {detail}", case.class_name));
                }
                (obs, "JLS-first verifier and behavior match")
            }
        };
        if obs.termination != Termination::Returned {
            return Err(format!(
                "{}: expected normal return, got {:?} (detail: {:?})",
                case.class_name, obs.termination, obs.detail
            ));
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
        println!(
            "  PASS  {}  ({} bytes; {pass_label})",
            case.class_name,
            candidate.len()
        );
    }

    println!("verify-boundaries done: all {} cases pass", cases.len());
    Ok(())
}

fn boundary_cases() -> Vec<BoundaryCase> {
    // Keep `$Probe$0` first as `JavacMatch` so `java.lang.classfile` initializes
    // on a small class before 32 KB..65 KB cases and failing-`javac` invocations
    // abort before the observer spawns.
    vec![
        BoundaryCase {
            class_name: "$Probe$0",
            oracle: BoundaryOracle::JavacMatch,
            source: "public class $Probe$0 {\n    public static void main(String[] args) {\n        System.out.println(42);\n    }\n}\n".to_string(),
            expected_code_len: None,
            expected_stdout: b"42\n".to_vec(),
        },
        long_conditional_narrow(),
        long_conditional_fat(),
        long_goto_fat(),
        near_limit_modified_utf8(),
        near_limit_source_line(),
        near_limit_code_length(),
        jls_first_const_folding(),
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

fn write_wide_adds(out: &mut String, count: usize) {
    for chunk_start in (0..count).step_by(16) {
        let chunk_len = (count - chunk_start).min(16);
        out.push_str("            ");
        for i in 0..chunk_len {
            if i > 0 {
                out.push(' ');
            }
            out.push_str("x += x;");
        }
        out.push('\n');
    }
    out.push_str("            x = -x;\n");
}

fn long_conditional_narrow() -> BoundaryCase {
    let mut source = String::with_capacity(24_000);
    write_wide_slot_preamble(&mut source, "LongConditionalNarrow", -1, None);
    source.push_str("        if (x > 0) {\n");
    write_wide_adds(&mut source, 2_500);
    source.push_str("        }\n");
    source.push_str("        System.out.println(x);\n    }\n}\n");
    BoundaryCase {
        class_name: "LongConditionalNarrow",
        oracle: BoundaryOracle::JavacMatch,
        source,
        expected_code_len: Some(32_000..=32_767),
        expected_stdout: b"-1\n".to_vec(),
    }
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
    BoundaryCase {
        class_name: "LongConditionalFat",
        oracle: BoundaryOracle::JavacMatch,
        source,
        expected_code_len: Some(33_000..=65_535),
        expected_stdout: b"-1\n6\ntrue\nfalse\ntrue\n".to_vec(),
    }
}

fn long_goto_fat() -> BoundaryCase {
    let mut source = String::with_capacity(26_000);
    write_wide_slot_preamble(&mut source, "LongGotoFat", 1, None);
    source.push_str("        if (x > 0) {\n            x++;\n        } else {\n");
    write_wide_adds(&mut source, 2_600);
    source.push_str("        }\n");
    source.push_str("        System.out.println(x);\n    }\n}\n");
    BoundaryCase {
        class_name: "LongGotoFat",
        oracle: BoundaryOracle::JavacMatch,
        source,
        expected_code_len: Some(33_000..=65_535),
        expected_stdout: b"2\n".to_vec(),
    }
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
    BoundaryCase {
        class_name: "NearLimitModifiedUtf8",
        oracle: BoundaryOracle::JavacMatch,
        source,
        expected_code_len: None,
        expected_stdout,
    }
}

fn near_limit_source_line() -> BoundaryCase {
    let mut source = String::with_capacity(66_000);
    source.push_str(
        "public class NearLimitSourceLine {\n    public static void main(String[] args) {\n",
    );
    for _ in 0..65_532 {
        source.push('\n');
    }
    source.push_str("        System.out.println(1); } }");
    BoundaryCase {
        class_name: "NearLimitSourceLine",
        oracle: BoundaryOracle::JavacMatch,
        source,
        expected_code_len: None,
        expected_stdout: b"1\n".to_vec(),
    }
}

fn near_limit_code_length() -> BoundaryCase {
    const INCREMENTS: usize = 21_820;
    let mut source = String::with_capacity(INCREMENTS * 6 + 128);
    source.push_str("public class NearLimitCodeLength {\n    public static void main(String[] args) {\n        int v0 = 0; ");
    for _ in 0..INCREMENTS {
        source.push_str("v0++; ");
    }
    source.push_str("System.out.println(v0);\n    }\n}\n");
    BoundaryCase {
        class_name: "NearLimitCodeLength",
        oracle: BoundaryOracle::JavacMatch,
        source,
        expected_code_len: Some(65_000..=65_535),
        expected_stdout: format!("{INCREMENTS}\n").into_bytes(),
    }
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
    }
}
"
    .to_string();
    let expected_stdout =
        b"9223372036854775807\n0\n1\n127\n63\n31\n1\n15\n10\n11\n12\n13\n14\ntrue\ntrue\ntrue\nfalse\n"
            .to_vec();
    BoundaryCase {
        class_name: "JlsFirstConstFolding",
        oracle: BoundaryOracle::CandidateOnly,
        source,
        expected_code_len: None,
        expected_stdout,
    }
}

#[cfg(test)]
mod tests {
    use super::{BoundaryOracle, boundary_cases};
    use crate::verify::{find_main_code, parse_main_code_attrs, read_u8, read_u16, read_u32, skip};

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum VType {
        Other(u8),
        Object(String),
        Uninitialized(u16),
    }

    #[derive(Debug, Clone)]
    struct DecodedFrame {
        pc: usize,
        stack: Vec<VType>,
    }

    #[derive(Debug, Clone)]
    struct DecodedInsn {
        pc: usize,
        opcode: u8,
        branch_i16: Option<i16>,
        branch_i32: Option<i32>,
    }

    struct DecodedClass<'a> {
        this_class: String,
        utf8s: Vec<Option<&'a [u8]>>,
        main_code: &'a [u8],
        main_lines: Vec<(u16, u16)>,
        main_frames: Vec<DecodedFrame>,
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

        let attrs = parse_main_code_attrs(bytes, &main)?;
        let mut main_lines = Vec::new();
        let mut main_frames = Vec::new();
        for sub in attrs.sub_attrs {
            let sub_slice = &bytes[sub.payload_start..sub.payload_end];
            match sub.name {
                Some(b"LineNumberTable") => {
                    let mut lpos = 0usize;
                    let count = usize::from(read_u16(sub_slice, &mut lpos)?);
                    for _ in 0..count {
                        let start_pc = read_u16(sub_slice, &mut lpos)?;
                        let line = read_u16(sub_slice, &mut lpos)?;
                        main_lines.push((start_pc, line));
                    }
                    if lpos != sub_slice.len() {
                        return Err("trailing bytes in LineNumberTable".to_string());
                    }
                }
                Some(b"StackMapTable") => {
                    main_frames = decode_stack_map(sub_slice, &class_name_at)?;
                }
                _ => {}
            }
        }

        Ok(DecodedClass {
            this_class,
            utf8s: main.utf8s,
            main_code,
            main_lines,
            main_frames,
        })
    }

    fn decode_vtype(
        bytes: &[u8],
        pos: &mut usize,
        class_name_at: &impl Fn(usize) -> Result<String, String>,
    ) -> Result<VType, String> {
        let tag = read_u8(bytes, pos)?;
        match tag {
            0..=6 => Ok(VType::Other(tag)),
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
                248..=251 => (usize::from(read_u16(bytes, &mut pos)?), Vec::new()),
                252..=254 => {
                    let delta = usize::from(read_u16(bytes, &mut pos)?);
                    for _ in 0..(tag - 251) {
                        let _ = decode_vtype(bytes, &mut pos, class_name_at)?;
                    }
                    (delta, Vec::new())
                }
                255 => {
                    let delta = usize::from(read_u16(bytes, &mut pos)?);
                    let locals_count = usize::from(read_u16(bytes, &mut pos)?);
                    for _ in 0..locals_count {
                        let _ = decode_vtype(bytes, &mut pos, class_name_at)?;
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
            frames.push(DecodedFrame { pc, stack });
        }
        if pos != bytes.len() {
            return Err("trailing bytes in StackMapTable".to_string());
        }
        Ok(frames)
    }

    fn decode_instructions(code: &[u8]) -> Result<Vec<DecodedInsn>, String> {
        let mut pos = 0usize;
        let mut insns = Vec::new();
        while pos < code.len() {
            let pc = pos;
            let opcode = read_u8(code, &mut pos)?;
            let mut branch_i16 = None;
            let mut branch_i32 = None;
            match opcode {
                0x00..=0x0f
                | 0x1a..=0x35
                | 0x3b..=0x56
                | 0x57..=0x83
                | 0x85..=0x98
                | 0xac..=0xb1
                | 0xbe
                | 0xbf => {}
                0x10 | 0x12 | 0x15..=0x19 | 0x36..=0x3a | 0xa9 | 0xbc => {
                    skip(code, &mut pos, 1)?;
                }
                0x11 | 0x13 | 0x14 | 0x84 | 0xb2..=0xb8 | 0xbb | 0xbd | 0xc0 | 0xc1 => {
                    skip(code, &mut pos, 2)?;
                }
                0x99..=0xa8 | 0xc6 | 0xc7 => {
                    branch_i16 = Some(read_u16(code, &mut pos)? as i16);
                }
                0xc8 | 0xc9 => {
                    branch_i32 = Some(read_u32(code, &mut pos)? as i32);
                }
                0xc4 => {
                    let sub = read_u8(code, &mut pos)?;
                    match sub {
                        0x84 => skip(code, &mut pos, 4)?,
                        0x15..=0x19 | 0x36..=0x3a | 0xa9 => skip(code, &mut pos, 2)?,
                        _ => return Err(format!("unsupported wide sub-opcode {sub:#04x} at {pc}")),
                    }
                }
                _ => return Err(format!("unsupported opcode {opcode:#04x} at pc {pc}")),
            }
            insns.push(DecodedInsn {
                pc,
                opcode,
                branch_i16,
                branch_i32,
            });
        }
        Ok(insns)
    }

    #[test]
    fn boundary_cases_compile_deterministically_with_expected_bytecode_and_metadata() {
        let cases = boundary_cases();
        assert_eq!(cases.len(), 8);
        assert_eq!(cases[0].class_name, "$Probe$0");
        assert_eq!(cases[0].oracle, BoundaryOracle::JavacMatch);

        for case in &cases {
            let expected_oracle = if case.class_name == "JlsFirstConstFolding" {
                BoundaryOracle::CandidateOnly
            } else {
                BoundaryOracle::JavacMatch
            };
            assert_eq!(
                case.oracle, expected_oracle,
                "unexpected oracle for {}",
                case.class_name
            );

            let source_file = format!("{}.java", case.class_name);
            let first = njavac::compile(&case.source, &source_file).unwrap();
            let second = njavac::compile(&case.source, &source_file).unwrap();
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
                    assert!(
                        insns.iter().any(|insn| insn.opcode == 0xc8),
                        "LongConditionalFat missing GOTO_W"
                    );
                    assert!(
                        insns.iter().any(|insn| insn.opcode == 0x9f),
                        "LongConditionalFat missing IF_ICMPEQ for fat v1 == 6 negation"
                    );
                    let mut live_stack_fat_prints = 0usize;
                    for window in insns.windows(5) {
                        let cond = &window[0];
                        let goto_false = &window[1];
                        let push_true = &window[2];
                        let goto_end = &window[3];
                        let push_false = &window[4];
                        if (0x99..=0xa6).contains(&cond.opcode)
                            && cond.branch_i16 == Some(8)
                            && goto_false.opcode == 0xc8
                            && push_true.pc == cond.pc + 8
                            && push_true.opcode == 0x04
                            && goto_end.opcode == 0xc8
                            && push_false.pc == cond.pc + 14
                            && push_false.opcode == 0x03
                        {
                            let expected_stack =
                                vec![VType::Object("java/io/PrintStream".to_string())];
                            let has_frame = decoded.main_frames.iter().any(|frame| {
                                frame.pc == cond.pc + 8 && frame.stack == expected_stack
                            });
                            assert!(
                                has_frame,
                                "missing PrintStream fallthrough StackMapTable frame at pc {}",
                                cond.pc + 8
                            );
                            live_stack_fat_prints += 1;
                        }
                    }
                    assert_eq!(
                        live_stack_fat_prints, 3,
                        "expected all three live-stack fat boolean prints"
                    );
                }
                "LongGotoFat" => {
                    let has_unconditional_long_goto =
                        insns.iter().enumerate().any(|(idx, insn)| {
                            if insn.opcode != 0xc8
                                || insn.branch_i32.is_none_or(|off| off <= 32_767)
                            {
                                return false;
                            }
                            let preceded_by_cond_plus_8 = idx > 0
                                && (0x99..=0xa6).contains(&insns[idx - 1].opcode)
                                && insns[idx - 1].branch_i16 == Some(8);
                            !preceded_by_cond_plus_8
                        });
                    assert!(
                        has_unconditional_long_goto,
                        "LongGotoFat missing unconditional GOTO_W with offset > 32,767"
                    );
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
                "NearLimitSourceLine" => {
                    assert_eq!(case.source.bytes().filter(|&b| b == b'\n').count(), 65_534);
                    assert!(!case.source.ends_with('\n'));
                    assert!(
                        decoded.main_lines.iter().any(|&(_, line)| line == 65_535),
                        "NearLimitSourceLine missing LineNumberTable entry at line 65,535"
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
                        decoded.main_frames.is_empty(),
                        "JlsFirstConstFolding unexpectedly emitted StackMapTable frames: {:?}",
                        decoded.main_frames
                    );
                }
                other => panic!("unexpected boundary case {other}"),
            }
        }
    }
}
