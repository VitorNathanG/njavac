use crate::Config;
use crate::javac::{JavacOutcome, JavacWorker, derive_java, worker_src_path};
use crate::signature::behavior_signature;
use njavac_observe::{ObserveWorker, Termination, observer_src_path};

/// Exercise the observer's semantic comparison, structural verification, and
/// lifecycle boundaries with reference-javac classes, including timeout retry.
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
    assert_structural_rejection(
        &mut observer,
        NAME,
        &reference,
        &invalid,
        "bad-magic",
        "bad class magic",
    )?;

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

    verify_structural_mutations(&mut javac, &mut observer, NAME, &looping)?;

    println!(
        "verify-observer done: return/difference/load-failure/throw/timeout/restart/digest/truncation/structural all pass"
    );
    Ok(())
}

fn verify_structural_mutations(
    javac: &mut JavacWorker,
    observer: &mut ObserveWorker,
    name: &str,
    looping: &[u8],
) -> Result<(), String> {
    let base = compile_probe(
        javac,
        name,
        "int x = args.length; if (x > 0) { System.out.println(x); }",
    )?;
    let baseline = observer
        .observe_pair(name, &base, &base)
        .map_err(|error| error.to_string())?;
    assert!(
        baseline.is_conclusive_match(),
        "structural mutation baseline failed: {baseline:?}"
    );

    let layout = ClassLayout::parse(&base)?;
    let branch_pc = layout.first_cond_branch_pc(&base)?;
    let mid_insn_pc = (branch_pc + 1) as u16;
    let return_pc = (layout.code_len - 1) as u16;

    let major_68 = mutate_major_version(&base, 68);
    assert_structural_rejection(
        observer,
        name,
        &base,
        &major_68,
        "major-68",
        "expected major version 69, got 68",
    )?;
    let retry_major_68 = observer
        .observe_pair(name, looping, &major_68)
        .map_err(|error| error.to_string())?;
    if retry_major_68.reference.termination != Termination::TimedOut
        || retry_major_68.candidate.termination != Termination::LoadFailed
        || !retry_major_68
            .candidate
            .detail
            .starts_with("structural: expected major version 69, got 68")
    {
        return Err(format!(
            "timeout retry failed structural check: ref={:?}, cand={:?}",
            retry_major_68.reference, retry_major_68.candidate
        ));
    }

    let cases: [(&str, Vec<u8>, &str); 11] = [
        (
            "trailing-byte",
            {
                let mut bytes = base.clone();
                bytes.push(0);
                bytes
            },
            "trailing bytes at offset",
        ),
        (
            "missing-phantom-long",
            mutate_missing_phantom_long(&base, &layout),
            "has no phantom slot",
        ),
        (
            "misaligned-line-table",
            mutate_first_line_start_pc(&base, &layout, mid_insn_pc),
            "LineNumberTable start_pc",
        ),
        (
            "second-misaligned-line-table",
            mutate_append_line_table(&base, &layout, mid_insn_pc),
            "LineNumberTable start_pc",
        ),
        (
            "branch-into-operand",
            mutate_branch_offset(&base, &layout, branch_pc, 1),
            "branch target",
        ),
        (
            "branch-out-of-range",
            mutate_branch_offset(&base, &layout, branch_pc, (layout.code_len as i16) + 5),
            "out of range",
        ),
        (
            "unknown-opcode",
            mutate_code_byte(&base, &layout, layout.code_len - 1, 0xff),
            "unknown instruction: 255",
        ),
        (
            "truncated-wide",
            mutate_code_byte(&base, &layout, layout.code_len - 1, 0xc4),
            "unknown wide instruction",
        ),
        (
            "misaligned-stack-map",
            mutate_replace_stack_map(&base, &layout, &[0, 1, mid_insn_pc as u8]),
            "StackMapTable frame",
        ),
        (
            "invalid-verification-type",
            mutate_replace_stack_map(&base, &layout, &[0, 1, 64 + return_pc as u8, 9]),
            "verification type",
        ),
        (
            "verify-type-mismatch",
            mutate_code_byte(&base, &layout, 0, 0x03),
            "java.lang.VerifyError",
        ),
    ];

    for (label, mutated, expected_detail) in cases {
        assert_structural_rejection(observer, name, &base, &mutated, label, expected_detail)?;
    }
    Ok(())
}

fn assert_structural_rejection(
    observer: &mut ObserveWorker,
    name: &str,
    reference: &[u8],
    candidate: &[u8],
    label: &str,
    expected_detail: &str,
) -> Result<(), String> {
    let pair = observer
        .observe_pair(name, reference, candidate)
        .map_err(|error| error.to_string())?;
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

struct MainCode<'a> {
    cp_end: usize,
    utf8s: Vec<Option<&'a [u8]>>,
    code_attr_len_offset: usize,
    code_attr_end: usize,
    code_offset: usize,
    code_len: usize,
    after_code_offset: usize,
}

fn find_main_code(bytes: &[u8]) -> Result<MainCode<'_>, String> {
    let mut pos = 8;
    let cp_count = read_u16(bytes, &mut pos)?;
    let mut utf8s: Vec<Option<&[u8]>> = vec![None; usize::from(cp_count)];
    let mut index = 1usize;
    while index < usize::from(cp_count) {
        let tag = read_u8(bytes, &mut pos)?;
        match tag {
            1 => {
                let len = usize::from(read_u16(bytes, &mut pos)?);
                let payload = bytes
                    .get(pos..pos + len)
                    .ok_or("truncated Utf8 entry in probe")?;
                utf8s[index] = Some(payload);
                pos += len;
            }
            3 | 4 | 9 | 10 | 11 | 12 | 17 | 18 => pos += 4,
            5 | 6 => {
                pos += 8;
                index += 1;
            }
            7 | 8 | 16 | 19 | 20 => pos += 2,
            15 => pos += 3,
            _ => return Err(format!("unknown constant pool tag {tag} in probe")),
        }
        index += 1;
    }
    if index != usize::from(cp_count) {
        return Err("constant pool wide entry overflowed constant_pool_count".to_string());
    }
    let cp_end = pos;

    pos += 6; // access_flags, this_class, super_class
    let interfaces = usize::from(read_u16(bytes, &mut pos)?);
    pos += interfaces * 2;
    let fields = usize::from(read_u16(bytes, &mut pos)?);
    for _ in 0..fields {
        pos += 6;
        skip_attrs(bytes, &mut pos)?;
    }
    let methods = usize::from(read_u16(bytes, &mut pos)?);
    for _ in 0..methods {
        pos += 2; // access_flags
        let name_index = usize::from(read_u16(bytes, &mut pos)?);
        let desc_index = usize::from(read_u16(bytes, &mut pos)?);
        let is_main = utf8s.get(name_index).copied().flatten() == Some(b"main")
            && utf8s.get(desc_index).copied().flatten() == Some(b"([Ljava/lang/String;)V");
        let attrs = usize::from(read_u16(bytes, &mut pos)?);
        for _ in 0..attrs {
            let attr_name = usize::from(read_u16(bytes, &mut pos)?);
            let attr_len_offset = pos;
            let attr_len = read_u32(bytes, &mut pos)? as usize;
            let attr_end = pos + attr_len;
            if is_main && utf8s.get(attr_name).copied().flatten() == Some(b"Code") {
                pos += 4; // max_stack, max_locals
                let code_len = read_u32(bytes, &mut pos)? as usize;
                let code_offset = pos;
                let after_code_offset = pos + code_len;
                if after_code_offset > attr_end || attr_end > bytes.len() {
                    return Err("truncated Code attribute in probe".to_string());
                }
                return Ok(MainCode {
                    cp_end,
                    utf8s,
                    code_attr_len_offset: attr_len_offset,
                    code_attr_end: attr_end,
                    code_offset,
                    code_len,
                    after_code_offset,
                });
            }
            pos = attr_end;
        }
    }
    Err("probe missing main Code attribute".to_string())
}

#[cfg(test)]
pub(crate) fn main_code_len(bytes: &[u8]) -> Result<usize, String> {
    Ok(find_main_code(bytes)?.code_len)
}

struct ClassLayout {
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
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let main = find_main_code(bytes)?;
        let lnt_name_index = main
            .utf8s
            .iter()
            .enumerate()
            .find_map(|(idx, payload)| (*payload == Some(b"LineNumberTable")).then_some(idx as u16))
            .ok_or("probe missing LineNumberTable Utf8")?;

        let mut pos = main.after_code_offset;
        let ex_len = usize::from(read_u16(bytes, &mut pos)?);
        pos += ex_len * 8;
        let code_attrs_count_offset = pos;
        let code_attrs = usize::from(read_u16(bytes, &mut pos)?);
        let mut lnt_first_start_pc_offset = None;
        let mut smt = None;
        for _ in 0..code_attrs {
            let sub_name = usize::from(read_u16(bytes, &mut pos)?);
            let sub_len_offset = pos;
            let sub_len = read_u32(bytes, &mut pos)? as usize;
            let sub_start = pos;
            let sub_end = pos + sub_len;
            match main.utf8s.get(sub_name).copied().flatten() {
                Some(b"LineNumberTable") if lnt_first_start_pc_offset.is_none() => {
                    lnt_first_start_pc_offset = Some(sub_start + 2);
                }
                Some(b"StackMapTable") if smt.is_none() => {
                    smt = Some((sub_len_offset, sub_start, sub_end));
                }
                _ => {}
            }
            pos = sub_end;
        }
        let (smt_attr_len_offset, smt_payload_start, smt_payload_end) =
            smt.ok_or("probe main Code missing StackMapTable")?;
        Ok(Self {
            cp_end: main.cp_end,
            lnt_name_index,
            code_attr_len_offset: main.code_attr_len_offset,
            code_offset: main.code_offset,
            code_len: main.code_len,
            code_attrs_count_offset,
            code_attrs_end: main.code_attr_end,
            lnt_first_start_pc_offset: lnt_first_start_pc_offset
                .ok_or("probe main Code missing LineNumberTable")?,
            smt_attr_len_offset,
            smt_payload_start,
            smt_payload_end,
        })
    }

    fn first_cond_branch_pc(&self, bytes: &[u8]) -> Result<usize, String> {
        let code = &bytes[self.code_offset..self.code_offset + self.code_len];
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

fn read_u8(bytes: &[u8], pos: &mut usize) -> Result<u8, String> {
    let value = *bytes.get(*pos).ok_or("unexpected EOF in probe")?;
    *pos += 1;
    Ok(value)
}

fn read_u16(bytes: &[u8], pos: &mut usize) -> Result<u16, String> {
    let slice = bytes.get(*pos..*pos + 2).ok_or("unexpected EOF in probe")?;
    *pos += 2;
    Ok(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, String> {
    let slice = bytes.get(*pos..*pos + 4).ok_or("unexpected EOF in probe")?;
    *pos += 4;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn skip_attrs(bytes: &[u8], pos: &mut usize) -> Result<(), String> {
    let count = usize::from(read_u16(bytes, pos)?);
    for _ in 0..count {
        *pos += 2;
        let len = read_u32(bytes, pos)? as usize;
        *pos += len;
    }
    Ok(())
}

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
}

fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}

fn mutate_major_version(base: &[u8], major: u16) -> Vec<u8> {
    let mut out = base.to_vec();
    write_u16(&mut out, 6, major);
    out
}

fn mutate_missing_phantom_long(base: &[u8], layout: &ClassLayout) -> Vec<u8> {
    let mut out = base.to_vec();
    let cp_count = u16::from_be_bytes([out[8], out[9]]);
    write_u16(&mut out, 8, cp_count + 1);
    let long_entry = [5u8, 0, 0, 0, 0, 0, 0, 0, 0];
    out.splice(layout.cp_end..layout.cp_end, long_entry);
    out
}

fn mutate_first_line_start_pc(base: &[u8], layout: &ClassLayout, start_pc: u16) -> Vec<u8> {
    let mut out = base.to_vec();
    write_u16(&mut out, layout.lnt_first_start_pc_offset, start_pc);
    out
}

fn mutate_append_line_table(base: &[u8], layout: &ClassLayout, start_pc: u16) -> Vec<u8> {
    let mut out = base.to_vec();
    let mut extra = Vec::with_capacity(12);
    extra.extend_from_slice(&layout.lnt_name_index.to_be_bytes());
    extra.extend_from_slice(&6u32.to_be_bytes());
    extra.extend_from_slice(&1u16.to_be_bytes());
    extra.extend_from_slice(&start_pc.to_be_bytes());
    extra.extend_from_slice(&1u16.to_be_bytes());

    let code_len = u32::from_be_bytes(
        out[layout.code_attr_len_offset..layout.code_attr_len_offset + 4]
            .try_into()
            .unwrap(),
    );
    write_u32(
        &mut out,
        layout.code_attr_len_offset,
        code_len + extra.len() as u32,
    );
    let attrs_count = u16::from_be_bytes([
        out[layout.code_attrs_count_offset],
        out[layout.code_attrs_count_offset + 1],
    ]);
    write_u16(&mut out, layout.code_attrs_count_offset, attrs_count + 1);
    out.splice(layout.code_attrs_end..layout.code_attrs_end, extra);
    out
}

fn mutate_branch_offset(
    base: &[u8],
    layout: &ClassLayout,
    branch_pc: usize,
    offset: i16,
) -> Vec<u8> {
    let mut out = base.to_vec();
    let at = layout.code_offset + branch_pc + 1;
    out[at..at + 2].copy_from_slice(&offset.to_be_bytes());
    out
}

fn mutate_code_byte(base: &[u8], layout: &ClassLayout, pc: usize, byte: u8) -> Vec<u8> {
    let mut out = base.to_vec();
    out[layout.code_offset + pc] = byte;
    out
}

fn mutate_replace_stack_map(base: &[u8], layout: &ClassLayout, new_payload: &[u8]) -> Vec<u8> {
    let mut out = base.to_vec();
    let old_len = layout.smt_payload_end - layout.smt_payload_start;
    let code_len = u32::from_be_bytes(
        out[layout.code_attr_len_offset..layout.code_attr_len_offset + 4]
            .try_into()
            .unwrap(),
    );
    let adjusted = (code_len as isize - old_len as isize + new_payload.len() as isize) as u32;
    write_u32(&mut out, layout.code_attr_len_offset, adjusted);
    write_u32(
        &mut out,
        layout.smt_attr_len_offset,
        new_payload.len() as u32,
    );
    out.splice(
        layout.smt_payload_start..layout.smt_payload_end,
        new_payload.iter().copied(),
    );
    out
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
