use crate::classfile::{ClassfileError, LocalsId, StackFrame, StackMapTable, VerificationType};
use crate::fxhash::FxHashMap;
use crate::sema::{FrameLocal, FrameLocalsId};

use super::CodegenError;
use super::instruction::{
    CodePosition, Emission, EmissionTransfer, GOTO, GOTO_W, IINC, Instruction, InstructionAnchor,
    Label, StackEffect, WIDE, is_cond_branch_opcode, negate_conditional,
};
use super::stack::{StackTy, StackValue};

#[derive(Clone, Copy)]
struct LabelBinding {
    position: Option<CodePosition>,
}

struct LineEvent {
    instruction: InstructionAnchor,
    line: u16,
}

struct LabelFrameReq {
    label: Label,
    locals: FrameLocalsId,
    stack: Option<StackSnapshot>,
}

struct FallthroughFrameReq {
    branch: InstructionAnchor,
    locals: FrameLocalsId,
    stack: Option<StackSnapshot>,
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

    fn len(&self) -> usize {
        usize::from(self.first.is_some()) + usize::from(self.second.is_some()) + self.overflow.len()
    }

    fn get(&self, index: usize) -> Option<&StackValue> {
        match index {
            0 => self.first.as_ref(),
            1 => self.second.as_ref(),
            n => self.overflow.get(n - 2),
        }
    }

    fn peek_from_top(&self, depth: usize) -> Option<&StackValue> {
        self.len()
            .checked_sub(1 + depth)
            .and_then(|idx| self.get(idx))
    }

    fn check_pop(&self, depth: usize, expected: &StackValue, anchor: InstructionAnchor) {
        let actual = self
            .peek_from_top(depth)
            .unwrap_or_else(|| panic!("operand-stack underflow at instruction {}", anchor.0));
        assert_eq!(
            actual, expected,
            "operand-stack type mismatch at instruction {}",
            anchor.0
        );
    }

    fn check_depth(&self, pop_words: u16, push_words: u16) -> Result<(), CodegenError> {
        self.words
            .checked_sub(pop_words)
            .expect("operand-stack word count underflow")
            .checked_add(push_words)
            .ok_or(CodegenError::MaxStackOverflow)?;
        Ok(())
    }

    fn push(&mut self, value: StackValue) -> Result<(), CodegenError> {
        let next = self
            .words
            .checked_add(value.width())
            .ok_or(CodegenError::MaxStackOverflow)?;
        self.words = next;
        if self.first.is_none() {
            self.first = Some(value);
        } else if self.second.is_none() {
            self.second = Some(value);
        } else {
            self.overflow.push(value);
        }
        Ok(())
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

    fn apply(
        &mut self,
        effect: StackEffect,
        anchor: InstructionAnchor,
    ) -> Result<(), CodegenError> {
        match effect {
            StackEffect::None => Ok(()),
            StackEffect::Push(ty) => self.push(StackValue::Primitive(ty)),
            StackEffect::Pop(ty) => {
                self.pop_primitive(ty, anchor);
                Ok(())
            }
            StackEffect::Dup | StackEffect::Dup2 => {
                let (expected_width, op_name) = match effect {
                    StackEffect::Dup => (1, "dup"),
                    StackEffect::Dup2 => (2, "dup2"),
                    _ => unreachable!(),
                };
                let top = self.peek_from_top(0).unwrap_or_else(|| {
                    panic!("operand-stack underflow at instruction {}", anchor.0)
                });
                assert_eq!(
                    top.width(),
                    expected_width,
                    "{op_name} requires a category-{expected_width} value at instruction {}",
                    anchor.0
                );
                let cloned = top.clone();
                self.push(cloned)
            }
            StackEffect::Unary { input, output } => {
                let input_value = StackValue::Primitive(input);
                let output_value = StackValue::Primitive(output);
                self.check_pop(0, &input_value, anchor);
                self.check_depth(input_value.width(), output_value.width())?;
                self.pop(&input_value, anchor);
                self.push(output_value)
            }
            StackEffect::Binary { input, output } => {
                self.pop_primitive(input, anchor);
                self.pop_primitive(input, anchor);
                if let Some(output) = output {
                    self.push(StackValue::Primitive(output))?;
                }
                Ok(())
            }
            StackEffect::Shift(value) => {
                self.pop_primitive(StackTy::Int, anchor);
                self.pop_primitive(value, anchor);
                self.push(StackValue::Primitive(value))
            }
            StackEffect::Return => {
                assert!(
                    self.is_empty(),
                    "return with non-empty operand stack at instruction {}",
                    anchor.0
                );
                Ok(())
            }
        }
    }

    fn apply_invoke(
        &mut self,
        receiver: &StackValue,
        parameter: Option<&StackValue>,
        result: Option<StackValue>,
        anchor: InstructionAnchor,
    ) -> Result<(), CodegenError> {
        let pop_words = if let Some(parameter) = parameter {
            self.check_pop(0, parameter, anchor);
            self.check_pop(1, receiver, anchor);
            parameter.width() + receiver.width()
        } else {
            self.check_pop(0, receiver, anchor);
            receiver.width()
        };
        let push_words = result.as_ref().map_or(0, StackValue::width);
        self.check_depth(pop_words, push_words)?;
        if let Some(parameter) = parameter {
            self.pop(parameter, anchor);
        }
        self.pop(receiver, anchor);
        if let Some(result) = result {
            self.push(result)?;
        }
        Ok(())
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
    pub(super) stack_map: Option<StackMapTable>,
    pub(super) max_stack: u16,
}

/// Symbolic per-method bytecode state. This is the single path for instruction
/// recording, pending-line consumption, and stack accounting; `finish` owns
/// per-branch relaxation, final layout, frame resolution, and encoding.
pub(super) struct Emitter {
    instructions: Vec<Instruction>,
    labels: Vec<LabelBinding>,
    line_events: Vec<LineEvent>,
    label_frames: Vec<LabelFrameReq>,
    fallthrough_frames: Vec<FallthroughFrameReq>,
    pending_line: Option<u16>,
    max_stack: u16,
    stack: OperandStack,
}

impl Emitter {
    pub(super) fn new() -> Self {
        Emitter {
            instructions: Vec::with_capacity(32),
            labels: Vec::new(),
            line_events: Vec::with_capacity(16),
            label_frames: Vec::new(),
            fallthrough_frames: Vec::new(),
            pending_line: None,
            max_stack: 0,
            stack: OperandStack::new(),
        }
    }

    fn record(&mut self, instruction: Instruction) -> InstructionAnchor {
        let anchor = InstructionAnchor(self.instructions.len());
        if let Some(line) = self.pending_line.take()
            && self.line_events.last().map(|event| event.line) != Some(line)
        {
            self.line_events.push(LineEvent {
                instruction: anchor,
                line,
            });
        }
        self.instructions.push(instruction);
        anchor
    }

    fn update_max_stack(&mut self) {
        self.max_stack = self.max_stack.max(self.stack.words);
    }

    pub(super) fn emit(
        &mut self,
        emission: impl Into<Emission>,
    ) -> Result<InstructionAnchor, CodegenError> {
        let (instruction, transfer) = emission.into().into_parts();
        let anchor = InstructionAnchor(self.instructions.len());
        match transfer {
            EmissionTransfer::Fixed => {
                let effect = instruction
                    .stack_effect()
                    .expect("instruction requires explicit typed stack operands");
                self.stack.apply(effect, anchor)?;
            }
            EmissionTransfer::Push(value) => {
                self.stack.push(value)?;
            }
            EmissionTransfer::Invoke {
                receiver,
                parameter,
                result,
            } => {
                self.stack
                    .apply_invoke(&receiver, parameter.as_ref(), result, anchor)?;
            }
        }
        let recorded = self.record(instruction);
        debug_assert_eq!(recorded, anchor);
        self.update_max_stack();
        Ok(recorded)
    }

    fn position(&self) -> CodePosition {
        CodePosition(self.instructions.len())
    }

    pub(super) fn new_label(&mut self) -> Label {
        let label = Label(self.labels.len());
        self.labels.push(LabelBinding { position: None });
        label
    }

    /// Bind a label at the current instruction boundary and record its
    /// label-bound verifier frame request. Unreferenced labels are dropped
    /// before PC resolution during assembly.
    pub(super) fn place_label_with_frame(&mut self, label: Label, locals: FrameLocalsId) {
        let position = self.position();
        let binding = &mut self.labels[label.0];
        debug_assert!(binding.position.is_none(), "branch label placed twice");
        binding.position = Some(position);
        self.label_frames.push(LabelFrameReq {
            label,
            locals,
            stack: self.optional_stack_snapshot(),
        });
    }

    pub(super) fn emit_goto(&mut self, target: Label) -> Result<InstructionAnchor, CodegenError> {
        self.emit(Instruction::Branch {
            opcode: GOTO,
            target,
        })
    }

    pub(super) fn emit_cond_branch(
        &mut self,
        opcode: u8,
        target: Label,
        fallthrough_locals: FrameLocalsId,
    ) -> Result<InstructionAnchor, CodegenError> {
        assert!(
            is_cond_branch_opcode(opcode),
            "expected conditional branch opcode, got {opcode:#x}"
        );
        let anchor = self.emit(Instruction::Branch { opcode, target })?;
        self.fallthrough_frames.push(FallthroughFrameReq {
            branch: anchor,
            locals: fallthrough_locals,
            stack: self.optional_stack_snapshot(),
        });
        Ok(anchor)
    }

    pub(super) fn assert_stack_empty(&self) {
        assert!(
            self.stack.is_empty(),
            "statement boundary has a live operand-stack value"
        );
    }

    pub(super) fn stack_snapshot(&self) -> StackSnapshot {
        self.stack.snapshot()
    }

    pub(super) fn restore_stack(&mut self, snapshot: StackSnapshot) {
        self.stack.restore(snapshot);
    }

    pub(super) fn set_pending_line(&mut self, line: u32) {
        self.pending_line = u16::try_from(line).ok();
    }

    fn optional_stack_snapshot(&self) -> Option<StackSnapshot> {
        (!self.stack.is_empty()).then(|| self.stack.snapshot())
    }

    fn label_position(&self, label: Label) -> CodePosition {
        self.labels[label.0]
            .position
            .unwrap_or_else(|| panic!("unplaced branch label {}", label.0))
    }

    fn encoded_len(instruction: Instruction, widened: bool) -> usize {
        match (widened, instruction) {
            (true, Instruction::Branch { opcode: GOTO, .. }) => 5,
            (true, Instruction::Branch { opcode, .. }) if is_cond_branch_opcode(opcode) => 8,
            (false, _) => instruction.narrow_encoded_len(),
            (true, _) => unreachable!("non-branch instruction marked widened"),
        }
    }

    fn layout(&self, widened: &[bool], pcs: &mut Vec<u16>) -> Result<(), ClassfileError> {
        debug_assert!(widened.is_empty() || widened.len() == self.instructions.len());
        pcs.clear();
        let mut pc: usize = 0;
        for (index, &instruction) in self.instructions.iter().enumerate() {
            if pc <= usize::from(u16::MAX) {
                pcs.push(pc as u16);
            }
            let is_widened = widened.get(index).copied().unwrap_or(false);
            pc = pc.saturating_add(Self::encoded_len(instruction, is_widened));
        }
        if pc > usize::from(u16::MAX) {
            return Err(ClassfileError::CodeTooLarge { len: pc });
        }
        pcs.push(pc as u16);
        Ok(())
    }

    /// Monotonically widen individual branches whose signed offset exceeds
    /// 16-bit signed range (`-32768..=32767`) until reaching the least fixed
    /// point. Keeps `widened` unallocated when all branches stay narrow.
    fn relax_branches(&self) -> Result<(Vec<bool>, Vec<u16>), ClassfileError> {
        for (index, &instruction) in self.instructions.iter().enumerate() {
            if let Instruction::Branch { opcode, target } = instruction {
                assert!(
                    self.label_position(target).0 < self.instructions.len(),
                    "branch target cannot land at end of code"
                );
                if is_cond_branch_opcode(opcode) {
                    assert!(
                        index + 1 < self.instructions.len(),
                        "conditional branch cannot be the final instruction"
                    );
                }
            }
        }

        let mut pcs = Vec::with_capacity(self.instructions.len() + 1);
        self.layout(&[], &mut pcs)?;
        let mut widened = Vec::new();
        loop {
            let mut changed = false;
            for (index, &instruction) in self.instructions.iter().enumerate() {
                let Instruction::Branch { target, .. } = instruction else {
                    continue;
                };
                if widened.get(index).copied().unwrap_or(false) {
                    continue;
                }
                let target_pc = i32::from(pcs[self.label_position(target).0]);
                let branch_pc = i32::from(pcs[index]);
                if i16::try_from(target_pc - branch_pc).is_err() {
                    if widened.is_empty() {
                        widened.resize(self.instructions.len(), false);
                    }
                    widened[index] = true;
                    changed = true;
                }
            }
            if !changed {
                return Ok((widened, pcs));
            }
            self.layout(&widened, &mut pcs)?;
        }
    }

    fn resolve_lines(&self, pcs: &[u16]) -> Vec<(u16, u16)> {
        self.line_events
            .iter()
            .map(|event| (pcs[event.instruction.0], event.line))
            .collect()
    }

    fn resolve_frames(
        &self,
        pcs: &[u16],
        widened: &[bool],
        sema_locals: &[Vec<FrameLocal>],
        entry_locals_id: FrameLocalsId,
    ) -> Option<StackMapTable> {
        let mut referenced_labels = vec![false; self.labels.len()];
        for &instruction in &self.instructions {
            if let Instruction::Branch { target, .. } = instruction {
                referenced_labels[target.0] = true;
            }
        }

        struct ActiveFrame<'a> {
            pc: u16,
            locals: FrameLocalsId,
            stack: Option<&'a StackSnapshot>,
        }

        let mut active = Vec::with_capacity(self.label_frames.len());
        for req in &self.label_frames {
            if referenced_labels[req.label.0] {
                active.push(ActiveFrame {
                    pc: pcs[self.label_position(req.label).0],
                    locals: req.locals,
                    stack: req.stack.as_ref(),
                });
            }
        }
        if !widened.is_empty() {
            for req in &self.fallthrough_frames {
                if widened[req.branch.0] {
                    assert!(
                        req.branch.0 + 1 < self.instructions.len(),
                        "conditional branch cannot be the final instruction"
                    );
                    active.push(ActiveFrame {
                        pc: pcs[req.branch.0 + 1],
                        locals: req.locals,
                        stack: req.stack.as_ref(),
                    });
                }
            }
        }
        if active.is_empty() {
            return None;
        }

        active.sort_by_key(|entry| entry.pc);

        let mut locals_table = Vec::new();
        let mut locals_map: FxHashMap<Vec<VerificationType>, LocalsId> = FxHashMap::default();
        let entry_locals = intern_locals(
            &mut locals_table,
            &mut locals_map,
            verification_locals(&sema_locals[entry_locals_id.index()]),
        );
        let mut sema_id_to_table = vec![None; sema_locals.len()];
        sema_id_to_table[entry_locals_id.index()] = Some(entry_locals);

        let mut frames: Vec<StackFrame> = Vec::new();
        for entry in active {
            let locals_idx = if let Some(idx) = sema_id_to_table[entry.locals.index()] {
                idx
            } else {
                let idx = intern_locals(
                    &mut locals_table,
                    &mut locals_map,
                    verification_locals(&sema_locals[entry.locals.index()]),
                );
                sema_id_to_table[entry.locals.index()] = Some(idx);
                idx
            };
            let stack = entry
                .stack
                .map_or_else(Vec::new, |snapshot| verification_stack(&snapshot.stack));
            let offset = entry.pc;
            if let Some(previous) = frames
                .last_mut()
                .filter(|previous| previous.offset == offset)
            {
                assert_eq!(
                    previous.stack, stack,
                    "conflicting operand stacks requested at pc {offset}"
                );
                if previous.locals != locals_idx {
                    let merged = meet_locals(
                        &locals_table[previous.locals.0],
                        &locals_table[locals_idx.0],
                    );
                    previous.locals = intern_locals(&mut locals_table, &mut locals_map, merged);
                }
                continue;
            }
            frames.push(StackFrame {
                offset,
                locals: locals_idx,
                stack,
            });
        }
        Some(StackMapTable {
            locals_table,
            entry_locals,
            frames,
        })
    }

    fn encode(&self, pcs: &[u16], widened: &[bool]) -> Vec<u8> {
        let mut code = Vec::with_capacity(usize::from(*pcs.last().unwrap()));
        for (index, &instruction) in self.instructions.iter().enumerate() {
            debug_assert_eq!(code.len(), usize::from(pcs[index]));
            let before = code.len();
            let is_widened = widened.get(index).copied().unwrap_or(false);
            match instruction {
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
                    let target_pc = i32::from(pcs[self.label_position(target).0]);
                    let branch_pc = i32::from(pcs[index]);
                    if !is_widened {
                        let offset = i16::try_from(target_pc - branch_pc)
                            .expect("branch offset exceeds selected narrow form");
                        code.push(opcode);
                        code.extend_from_slice(&offset.to_be_bytes());
                    } else if opcode == GOTO {
                        code.push(GOTO_W);
                        code.extend_from_slice(&(target_pc - branch_pc).to_be_bytes());
                    } else if is_cond_branch_opcode(opcode) {
                        code.push(negate_conditional(opcode));
                        code.extend_from_slice(&8i16.to_be_bytes());
                        let goto_pc = branch_pc + 3;
                        code.push(GOTO_W);
                        code.extend_from_slice(&(target_pc - goto_pc).to_be_bytes());
                    } else {
                        panic!("unsupported branch opcode: {opcode:#x}");
                    }
                }
            }
            debug_assert_eq!(
                code.len() - before,
                Self::encoded_len(instruction, is_widened)
            );
        }
        debug_assert_eq!(code.len(), usize::from(*pcs.last().unwrap()));
        code
    }

    pub(super) fn finish_straight_line(self) -> Result<AssembledCode, ClassfileError> {
        assert!(
            self.labels.is_empty()
                && self.label_frames.is_empty()
                && self.fallthrough_frames.is_empty(),
            "straight-line method emitted control-flow labels or branches"
        );
        self.finish_with_frames(None)
    }

    pub(super) fn finish(
        self,
        sema_locals: &[Vec<FrameLocal>],
        entry_locals_id: FrameLocalsId,
    ) -> Result<AssembledCode, ClassfileError> {
        self.finish_with_frames(Some((sema_locals, entry_locals_id)))
    }

    fn finish_with_frames(
        self,
        stack_map_locals: Option<(&[Vec<FrameLocal>], FrameLocalsId)>,
    ) -> Result<AssembledCode, ClassfileError> {
        self.assert_stack_empty();
        assert!(
            !self.instructions.is_empty(),
            "assembled method must contain at least one instruction"
        );
        debug_assert!(
            self.labels.iter().all(|binding| binding.position.is_some()),
            "allocated branch label was never placed"
        );
        let (widened, pcs) = self.relax_branches()?;
        let line_numbers = self.resolve_lines(&pcs);
        let stack_map = stack_map_locals.and_then(|(sema_locals, entry_locals_id)| {
            self.resolve_frames(&pcs, &widened, sema_locals, entry_locals_id)
        });
        let code = self.encode(&pcs, &widened);
        Ok(AssembledCode {
            code,
            line_numbers,
            stack_map,
            max_stack: self.max_stack,
        })
    }
}

fn intern_locals(
    table: &mut Vec<Vec<VerificationType>>,
    map: &mut FxHashMap<Vec<VerificationType>, LocalsId>,
    locals: Vec<VerificationType>,
) -> LocalsId {
    if let Some(&idx) = map.get(&locals) {
        return idx;
    }
    let idx = LocalsId(table.len());
    map.insert(locals.clone(), idx);
    table.push(locals);
    idx
}

fn expand_physical_slots(locals: &[VerificationType]) -> Vec<&VerificationType> {
    let mut slots = Vec::with_capacity(locals.len());
    for vt in locals {
        slots.push(vt);
        if matches!(vt, VerificationType::Long | VerificationType::Double) {
            slots.push(&VerificationType::Top);
        }
    }
    slots
}

/// Lattice meet of two verifier-local states aligned by physical JVM local slot.
/// Category-2 `Long` and `Double` entries expand across two physical slots so a
/// `[Top, Top]` versus `[Long]` join preserves higher-numbered local slots.
fn meet_locals(a: &[VerificationType], b: &[VerificationType]) -> Vec<VerificationType> {
    let phys_a = expand_physical_slots(a);
    let phys_b = expand_physical_slots(b);
    let shared = phys_a.len().min(phys_b.len());
    let mut out = Vec::with_capacity(shared);
    let mut i = 0;
    while i < shared {
        match (phys_a[i], phys_b[i]) {
            (VerificationType::Long, VerificationType::Long) => {
                out.push(VerificationType::Long);
                i += 2;
            }
            (VerificationType::Double, VerificationType::Double) => {
                out.push(VerificationType::Double);
                i += 2;
            }
            (x, y) if x == y => {
                out.push(x.clone());
                i += 1;
            }
            _ => {
                out.push(VerificationType::Top);
                i += 1;
            }
        }
    }
    while matches!(out.last(), Some(VerificationType::Top)) {
        out.pop();
    }
    out
}

fn verification_locals(locals: &[FrameLocal]) -> Vec<VerificationType> {
    locals
        .iter()
        .map(|local| match local {
            FrameLocal::Top => VerificationType::Top,
            FrameLocal::Integer => VerificationType::Integer,
            FrameLocal::Float => VerificationType::Float,
            FrameLocal::Long => VerificationType::Long,
            FrameLocal::Double => VerificationType::Double,
            FrameLocal::Object(name) => VerificationType::Object(name.clone()),
        })
        .collect()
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
        DCONST_0, DUP, DUP2, FCONST_0, GETSTATIC, I2L, ICONST_0, ICONST_1, IFEQ, IFNE,
        INVOKEVIRTUAL, ISTORE, ISTORE_0, LCONST_0, LDC2_W, LNEG, LSHL, RETURN,
    };

    const EMPTY_LOCALS: FrameLocalsId = FrameLocalsId::for_test(0);

    #[test]
    fn typed_stack_tracks_category_two_invocation_values() {
        let receiver = StackValue::Reference(Cow::Borrowed("java/io/PrintStream"));
        let mut emitter = Emitter::new();
        emitter
            .emit(Emission::field(GETSTATIC, 1, receiver.clone()))
            .unwrap();
        emitter.emit(Instruction::Simple(LCONST_0)).unwrap();
        emitter
            .emit(Emission::invoke(
                INVOKEVIRTUAL,
                2,
                receiver,
                Some(StackValue::Primitive(StackTy::Long)),
                Some(StackValue::Primitive(StackTy::Double)),
            ))
            .unwrap();
        let target = emitter.new_label();
        emitter.place_label_with_frame(target, EMPTY_LOCALS);

        assert_eq!(emitter.stack.words, 2);
        assert_eq!(emitter.max_stack, 3);
        let stack = verification_stack(&emitter.label_frames[0].stack.as_ref().unwrap().stack);
        assert_eq!(stack, vec![VerificationType::Double]);
    }

    #[test]
    fn frame_requests_snapshot_restored_stack_state() {
        let receiver = StackValue::Reference(Cow::Borrowed("java/io/PrintStream"));
        let mut emitter = Emitter::new();
        emitter
            .emit(Emission::field(GETSTATIC, 1, receiver))
            .unwrap();
        let base = emitter.stack_snapshot();
        emitter.emit(Instruction::Simple(ICONST_1)).unwrap();
        emitter.restore_stack(base);
        let target = emitter.new_label();
        emitter.place_label_with_frame(target, EMPTY_LOCALS);

        let stack = verification_stack(&emitter.label_frames[0].stack.as_ref().unwrap().stack);
        assert_eq!(
            stack,
            vec![VerificationType::Object("java/io/PrintStream".into())]
        );
    }

    #[test]
    fn meet_locals_preserves_matching_slots_and_aligns_category_two_joins() {
        let long_int = [VerificationType::Long, VerificationType::Integer];
        let top_top_int = [
            VerificationType::Top,
            VerificationType::Top,
            VerificationType::Integer,
        ];
        assert_eq!(meet_locals(&long_int, &top_top_int), top_top_int);
        assert_eq!(meet_locals(&top_top_int, &long_int), top_top_int);

        assert_eq!(
            meet_locals(
                &[VerificationType::Long, VerificationType::Integer],
                &[VerificationType::Double, VerificationType::Integer],
            ),
            top_top_int
        );
        assert_eq!(
            meet_locals(
                &[VerificationType::Long, VerificationType::Integer],
                &[VerificationType::Integer, VerificationType::Long],
            ),
            Vec::<VerificationType>::new()
        );
        assert_eq!(
            meet_locals(
                &[
                    VerificationType::Object("A".into()),
                    VerificationType::Integer
                ],
                &[
                    VerificationType::Object("B".into()),
                    VerificationType::Integer
                ],
            ),
            vec![VerificationType::Top, VerificationType::Integer]
        );
        assert_eq!(
            meet_locals(
                &[VerificationType::Integer, VerificationType::Long],
                &[VerificationType::Integer],
            ),
            vec![VerificationType::Integer]
        );
        assert_eq!(
            meet_locals(
                &[VerificationType::Integer, VerificationType::Long],
                &[VerificationType::Integer, VerificationType::Float],
            ),
            vec![VerificationType::Integer]
        );
        assert_eq!(
            meet_locals(
                &[
                    VerificationType::Long,
                    VerificationType::Top,
                    VerificationType::Integer,
                ],
                &[
                    VerificationType::Integer,
                    VerificationType::Long,
                    VerificationType::Integer,
                ],
            ),
            vec![
                VerificationType::Top,
                VerificationType::Top,
                VerificationType::Top,
                VerificationType::Integer,
            ]
        );
        assert_eq!(
            meet_locals(
                &[
                    VerificationType::Object("A".into()),
                    VerificationType::Long,
                    VerificationType::Double,
                    VerificationType::Float,
                    VerificationType::Integer,
                ],
                &[
                    VerificationType::Object("A".into()),
                    VerificationType::Long,
                    VerificationType::Double,
                    VerificationType::Float,
                    VerificationType::Top,
                ],
            ),
            vec![
                VerificationType::Object("A".into()),
                VerificationType::Long,
                VerificationType::Double,
                VerificationType::Float,
            ]
        );
    }

    #[test]
    fn unreferenced_label_at_same_pc_does_not_conflict_with_referenced_label() {
        let sema_locals = vec![vec![], vec![FrameLocal::Integer]];
        let int_locals = FrameLocalsId::for_test(1);
        let mut emitter = Emitter::new();
        let referenced = emitter.new_label();
        let unreferenced = emitter.new_label();
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter
            .emit_cond_branch(IFEQ, referenced, int_locals)
            .unwrap();
        // Place the unreferenced label with both fewer locals and a non-empty stack
        // at the same PC as the referenced label; label-bound filtering must drop it.
        emitter.place_label_with_frame(referenced, int_locals);
        let after_ref = emitter.stack_snapshot();
        emitter
            .stack
            .push(StackValue::Primitive(StackTy::Int))
            .unwrap();
        emitter.place_label_with_frame(unreferenced, EMPTY_LOCALS);
        emitter.restore_stack(after_ref);
        emitter.emit(Instruction::Simple(RETURN)).unwrap();

        let assembled = emitter.finish(&sema_locals, EMPTY_LOCALS).unwrap();
        let stack_map = assembled.stack_map.expect("expected stack map");
        assert_eq!(stack_map.frames.len(), 1);
        assert!(stack_map.frames[0].stack.is_empty());
        assert_eq!(
            stack_map.locals_table[stack_map.frames[0].locals.0],
            vec![VerificationType::Integer]
        );
    }

    #[test]
    fn long_shift_keeps_one_category_two_value() {
        let mut emitter = Emitter::new();
        emitter.emit(Instruction::Simple(LCONST_0)).unwrap();
        emitter.emit(Instruction::Simple(ICONST_1)).unwrap();
        emitter.emit(Instruction::Simple(LSHL)).unwrap();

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
        stack.push(StackValue::Primitive(StackTy::Int)).unwrap();
        stack.push(StackValue::Primitive(StackTy::Long)).unwrap();
        stack.push(reference.clone()).unwrap();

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
        emitter.emit(Instruction::Simple(FCONST_0)).unwrap();
        let _ = emitter.emit(Instruction::U8 {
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

    fn emit_stack_neutral_bytes(emitter: &mut Emitter, byte_count: usize) {
        assert_ne!(byte_count, 1, "cannot emit 1 stack-neutral byte");
        let pairs = match byte_count % 3 {
            0 => 0,
            1 => 2,
            2 => 1,
            _ => unreachable!(),
        };
        for _ in 0..((byte_count - pairs * 2) / 3) {
            emitter
                .emit(Instruction::Iinc { slot: 0, delta: 1 })
                .unwrap();
        }
        for _ in 0..pairs {
            emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
            emitter.emit(Instruction::Simple(ISTORE_0)).unwrap();
        }
    }

    fn fill_emitter_words(words: u16) -> Emitter {
        let mut emitter = Emitter::new();
        for _ in 0..(words / 2) {
            emitter.emit(Instruction::Simple(LCONST_0)).unwrap();
        }
        if words % 2 == 1 {
            emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        }
        assert_eq!(emitter.stack.words, words);
        assert_eq!(emitter.max_stack, words);
        emitter
    }

    #[test]
    fn max_stack_overflow_is_atomic_across_all_transfer_forms() {
        let receiver = StackValue::Reference(Cow::Borrowed("java/lang/Object"));

        // Exact 65_535 succeeds; +1 Fixed push (ICONST_0) and +1 Explicit Push (GETSTATIC) fail atomically.
        let mut at_max = fill_emitter_words(65_535);
        at_max.set_pending_line(42);
        let insn_count = at_max.instructions.len();
        let line_count = at_max.line_events.len();
        assert_eq!(
            at_max.emit(Instruction::Simple(ICONST_0)),
            Err(CodegenError::MaxStackOverflow)
        );
        assert_eq!(at_max.stack.words, 65_535);
        assert_eq!(
            at_max.stack.peek_from_top(0),
            Some(&StackValue::Primitive(StackTy::Int))
        );
        assert_eq!(at_max.instructions.len(), insn_count);
        assert_eq!(at_max.pending_line, Some(42));
        assert_eq!(at_max.line_events.len(), line_count);
        assert_eq!(at_max.max_stack, 65_535);

        assert_eq!(
            at_max.emit(Emission::field(GETSTATIC, 1, receiver.clone())),
            Err(CodegenError::MaxStackOverflow)
        );
        assert_eq!(at_max.stack.words, 65_535);
        assert_eq!(at_max.instructions.len(), insn_count);
        assert_eq!(at_max.pending_line, Some(42));
        assert_eq!(at_max.line_events.len(), line_count);

        // Pop-then-push widening Unary (I2L: Int -> Long, net +1) at words == 65_535 leaves stack intact.
        assert_eq!(
            at_max.emit(Instruction::Simple(I2L)),
            Err(CodegenError::MaxStackOverflow)
        );
        assert_eq!(at_max.stack.words, 65_535);
        assert_eq!(
            at_max.stack.peek_from_top(0),
            Some(&StackValue::Primitive(StackTy::Int))
        );
        assert_eq!(at_max.instructions.len(), insn_count);
        assert_eq!(at_max.pending_line, Some(42));
        assert_eq!(at_max.line_events.len(), line_count);

        // 2-word Fixed push (LCONST_0) and 2-word Explicit Push (LDC2_W) at words == 65_534 fail atomically.
        let mut at_65534 = fill_emitter_words(65_534);
        at_65534.set_pending_line(42);
        let insn_count_65534 = at_65534.instructions.len();
        assert_eq!(
            at_65534.emit(Instruction::Simple(LCONST_0)),
            Err(CodegenError::MaxStackOverflow)
        );
        assert_eq!(at_65534.stack.words, 65_534);
        assert_eq!(at_65534.instructions.len(), insn_count_65534);
        assert_eq!(at_65534.pending_line, Some(42));
        assert_eq!(at_65534.line_events.len(), 0);
        assert_eq!(at_65534.max_stack, 65_534);

        assert_eq!(
            at_65534.emit(Emission::push(
                Instruction::U16 {
                    opcode: LDC2_W,
                    operand: 1,
                },
                StackValue::Primitive(StackTy::Long),
            )),
            Err(CodegenError::MaxStackOverflow)
        );
        assert_eq!(at_65534.stack.words, 65_534);
        assert_eq!(at_65534.instructions.len(), insn_count_65534);
        assert_eq!(at_65534.pending_line, Some(42));
        assert_eq!(at_65534.line_events.len(), 0);

        // Pop-then-push 0-arg Invoke returning Double at words == 65_535 (top = Reference) fails atomically.
        at_65534
            .emit(Emission::field(GETSTATIC, 1, receiver.clone()))
            .unwrap();
        assert_eq!(at_65534.stack.words, 65_535);
        at_65534.set_pending_line(43);
        let insn_count_inv = at_65534.instructions.len();
        let line_count_inv = at_65534.line_events.len();
        assert_eq!(
            at_65534.emit(Emission::invoke(
                INVOKEVIRTUAL,
                2,
                receiver.clone(),
                None,
                Some(StackValue::Primitive(StackTy::Double)),
            )),
            Err(CodegenError::MaxStackOverflow)
        );
        assert_eq!(at_65534.stack.words, 65_535);
        assert_eq!(at_65534.stack.peek_from_top(0), Some(&receiver));
        assert_eq!(at_65534.instructions.len(), insn_count_inv);
        assert_eq!(at_65534.pending_line, Some(43));
        assert_eq!(at_65534.line_events.len(), line_count_inv);
        assert_eq!(at_65534.max_stack, 65_535);

        // Pop-then-push ceiling transitions (65_534 -> 65_535 and 65_535 -> 65_535) succeed
        // across category-1/2 Unary and 0/1-argument Invoke forms.
        let mut unary_ok = fill_emitter_words(65_533);
        unary_ok.emit(Instruction::Simple(ICONST_0)).unwrap();
        assert_eq!(unary_ok.stack.words, 65_534);
        unary_ok.emit(Instruction::Simple(I2L)).unwrap();
        assert_eq!(unary_ok.stack.words, 65_535);
        assert_eq!(unary_ok.max_stack, 65_535);
        assert_eq!(
            unary_ok.stack.peek_from_top(0),
            Some(&StackValue::Primitive(StackTy::Long))
        );
        unary_ok.emit(Instruction::Simple(LNEG)).unwrap();
        assert_eq!(unary_ok.stack.words, 65_535);
        assert_eq!(unary_ok.max_stack, 65_535);
        assert_eq!(
            unary_ok.stack.peek_from_top(0),
            Some(&StackValue::Primitive(StackTy::Long))
        );

        let mut invoke_ok = fill_emitter_words(65_533);
        invoke_ok
            .emit(Emission::field(GETSTATIC, 1, receiver.clone()))
            .unwrap();
        assert_eq!(invoke_ok.stack.words, 65_534);
        invoke_ok
            .emit(Emission::invoke(
                INVOKEVIRTUAL,
                2,
                receiver.clone(),
                None,
                Some(StackValue::Primitive(StackTy::Double)),
            ))
            .unwrap();
        assert_eq!(invoke_ok.stack.words, 65_535);
        assert_eq!(invoke_ok.max_stack, 65_535);
        assert_eq!(
            invoke_ok.stack.peek_from_top(0),
            Some(&StackValue::Primitive(StackTy::Double))
        );

        let mut invoke_param_ok = fill_emitter_words(65_533);
        invoke_param_ok
            .emit(Emission::field(GETSTATIC, 1, receiver.clone()))
            .unwrap();
        invoke_param_ok.emit(Instruction::Simple(ICONST_0)).unwrap();
        assert_eq!(invoke_param_ok.stack.words, 65_535);
        invoke_param_ok
            .emit(Emission::invoke(
                INVOKEVIRTUAL,
                2,
                receiver,
                Some(StackValue::Primitive(StackTy::Int)),
                Some(StackValue::Primitive(StackTy::Double)),
            ))
            .unwrap();
        assert_eq!(invoke_param_ok.stack.words, 65_535);
        assert_eq!(invoke_param_ok.max_stack, 65_535);
        assert_eq!(
            invoke_param_ok.stack.peek_from_top(0),
            Some(&StackValue::Primitive(StackTy::Double))
        );
    }

    #[test]
    #[should_panic(expected = "operand-stack type mismatch")]
    fn unary_type_mismatch_panics_before_max_stack_overflow() {
        let mut emitter = fill_emitter_words(65_534);
        emitter.emit(Instruction::Simple(FCONST_0)).unwrap();
        assert_eq!(emitter.stack.words, 65_535);
        let _ = emitter.emit(Instruction::Simple(I2L));
    }

    #[test]
    #[should_panic(expected = "operand-stack type mismatch")]
    fn invoke_type_mismatch_panics_before_max_stack_overflow() {
        let mut emitter = fill_emitter_words(65_535); // top is Int
        let _ = emitter.emit(Emission::invoke(
            INVOKEVIRTUAL,
            2,
            StackValue::Reference(Cow::Borrowed("java/lang/Object")),
            None,
            Some(StackValue::Primitive(StackTy::Double)),
        ));
    }

    #[test]
    fn set_pending_line_over_65535_clears_earlier_pending_line() {
        let mut emitter = Emitter::new();
        emitter.set_pending_line(65_535);
        emitter.set_pending_line(65_536);
        emitter.emit(Instruction::Simple(RETURN)).unwrap();
        let assembled = emitter.finish_straight_line().unwrap();
        assert!(assembled.line_numbers.is_empty());
    }

    #[test]
    fn relax_branches_handles_exact_forward_and_backward_signed_boundaries() {
        let sema_locals = vec![vec![]];

        // Forward conditional: +32_767 stays narrow (0 fallthrough frames); +32_768 widens (+32_770 GOTO_W, 1 fallthrough).
        for (pad_bytes, expect_widened) in [(32_764usize, false), (32_765usize, true)] {
            let mut emitter = Emitter::new();
            let target = emitter.new_label();
            emitter.set_pending_line(10);
            emitter.emit(Instruction::Simple(ICONST_0)).unwrap(); // pc 0 (1B)
            emitter
                .emit_cond_branch(IFEQ, target, EMPTY_LOCALS)
                .unwrap(); // pc 1 (3B narrow -> target at 1 + 3 + pad_bytes)
            emitter.set_pending_line(15);
            emit_stack_neutral_bytes(&mut emitter, pad_bytes);
            emitter.place_label_with_frame(target, EMPTY_LOCALS);
            emitter.set_pending_line(20);
            emitter.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = emitter.finish(&sema_locals, EMPTY_LOCALS).unwrap();
            let frames = assembled.stack_map.expect("expected stack map").frames;
            if expect_widened {
                assert_eq!(assembled.code[1], IFNE);
                assert_eq!(
                    i16::from_be_bytes([assembled.code[2], assembled.code[3]]),
                    8
                );
                assert_eq!(assembled.code[4], GOTO_W);
                assert_eq!(
                    i32::from_be_bytes([
                        assembled.code[5],
                        assembled.code[6],
                        assembled.code[7],
                        assembled.code[8],
                    ]),
                    32_770
                );
                assert_eq!(frames.len(), 2);
                assert_eq!(frames[0].offset, 9);
                assert_eq!(frames[1].offset, 32_774);
                assert_eq!(assembled.line_numbers, vec![(0, 10), (9, 15), (32_774, 20)]);
            } else {
                assert_eq!(assembled.code[1], IFEQ);
                assert_eq!(
                    i16::from_be_bytes([assembled.code[2], assembled.code[3]]),
                    32_767
                );
                assert_eq!(frames.len(), 1);
                assert_eq!(frames[0].offset, 32_768);
                assert_eq!(assembled.line_numbers, vec![(0, 10), (4, 15), (32_768, 20)]);
            }
        }

        // Forward GOTO: +32_767 stays narrow; +32_768 widens to GOTO_W (+32_770) without fallthrough frames.
        for (pad_bytes, expect_widened) in [(32_764usize, false), (32_765usize, true)] {
            let mut emitter = Emitter::new();
            let target = emitter.new_label();
            emitter.set_pending_line(10);
            emitter.emit_goto(target).unwrap();
            emitter.set_pending_line(15);
            emit_stack_neutral_bytes(&mut emitter, pad_bytes);
            emitter.place_label_with_frame(target, EMPTY_LOCALS);
            emitter.set_pending_line(20);
            emitter.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = emitter.finish(&sema_locals, EMPTY_LOCALS).unwrap();
            let frames = assembled.stack_map.expect("expected stack map").frames;
            assert_eq!(frames.len(), 1);
            if expect_widened {
                assert_eq!(assembled.code[0], GOTO_W);
                assert_eq!(
                    i32::from_be_bytes([
                        assembled.code[1],
                        assembled.code[2],
                        assembled.code[3],
                        assembled.code[4],
                    ]),
                    32_770
                );
                assert_eq!(frames[0].offset, 32_770);
                assert_eq!(assembled.line_numbers, vec![(0, 10), (5, 15), (32_770, 20)]);
            } else {
                assert_eq!(assembled.code[0], GOTO);
                assert_eq!(
                    i16::from_be_bytes([assembled.code[1], assembled.code[2]]),
                    32_767
                );
                assert_eq!(frames[0].offset, 32_767);
                assert_eq!(assembled.line_numbers, vec![(0, 10), (3, 15), (32_767, 20)]);
            }
        }

        // Backward conditional: -32_768 stays narrow (0 fallthrough frames); -32_769 widens (-32_772 GOTO_W, 1 fallthrough).
        for (pad_bytes, expect_widened) in [(32_767usize, false), (32_768usize, true)] {
            let mut emitter = Emitter::new();
            let loop_head = emitter.new_label();
            emitter.place_label_with_frame(loop_head, EMPTY_LOCALS);
            emit_stack_neutral_bytes(&mut emitter, pad_bytes);
            emitter.emit(Instruction::Simple(ICONST_0)).unwrap(); // 1B -> branch at pad_bytes + 1
            let branch_pc = pad_bytes + 1;
            emitter
                .emit_cond_branch(IFEQ, loop_head, EMPTY_LOCALS)
                .unwrap();
            emitter.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = emitter.finish(&sema_locals, EMPTY_LOCALS).unwrap();
            let frames = assembled.stack_map.expect("expected stack map").frames;
            if expect_widened {
                assert_eq!(assembled.code[branch_pc], IFNE);
                assert_eq!(
                    i16::from_be_bytes([
                        assembled.code[branch_pc + 1],
                        assembled.code[branch_pc + 2],
                    ]),
                    8
                );
                assert_eq!(assembled.code[branch_pc + 3], GOTO_W);
                assert_eq!(
                    i32::from_be_bytes([
                        assembled.code[branch_pc + 4],
                        assembled.code[branch_pc + 5],
                        assembled.code[branch_pc + 6],
                        assembled.code[branch_pc + 7],
                    ]),
                    -32_772
                );
                assert_eq!(frames.len(), 2);
                assert_eq!(frames[0].offset, 0);
                assert_eq!(frames[1].offset, (branch_pc + 8) as u16);
            } else {
                assert_eq!(assembled.code[branch_pc], IFEQ);
                assert_eq!(
                    i16::from_be_bytes([
                        assembled.code[branch_pc + 1],
                        assembled.code[branch_pc + 2],
                    ]),
                    -32_768
                );
                assert_eq!(frames.len(), 1);
                assert_eq!(frames[0].offset, 0);
            }
        }

        // Backward GOTO: -32_768 stays narrow; -32_769 widens to GOTO_W (-32_769).
        for (pad_bytes, expect_widened) in [(32_768usize, false), (32_769usize, true)] {
            let mut emitter = Emitter::new();
            let loop_head = emitter.new_label();
            emitter.place_label_with_frame(loop_head, EMPTY_LOCALS);
            emit_stack_neutral_bytes(&mut emitter, pad_bytes);
            emitter.emit_goto(loop_head).unwrap();

            let assembled = emitter.finish(&sema_locals, EMPTY_LOCALS).unwrap();
            let frames = assembled.stack_map.expect("expected stack map").frames;
            assert_eq!(frames.len(), 1);
            assert_eq!(frames[0].offset, 0);
            if expect_widened {
                assert_eq!(assembled.code[pad_bytes], GOTO_W);
                assert_eq!(
                    i32::from_be_bytes([
                        assembled.code[pad_bytes + 1],
                        assembled.code[pad_bytes + 2],
                        assembled.code[pad_bytes + 3],
                        assembled.code[pad_bytes + 4],
                    ]),
                    -32_769
                );
            } else {
                assert_eq!(assembled.code[pad_bytes], GOTO);
                assert_eq!(
                    i16::from_be_bytes([
                        assembled.code[pad_bytes + 1],
                        assembled.code[pad_bytes + 2],
                    ]),
                    -32_768
                );
            }
        }
    }

    #[test]
    fn relax_branches_converges_on_cascading_forward_and_backward_branches() {
        let sema_locals = vec![vec![]];

        // Cascading forward: A at pc 1 (+32_767 narrow), B at pc 5 (+32_768 narrow).
        // The first relaxation pass widens B (+5), shifting label_a to +32_772;
        // the next pass widens A (+5).
        let mut fwd = Emitter::new();
        let label_a = fwd.new_label();
        let label_b = fwd.new_label();
        fwd.emit(Instruction::Simple(ICONST_0)).unwrap(); // pc 0
        fwd.emit_cond_branch(IFEQ, label_a, EMPTY_LOCALS).unwrap(); // pc 1
        fwd.emit(Instruction::Simple(ICONST_0)).unwrap(); // pc 4
        fwd.emit_cond_branch(IFEQ, label_b, EMPTY_LOCALS).unwrap(); // pc 5
        emit_stack_neutral_bytes(&mut fwd, 32_760); // pc 8..32_768
        fwd.place_label_with_frame(label_a, EMPTY_LOCALS); // narrow 32_768
        emit_stack_neutral_bytes(&mut fwd, 5); // narrow 32_768..32_773
        fwd.place_label_with_frame(label_b, EMPTY_LOCALS); // narrow 32_773
        fwd.emit(Instruction::Simple(RETURN)).unwrap();

        let assembled = fwd.finish(&sema_locals, EMPTY_LOCALS).unwrap();
        let code = &assembled.code;
        // A widened at pc 1 (IFNE +8; GOTO_W at pc 4 -> 32_778, offset +32_774).
        assert_eq!(code[1], IFNE);
        assert_eq!(i16::from_be_bytes([code[2], code[3]]), 8);
        assert_eq!(code[4], GOTO_W);
        assert_eq!(
            i32::from_be_bytes([code[5], code[6], code[7], code[8]]),
            32_774
        );
        // B widened at pc 10 (IFNE +8; GOTO_W at pc 13 -> 32_783, offset +32_770).
        assert_eq!(code[10], IFNE);
        assert_eq!(i16::from_be_bytes([code[11], code[12]]), 8);
        assert_eq!(code[13], GOTO_W);
        assert_eq!(
            i32::from_be_bytes([code[14], code[15], code[16], code[17]]),
            32_770
        );
        let frame_pcs: Vec<u16> = assembled
            .stack_map
            .expect("expected stack map")
            .frames
            .iter()
            .map(|f| f.offset)
            .collect();
        assert_eq!(frame_pcs, vec![9, 18, 32_778, 32_783]);

        // Cascading backward: B starts at exact -32_768 (narrow), intervening forward A widens (+5),
        // pushing B to -32_773 and forcing the next relaxation pass to widen B.
        let mut bwd = Emitter::new();
        let label_head = bwd.new_label();
        let label_far = bwd.new_label();
        bwd.place_label_with_frame(label_head, EMPTY_LOCALS); // pc 0
        bwd.emit(Instruction::Simple(ICONST_0)).unwrap(); // pc 0
        bwd.emit_cond_branch(IFEQ, label_far, EMPTY_LOCALS).unwrap(); // pc 1
        emit_stack_neutral_bytes(&mut bwd, 32_763); // pc 4..32_767
        bwd.emit(Instruction::Simple(ICONST_0)).unwrap(); // pc 32_767
        bwd.emit_cond_branch(IFEQ, label_head, EMPTY_LOCALS)
            .unwrap(); // narrow pc 32_768 (delta_0 = -32_768)
        bwd.place_label_with_frame(label_far, EMPTY_LOCALS); // narrow pc 32_771 (delta_0(A) = +32_770)
        bwd.emit(Instruction::Simple(RETURN)).unwrap();

        let assembled = bwd.finish(&sema_locals, EMPTY_LOCALS).unwrap();
        let code = &assembled.code;
        // A widened at pc 1 (+5), B widened at pc 32_773 (+5): label_far moves to 32_781.
        // A's GOTO_W at pc 4 has offset 32_781 - 4 = +32_777.
        assert_eq!(code[1], IFNE);
        assert_eq!(code[4], GOTO_W);
        assert_eq!(
            i32::from_be_bytes([code[5], code[6], code[7], code[8]]),
            32_777
        );
        // B widened at pc 32_773: GOTO_W at pc 32_776 has offset 0 - 32_776 = -32_776.
        assert_eq!(code[32_773], IFNE);
        assert_eq!(code[32_776], GOTO_W);
        assert_eq!(
            i32::from_be_bytes([code[32_777], code[32_778], code[32_779], code[32_780]]),
            -32_776
        );
        let frame_pcs: Vec<u16> = assembled
            .stack_map
            .expect("expected stack map")
            .frames
            .iter()
            .map(|f| f.offset)
            .collect();
        assert_eq!(frame_pcs, vec![0, 9, 32_781]);
    }

    #[test]
    fn localized_widening_emits_fallthrough_only_for_widened_branches_and_merges_collisions() {
        // Symmetric meet test: colliding [Long, Integer] fallthrough with [Double, Integer]
        // referenced label produces [Top, Top, Integer] (distinct from both inputs), while
        // narrow sibling conditionals emit zero fallthrough frames and an unreferenced label
        // at the same PC or at end of code is dropped cleanly.
        let sema_locals = vec![
            vec![],
            vec![FrameLocal::Long, FrameLocal::Integer],
            vec![FrameLocal::Double, FrameLocal::Integer],
        ];
        let long_int = FrameLocalsId::for_test(1);
        let double_int = FrameLocalsId::for_test(2);

        let mut emitter = Emitter::new();
        let long_target = emitter.new_label();
        let colliding_ref = emitter.new_label();
        let colliding_unref = emitter.new_label();
        let end_unref = emitter.new_label();
        let short_target = emitter.new_label();

        // Jump to colliding_ref so it is referenced.
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter
            .emit_cond_branch(IFEQ, colliding_ref, EMPTY_LOCALS)
            .unwrap();
        // Widened conditional branch with [Long, Integer] fallthrough.
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter
            .emit_cond_branch(IFEQ, long_target, long_int)
            .unwrap();
        // Immediately place colliding_ref ([Double, Integer]) AND colliding_unref (incompatible stack).
        emitter.place_label_with_frame(colliding_ref, double_int);
        let snap = emitter.stack_snapshot();
        emitter
            .stack
            .push(StackValue::Primitive(StackTy::Float))
            .unwrap();
        emitter.place_label_with_frame(colliding_unref, EMPTY_LOCALS);
        emitter.restore_stack(snap);
        emit_stack_neutral_bytes(&mut emitter, 32_770);
        emitter.place_label_with_frame(long_target, EMPTY_LOCALS);
        // Narrow sibling conditional after the long arm.
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter
            .emit_cond_branch(IFEQ, short_target, EMPTY_LOCALS)
            .unwrap();
        emit_stack_neutral_bytes(&mut emitter, 6);
        emitter.place_label_with_frame(short_target, EMPTY_LOCALS);
        emitter.emit(Instruction::Simple(RETURN)).unwrap();
        emitter.place_label_with_frame(end_unref, EMPTY_LOCALS);

        let assembled = emitter.finish(&sema_locals, EMPTY_LOCALS).unwrap();
        let smt = assembled.stack_map.expect("expected stack map");
        // Frames: colliding_ref/widened fallthrough (pc 13), long_target, short_target -> 3 frames total.
        // Zero fallthrough frame for the two narrow conditionals; end_unref dropped.
        assert_eq!(smt.frames.len(), 3);
        assert_eq!(smt.frames[0].offset, 13);
        assert!(smt.frames[0].stack.is_empty());
        assert_eq!(
            smt.locals_table[smt.frames[0].locals.0],
            vec![
                VerificationType::Top,
                VerificationType::Top,
                VerificationType::Integer,
            ]
        );
    }

    #[test]
    fn relax_branches_enforces_exact_code_length_cliff_before_and_after_widening() {
        let sema_locals = vec![vec![]];

        // Straight-line exact 65_535 succeeds; 65_536 fails with exact len.
        let mut ok_narrow = Emitter::new();
        emit_stack_neutral_bytes(&mut ok_narrow, 65_534);
        ok_narrow.emit(Instruction::Simple(RETURN)).unwrap();
        let assembled = ok_narrow.finish_straight_line().unwrap();
        assert_eq!(assembled.code.len(), 65_535);

        let mut over_narrow = Emitter::new();
        emit_stack_neutral_bytes(&mut over_narrow, 65_535);
        over_narrow.emit(Instruction::Simple(RETURN)).unwrap();
        assert_eq!(
            over_narrow.finish_straight_line().err(),
            Some(ClassfileError::CodeTooLarge { len: 65_536 })
        );

        // Multi-instruction overflow reports the full accumulated byte length, not an early loop stop.
        let mut over_multi = Emitter::new();
        emit_stack_neutral_bytes(&mut over_multi, 65_541);
        over_multi.emit(Instruction::Simple(RETURN)).unwrap();
        assert_eq!(
            over_multi.finish_straight_line().err(),
            Some(ClassfileError::CodeTooLarge { len: 65_542 })
        );

        // Post-widening exact 65_535 (narrow 65_530 + 5) succeeds.
        let mut ok_widened = Emitter::new();
        let target_ok = ok_widened.new_label();
        ok_widened.emit(Instruction::Simple(ICONST_0)).unwrap(); // 1B
        ok_widened
            .emit_cond_branch(IFEQ, target_ok, EMPTY_LOCALS)
            .unwrap(); // 3B -> 8B (+5)
        emit_stack_neutral_bytes(&mut ok_widened, 65_525); // 1 + 3 + 65_525 + 1 = 65_530 narrow
        ok_widened.place_label_with_frame(target_ok, EMPTY_LOCALS);
        ok_widened.emit(Instruction::Simple(RETURN)).unwrap();
        let assembled = ok_widened.finish(&sema_locals, EMPTY_LOCALS).unwrap();
        assert_eq!(assembled.code.len(), 65_535);
        let ok_widened_pcs: Vec<u16> = assembled
            .stack_map
            .expect("expected stack map")
            .frames
            .iter()
            .map(|f| f.offset)
            .collect();
        assert_eq!(ok_widened_pcs, vec![9, 65_534]);

        // Post-widening exact 65_536 (narrow 65_531 + 5) fails with exact len 65_536.
        let mut over_widened = Emitter::new();
        let target_over = over_widened.new_label();
        over_widened.emit(Instruction::Simple(ICONST_0)).unwrap(); // 1B
        over_widened
            .emit_cond_branch(IFEQ, target_over, EMPTY_LOCALS)
            .unwrap(); // 3B -> 8B (+5)
        emit_stack_neutral_bytes(&mut over_widened, 65_526); // 1 + 3 + 65_526 + 1 = 65_531 narrow
        over_widened.place_label_with_frame(target_over, EMPTY_LOCALS);
        over_widened.emit(Instruction::Simple(RETURN)).unwrap();
        assert_eq!(
            over_widened.finish(&sema_locals, EMPTY_LOCALS).err(),
            Some(ClassfileError::CodeTooLarge { len: 65_536 })
        );
    }

    #[test]
    #[should_panic(expected = "assembled method must contain at least one instruction")]
    fn empty_emitter_finish_panics() {
        let _ = Emitter::new().finish_straight_line();
    }

    #[test]
    #[should_panic(expected = "conditional branch cannot be the final instruction")]
    fn trailing_conditional_branch_panics() {
        let sema_locals = vec![vec![]];
        let mut emitter = Emitter::new();
        let target = emitter.new_label();
        emitter.place_label_with_frame(target, EMPTY_LOCALS);
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter
            .emit_cond_branch(IFEQ, target, EMPTY_LOCALS)
            .unwrap();
        let _ = emitter.finish(&sema_locals, EMPTY_LOCALS);
    }

    #[test]
    #[should_panic(expected = "branch target cannot land at end of code")]
    fn referenced_end_label_panics_before_code_too_large() {
        let sema_locals = vec![vec![]];
        let mut emitter = Emitter::new();
        let end = emitter.new_label();
        emitter.emit_goto(end).unwrap();
        // Oversized body (> 65_535 bytes) proves upfront invariant panic takes precedence over CodeTooLarge.
        emit_stack_neutral_bytes(&mut emitter, 66_000);
        emitter.place_label_with_frame(end, EMPTY_LOCALS);
        let _ = emitter.finish(&sema_locals, EMPTY_LOCALS);
    }

    #[test]
    #[should_panic(expected = "expected conditional branch opcode")]
    fn emit_cond_branch_rejects_goto() {
        let mut emitter = Emitter::new();
        let target = emitter.new_label();
        let _ = emitter.emit_cond_branch(GOTO, target, EMPTY_LOCALS);
    }

    #[test]
    fn dup_and_dup2_preserve_types_hit_exact_ceilings_and_overflow_atomically() {
        // DUP preserves Float and Reference; DUP2 preserves Double.
        let mut typed = Emitter::new();
        let receiver = StackValue::Reference(Cow::Borrowed("java/io/PrintStream"));
        typed.emit(Instruction::Simple(FCONST_0)).unwrap();
        typed.emit(Instruction::Simple(DUP)).unwrap();
        typed
            .emit(Emission::field(GETSTATIC, 1, receiver.clone()))
            .unwrap();
        typed.emit(Instruction::Simple(DUP)).unwrap();
        typed.emit(Instruction::Simple(DCONST_0)).unwrap();
        typed.emit(Instruction::Simple(DUP2)).unwrap();
        assert_eq!(
            typed.stack.iter().cloned().collect::<Vec<_>>(),
            vec![
                StackValue::Primitive(StackTy::Float),
                StackValue::Primitive(StackTy::Float),
                receiver.clone(),
                receiver,
                StackValue::Primitive(StackTy::Double),
                StackValue::Primitive(StackTy::Double),
            ]
        );
        assert_eq!(typed.stack.words, 8);
        assert_eq!(typed.max_stack, 8);

        // Exact ceiling success: DUP 65534 -> 65535 and DUP2 65533 -> 65535.
        let mut dup_ok = fill_emitter_words(65_533);
        dup_ok.emit(Instruction::Simple(ICONST_0)).unwrap();
        dup_ok.emit(Instruction::Simple(DUP)).unwrap();
        assert_eq!(dup_ok.stack.words, u16::MAX);
        assert_eq!(dup_ok.max_stack, u16::MAX);

        let mut dup2_ok = fill_emitter_words(65_531);
        dup2_ok.emit(Instruction::Simple(LCONST_0)).unwrap();
        dup2_ok.emit(Instruction::Simple(DUP2)).unwrap();
        assert_eq!(dup2_ok.stack.words, u16::MAX);
        assert_eq!(dup2_ok.max_stack, u16::MAX);

        // Atomic MaxStackOverflow for DUP at 65535, DUP2 at 65534 (Long), and DUP2 at 65535 (Double).
        for (prefix_words, top_op, start_words, dup_op) in [
            (65_534u16, ICONST_0, 65_535u16, DUP),
            (65_532, LCONST_0, 65_534, DUP2),
            (65_533, DCONST_0, 65_535, DUP2),
        ] {
            let mut em = fill_emitter_words(prefix_words);
            em.emit(Instruction::Simple(top_op)).unwrap();
            assert_eq!(em.stack.words, start_words);
            em.set_pending_line(42);
            let before_insns = em.instructions.len();
            let before_lines = em.line_events.len();
            let before_max = em.max_stack;
            let before_stack: Vec<_> = em.stack.iter().cloned().collect();
            assert_eq!(
                em.emit(Instruction::Simple(dup_op)),
                Err(CodegenError::MaxStackOverflow)
            );
            assert_eq!(em.instructions.len(), before_insns);
            assert_eq!(em.line_events.len(), before_lines);
            assert_eq!(em.pending_line, Some(42));
            assert_eq!(em.max_stack, before_max);
            assert_eq!(em.stack.words, start_words);
            assert_eq!(em.stack.iter().cloned().collect::<Vec<_>>(), before_stack);
        }
    }

    #[test]
    #[should_panic(expected = "operand-stack underflow")]
    fn dup_panics_on_empty_stack() {
        let mut emitter = Emitter::new();
        let _ = emitter.emit(Instruction::Simple(DUP));
    }

    #[test]
    #[should_panic(expected = "operand-stack underflow")]
    fn dup2_panics_on_empty_stack() {
        let mut emitter = Emitter::new();
        let _ = emitter.emit(Instruction::Simple(DUP2));
    }

    #[test]
    #[should_panic(expected = "dup requires a category-1 value")]
    fn dup_wrong_width_panics_before_overflow_at_65535() {
        let mut emitter = fill_emitter_words(65_533);
        emitter.emit(Instruction::Simple(LCONST_0)).unwrap();
        let _ = emitter.emit(Instruction::Simple(DUP));
    }

    #[test]
    #[should_panic(expected = "dup2 requires a category-2 value")]
    fn dup2_wrong_width_panics_before_overflow_at_65534() {
        let mut emitter = fill_emitter_words(65_533);
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        let _ = emitter.emit(Instruction::Simple(DUP2));
    }

    #[test]
    #[should_panic(expected = "dup2 requires a category-2 value")]
    fn dup2_wrong_width_panics_before_overflow_at_65535() {
        let mut emitter = fill_emitter_words(65_534);
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        let _ = emitter.emit(Instruction::Simple(DUP2));
    }
}
