use crate::classfile::{StackFrame, VerificationType};

use super::instruction::{
    CodePosition, Emission, EmissionTransfer, GOTO, GOTO_W, IINC, Instruction, InstructionAnchor,
    Label, StackEffect, WIDE, is_cond_branch_opcode, negate_conditional,
};
use super::stack::{StackTy, StackValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BranchMode {
    Narrow,
    Fat,
}

#[derive(Clone, Copy)]
struct InstructionEntry {
    instruction: Instruction,
    live: bool,
}

#[derive(Clone, Copy)]
struct LabelBinding {
    position: Option<CodePosition>,
}

struct LineEvent {
    instruction: InstructionAnchor,
    line: u16,
}

struct FrameReq {
    position: CodePosition,
    locals: Vec<VerificationType>,
    stack: Vec<VerificationType>,
}

#[derive(Clone)]
pub(super) struct StackSnapshot {
    stack: OperandStack,
}

#[derive(Clone)]
struct OperandStack {
    first: Option<StackValue>,
    second: Option<StackValue>,
    overflow: Vec<StackValue>,
    words: u16,
}

impl OperandStack {
    fn new() -> Self {
        Self {
            first: None,
            second: None,
            overflow: Vec::new(),
            words: 0,
        }
    }

    fn push(&mut self, value: StackValue, anchor: InstructionAnchor) {
        self.words = self
            .words
            .checked_add(value.width())
            .unwrap_or_else(|| panic!("operand-stack overflow at instruction {}", anchor.0));
        if self.first.is_none() {
            self.first = Some(value);
        } else if self.second.is_none() {
            self.second = Some(value);
        } else {
            self.overflow.push(value);
        }
    }

    fn pop(&mut self, expected: &StackValue, anchor: InstructionAnchor) {
        let actual = self
            .overflow
            .pop()
            .or_else(|| self.second.take())
            .or_else(|| self.first.take())
            .unwrap_or_else(|| panic!("operand-stack underflow at instruction {}", anchor.0));
        assert_eq!(
            &actual, expected,
            "operand-stack type mismatch at instruction {}",
            anchor.0
        );
        self.words = self
            .words
            .checked_sub(actual.width())
            .expect("operand-stack word count underflow");
    }

    fn pop_primitive(&mut self, expected: StackTy, anchor: InstructionAnchor) {
        self.pop(&StackValue::Primitive(expected), anchor);
    }

    fn apply(&mut self, effect: StackEffect, anchor: InstructionAnchor) {
        match effect {
            StackEffect::None => {}
            StackEffect::Push(ty) => self.push(StackValue::Primitive(ty), anchor),
            StackEffect::Pop(ty) => self.pop_primitive(ty, anchor),
            StackEffect::Unary { input, output } => {
                self.pop_primitive(input, anchor);
                self.push(StackValue::Primitive(output), anchor);
            }
            StackEffect::Binary { input, output } => {
                self.pop_primitive(input, anchor);
                self.pop_primitive(input, anchor);
                if let Some(output) = output {
                    self.push(StackValue::Primitive(output), anchor);
                }
            }
            StackEffect::Shift(value) => {
                self.pop_primitive(StackTy::Int, anchor);
                self.pop_primitive(value, anchor);
                self.push(StackValue::Primitive(value), anchor);
            }
            StackEffect::Return => {
                assert!(
                    self.is_empty(),
                    "return with non-empty operand stack at instruction {}",
                    anchor.0
                );
            }
        }
    }

    fn snapshot(&self) -> StackSnapshot {
        StackSnapshot {
            stack: self.clone(),
        }
    }

    fn restore(&mut self, snapshot: StackSnapshot) {
        *self = snapshot.stack;
    }

    fn is_empty(&self) -> bool {
        self.first.is_none()
    }

    fn iter(&self) -> impl Iterator<Item = &StackValue> {
        self.first
            .iter()
            .chain(self.second.iter())
            .chain(self.overflow.iter())
    }
}

pub(super) struct AssembledCode {
    pub(super) code: Vec<u8>,
    pub(super) line_numbers: Vec<(u16, u16)>,
    pub(super) stack_frames: Vec<StackFrame>,
    pub(super) max_stack: u16,
}

/// Symbolic per-method bytecode state. This is the single path for instruction
/// recording, pending-line consumption, and stack accounting; `finish` owns the
/// narrow probe, branch-mode selection, final layout, and encoding pass.
pub(super) struct Emitter {
    instructions: Vec<InstructionEntry>,
    labels: Vec<LabelBinding>,
    line_events: Vec<LineEvent>,
    frames: Vec<FrameReq>,
    fat_fallthrough_frames: Vec<FrameReq>,
    pending_line: Option<u16>,
    at_control_entry: bool,
    max_stack: u16,
    stack: OperandStack,
}

impl Emitter {
    pub(super) fn new() -> Self {
        Emitter {
            instructions: Vec::with_capacity(32),
            labels: Vec::new(),
            line_events: Vec::with_capacity(16),
            frames: Vec::new(),
            fat_fallthrough_frames: Vec::new(),
            pending_line: None,
            at_control_entry: false,
            max_stack: 0,
            stack: OperandStack::new(),
        }
    }

    fn record(&mut self, instruction: Instruction) -> InstructionAnchor {
        let anchor = InstructionAnchor(self.instructions.len());
        if let Some(line) = self.pending_line.take() {
            if self.line_events.last().map(|event| event.line) != Some(line) {
                self.line_events.push(LineEvent {
                    instruction: anchor,
                    line,
                });
            }
        }
        self.at_control_entry = false;
        self.instructions.push(InstructionEntry {
            instruction,
            live: true,
        });
        anchor
    }

    fn update_max_stack(&mut self) {
        self.max_stack = self.max_stack.max(self.stack.words);
    }

    pub(super) fn emit(&mut self, emission: impl Into<Emission>) -> InstructionAnchor {
        let (instruction, transfer) = emission.into().into_parts();
        let anchor = self.record(instruction);
        match transfer {
            EmissionTransfer::Fixed => {
                let effect = instruction
                    .stack_effect()
                    .expect("instruction requires explicit typed stack operands");
                self.stack.apply(effect, anchor);
            }
            EmissionTransfer::Push(value) => {
                self.stack.push(value, anchor);
            }
            EmissionTransfer::Invoke {
                receiver,
                parameter,
                result,
            } => {
                if let Some(parameter) = parameter {
                    self.stack.pop(&parameter, anchor);
                }
                self.stack.pop(&receiver, anchor);
                if let Some(result) = result {
                    self.stack.push(result, anchor);
                }
            }
        }
        self.update_max_stack();
        anchor
    }

    pub(super) fn position(&self) -> CodePosition {
        CodePosition(self.instructions.len())
    }

    pub(super) fn new_label(&mut self) -> Label {
        let label = Label(self.labels.len());
        self.labels.push(LabelBinding { position: None });
        label
    }

    pub(super) fn place_label(&mut self, label: Label) {
        let position = self.position();
        let binding = &mut self.labels[label.0];
        debug_assert!(binding.position.is_none(), "branch label placed twice");
        binding.position = Some(position);
    }

    pub(super) fn emit_branch(
        &mut self,
        opcode: u8,
        target: Label,
        fallthrough_locals: Option<Vec<VerificationType>>,
    ) -> InstructionAnchor {
        debug_assert_eq!(fallthrough_locals.is_some(), is_cond_branch_opcode(opcode));
        let anchor = self.emit(Instruction::Branch { opcode, target });
        if let Some(locals) = fallthrough_locals {
            self.fat_fallthrough_frames.push(FrameReq {
                position: CodePosition(anchor.0 + 1),
                locals,
                stack: verification_stack(&self.stack),
            });
        }
        anchor
    }

    pub(super) fn instruction_count(&self) -> usize {
        self.instructions.len()
    }

    pub(super) fn stack_is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    pub(super) fn assert_stack_empty(&self) {
        assert!(
            self.stack_is_empty(),
            "statement boundary has a live operand-stack value"
        );
    }

    pub(super) fn stack_snapshot(&self) -> StackSnapshot {
        self.stack.snapshot()
    }

    pub(super) fn restore_stack(&mut self, snapshot: StackSnapshot) {
        self.stack.restore(snapshot);
    }

    pub(super) fn pending_line(&self) -> Option<u16> {
        self.pending_line
    }

    pub(super) fn set_pending_line(&mut self, line: Option<u16>) {
        self.pending_line = line;
    }

    pub(super) fn at_control_entry(&self) -> bool {
        self.at_control_entry
    }

    pub(super) fn retarget_branches(&mut self, from: Label, to: Label) {
        for entry in &mut self.instructions {
            if let Instruction::Branch { target, .. } = &mut entry.instruction {
                if *target == from {
                    *target = to;
                }
            }
        }
    }

    pub(super) fn request_frame(&mut self, locals: Vec<VerificationType>) {
        self.at_control_entry = true;
        self.frames.push(FrameReq {
            position: self.position(),
            locals,
            stack: verification_stack(&self.stack),
        });
    }

    fn label_position(&self, label: Label) -> CodePosition {
        self.labels[label.0]
            .position
            .unwrap_or_else(|| panic!("unplaced branch label {}", label.0))
    }

    fn next_live_position(&self, position: CodePosition) -> CodePosition {
        let mut index = position.0;
        while index < self.instructions.len() && !self.instructions[index].live {
            index += 1;
        }
        CodePosition(index)
    }

    /// Follow unconditional gotos from a symbolic boundary to the final live
    /// non-goto boundary. The bound also guards malformed goto cycles.
    fn thread_from_position(&self, start: CodePosition) -> CodePosition {
        let mut position = self.next_live_position(start);
        for _ in 0..=self.instructions.len() {
            let Some(entry) = self.instructions.get(position.0).filter(|entry| entry.live) else {
                break;
            };
            let Instruction::Branch {
                opcode: GOTO,
                target,
            } = entry.instruction
            else {
                break;
            };
            let next = self.next_live_position(self.label_position(target));
            if next == position {
                break;
            }
            position = next;
        }
        position
    }

    fn thread_target(&self, label: Label) -> CodePosition {
        self.thread_from_position(self.label_position(label))
    }

    /// Delete unreachable gotos and, in narrow mode, goto-to-next instructions,
    /// preserving javac's observed fixpoint behavior. Fat mode retains redundant
    /// gotos but still removes unreachable chains. Tombstones keep every symbolic
    /// anchor stable.
    fn compact_gotos(&mut self, remove_redundant: bool) {
        if !self
            .instructions
            .iter()
            .any(|entry| entry.live && entry.instruction.is_goto())
        {
            return;
        }

        #[cfg(debug_assertions)]
        self.assert_compaction_preconditions();

        loop {
            let n = self.instructions.len();
            let mut reachable = vec![false; n];
            let mut work = vec![self.next_live_position(CodePosition(0))];
            while let Some(position) = work.pop() {
                let index = position.0;
                if index >= n || reachable[index] || !self.instructions[index].live {
                    continue;
                }
                reachable[index] = true;
                let instruction = self.instructions[index].instruction;
                match instruction {
                    Instruction::Branch { target, .. } if instruction.is_goto() => {
                        work.push(self.thread_target(target));
                    }
                    Instruction::Branch { target, .. } if instruction.is_cond_branch() => {
                        work.push(self.thread_target(target));
                        work.push(self.next_live_position(CodePosition(index + 1)));
                    }
                    _ if instruction.is_return() => {}
                    _ => work.push(self.next_live_position(CodePosition(index + 1))),
                }
            }

            let mut dead = Vec::new();
            for (index, entry) in self.instructions.iter().enumerate() {
                if !entry.live || !entry.instruction.is_goto() {
                    continue;
                }
                let Instruction::Branch { target, .. } = entry.instruction else {
                    unreachable!()
                };
                if !reachable[index]
                    || (remove_redundant
                        && self.thread_target(target)
                            == self.next_live_position(CodePosition(index + 1)))
                {
                    dead.push(index);
                }
            }
            if dead.is_empty() {
                break;
            }

            let threaded_labels: Vec<Option<CodePosition>> = self
                .labels
                .iter()
                .map(|binding| {
                    binding
                        .position
                        .map(|position| self.thread_from_position(position))
                })
                .collect();

            for &index in &dead {
                debug_assert!(
                    self.frames.iter().all(|frame| frame.position.0 != index),
                    "frame at a deleted goto"
                );
                self.instructions[index].live = false;
            }

            let normalized_labels: Vec<Option<CodePosition>> = threaded_labels
                .into_iter()
                .map(|position| position.map(|position| self.next_live_position(position)))
                .collect();
            for (binding, position) in self.labels.iter_mut().zip(normalized_labels) {
                binding.position = position;
            }
        }
    }

    #[cfg(debug_assertions)]
    fn assert_compaction_preconditions(&self) {
        for frame in &self.frames {
            debug_assert!(
                self.instructions
                    .get(frame.position.0)
                    .is_none_or(|entry| !entry.instruction.is_goto()),
                "frame requested at a goto"
            );
        }
    }

    fn encoded_len(instruction: Instruction, mode: BranchMode) -> usize {
        match (mode, instruction) {
            (BranchMode::Fat, Instruction::Branch { opcode: GOTO, .. }) => 5,
            (BranchMode::Fat, Instruction::Branch { opcode, .. })
                if is_cond_branch_opcode(opcode) =>
            {
                8
            }
            _ => instruction.narrow_encoded_len(),
        }
    }

    fn layout(&self, mode: BranchMode) -> Vec<u32> {
        let mut pcs = Vec::with_capacity(self.instructions.len() + 1);
        let mut pc = 0u32;
        for entry in &self.instructions {
            pcs.push(pc);
            if entry.live {
                pc = pc
                    .checked_add(Self::encoded_len(entry.instruction, mode) as u32)
                    .expect("method code length overflow");
            }
        }
        pcs.push(pc);
        pcs
    }

    fn branch_target_position(&self, target: Label, mode: BranchMode) -> CodePosition {
        match mode {
            BranchMode::Narrow => self.thread_target(target),
            BranchMode::Fat => self.label_position(target),
        }
    }

    fn narrow_branch_overflows(&self, pcs: &[u32]) -> bool {
        self.instructions.iter().enumerate().any(|(index, entry)| {
            let Instruction::Branch { target, .. } = entry.instruction else {
                return false;
            };
            if !entry.live {
                return false;
            }
            let target_pc = pcs[self.branch_target_position(target, BranchMode::Narrow).0] as i64;
            let branch_pc = pcs[index] as i64;
            i16::try_from(target_pc - branch_pc).is_err()
        })
    }

    /// The assembler retries the complete method in global fat-code mode when any
    /// branch in the compacted narrow layout overflows. The retry restores the
    /// original stream, removes only unreachable goto chains, expands every
    /// conditional, and writes every retained goto as `goto_w`.
    /// `LongBranchBoundary.java`, `LongBranchFat.java`, and `LongGotoFat.java`
    /// cover the threshold and both retry triggers.
    fn select_branch_mode(&mut self) -> (BranchMode, Vec<u32>) {
        let original_instructions = self.instructions.clone();
        let original_labels = self.labels.clone();

        self.compact_gotos(true);
        let narrow_pcs = self.layout(BranchMode::Narrow);
        if !self.narrow_branch_overflows(&narrow_pcs) {
            return (BranchMode::Narrow, narrow_pcs);
        }

        self.instructions = original_instructions;
        self.labels = original_labels;
        self.compact_gotos(false);
        (BranchMode::Fat, self.layout(BranchMode::Fat))
    }

    fn resolve_lines(&self, pcs: &[u32]) -> Vec<(u16, u16)> {
        let mut out = Vec::with_capacity(self.line_events.len());
        for event in &self.line_events {
            if !self.instructions[event.instruction.0].live {
                continue;
            }
            if out.last().map(|&(_, line)| line) != Some(event.line) {
                out.push((pcs[event.instruction.0] as u16, event.line));
            }
        }
        out
    }

    fn live_target_pcs(&self, pcs: &[u32], mode: BranchMode) -> std::collections::HashSet<u32> {
        let mut targets = std::collections::HashSet::new();
        for (index, entry) in self.instructions.iter().enumerate() {
            let Instruction::Branch { opcode, target } = entry.instruction else {
                continue;
            };
            if !entry.live {
                continue;
            }
            targets.insert(pcs[self.branch_target_position(target, mode).0]);
            if mode == BranchMode::Fat && is_cond_branch_opcode(opcode) {
                targets.insert(pcs[index + 1]);
            }
        }
        targets
    }

    fn resolve_frames(
        &mut self,
        pcs: &[u32],
        live_targets: &std::collections::HashSet<u32>,
        mode: BranchMode,
    ) -> Vec<StackFrame> {
        if mode == BranchMode::Fat {
            self.frames.append(&mut self.fat_fallthrough_frames);
        }
        self.frames.sort_by_key(|frame| pcs[frame.position.0]);
        let mut out: Vec<StackFrame> = Vec::new();
        for frame in &self.frames {
            let offset = pcs[frame.position.0];
            if !live_targets.contains(&offset) {
                continue;
            }
            let offset = offset as u16;
            if let Some(previous) = out.last().filter(|previous| previous.offset == offset) {
                assert_eq!(
                    (&previous.locals, &previous.stack),
                    (&frame.locals, &frame.stack),
                    "conflicting frame states requested at pc {offset}"
                );
                continue;
            }
            out.push(StackFrame {
                offset,
                locals: frame.locals.clone(),
                stack: frame.stack.clone(),
            });
        }
        out
    }

    fn encode(&self, pcs: &[u32], mode: BranchMode) -> Vec<u8> {
        let mut code = Vec::with_capacity(*pcs.last().unwrap() as usize);
        for (index, entry) in self.instructions.iter().enumerate() {
            if !entry.live {
                continue;
            }
            debug_assert_eq!(code.len(), pcs[index] as usize);
            let before = code.len();
            match entry.instruction {
                Instruction::Simple(opcode) => code.push(opcode),
                Instruction::U8 { opcode, operand } => {
                    code.push(opcode);
                    code.push(operand);
                }
                Instruction::U16 { opcode, operand }
                | Instruction::Field {
                    opcode,
                    index: operand,
                    ..
                }
                | Instruction::Invoke {
                    opcode,
                    index: operand,
                    ..
                } => {
                    code.push(opcode);
                    push_u16(&mut code, operand);
                }
                Instruction::Iinc { slot, delta } => {
                    code.push(IINC);
                    code.push(slot);
                    code.push(delta as u8);
                }
                Instruction::WideLocal { opcode, slot } => {
                    code.push(WIDE);
                    code.push(opcode);
                    push_u16(&mut code, slot);
                }
                Instruction::WideIinc { slot, delta } => {
                    code.push(WIDE);
                    code.push(IINC);
                    push_u16(&mut code, slot);
                    push_u16(&mut code, delta as u16);
                }
                Instruction::Branch { opcode, target } => {
                    let target_pc = pcs[self.branch_target_position(target, mode).0] as i64;
                    let branch_pc = pcs[index] as i64;
                    match mode {
                        BranchMode::Narrow => {
                            let offset = i16::try_from(target_pc - branch_pc)
                                .expect("branch offset exceeds selected narrow form");
                            code.push(opcode);
                            code.extend_from_slice(&offset.to_be_bytes());
                        }
                        BranchMode::Fat if opcode == GOTO => {
                            let offset = i32::try_from(target_pc - branch_pc)
                                .expect("goto_w offset exceeds i32");
                            code.push(GOTO_W);
                            code.extend_from_slice(&offset.to_be_bytes());
                        }
                        BranchMode::Fat if is_cond_branch_opcode(opcode) => {
                            code.push(negate_conditional(opcode));
                            code.extend_from_slice(&8i16.to_be_bytes());
                            let goto_pc = branch_pc + 3;
                            let offset = i32::try_from(target_pc - goto_pc)
                                .expect("conditional goto_w offset exceeds i32");
                            code.push(GOTO_W);
                            code.extend_from_slice(&offset.to_be_bytes());
                        }
                        BranchMode::Fat => panic!("unsupported branch opcode: {opcode:#x}"),
                    }
                }
            }
            debug_assert_eq!(
                code.len() - before,
                Self::encoded_len(entry.instruction, mode)
            );
        }
        debug_assert_eq!(code.len(), *pcs.last().unwrap() as usize);
        code
    }

    pub(super) fn finish(mut self) -> AssembledCode {
        self.assert_stack_empty();
        let (mode, pcs) = self.select_branch_mode();
        assert!(
            *pcs.last().unwrap() <= u16::MAX as u32,
            "method code exceeds JVM Code attribute limit"
        );
        let live_targets = self.live_target_pcs(&pcs, mode);
        let line_numbers = self.resolve_lines(&pcs);
        let stack_frames = self.resolve_frames(&pcs, &live_targets, mode);
        let code = self.encode(&pcs, mode);
        AssembledCode {
            code,
            line_numbers,
            stack_frames,
            max_stack: self.max_stack,
        }
    }
}

fn verification_stack(stack: &OperandStack) -> Vec<VerificationType> {
    stack
        .iter()
        .map(|value| match value {
            StackValue::Primitive(StackTy::Int) => VerificationType::Integer,
            StackValue::Primitive(StackTy::Float) => VerificationType::Float,
            StackValue::Primitive(StackTy::Long) => VerificationType::Long,
            StackValue::Primitive(StackTy::Double) => VerificationType::Double,
            StackValue::Reference(name) => VerificationType::Object(name.to_string()),
            StackValue::UninitializedThis => {
                panic!("uninitialized this cannot enter a current frame")
            }
        })
        .collect()
}

fn push_u16(code: &mut Vec<u8>, v: u16) {
    code.extend_from_slice(&v.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;
    use crate::codegen::instruction::{
        FCONST_0, GETSTATIC, ICONST_1, INVOKEVIRTUAL, ISTORE, LCONST_0, LSHL,
    };

    #[test]
    fn typed_stack_tracks_category_two_invocation_values() {
        let receiver = StackValue::Reference(Cow::Borrowed("java/io/PrintStream"));
        let mut emitter = Emitter::new();
        emitter.emit(Emission::field(GETSTATIC, 1, receiver.clone()));
        emitter.emit(Instruction::Simple(LCONST_0));
        emitter.emit(Emission::invoke(
            INVOKEVIRTUAL,
            2,
            receiver,
            Some(StackValue::Primitive(StackTy::Long)),
            Some(StackValue::Primitive(StackTy::Double)),
        ));
        emitter.request_frame(Vec::new());

        assert_eq!(emitter.stack.words, 2);
        assert_eq!(emitter.max_stack, 3);
        assert_eq!(emitter.frames[0].stack, vec![VerificationType::Double]);
    }

    #[test]
    fn frame_requests_snapshot_restored_stack_state() {
        let receiver = StackValue::Reference(Cow::Borrowed("java/io/PrintStream"));
        let mut emitter = Emitter::new();
        emitter.emit(Emission::field(GETSTATIC, 1, receiver));
        let base = emitter.stack_snapshot();
        emitter.emit(Instruction::Simple(ICONST_1));
        emitter.restore_stack(base);
        emitter.request_frame(Vec::new());

        assert_eq!(
            emitter.frames[0].stack,
            vec![VerificationType::Object("java/io/PrintStream".into())]
        );
    }

    #[test]
    fn long_shift_keeps_one_category_two_value() {
        let mut emitter = Emitter::new();
        emitter.emit(Instruction::Simple(LCONST_0));
        emitter.emit(Instruction::Simple(ICONST_1));
        emitter.emit(Instruction::Simple(LSHL));

        assert_eq!(
            emitter.stack.iter().cloned().collect::<Vec<_>>(),
            vec![StackValue::Primitive(StackTy::Long)]
        );
        assert_eq!(emitter.stack.words, 2);
        assert_eq!(emitter.max_stack, 3);
    }

    #[test]
    fn inline_stack_spills_without_reordering_values() {
        let anchor = InstructionAnchor(0);
        let mut stack = OperandStack::new();
        let reference = StackValue::Reference(Cow::Borrowed("java/lang/String"));
        stack.push(StackValue::Primitive(StackTy::Int), anchor);
        stack.push(StackValue::Primitive(StackTy::Long), anchor);
        stack.push(reference.clone(), anchor);

        assert_eq!(
            stack.iter().cloned().collect::<Vec<_>>(),
            vec![
                StackValue::Primitive(StackTy::Int),
                StackValue::Primitive(StackTy::Long),
                reference.clone(),
            ]
        );
        stack.pop(&reference, anchor);
        stack.pop(&StackValue::Primitive(StackTy::Long), anchor);
        stack.pop(&StackValue::Primitive(StackTy::Int), anchor);
        assert!(stack.is_empty());
        assert_eq!(stack.words, 0);
    }

    #[test]
    #[should_panic(expected = "operand-stack type mismatch")]
    fn typed_stack_rejects_wrong_store_family() {
        let mut emitter = Emitter::new();
        emitter.emit(Instruction::Simple(FCONST_0));
        emitter.emit(Instruction::U8 {
            opcode: ISTORE,
            operand: 1,
        });
    }

    #[test]
    #[should_panic(expected = "instruction and explicit stack type are incompatible")]
    fn typed_emission_rejects_wrong_pool_load_width() {
        Emission::push(
            Instruction::U16 {
                opcode: crate::codegen::instruction::LDC2_W,
                operand: 1,
            },
            StackValue::Reference(Cow::Borrowed("java/lang/String")),
        );
    }

    #[test]
    #[should_panic(expected = "invocation receiver must be a reference")]
    fn typed_emission_rejects_primitive_invocation_receiver() {
        Emission::invoke(
            INVOKEVIRTUAL,
            1,
            StackValue::Primitive(StackTy::Int),
            None,
            None,
        );
    }

    #[test]
    #[should_panic(expected = "opcode is incompatible with its instruction form")]
    fn typed_emission_rejects_missing_physical_operand() {
        let _: Emission = Instruction::Simple(crate::codegen::instruction::BIPUSH).into();
    }

    #[test]
    #[should_panic(expected = "opcode is incompatible with its instruction form")]
    fn typed_emission_rejects_spurious_physical_operand() {
        let _: Emission = Instruction::U8 {
            opcode: crate::codegen::instruction::IADD,
            operand: 0,
        }
        .into();
    }
}
