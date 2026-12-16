use crate::classfile::{LocalsId, StackFrame, StackMapTable, VerificationType};
use crate::fxhash::FxHashMap;
use crate::sema::{FrameLocal, FrameLocalsId};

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
    position: CodePosition,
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
    pub(super) stack_map: Option<StackMapTable>,
    pub(super) max_stack: u16,
}

/// Symbolic per-method bytecode state. This is the single path for instruction
/// recording, pending-line consumption, and stack accounting; `finish` owns
/// narrow/fat branch-mode selection, final layout, frame resolution, and encoding.
pub(super) struct Emitter {
    instructions: Vec<Instruction>,
    labels: Vec<LabelBinding>,
    line_events: Vec<LineEvent>,
    label_frames: Vec<LabelFrameReq>,
    fat_fallthrough_frames: Vec<FallthroughFrameReq>,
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
            fat_fallthrough_frames: Vec::new(),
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

    pub(super) fn emit_branch(
        &mut self,
        opcode: u8,
        target: Label,
        fallthrough_locals: FrameLocalsId,
    ) -> InstructionAnchor {
        let anchor = self.emit(Instruction::Branch { opcode, target });
        if is_cond_branch_opcode(opcode) {
            self.fat_fallthrough_frames.push(FallthroughFrameReq {
                position: CodePosition(anchor.0 + 1),
                locals: fallthrough_locals,
                stack: self.optional_stack_snapshot(),
            });
        }
        anchor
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

    pub(super) fn set_pending_line(&mut self, line: Option<u16>) {
        self.pending_line = line;
    }

    fn optional_stack_snapshot(&self) -> Option<StackSnapshot> {
        (!self.stack.is_empty()).then(|| self.stack.snapshot())
    }

    fn label_position(&self, label: Label) -> CodePosition {
        self.labels[label.0]
            .position
            .unwrap_or_else(|| panic!("unplaced branch label {}", label.0))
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
        for &instruction in &self.instructions {
            pcs.push(pc);
            pc = pc
                .checked_add(Self::encoded_len(instruction, mode) as u32)
                .expect("method code length overflow");
        }
        pcs.push(pc);
        pcs
    }

    fn narrow_branch_overflows(&self, pcs: &[u32]) -> bool {
        self.instructions
            .iter()
            .enumerate()
            .any(|(index, &instruction)| {
                let Instruction::Branch { target, .. } = instruction else {
                    return false;
                };
                let target_pc = pcs[self.label_position(target).0] as i64;
                let branch_pc = pcs[index] as i64;
                i16::try_from(target_pc - branch_pc).is_err()
            })
    }

    /// Select narrow 16-bit branch layout when every branch fits in `i16`;
    /// otherwise emit the method in global fat mode (`goto_w` and inverted
    /// conditional + `goto_w`).
    fn select_branch_mode(&self) -> (BranchMode, Vec<u32>) {
        let narrow_pcs = self.layout(BranchMode::Narrow);
        if !self.narrow_branch_overflows(&narrow_pcs) {
            return (BranchMode::Narrow, narrow_pcs);
        }
        (BranchMode::Fat, self.layout(BranchMode::Fat))
    }

    fn resolve_lines(&self, pcs: &[u32]) -> Vec<(u16, u16)> {
        self.line_events
            .iter()
            .map(|event| (pcs[event.instruction.0] as u16, event.line))
            .collect()
    }

    fn resolve_frames(
        &self,
        pcs: &[u32],
        mode: BranchMode,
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
            pc: u32,
            locals: FrameLocalsId,
            stack: Option<&'a StackSnapshot>,
        }

        let capacity = self.label_frames.len()
            + if mode == BranchMode::Fat {
                self.fat_fallthrough_frames.len()
            } else {
                0
            };
        let mut active = Vec::with_capacity(capacity);
        for req in &self.label_frames {
            if referenced_labels[req.label.0] {
                active.push(ActiveFrame {
                    pc: pcs[self.label_position(req.label).0],
                    locals: req.locals,
                    stack: req.stack.as_ref(),
                });
            }
        }
        if mode == BranchMode::Fat {
            for req in &self.fat_fallthrough_frames {
                active.push(ActiveFrame {
                    pc: pcs[req.position.0],
                    locals: req.locals,
                    stack: req.stack.as_ref(),
                });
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
            let offset = u16::try_from(entry.pc).expect("stack-map offset exceeds u16");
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

    fn encode(&self, pcs: &[u32], mode: BranchMode) -> Vec<u8> {
        let mut code = Vec::with_capacity(*pcs.last().unwrap() as usize);
        for (index, &instruction) in self.instructions.iter().enumerate() {
            debug_assert_eq!(code.len(), pcs[index] as usize);
            let before = code.len();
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
                    let target_pc = pcs[self.label_position(target).0] as i64;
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
            debug_assert_eq!(code.len() - before, Self::encoded_len(instruction, mode));
        }
        debug_assert_eq!(code.len(), *pcs.last().unwrap() as usize);
        code
    }

    pub(super) fn finish_straight_line(self) -> AssembledCode {
        assert!(
            self.labels.is_empty()
                && self.label_frames.is_empty()
                && self.fat_fallthrough_frames.is_empty(),
            "straight-line method emitted control-flow labels or branches"
        );
        self.finish_with_frames(None)
    }

    pub(super) fn finish(
        self,
        sema_locals: &[Vec<FrameLocal>],
        entry_locals_id: FrameLocalsId,
    ) -> AssembledCode {
        self.finish_with_frames(Some((sema_locals, entry_locals_id)))
    }

    fn finish_with_frames(
        self,
        stack_map_locals: Option<(&[Vec<FrameLocal>], FrameLocalsId)>,
    ) -> AssembledCode {
        self.assert_stack_empty();
        debug_assert!(
            self.labels.iter().all(|binding| binding.position.is_some()),
            "allocated branch label was never placed"
        );
        let (mode, pcs) = self.select_branch_mode();
        assert!(
            *pcs.last().unwrap() <= u16::MAX as u32,
            "method code exceeds JVM Code attribute limit"
        );
        let line_numbers = self.resolve_lines(&pcs);
        let stack_map = stack_map_locals.and_then(|(sema_locals, entry_locals_id)| {
            self.resolve_frames(&pcs, mode, sema_locals, entry_locals_id)
        });
        let code = self.encode(&pcs, mode);
        AssembledCode {
            code,
            line_numbers,
            stack_map,
            max_stack: self.max_stack,
        }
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
        FCONST_0, GETSTATIC, ICONST_0, ICONST_1, IFEQ, INVOKEVIRTUAL, ISTORE, LCONST_0, LSHL,
        RETURN,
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
        let target = emitter.new_label();
        emitter.place_label_with_frame(target, FrameLocalsId::EMPTY);

        assert_eq!(emitter.stack.words, 2);
        assert_eq!(emitter.max_stack, 3);
        let stack = verification_stack(&emitter.label_frames[0].stack.as_ref().unwrap().stack);
        assert_eq!(stack, vec![VerificationType::Double]);
    }

    #[test]
    fn frame_requests_snapshot_restored_stack_state() {
        let receiver = StackValue::Reference(Cow::Borrowed("java/io/PrintStream"));
        let mut emitter = Emitter::new();
        emitter.emit(Emission::field(GETSTATIC, 1, receiver));
        let base = emitter.stack_snapshot();
        emitter.emit(Instruction::Simple(ICONST_1));
        emitter.restore_stack(base);
        let target = emitter.new_label();
        emitter.place_label_with_frame(target, FrameLocalsId::EMPTY);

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
        emitter.emit(Instruction::Simple(ICONST_0));
        emitter.emit_branch(IFEQ, referenced, int_locals);
        // Place the unreferenced label with both fewer locals and a non-empty stack
        // at the same PC as the referenced label; label-bound filtering must drop it.
        emitter.place_label_with_frame(referenced, int_locals);
        let after_ref = emitter.stack_snapshot();
        emitter.stack.push(
            StackValue::Primitive(StackTy::Int),
            InstructionAnchor(emitter.instructions.len()),
        );
        emitter.place_label_with_frame(unreferenced, FrameLocalsId::EMPTY);
        emitter.restore_stack(after_ref);
        emitter.emit(Instruction::Simple(RETURN));

        let assembled = emitter.finish(&sema_locals, FrameLocalsId::EMPTY);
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
