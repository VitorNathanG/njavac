//! What the bytecode of the boundary programs must look like.

use super::boundaries::BoundaryCase;
use super::{
    find_main_code, parse_bootstrap_arg_counts, parse_main_code_attrs, read_u8, read_u16, read_u32,
    skip,
};

/// Return an error unless the condition holds.
macro_rules! ensure {
    ($condition:expr $(,)?) => {
        if !$condition {
            return Err(format!("expected {}", stringify!($condition)));
        }
    };
    ($condition:expr, $($message:tt)+) => {
        if !$condition {
            return Err(format!($($message)+));
        }
    };
}

/// Return an error unless both values are equal.
macro_rules! ensure_eq {
    ($left:expr, $right:expr $(,)?) => {
        ensure_eq!($left, $right, "expected {}", stringify!($left == $right))
    };
    ($left:expr, $right:expr, $($message:tt)+) => {
        match (&$left, &$right) {
            (left, right) => {
                if left != right {
                    let message = format!($($message)+);
                    return Err(format!("{message}: {left:?} instead of {right:?}"));
                }
            }
        }
    };
}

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
    fn utf8(&self, index: u16) -> Result<&str, String> {
        let bytes = self.utf8s.get(usize::from(index)).copied().flatten();
        bytes
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .ok_or_else(|| format!("cp index {index} is not UTF-8 text"))
    }

    /// Opcode, class operand, and dimension count of each array creation in `main`.
    fn array_creations(
        &self,
        insns: &[DecodedInsn],
    ) -> Result<Vec<(u8, String, Option<u8>)>, String> {
        let mut creations = Vec::new();
        for insn in insns {
            let Some(class_index) = insn.class_index else {
                continue;
            };
            let name_index = self.class_name_indices.get(usize::from(class_index));
            let name_index = name_index
                .copied()
                .flatten()
                .ok_or_else(|| format!("cp index {class_index} is not Class"))?;
            let name = self.utf8(name_index)?.to_owned();
            creations.push((insn.opcode, name, insn.dimensions));
        }
        Ok(creations)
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
        self.utf8(desc_idx)
    }
}

impl DecodedInsn {
    /// The position `offset` bytes from this instruction.
    fn target(&self, offset: i32) -> Result<usize, String> {
        i32::try_from(self.pc)
            .ok()
            .and_then(|pc| pc.checked_add(offset))
            .and_then(|pc| usize::try_from(pc).ok())
            .ok_or_else(|| format!("branch at {} leaves the code", self.pc))
    }

    fn wide_target(&self) -> Result<usize, String> {
        self.target(self.branch_i32.ok_or("a branch without a wide offset")?)
    }
}

fn instruction_before(insns: &[DecodedInsn], index: usize) -> Result<&DecodedInsn, String> {
    index
        .checked_sub(1)
        .and_then(|index| insns.get(index))
        .ok_or_else(|| "a widened branch without a condition before it".to_owned())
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

fn read_switch_header(code: &[u8], pos: &mut usize, pc: usize, kind: &str) -> Result<i32, String> {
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
                    .ok_or_else(|| format!("lookupswitch npairs {npairs} overflows at pc {pc}"))?;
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

/// Check the instructions, frames, constants, and lines of the compiled class.
pub(super) fn check_bytecode(case: &BoundaryCase, class_file: &[u8]) -> Result<(), String> {
    let decoded = decode_class(class_file)?;
    let insns = decode_instructions(decoded.main_code)?;
    match case.class_name {
        "WidenedBeforeCreation" | "WidenedCreationArguments" => {
            let goto_w = insns
                .iter()
                .find(|insn| insn.opcode == 0xc8)
                .ok_or("no widened branch")?;
            let created: Vec<VType> = insns
                .iter()
                .filter(|insn| insn.opcode == 0xbb)
                .map(|insn| u16::try_from(insn.pc).map(VType::Uninitialized))
                .collect::<Result<_, _>>()
                .map_err(|error| error.to_string())?;
            let pending = |frame: &DecodedFrame| -> Vec<VType> {
                let mut stack = frame.stack.clone();
                stack.retain(|value| matches!(value, VType::Uninitialized(_)));
                stack
            };
            let mut stacks: Vec<Vec<VType>> = decoded.main_frames.iter().map(pending).collect();
            stacks.dedup();
            // `new` pushes one value and `dup` another.
            let twice = |value: &VType| [value.clone(), value.clone()];
            let expected = match created.as_slice() {
                [only] => vec![vec![], twice(only).to_vec()],
                [outer, inner] => {
                    vec![twice(outer).to_vec(), [twice(outer), twice(inner)].concat()]
                }
                _ => return Err("unexpected number of created objects".to_owned()),
            };
            ensure_eq!(stacks, expected, "{}", case.class_name);
            let is_later = |value: &VType| matches!(value, VType::Uninitialized(pc) if usize::from(*pc) > goto_w.pc);
            ensure!(
                created.iter().any(is_later),
                "{}: no object is created after the widened branch",
                case.class_name
            );
        }
        "$Probe$0" => {
            ensure_eq!(decoded.this_class, "$Probe$0");
        }
        "LongConditionalNarrow" => {
            ensure!(
                insns.iter().all(|insn| insn.opcode != 0xc8),
                "LongConditionalNarrow unexpectedly emitted GOTO_W"
            );
            ensure!(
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
            ensure_eq!(
                goto_ws.len(),
                1,
                "LongConditionalFat should widen only the single >32 KB if"
            );
            let (goto_idx, goto_insn) = goto_ws[0];
            let cond = instruction_before(&insns, goto_idx)?;
            ensure_eq!(cond.opcode, 0x9d, "expected inverted IFGT before GOTO_W");
            ensure_eq!(cond.branch_i16, Some(8));
            let target_pc = goto_insn.wide_target()?;
            let fallthrough_frame = decoded
                .main_frames
                .iter()
                .find(|f| f.pc == cond.pc + 8 && f.stack.is_empty())
                .ok_or_else(|| {
                    format!("missing empty-stack fallthrough frame at {}", cond.pc + 8)
                })?;
            let target_frame = decoded
                .main_frames
                .iter()
                .find(|f| f.pc == target_pc && f.stack.is_empty())
                .ok_or_else(|| format!("missing long if end_label frame at {target_pc}"))?;
            ensure!(
                fallthrough_frame.locals.len() > 1,
                "expected non-empty widened locals in LongConditionalFat"
            );
            ensure_eq!(
                target_frame.locals,
                fallthrough_frame.locals,
                "SAME_FRAME_EXTENDED target_pc did not preserve widened locals"
            );
            ensure!(
                insns.iter().any(|insn| insn.opcode == 0xa0),
                "LongConditionalFat missing narrow IF_ICMPNE for v1 == 6"
            );
            ensure_eq!(decoded.main_frames.len(), 9);
        }
        "LongGotoFat" => {
            let goto_ws: Vec<_> = insns
                .iter()
                .enumerate()
                .filter(|(_, insn)| insn.opcode == 0xc8)
                .collect();
            ensure_eq!(
                goto_ws.len(),
                1,
                "LongGotoFat should emit exactly one GOTO_W"
            );
            let (idx, insn) = goto_ws[0];
            ensure!(insn.branch_i32.is_some_and(|off| off > 32_767));
            let target_pc = insn.wide_target()?;
            let preceded_by_cond_plus_8 = idx > 0
                && (0x99..=0xa6).contains(&insns[idx - 1].opcode)
                && insns[idx - 1].branch_i16 == Some(8);
            ensure!(
                !preceded_by_cond_plus_8,
                "LongGotoFat GOTO_W should be unconditional"
            );
            ensure!(
                decoded
                    .main_frames
                    .iter()
                    .any(|f| f.pc == target_pc && f.stack.is_empty()),
                "LongGotoFat missing empty-stack frame at GOTO_W target {target_pc}"
            );
            ensure_eq!(decoded.main_frames.len(), 2);
        }
        "LocalizedRelaxBranches" => {
            ensure_eq!(decoded.main_code.len(), 61_846);
            let goto_ws: Vec<_> = insns
                .iter()
                .enumerate()
                .filter(|(_, insn)| insn.opcode == 0xc8)
                .collect();
            ensure_eq!(goto_ws.len(), 1);
            let (goto_idx, goto_insn) = goto_ws[0];
            let cond = instruction_before(&insns, goto_idx)?;
            ensure_eq!(cond.opcode, 0x9d);
            ensure_eq!(cond.branch_i16, Some(8));
            let target_pc = goto_insn.wide_target()?;
            ensure!(
                decoded
                    .main_frames
                    .iter()
                    .any(|f| f.pc == cond.pc + 8 && f.stack.is_empty()),
                "missing empty-stack widened fallthrough frame"
            );
            ensure!(
                decoded
                    .main_frames
                    .iter()
                    .any(|f| f.pc == target_pc && f.stack.is_empty()),
                "missing empty-stack long if end_label frame"
            );
            ensure_eq!(decoded.main_frames.len(), 4_002);
        }
        "LiveStackWidenedConditional" => {
            ensure_eq!(decoded.main_code.len(), 33_012);
            let expected_stack = vec![VType::Object("java/io/PrintStream".to_string())];
            let false_label_pc = insns
                .iter()
                .find(|insn| insn.opcode == 0x03) // sole ICONST_0
                .ok_or("missing false_label ICONST_0")?
                .pc;
            let goto_ws: Vec<_> = insns
                .iter()
                .enumerate()
                .filter(|(_, insn)| insn.opcode == 0xc8)
                .collect();
            ensure_eq!(goto_ws.len(), 19);
            for (idx, &(goto_idx, goto_insn)) in goto_ws.iter().enumerate() {
                let cond = instruction_before(&insns, goto_idx)?;
                ensure_eq!(cond.opcode, if idx.is_multiple_of(2) { 0x9d } else { 0x9a });
                ensure_eq!(cond.branch_i16, Some(8));
                let target_pc = goto_insn.wide_target()?;
                ensure_eq!(target_pc, false_label_pc);
                ensure!(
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
            ensure_eq!(narrow_to_false.len(), 4_681);
            ensure_eq!(narrow_to_false[0].branch_i16, Some(32_767));
            ensure_eq!(decoded.main_frames.len(), 21);
        }
        "NearLimitModifiedUtf8" => {
            let mut expected_mutf8 = Vec::with_capacity(65_535);
            for _ in 0..8_191 {
                expected_mutf8.extend_from_slice(&[0x41, 0xc0, 0x80, 0xc2, 0x80, 0xe0, 0xa0, 0x80]);
            }
            expected_mutf8.extend_from_slice(&[0x41; 7]);
            ensure!(
                decoded.utf8s.contains(&Some(expected_mutf8.as_slice())),
                "NearLimitModifiedUtf8 missing exact 65,535-byte CONSTANT_Utf8 entry"
            );
        }
        "AsciiString65535" => {
            let expected_ascii = vec![b'a'; 65_535];
            ensure!(
                decoded.utf8s.contains(&Some(expected_ascii.as_slice())),
                "AsciiString65535 missing exact 65,535-byte ASCII CONSTANT_Utf8 entry"
            );
        }
        "Over65535SourceLines" => {
            let lines = decoded
                .main_lines
                .as_ref()
                .ok_or("Over65535SourceLines missing LineNumberTable")?;
            ensure_eq!(lines.as_slice(), &[(0, 3), (7, 65_535)]);
        }
        "AllOver65535SourceLines" => {
            ensure!(
                decoded.main_lines.is_none(),
                "AllOver65535SourceLines should omit LineNumberTable"
            );
            ensure!(
                !decoded.utf8s.contains(&Some(b"LineNumberTable".as_slice())),
                "AllOver65535SourceLines should not intern LineNumberTable"
            );
        }
        "NearLimitCodeLength" => {}
        "JlsFirstConstFolding" => {
            for forbidden in [0x6cu8, 0x6d, 0x70, 0x71, 0x7d] {
                ensure!(
                    insns.iter().all(|insn| insn.opcode != forbidden),
                    "JlsFirstConstFolding unexpectedly emitted opcode 0x{forbidden:02x}"
                );
            }
            ensure!(
                insns
                    .iter()
                    .all(|insn| !(0x99..=0xa7).contains(&insn.opcode) && insn.opcode != 0xc8),
                "JlsFirstConstFolding unexpectedly emitted a branch opcode"
            );
            ensure!(
                decoded.main_frames.is_empty(),
                "JlsFirstConstFolding unexpectedly emitted StackMapTable frames: {:?}",
                decoded.main_frames
            );
        }
        "JlsFirstSwitchAndLoopFolding" => {
            for forbidden in [0x6cu8, 0x6d, 0x70, 0x71, 0x7d, 0xba] {
                ensure!(
                    insns.iter().all(|insn| insn.opcode != forbidden),
                    "JlsFirstSwitchAndLoopFolding unexpectedly emitted opcode 0x{forbidden:02x}"
                );
            }
            let cond_ops: Vec<u8> = insns
                .iter()
                .filter(|insn| {
                    (0x99..=0xa6).contains(&insn.opcode) || matches!(insn.opcode, 0xc6 | 0xc7)
                })
                .map(|insn| insn.opcode)
                .collect();
            ensure_eq!(
                cond_ops,
                vec![0x9a, 0x9a],
                "JlsFirstSwitchAndLoopFolding unexpected conditional branches: {cond_ops:x?}"
            );
            let switches: Vec<_> = insns
                .iter()
                .filter_map(|insn| insn.switch_info.as_ref())
                .collect();
            ensure_eq!(switches.len(), 2);
            let keys0: Vec<i32> = switches[0].cases.iter().map(|&(k, _)| k).collect();
            let keys1: Vec<i32> = switches[1].cases.iter().map(|&(k, _)| k).collect();
            ensure_eq!(keys0, vec![0, 1]);
            ensure_eq!(keys1, vec![48, 3_548]);
        }
        "LazyFrameLocalsMatrix" => {
            ensure!(
                decoded.main_frames.iter().any(|f| f.stack.is_empty()),
                "LazyFrameLocalsMatrix missing empty-stack merge frame"
            );
            ensure!(
                decoded
                    .main_frames
                    .iter()
                    .any(|f| f.stack == vec![VType::Integer]),
                "LazyFrameLocalsMatrix missing single-Int stack frame"
            );
            ensure!(
                decoded
                    .main_frames
                    .iter()
                    .any(|f| f.stack == vec![VType::Integer, VType::Integer]),
                "LazyFrameLocalsMatrix missing live two-Int merge frame"
            );
            ensure!(
                decoded
                    .main_frames
                    .iter()
                    .any(|f| f.stack == vec![VType::Object("java/io/PrintStream".to_string())]),
                "LazyFrameLocalsMatrix missing live PrintStream stack frame"
            );
            ensure!(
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
            ensure_eq!(
                goto_ws.len(),
                2,
                "WidenedMidConditionAssign should widen exactly two conditional branches"
            );
            let (goto1_idx, goto1_insn) = goto_ws[0];
            let (goto2_idx, goto2_insn) = goto_ws[1];
            let cond1 = instruction_before(&insns, goto1_idx)?;
            let cond2 = instruction_before(&insns, goto2_idx)?;
            ensure_eq!(
                cond1.opcode,
                0xa1,
                "outer widened Compare should emit inverted IF_ICMPLT (0xa1)"
            );
            ensure_eq!(cond1.branch_i16, Some(8));
            ensure_eq!(
                cond2.opcode,
                0x9a,
                "inner widened leaf Assign should emit inverted IFNE (0x9a)"
            );
            ensure_eq!(cond2.branch_i16, Some(8));
            let end1 = goto1_insn.wide_target()?;
            let end2 = goto2_insn.wide_target()?;
            ensure!(
                end2 != end1,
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
                .ok_or("missing outer widened fallthrough frame")?;
            ensure_eq!(f_cond1.locals, locals_2);
            ensure!(f_cond1.stack.is_empty());

            let f_cond2 = decoded
                .main_frames
                .iter()
                .find(|f| f.pc == cond2.pc + 8)
                .ok_or("missing inner widened fallthrough frame")?;
            ensure_eq!(f_cond2.locals, locals_5);
            ensure!(f_cond2.stack.is_empty());

            let end2_pos = decoded
                .main_frames
                .iter()
                .position(|f| f.pc == end2)
                .ok_or("missing inner widened target frame")?;
            ensure!(end2_pos > 0, "expected a frame preceding end2");
            ensure_eq!(
                decoded.main_frames[end2_pos - 1].locals,
                locals_6,
                "frame preceding end2 must include r2 so end2 exercises CHOP(1)"
            );
            ensure_eq!(decoded.main_frames[end2_pos].locals, locals_5);
            ensure!(decoded.main_frames[end2_pos].stack.is_empty());

            let f_end1 = decoded
                .main_frames
                .iter()
                .find(|f| f.pc == end1)
                .ok_or("missing outer widened target frame")?;
            ensure_eq!(f_end1.locals, locals_2);
            ensure!(f_end1.stack.is_empty());
        }
        "LongBackwardWhileGoto" => {
            let goto_ws: Vec<_> = insns
                .iter()
                .enumerate()
                .filter(|(_, insn)| insn.opcode == 0xc8)
                .collect();
            ensure_eq!(
                goto_ws.len(),
                2,
                "LongBackwardWhileGoto should emit one forward widened cond and one backward GOTO_W"
            );
            let (fwd_idx, fwd_goto) = goto_ws[0];
            let cond = instruction_before(&insns, fwd_idx)?;
            ensure!(
                (0x99..=0xa6).contains(&cond.opcode) && cond.branch_i16 == Some(8),
                "expected inverted conditional +8 before forward GOTO_W"
            );
            let exit_pc = fwd_goto.wide_target()?;
            ensure!(
                decoded
                    .main_frames
                    .iter()
                    .any(|f| f.pc == cond.pc + 8 && f.stack.is_empty()),
                "missing empty-stack fallthrough frame at {}",
                cond.pc + 8
            );
            ensure!(
                decoded
                    .main_frames
                    .iter()
                    .any(|f| f.pc == exit_pc && f.stack.is_empty()),
                "missing empty-stack while exit frame at {exit_pc}"
            );

            let (back_idx, back_goto) = goto_ws[1];
            let back_off = back_goto.branch_i32.ok_or("no wide offset")?;
            ensure!(
                back_off < -32_768,
                "expected backward GOTO_W offset < -32768, got {back_off}"
            );
            let preceded_by_cond_plus_8 = back_idx > 0
                && (0x99..=0xa6).contains(&insns[back_idx - 1].opcode)
                && insns[back_idx - 1].branch_i16 == Some(8);
            ensure!(
                !preceded_by_cond_plus_8,
                "LongBackwardWhileGoto back-edge GOTO_W should be unconditional"
            );
            let loop_head_pc = back_goto.wide_target()?;
            ensure!(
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
            ensure_eq!(
                goto_ws.len(),
                1,
                "LongBackwardDoCond should emit exactly one widened backward conditional"
            );
            let (goto_idx, goto_insn) = goto_ws[0];
            let cond = instruction_before(&insns, goto_idx)?;
            ensure_eq!(
                cond.opcode,
                0xa2,
                "expected inverted IF_ICMPGE before GOTO_W"
            );
            ensure_eq!(cond.branch_i16, Some(8));
            let back_off = goto_insn.branch_i32.ok_or("no wide offset")?;
            ensure!(
                back_off < -32_768,
                "expected backward GOTO_W offset < -32768, got {back_off}"
            );
            let loop_head_pc = goto_insn.wide_target()?;
            let head_frame = decoded
                .main_frames
                .iter()
                .find(|f| f.pc == loop_head_pc && f.stack.is_empty())
                .ok_or("missing do loop_head frame")?;
            let fallthrough_frame = decoded
                .main_frames
                .iter()
                .find(|f| f.pc == cond.pc + 8 && f.stack.is_empty())
                .ok_or("missing widened do fallthrough frame")?;
            ensure_eq!(
                head_frame.locals.get(1),
                Some(&VType::Top),
                "expected unassigned interior slot 1 (`t`) at loop_head"
            );
            ensure_eq!(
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
            ensure_eq!(
                goto_ws.len(),
                1,
                "SwitchPaddingAndWidening should emit exactly one preceding widened conditional"
            );
            let (goto_idx, goto_insn) = goto_ws[0];
            let cond = instruction_before(&insns, goto_idx)?;
            ensure_eq!(cond.opcode, 0x9d, "expected inverted IFGT before GOTO_W");
            ensure_eq!(cond.branch_i16, Some(8));

            let insn_pcs: std::collections::BTreeSet<usize> =
                insns.iter().map(|insn| insn.pc).collect();
            let frame_pcs: std::collections::BTreeSet<usize> =
                decoded.main_frames.iter().map(|f| f.pc).collect();

            let table_sw = insns
                .iter()
                .find(|insn| insn.opcode == 0xaa)
                .ok_or("missing TABLESWITCH after widening")?;
            let lookup_sw = insns
                .iter()
                .find(|insn| insn.opcode == 0xab)
                .ok_or("missing LOOKUPSWITCH after widening")?;
            ensure!(table_sw.pc > goto_insn.pc);
            ensure!(lookup_sw.pc > table_sw.pc);

            for (sw, expected_keys) in [
                (table_sw, vec![0i32, 1, 2]),
                (lookup_sw, vec![0i32, 2_000, 4_000]),
            ] {
                let info = sw
                    .switch_info
                    .as_ref()
                    .ok_or("missing decoded switch_info")?;
                let keys: Vec<i32> = info.cases.iter().map(|&(k, _)| k).collect();
                ensure_eq!(keys, expected_keys);

                let default_pc = sw.target(info.default)?;
                ensure!(
                    insn_pcs.contains(&default_pc),
                    "switch default target {default_pc} not on instruction boundary"
                );
                ensure!(
                    frame_pcs.contains(&default_pc),
                    "switch default target {default_pc} missing StackMapTable frame"
                );
                let mut distinct_targets = std::collections::BTreeSet::new();
                distinct_targets.insert(default_pc);
                for &(_, off) in &info.cases {
                    let target_pc = sw.target(off)?;
                    ensure!(
                        insn_pcs.contains(&target_pc),
                        "switch case target {target_pc} not on instruction boundary"
                    );
                    ensure!(
                        frame_pcs.contains(&target_pc),
                        "switch case target {target_pc} missing StackMapTable frame"
                    );
                    distinct_targets.insert(target_pc);
                }
                ensure_eq!(
                    distinct_targets.len(),
                    expected_keys.len() + 1,
                    "expected distinct group and default targets"
                );
            }
        }
        "MaxParamSlots" => {
            ensure!(insns.iter().any(|insn| insn.opcode == 0xb8));
        }
        "DeadClinitTail" => {
            ensure_eq!(decoded.main_code, &[0xb1]);
        }
        "JlsFirstStaticConstantValue" => {
            ensure_eq!(decoded.main_code, &[0xb1]);
        }
        "System" => {
            ensure!(insns.iter().any(|insn| insn.opcode == 0xb8));
        }
        "JlsFirstUnicodeSurrogateBackslash" => {
            let expected_mutf8 = [0xed, 0xa0, 0x80, b'\\', b'u', b'0', b'0', b'6', b'e'];
            ensure!(
                decoded.utf8s.contains(&Some(expected_mutf8.as_slice())),
                "JlsFirstUnicodeSurrogateBackslash missing exact lone-surrogate + \\u006e UTF-8 entry"
            );
        }
        "AsciiConstantValue65535" => {
            let expected_ascii = vec![b'a'; 65_535];
            ensure!(
                decoded.utf8s.contains(&Some(expected_ascii.as_slice())),
                "AsciiConstantValue65535 missing exact 65,535-byte ASCII CONSTANT_Utf8 entry"
            );
            ensure!(
                decoded.utf8s.contains(&Some(b"ConstantValue".as_slice())),
                "AsciiConstantValue65535 missing ConstantValue attribute"
            );
            ensure!(
                !decoded.utf8s.contains(&Some(b"<clinit>".as_slice())),
                "AsciiConstantValue65535 unexpectedly emitted <clinit>"
            );
        }
        "WidenedRefBranchesAndLocals" => {
            // Widened outer loop exit (inverted IF_ICMPLT) plus all four reference
            // branches (inverted IFNULL, IFNONNULL, IF_ACMPEQ, IF_ACMPNE) and wide ALOAD/ASTORE.
            let widened_cond_ops: Vec<u8> = insns
                .windows(2)
                .filter(|pair| pair[1].opcode == 0xc8 && pair[0].branch_i16 == Some(8))
                .map(|pair| pair[0].opcode)
                .collect();
            ensure_eq!(widened_cond_ops, vec![0xa1, 0xc6, 0xc7, 0xa5, 0xa6]);
            ensure!(
                insns.iter().any(|insn| insn.wide_op == Some(0x19)
                    && insn.wide_slot.is_some_and(|slot| slot >= 256)),
                "WidenedRefBranchesAndLocals missing wide ALOAD (0x19) at slot >= 256"
            );
            ensure!(
                insns.iter().any(|insn| insn.wide_op == Some(0x3a)
                    && insn.wide_slot.is_some_and(|slot| slot >= 256)),
                "WidenedRefBranchesAndLocals missing wide ASTORE (0x3a) at slot >= 256"
            );
        }
        "AsciiConcat65535" => {
            let expected_ascii = vec![b'a'; 65_535];
            ensure!(
                decoded.utf8s.contains(&Some(expected_ascii.as_slice())),
                "AsciiConcat65535 missing exact 65,535-byte CONSTANT_Utf8"
            );
            ensure!(decoded.utf8s.contains(&Some(b"ConstantValue".as_slice())));
            ensure!(!decoded.utf8s.contains(&Some(b"<clinit>".as_slice())));
            ensure_eq!(decoded.bootstrap_arg_counts.as_deref(), Some(&[2][..]));
            ensure_eq!(insns.iter().filter(|insn| insn.opcode == 0xba).count(), 1);
        }
        "ChunkedObjectCompoundConcat" => {
            let indy_descs: Vec<&str> = insns
                .iter()
                .filter_map(|insn| insn.indy_index)
                .map(|idx| decoded.indy_descriptor(idx))
                .collect::<Result<_, _>>()?;
            ensure_eq!(indy_descs.len(), 4);
            ensure!(
                indy_descs
                    .iter()
                    .all(|desc| desc.ends_with(")Ljava/lang/String;")),
                "every ChunkedObjectCompoundConcat chunk must return String, got {indy_descs:?}"
            );
            ensure_eq!(
                indy_descs[1],
                "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"
            );
            ensure_eq!(indy_descs[3], "(Ljava/lang/String;J)Ljava/lang/String;");
            ensure_eq!(
                decoded.bootstrap_arg_counts.as_deref(),
                Some(&[1, 1, 1][..])
            );
        }
        "ZeroArgLeadingConcat" => {
            let indy_descs: Vec<&str> = insns
                .iter()
                .filter_map(|insn| insn.indy_index)
                .map(|idx| decoded.indy_descriptor(idx))
                .collect::<Result<_, _>>()?;
            ensure_eq!(
                indy_descs,
                vec![
                    "()Ljava/lang/String;",
                    "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                    "()Ljava/lang/String;",
                    "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                ]
            );
            ensure_eq!(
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
            ensure_eq!(
                widened_ifeq.len(),
                2,
                "expected both colliding String.equals IFNE branches to widen"
            );
            let (_, cond, goto_w) = widened_ifeq[0];
            let fallthrough_pc = cond.pc + 8;
            let next_insn = insns
                .iter()
                .find(|insn| insn.pc == fallthrough_pc)
                .ok_or("missing instruction at widened String.equals fallthrough")?;
            let tmp_slot = aload_slot(next_insn).ok_or_else(|| {
                format!("expected aload tmp_slot at pc {fallthrough_pc}, got {next_insn:?}")
            })?;
            let fallthrough_frame = decoded
                .main_frames
                .iter()
                .find(|f| f.pc == fallthrough_pc && f.stack.is_empty())
                .ok_or("missing dispatch_frame at widened String.equals fallthrough")?;
            ensure_eq!(
                fallthrough_frame.locals.get(usize::from(tmp_slot)),
                Some(&VType::Object("java/lang/String".to_string())),
                "fallthrough frame at {fallthrough_pc} missing String tmp_slot {tmp_slot}: {:?}",
                fallthrough_frame.locals
            );
            let group_pc = goto_w.wide_target()?;
            let group_frame = decoded
                .main_frames
                .iter()
                .find(|f| f.pc == group_pc && f.stack.is_empty())
                .ok_or("missing entry_frame at widened case group")?;
            ensure_eq!(
                group_frame.locals.len(),
                usize::from(tmp_slot),
                "group entry_frame should chop tmp_slot {tmp_slot}: {:?}",
                group_frame.locals
            );
        }
        "ArrayDims255" => {
            let brackets = "[".repeat(254);
            ensure_eq!(
                decoded.array_creations(&insns)?,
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
            ensure_eq!(widened, [(0x9d, Some(8))], "{}", case.class_name);
            let ints = || VType::Object("[I".to_string());
            let live = match case.class_name {
                "WidenedArrayAssign" => vec![ints(), VType::Integer],
                "WidenedArrayCompound" => vec![ints(), VType::Integer, VType::Integer],
                _ => vec![ints(), ints(), VType::Integer],
            };
            let mut joined = live.clone();
            joined.push(VType::Integer);
            let stacks: Vec<_> = decoded.main_frames.iter().map(|f| &f.stack).collect();
            ensure_eq!(stacks, [&live, &live, &joined], "{}", case.class_name);
        }
        "CollidingArrayLcaMerge" => {
            let merged = vec![VType::Object("[Ljava/lang/Object;".to_string())];
            let array_stacks: Vec<_> = decoded
                .main_frames
                .iter()
                .map(|f| &f.stack)
                .filter(|stack| matches!(stack[..], [VType::Object(_)]))
                .collect();
            ensure_eq!(array_stacks, [&merged, &merged]);
        }
        "LargeArrayInitializerStack" => {
            ensure_eq!(
                insns.iter().filter(|insn| insn.opcode == 0x4f).count(),
                1_000
            );
            ensure!(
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
            ensure!(chunks >= 2 * statements, "only {chunks} concat chunks");
            let count = |opcode| insns.iter().filter(|insn| insn.opcode == opcode).count();
            ensure_eq!(count(0x5c), statements, "one DUP2 per compound assignment");
        }
        "Math" | "VariablesNamedAsClasses" => {}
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
        other => return Err(format!("unexpected boundary case {other}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{DecodedSwitch, decode_instructions, decode_stack_map};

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
}
