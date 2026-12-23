use std::rc::Rc;

use crate::ast::{ClassTable, ClassType, PrimitiveType};
use crate::classfile::{
    ClassfileError, LocalsId, StackFrame, StackId, StackMapTable, VerificationType,
};
use crate::fxhash::FxHashMap;
use crate::library::JAVA_LANG_OBJECT;
use crate::sema::{FrameLocal, FrameLocalsId};

use super::CodegenError;
use super::instruction::{
    CodePosition, Emission, EmissionTransfer, GOTO, GOTO_W, IINC, INVOKEDYNAMIC, INVOKEINTERFACE,
    Instruction, InstructionAnchor, LOOKUPSWITCH, Label, LookupSwitchId, MULTIANEWARRAY, NEWARRAY,
    StackEffect, TABLESWITCH, TableSwitchId, WIDE, is_cond_branch_opcode, negate_conditional,
};
use super::stack::{StackArrayType, StackTy, StackValue};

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
    stack: StackId,
}

struct FallthroughFrameReq {
    branch: InstructionAnchor,
    locals: FrameLocalsId,
    stack: StackId,
}

#[derive(Clone)]
pub(super) struct StackSnapshot {
    stack: OperandStack,
}

#[derive(Clone, PartialEq, Eq, Hash)]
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

    fn value_at(&self, depth: usize, anchor: InstructionAnchor) -> &StackValue {
        self.peek_from_top(depth)
            .unwrap_or_else(|| panic!("operand-stack underflow at instruction {}", anchor.0))
    }

    fn check_pop(
        &self,
        depth: usize,
        expected: &StackValue,
        classes: &ClassTable<'_>,
        anchor: InstructionAnchor,
    ) {
        let actual = self.value_at(depth, anchor);
        assert!(
            actual.is_assignable_to(expected, classes),
            "operand-stack type mismatch at instruction {}: expected {expected:?}, got {actual:?}",
            anchor.0
        );
    }

    fn check_primitive(&self, depth: usize, expected: StackTy, anchor: InstructionAnchor) {
        let expected = StackValue::Primitive(expected);
        let actual = self.value_at(depth, anchor);
        assert!(
            *actual == expected,
            "operand-stack type mismatch at instruction {}: expected {expected:?}, got {actual:?}",
            anchor.0
        );
    }

    /// Require an initialized reference or `null` at `depth`.
    fn check_ref(&self, depth: usize, anchor: InstructionAnchor) {
        let actual = self.value_at(depth, anchor);
        assert!(
            actual.is_typed_reference() || *actual == StackValue::Null,
            "operand-stack type mismatch at instruction {}: expected reference or null, got {actual:?}",
            anchor.0
        );
    }

    /// Require an array or `null` at `depth`, returning the array's type.
    fn check_array(&self, depth: usize, anchor: InstructionAnchor) -> Option<StackArrayType> {
        match self.peek_from_top(depth) {
            Some(StackValue::Array(array)) => Some(*array),
            Some(StackValue::Null) => None,
            other => panic!(
                "operand-stack type mismatch at instruction {}: expected array or null, got {other:?}",
                anchor.0
            ),
        }
    }

    /// Require `null` or a one-dimensional primitive array that the element
    /// instructions for `element` accept.
    fn check_primitive_array(
        &self,
        depth: usize,
        element: PrimitiveType,
        anchor: InstructionAnchor,
    ) {
        if let Some(array) = self.check_array(depth, anchor) {
            let component = array.primitive_component();
            assert!(
                component == Some(element)
                    || (element == PrimitiveType::Byte
                        && component == Some(PrimitiveType::Boolean)),
                "operand-stack type mismatch at instruction {}: expected {element:?} array, got {array:?}",
                anchor.0
            );
        }
    }

    /// Require `null` or an array whose elements are references.
    fn check_reference_array(
        &self,
        depth: usize,
        anchor: InstructionAnchor,
    ) -> Option<StackArrayType> {
        let array = self.check_array(depth, anchor)?;
        assert!(
            array.primitive_component().is_none(),
            "operand-stack type mismatch at instruction {}: expected reference array, got {array:?}",
            anchor.0
        );
        Some(array)
    }

    /// Duplicate the top value below the `under` single-word values under it.
    fn dup_below(
        &mut self,
        op_name: &str,
        top_width: u16,
        under: usize,
        anchor: InstructionAnchor,
    ) -> Result<(), CodegenError> {
        let has_width = |depth, width| {
            self.peek_from_top(depth)
                .is_some_and(|value: &StackValue| value.width() == width)
        };
        assert!(
            has_width(0, top_width) && (1..=under).all(|depth| has_width(depth, 1)),
            "{op_name} operand widths mismatch at instruction {}",
            anchor.0
        );
        self.check_depth(0, top_width)?;
        let top = self.pop_raw(anchor);
        let mut passed = [StackValue::Null; 2];
        for slot in &mut passed[..under] {
            *slot = self.pop_raw(anchor);
        }
        self.push(top)?;
        for &value in passed[..under].iter().rev() {
            self.push(value)?;
        }
        self.push(top)
    }

    /// Pop `value` and the object of `owner` below it. A constructor of `this_class` may
    /// store into a field that this class declares before `this` is initialized.
    fn put_field(
        &mut self,
        this_class: ClassType,
        owner: ClassType,
        value: &StackValue,
        classes: &ClassTable<'_>,
        anchor: InstructionAnchor,
    ) {
        self.pop(value, classes, anchor);
        let object = self.pop_raw(anchor);
        assert!(
            object == StackValue::UninitializedThis && owner == this_class
                || object.is_assignable_to(&StackValue::Class(owner), classes),
            "field of {owner:?} stored into {object:?} at instruction {}",
            anchor.0
        );
    }

    /// Pop `parameters` and the uninitialized object below them, then replace every
    /// remaining copy of that object. A constructor of `class` initializes an object of
    /// this class, or `this` in a constructor of `this_class`.
    fn construct(
        &mut self,
        this_class: ClassType,
        class: ClassType,
        parameters: &[StackValue],
        classes: &ClassTable<'_>,
        anchor: InstructionAnchor,
    ) {
        for parameter in parameters.iter().rev() {
            self.pop(parameter, classes, anchor);
        }
        let object = self.pop_raw(anchor);
        let (is_constructible, constructed) = match object {
            StackValue::Uninitialized { class: created, .. } => (created == class, created),
            StackValue::UninitializedThis => {
                let superclass = match this_class {
                    ClassType::Source(this_class) => classes.superclass(this_class),
                    _ => ClassType::Object,
                };
                (class == this_class || class == superclass, this_class)
            }
            _ => (false, class),
        };
        assert!(
            is_constructible,
            "constructor of {class:?} called on {object:?} at instruction {}",
            anchor.0
        );
        for value in self
            .first
            .iter_mut()
            .chain(self.second.iter_mut())
            .chain(self.overflow.iter_mut())
        {
            if *value == object {
                *value = StackValue::Class(constructed);
            }
        }
    }

    fn create_array(
        &mut self,
        dimensions: u8,
        result: StackArrayType,
        anchor: InstructionAnchor,
    ) -> Result<(), CodegenError> {
        for depth in 0..usize::from(dimensions) {
            self.check_primitive(depth, StackTy::Int, anchor);
        }
        for _ in 0..dimensions {
            self.pop_raw(anchor);
        }
        self.push(StackValue::Array(result))
    }

    fn apply_checkcast(
        &mut self,
        target: StackValue,
        anchor: InstructionAnchor,
    ) -> Result<(), CodegenError> {
        self.pop_ref(anchor);
        self.push(target)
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

    fn pop_raw(&mut self, anchor: InstructionAnchor) -> StackValue {
        let actual = self
            .overflow
            .pop()
            .or_else(|| self.second.take())
            .or_else(|| self.first.take())
            .unwrap_or_else(|| panic!("operand-stack underflow at instruction {}", anchor.0));
        self.words = self
            .words
            .checked_sub(actual.width())
            .expect("operand-stack word count underflow");
        actual
    }

    fn pop(&mut self, expected: &StackValue, classes: &ClassTable<'_>, anchor: InstructionAnchor) {
        self.check_pop(0, expected, classes, anchor);
        self.pop_raw(anchor);
    }

    fn pop_primitive(&mut self, expected: StackTy, anchor: InstructionAnchor) {
        self.check_primitive(0, expected, anchor);
        self.pop_raw(anchor);
    }

    fn pop_ref(&mut self, anchor: InstructionAnchor) {
        self.check_ref(0, anchor);
        self.pop_raw(anchor);
    }

    fn widen_top(&mut self, target: StackValue, classes: &ClassTable<'_>) {
        let top = self
            .overflow
            .last_mut()
            .or(self.second.as_mut())
            .or(self.first.as_mut())
            .expect("operand-stack underflow when widening stack top");
        assert!(
            top.is_assignable_to(&target, classes) && top.width() == target.width(),
            "cannot widen operand-stack top {top:?} to {target:?}"
        );
        *top = target;
    }

    fn apply(
        &mut self,
        effect: StackEffect,
        anchor: InstructionAnchor,
    ) -> Result<(), CodegenError> {
        match effect {
            StackEffect::None => Ok(()),
            StackEffect::Push(ty) => self.push(StackValue::Primitive(ty)),
            StackEffect::PushNull => self.push(StackValue::Null),
            StackEffect::Pop(ty) => {
                self.pop_primitive(ty, anchor);
                Ok(())
            }
            StackEffect::PopRef => {
                self.pop_ref(anchor);
                Ok(())
            }
            StackEffect::PopTwoRefs => {
                self.pop_ref(anchor);
                self.pop_ref(anchor);
                Ok(())
            }
            StackEffect::Pop1 | StackEffect::Pop2 => {
                let (expected_width, op_name) = match effect {
                    StackEffect::Pop1 => (1, "pop"),
                    StackEffect::Pop2 => (2, "pop2"),
                    _ => unreachable!(),
                };
                let actual = self.pop_raw(anchor);
                assert_eq!(
                    actual.width(),
                    expected_width,
                    "{op_name} requires a category-{expected_width} value at instruction {}",
                    anchor.0
                );
                // An assignment to a static field through `this` discards `this`.
                assert!(
                    !matches!(actual, StackValue::Uninitialized { .. }),
                    "{op_name} discards a created object before its constructor call at instruction {}",
                    anchor.0
                );
                Ok(())
            }
            StackEffect::Dup => {
                let top = self.value_at(0, anchor);
                assert_eq!(
                    top.width(),
                    1,
                    "dup requires a category-1 value at instruction {}",
                    anchor.0
                );
                let copy = *top;
                self.push(copy)
            }
            StackEffect::Dup2 => {
                let top = self.value_at(0, anchor);
                if top.width() == 2 {
                    let copy = *top;
                    return self.push(copy);
                }
                let second = self
                    .peek_from_top(1)
                    .filter(|second| second.width() == 1)
                    .unwrap_or_else(|| {
                        panic!(
                            "dup2 requires one category-2 or two category-1 values at instruction {}",
                            anchor.0
                        )
                    });
                let (second, top) = (*second, *top);
                self.check_depth(0, 2)?;
                self.push(second)?;
                self.push(top)
            }
            StackEffect::DupX1 => self.dup_below("dup_x1", 1, 1, anchor),
            StackEffect::DupX2 => self.dup_below("dup_x2", 1, 2, anchor),
            StackEffect::Dup2X1 => self.dup_below("dup2_x1", 2, 1, anchor),
            StackEffect::Dup2X2 => self.dup_below("dup2_x2", 2, 2, anchor),
            StackEffect::NewPrimitiveArray(code) => {
                self.pop_primitive(StackTy::Int, anchor);
                self.push(code.array_value())
            }
            StackEffect::ArrayLength => {
                self.check_array(0, anchor);
                self.pop_raw(anchor);
                self.push(StackValue::Primitive(StackTy::Int))
            }
            StackEffect::PrimitiveArrayLoad(element) => {
                self.check_primitive(0, StackTy::Int, anchor);
                self.check_primitive_array(1, element, anchor);
                self.pop_raw(anchor);
                self.pop_raw(anchor);
                self.push(StackValue::Primitive(element.stack()))
            }
            StackEffect::PrimitiveArrayStore(element) => {
                self.check_primitive(0, element.stack(), anchor);
                self.check_primitive(1, StackTy::Int, anchor);
                self.check_primitive_array(2, element, anchor);
                self.pop_raw(anchor);
                self.pop_raw(anchor);
                self.pop_raw(anchor);
                Ok(())
            }
            StackEffect::ReferenceArrayLoad => {
                self.check_primitive(0, StackTy::Int, anchor);
                let array = self.check_reference_array(1, anchor);
                self.pop_raw(anchor);
                self.pop_raw(anchor);
                self.push(array.map_or(StackValue::Null, StackArrayType::component))
            }
            StackEffect::ReferenceArrayStore => {
                self.check_ref(0, anchor);
                self.check_primitive(1, StackTy::Int, anchor);
                self.check_reference_array(2, anchor);
                self.pop_raw(anchor);
                self.pop_raw(anchor);
                self.pop_raw(anchor);
                Ok(())
            }
            StackEffect::Unary { input, output } => {
                let input_value = StackValue::Primitive(input);
                let output_value = StackValue::Primitive(output);
                self.check_primitive(0, input, anchor);
                self.check_depth(input_value.width(), output_value.width())?;
                self.pop_primitive(input, anchor);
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
            StackEffect::ReturnValue(ty) => {
                self.pop_primitive(ty, anchor);
                assert!(
                    self.is_empty(),
                    "value return with non-empty operand stack at instruction {}",
                    anchor.0
                );
                Ok(())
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
        receiver: Option<&StackValue>,
        parameters: &[StackValue],
        result: Option<StackValue>,
        classes: &ClassTable<'_>,
        anchor: InstructionAnchor,
    ) -> Result<(), CodegenError> {
        let mut pop_words = 0u16;
        for (depth, param) in parameters.iter().rev().enumerate() {
            self.check_pop(depth, param, classes, anchor);
            pop_words = pop_words
                .checked_add(param.width())
                .expect("invocation popped words overflow");
        }
        if let Some(receiver) = receiver {
            self.check_pop(parameters.len(), receiver, classes, anchor);
            pop_words = pop_words
                .checked_add(receiver.width())
                .expect("invocation popped words overflow");
        }
        let push_words = result.as_ref().map_or(0, StackValue::width);
        self.check_depth(pop_words, push_words)?;
        for param in parameters.iter().rev() {
            self.pop(param, classes, anchor);
        }
        if let Some(receiver) = receiver {
            self.pop(receiver, classes, anchor);
        }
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

struct TableSwitchData {
    low: i32,
    high: i32,
    default: Label,
    targets: Vec<Label>,
}

struct LookupSwitchData {
    default: Label,
    entries: Vec<(i32, Label)>,
}

/// Symbolic per-method bytecode state. This is the single path for instruction
/// recording, pending-line consumption, and stack accounting; `finish` owns
/// per-branch relaxation, final layout, frame resolution, and encoding.
pub(super) struct Emitter<'c> {
    classes: &'c ClassTable<'c>,
    /// The class that declares the method.
    this_class: ClassType,
    instructions: Vec<Instruction>,
    labels: Vec<LabelBinding>,
    table_switches: Vec<TableSwitchData>,
    lookup_switches: Vec<LookupSwitchData>,
    line_events: Vec<LineEvent>,
    label_frames: Vec<LabelFrameReq>,
    fallthrough_frames: Vec<FallthroughFrameReq>,
    pending_line: Option<u16>,
    max_stack: u16,
    stack: OperandStack,
    /// Distinct non-empty stacks requested by frames, in first-use order.
    /// `StackId` `n + 1` names entry `n`; `StackId::EMPTY` has no entry.
    frame_stacks: Vec<Rc<OperandStack>>,
    frame_stack_ids: FxHashMap<Rc<OperandStack>, StackId>,
}

impl<'c> Emitter<'c> {
    pub(super) fn new(classes: &'c ClassTable<'c>, this_class: ClassType) -> Self {
        Emitter {
            classes,
            this_class,
            instructions: Vec::with_capacity(32),
            labels: Vec::new(),
            table_switches: Vec::new(),
            lookup_switches: Vec::new(),
            line_events: Vec::with_capacity(16),
            label_frames: Vec::new(),
            fallthrough_frames: Vec::new(),
            pending_line: None,
            max_stack: 0,
            stack: OperandStack::new(),
            frame_stacks: Vec::new(),
            frame_stack_ids: FxHashMap::default(),
        }
    }

    pub(super) fn instruction_count(&self) -> usize {
        self.instructions.len()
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
            EmissionTransfer::Pop(expected) => {
                self.stack.pop(&expected, self.classes, anchor);
            }
            EmissionTransfer::Return(expected) => {
                self.stack.pop(&expected, self.classes, anchor);
                assert!(
                    self.stack.is_empty(),
                    "value return with non-empty operand stack at instruction {}",
                    anchor.0
                );
            }
            EmissionTransfer::Invoke {
                receiver,
                parameters,
                result,
            } => {
                self.stack.apply_invoke(
                    receiver.as_ref(),
                    &parameters,
                    result,
                    self.classes,
                    anchor,
                )?;
            }
            EmissionTransfer::PutField { owner, value } => {
                let this_class = self.this_class;
                self.stack
                    .put_field(this_class, owner, &value, self.classes, anchor);
            }
            EmissionTransfer::NewObject(class) => {
                self.stack.push(StackValue::Uninitialized {
                    site: anchor,
                    class,
                })?;
            }
            EmissionTransfer::Construct { class, parameters } => {
                let this_class = self.this_class;
                self.stack
                    .construct(this_class, class, &parameters, self.classes, anchor);
            }
            EmissionTransfer::CreateArray { dimensions, result } => {
                self.stack.create_array(dimensions, result, anchor)?;
            }
            EmissionTransfer::CheckCast(target) => {
                self.stack.apply_checkcast(target, anchor)?;
            }
            EmissionTransfer::InstanceOf => {
                self.stack.pop_ref(anchor);
                self.stack.push(StackValue::Primitive(StackTy::Int))?;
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
        let stack = self.frame_stack_id();
        self.label_frames.push(LabelFrameReq {
            label,
            locals,
            stack,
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
        let stack = self.frame_stack_id();
        self.fallthrough_frames.push(FallthroughFrameReq {
            branch: anchor,
            locals: fallthrough_locals,
            stack,
        });
        Ok(anchor)
    }

    pub(super) fn emit_table_switch(
        &mut self,
        low: i32,
        high: i32,
        default: Label,
        targets: Vec<Label>,
    ) -> Result<InstructionAnchor, CodegenError> {
        assert!(low <= high, "tableswitch low ({low}) exceeds high ({high})");
        let expected_span = i64::from(high) - i64::from(low) + 1;
        assert_eq!(
            i64::try_from(targets.len()),
            Ok(expected_span),
            "tableswitch target count does not match high - low + 1"
        );
        let anchor = InstructionAnchor(self.instructions.len());
        self.stack.apply(StackEffect::Pop(StackTy::Int), anchor)?;
        let id = TableSwitchId(
            u32::try_from(self.table_switches.len()).expect("tableswitch side table exceeds u32"),
        );
        self.table_switches.push(TableSwitchData {
            low,
            high,
            default,
            targets,
        });
        let recorded = self.record(Instruction::TableSwitch(id));
        debug_assert_eq!(recorded, anchor);
        self.update_max_stack();
        Ok(recorded)
    }

    pub(super) fn emit_lookup_switch(
        &mut self,
        default: Label,
        entries: Vec<(i32, Label)>,
    ) -> Result<InstructionAnchor, CodegenError> {
        assert!(
            entries.windows(2).all(|w| w[0].0 < w[1].0),
            "lookupswitch keys must be strictly ascending signed i32"
        );
        let anchor = InstructionAnchor(self.instructions.len());
        self.stack.apply(StackEffect::Pop(StackTy::Int), anchor)?;
        let id = LookupSwitchId(
            u32::try_from(self.lookup_switches.len()).expect("lookupswitch side table exceeds u32"),
        );
        self.lookup_switches
            .push(LookupSwitchData { default, entries });
        let recorded = self.record(Instruction::LookupSwitch(id));
        debug_assert_eq!(recorded, anchor);
        self.update_max_stack();
        Ok(recorded)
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

    pub(super) fn widen_stack_top(&mut self, target: StackValue) {
        self.stack.widen_top(target, self.classes);
    }

    pub(super) fn set_pending_line(&mut self, line: u32) {
        self.pending_line = u16::try_from(line).ok();
    }

    /// Intern the current operand stack for a frame request.
    fn frame_stack_id(&mut self) -> StackId {
        if self.stack.is_empty() {
            return StackId::EMPTY;
        }
        if let Some(&id) = self.frame_stack_ids.get(&self.stack) {
            return id;
        }
        let stack = Rc::new(self.stack.clone());
        self.frame_stacks.push(Rc::clone(&stack));
        let id = StackId(self.frame_stacks.len());
        self.frame_stack_ids.insert(stack, id);
        id
    }

    fn label_position(&self, label: Label) -> CodePosition {
        self.labels[label.0]
            .position
            .unwrap_or_else(|| panic!("unplaced branch label {}", label.0))
    }

    fn encoded_len(&self, instruction: Instruction, pc: usize, widened: bool) -> usize {
        match (widened, instruction) {
            (true, Instruction::Branch { opcode: GOTO, .. }) => 5,
            (true, Instruction::Branch { opcode, .. }) if is_cond_branch_opcode(opcode) => 8,
            (true, _) => unreachable!("non-branch instruction marked widened"),
            (false, Instruction::Simple(_)) => 1,
            (false, Instruction::U8 { .. } | Instruction::NewArray(_)) => 2,
            (
                false,
                Instruction::U16 { .. }
                | Instruction::Iinc { .. }
                | Instruction::Field { .. }
                | Instruction::Invoke { .. }
                | Instruction::Class { .. }
                | Instruction::Branch { .. },
            ) => 3,
            (false, Instruction::WideLocal { .. } | Instruction::MultiANewArray { .. }) => 4,
            (false, Instruction::InvokeInterface { .. } | Instruction::InvokeDynamic { .. }) => 5,
            (false, Instruction::WideIinc { .. }) => 6,
            (false, Instruction::TableSwitch(id)) => {
                let pad = 3 - (pc & 3);
                let data = &self.table_switches[id.0 as usize];
                1usize
                    .saturating_add(pad)
                    .saturating_add(12)
                    .saturating_add(data.targets.len().saturating_mul(4))
            }
            (false, Instruction::LookupSwitch(id)) => {
                let pad = 3 - (pc & 3);
                let data = &self.lookup_switches[id.0 as usize];
                1usize
                    .saturating_add(pad)
                    .saturating_add(8)
                    .saturating_add(data.entries.len().saturating_mul(8))
            }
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
            pc = pc.saturating_add(self.encoded_len(instruction, pc, is_widened));
        }
        if pc > usize::from(u16::MAX) {
            return Err(ClassfileError::CodeTooLarge { len: pc });
        }
        pcs.push(pc as u16);
        Ok(())
    }

    fn for_each_target(&self, instruction: Instruction, mut f: impl FnMut(Label)) {
        match instruction {
            Instruction::Branch { target, .. } => f(target),
            Instruction::TableSwitch(id) => {
                let data = &self.table_switches[id.0 as usize];
                f(data.default);
                for &target in &data.targets {
                    f(target);
                }
            }
            Instruction::LookupSwitch(id) => {
                let data = &self.lookup_switches[id.0 as usize];
                f(data.default);
                for &(_, target) in &data.entries {
                    f(target);
                }
            }
            _ => {}
        }
    }

    /// Monotonically widen individual branches whose signed offset exceeds
    /// 16-bit signed range (`-32768..=32767`) until reaching a fixed point.
    /// Keeps `widened` unallocated when all branches stay narrow.
    fn relax_branches(&self) -> Result<(Vec<bool>, Vec<u16>), ClassfileError> {
        for (index, &instruction) in self.instructions.iter().enumerate() {
            self.for_each_target(instruction, |target| {
                assert!(
                    self.label_position(target).0 < self.instructions.len(),
                    "branch target cannot land at end of code"
                );
            });
            if let Instruction::Branch { opcode, .. } = instruction
                && is_cond_branch_opcode(opcode)
            {
                assert!(
                    index + 1 < self.instructions.len(),
                    "conditional branch cannot be the final instruction"
                );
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
        sema_locals: &[&[FrameLocal]],
        entry_locals_id: FrameLocalsId,
    ) -> Option<StackMapTable> {
        let classes = self.classes;
        let mut referenced_labels = vec![false; self.labels.len()];
        for &instruction in &self.instructions {
            self.for_each_target(instruction, |target| {
                referenced_labels[target.0] = true;
            });
        }

        struct ActiveFrame {
            pc: u16,
            locals: FrameLocalsId,
            stack: StackId,
            /// Whether a label requests the frame, not a widened branch.
            is_label: bool,
        }

        let mut active = Vec::with_capacity(self.label_frames.len());
        for req in &self.label_frames {
            if referenced_labels[req.label.0] {
                active.push(ActiveFrame {
                    pc: pcs[self.label_position(req.label).0],
                    locals: req.locals,
                    stack: req.stack,
                    is_label: true,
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
                        stack: req.stack,
                        is_label: false,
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
            verification_locals(sema_locals[entry_locals_id.index()], classes),
        );
        let stack_table: Vec<Vec<VerificationType>> = std::iter::once(Vec::new())
            .chain(
                self.frame_stacks
                    .iter()
                    .map(|stack| verification_stack(stack, pcs, classes)),
            )
            .collect();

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
                    verification_locals(sema_locals[entry.locals.index()], classes),
                );
                sema_id_to_table[entry.locals.index()] = Some(idx);
                idx
            };
            let offset = entry.pc;
            if let Some(previous) = frames
                .last_mut()
                .filter(|previous| previous.offset == offset)
            {
                // Code that reaches one offset through several labels only widens the
                // stack from label to label, so the last label has the final types.
                let (from, to) = if entry.is_label {
                    (previous.stack, entry.stack)
                } else {
                    (entry.stack, previous.stack)
                };
                assert!(
                    self.is_stack_assignable(from, to),
                    "conflicting operand stacks requested at pc {offset}"
                );
                previous.stack = to;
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
                stack: entry.stack,
            });
        }
        Some(StackMapTable {
            locals_table,
            entry_locals,
            stack_table,
            frames,
        })
    }

    fn is_stack_assignable(&self, from: StackId, to: StackId) -> bool {
        if from == to {
            return true;
        }
        if from == StackId::EMPTY || to == StackId::EMPTY {
            return false;
        }
        let (from, to) = (&self.frame_stacks[from.0 - 1], &self.frame_stacks[to.0 - 1]);
        from.len() == to.len()
            && from
                .iter()
                .zip(to.iter())
                .all(|(from, to)| from.is_assignable_to(to, self.classes))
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
                Instruction::InvokeInterface { index, count } => {
                    code.push(INVOKEINTERFACE);
                    push_u16(&mut code, index);
                    code.push(count);
                    code.push(0);
                }
                Instruction::InvokeDynamic { index } => {
                    code.push(INVOKEDYNAMIC);
                    push_u16(&mut code, index);
                    code.push(0);
                    code.push(0);
                }
                Instruction::NewArray(element) => {
                    code.push(NEWARRAY);
                    code.push(element as u8);
                }
                Instruction::Class { op, index } => {
                    code.push(op as u8);
                    push_u16(&mut code, index);
                }
                Instruction::MultiANewArray { index, dimensions } => {
                    code.push(MULTIANEWARRAY);
                    push_u16(&mut code, index);
                    code.push(dimensions);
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
                Instruction::TableSwitch(id) => {
                    let data = &self.table_switches[id.0 as usize];
                    let switch_pc = i32::from(pcs[index]);
                    let pad = 3 - (before & 3);
                    code.push(TABLESWITCH);
                    code.resize(code.len() + pad, 0);
                    debug_assert_eq!(code.len() % 4, 0);
                    let default_pc = i32::from(pcs[self.label_position(data.default).0]);
                    code.extend_from_slice(&(default_pc - switch_pc).to_be_bytes());
                    code.extend_from_slice(&data.low.to_be_bytes());
                    code.extend_from_slice(&data.high.to_be_bytes());
                    for &target in &data.targets {
                        let target_pc = i32::from(pcs[self.label_position(target).0]);
                        code.extend_from_slice(&(target_pc - switch_pc).to_be_bytes());
                    }
                }
                Instruction::LookupSwitch(id) => {
                    let data = &self.lookup_switches[id.0 as usize];
                    let switch_pc = i32::from(pcs[index]);
                    let pad = 3 - (before & 3);
                    code.push(LOOKUPSWITCH);
                    code.resize(code.len() + pad, 0);
                    debug_assert_eq!(code.len() % 4, 0);
                    let default_pc = i32::from(pcs[self.label_position(data.default).0]);
                    code.extend_from_slice(&(default_pc - switch_pc).to_be_bytes());
                    let npairs =
                        i32::try_from(data.entries.len()).expect("lookupswitch npairs exceeds i32");
                    code.extend_from_slice(&npairs.to_be_bytes());
                    for &(key, target) in &data.entries {
                        let target_pc = i32::from(pcs[self.label_position(target).0]);
                        code.extend_from_slice(&key.to_be_bytes());
                        code.extend_from_slice(&(target_pc - switch_pc).to_be_bytes());
                    }
                }
            }
            debug_assert_eq!(
                code.len() - before,
                self.encoded_len(instruction, before, is_widened)
            );
        }
        debug_assert_eq!(code.len(), usize::from(*pcs.last().unwrap()));
        code
    }

    pub(super) fn finish(
        self,
        sema_locals: &[&[FrameLocal]],
        entry_locals_id: FrameLocalsId,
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
        let stack_map = self.resolve_frames(&pcs, &widened, sema_locals, entry_locals_id);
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

fn meet_verification_type(a: &VerificationType, b: &VerificationType) -> Option<VerificationType> {
    if a == b {
        return Some(a.clone());
    }
    match (a, b) {
        (VerificationType::Null, VerificationType::Object(t))
        | (VerificationType::Object(t), VerificationType::Null) => {
            Some(VerificationType::Object(t.clone()))
        }
        (VerificationType::Object(a), VerificationType::Object(b)) => {
            Some(VerificationType::Object(common_supertype(a, b)))
        }
        _ => None,
    }
}

/// Least verifier supertype of two distinct class or array names: `Object` with
/// as many dimensions as both share above reference components.
fn common_supertype(a: &str, b: &str) -> String {
    let is_reference = |descriptor: &str| descriptor.starts_with(['[', 'L']);
    let mut dims = 0;
    let (mut a, mut b) = (a, b);
    while let (Some(a_component), Some(b_component)) = (a.strip_prefix('['), b.strip_prefix('['))
        && is_reference(a_component)
        && is_reference(b_component)
    {
        dims += 1;
        (a, b) = (a_component, b_component);
    }
    if dims == 0 {
        JAVA_LANG_OBJECT.to_owned()
    } else {
        format!("{}L{JAVA_LANG_OBJECT};", "[".repeat(dims))
    }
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
            (x, y) => {
                out.push(meet_verification_type(x, y).unwrap_or(VerificationType::Top));
                i += 1;
            }
        }
    }
    while matches!(out.last(), Some(VerificationType::Top)) {
        out.pop();
    }
    out
}

fn verification_locals(locals: &[FrameLocal], classes: &ClassTable<'_>) -> Vec<VerificationType> {
    locals
        .iter()
        .map(|local| match local {
            FrameLocal::Top => VerificationType::Top,
            FrameLocal::Integer => VerificationType::Integer,
            FrameLocal::Float => VerificationType::Float,
            FrameLocal::Long => VerificationType::Long,
            FrameLocal::Double => VerificationType::Double,
            FrameLocal::Class(class) => {
                VerificationType::Object(class.internal_name(classes).to_owned())
            }
            FrameLocal::Array(array) => VerificationType::Object(array.internal_name(classes)),
            FrameLocal::UninitializedThis => VerificationType::UninitializedThis,
        })
        .collect()
}

/// Convert a stack requested by a frame. `pcs` holds the final instruction
/// offsets, which identify uninitialized objects.
fn verification_stack(
    stack: &OperandStack,
    pcs: &[u16],
    classes: &ClassTable<'_>,
) -> Vec<VerificationType> {
    stack
        .iter()
        .map(|value| match value {
            StackValue::Primitive(StackTy::Int) => VerificationType::Integer,
            StackValue::Primitive(StackTy::Float) => VerificationType::Float,
            StackValue::Primitive(StackTy::Long) => VerificationType::Long,
            StackValue::Primitive(StackTy::Double) => VerificationType::Double,
            StackValue::Class(class) => {
                VerificationType::Object(class.internal_name(classes).to_owned())
            }
            StackValue::Array(array) => VerificationType::Object(array.internal_name(classes)),
            StackValue::Null => VerificationType::Null,
            StackValue::Uninitialized { site, .. } => VerificationType::Uninitialized(pcs[site.0]),
            StackValue::UninitializedThis => VerificationType::UninitializedThis,
        })
        .collect()
}

fn push_u16(code: &mut Vec<u8>, v: u16) {
    code.extend_from_slice(&v.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU8;

    use super::*;
    use crate::ast::{ArrayElement, ArrayType, ClassId, Type};
    use crate::codegen::instruction::{
        AALOAD, AASTORE, ACONST_NULL, ARRAYLENGTH, BALOAD, BASTORE, CALOAD, CASTORE, DALOAD,
        DASTORE, DCONST_0, DRETURN, DUP, DUP_X2, DUP2, DUP2_X2, FALOAD, FASTORE, FCONST_0, FRETURN,
        I2L, IALOAD, IASTORE, ICONST_0, ICONST_1, IFEQ, IFNE, INVOKESTATIC, INVOKEVIRTUAL, IRETURN,
        ISTORE, ISTORE_0, LALOAD, LASTORE, LCONST_0, LDC2_W, LNEG, LRETURN, LSHL, POP, POP2,
        PrimitiveArrayCode, RETURN, SALOAD, SASTORE,
    };
    use crate::sema::subtyping::conditional_reference_type;
    use crate::test_library::standard;

    const EMPTY_LOCALS: FrameLocalsId = FrameLocalsId::for_test(0);

    fn new_emitter() -> Emitter<'static> {
        Emitter::new(Box::leak(Box::default()), ClassType::Object)
    }

    #[test]
    fn typed_stack_tracks_category_two_invocation_values() {
        let receiver = StackValue::Class(ClassType::String);
        let mut emitter = new_emitter();
        emitter.emit(Emission::get_static(1, receiver)).unwrap();
        emitter.emit(Instruction::Simple(LCONST_0)).unwrap();
        emitter
            .emit(Emission::invoke(
                INVOKEVIRTUAL,
                2,
                Some(receiver),
                vec![StackValue::Primitive(StackTy::Long)],
                Some(StackValue::Primitive(StackTy::Double)),
            ))
            .unwrap();
        let target = emitter.new_label();
        emitter.place_label_with_frame(target, EMPTY_LOCALS);

        assert_eq!(emitter.stack.words, 2);
        assert_eq!(emitter.max_stack, 3);
        let stack = verification_stack(
            &emitter.frame_stacks[emitter.label_frames[0].stack.0 - 1],
            &[],
            &ClassTable::default(),
        );
        assert_eq!(stack, vec![VerificationType::Double]);
    }

    #[test]
    fn frame_requests_snapshot_restored_stack_state() {
        let receiver = StackValue::Class(ClassType::String);
        let mut emitter = new_emitter();
        emitter.emit(Emission::get_static(1, receiver)).unwrap();
        let base = emitter.stack_snapshot();
        emitter.emit(Instruction::Simple(ICONST_1)).unwrap();
        emitter.restore_stack(base);
        let target = emitter.new_label();
        emitter.place_label_with_frame(target, EMPTY_LOCALS);

        let stack = verification_stack(
            &emitter.frame_stacks[emitter.label_frames[0].stack.0 - 1],
            &[],
            &ClassTable::default(),
        );
        assert_eq!(
            stack,
            vec![VerificationType::Object("java/lang/String".into())]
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
            vec![
                VerificationType::Object(JAVA_LANG_OBJECT.into()),
                VerificationType::Integer
            ]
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
        let sema_locals: [&[FrameLocal]; 2] = [&[], &[FrameLocal::Integer]];
        let int_locals = FrameLocalsId::for_test(1);
        let mut emitter = new_emitter();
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
        assert_eq!(stack_map.frames[0].stack, StackId::EMPTY);
        assert_eq!(
            stack_map.locals_table[stack_map.frames[0].locals.0],
            vec![VerificationType::Integer]
        );
    }

    #[test]
    fn long_shift_keeps_one_category_two_value() {
        let mut emitter = new_emitter();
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
        let classes = ClassTable::default();
        let mut stack = OperandStack::new();
        let reference = StackValue::Class(ClassType::String);
        stack.push(StackValue::Primitive(StackTy::Int)).unwrap();
        stack.push(StackValue::Primitive(StackTy::Long)).unwrap();
        stack.push(reference).unwrap();

        assert_eq!(
            stack.iter().cloned().collect::<Vec<_>>(),
            vec![
                StackValue::Primitive(StackTy::Int),
                StackValue::Primitive(StackTy::Long),
                reference,
            ]
        );
        stack.pop(&reference, &classes, anchor);
        stack.pop(&StackValue::Primitive(StackTy::Long), &classes, anchor);
        stack.pop(&StackValue::Primitive(StackTy::Int), &classes, anchor);
        assert!(stack.is_empty());
        assert_eq!(stack.words, 0);
    }

    #[test]
    #[should_panic(expected = "operand-stack type mismatch")]
    fn typed_stack_rejects_wrong_store_family() {
        let mut emitter = new_emitter();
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
            StackValue::Class(ClassType::String),
        );
    }

    #[test]
    #[should_panic(expected = "invocation receiver must be a reference")]
    fn typed_emission_rejects_primitive_invocation_receiver() {
        Emission::invoke(
            INVOKEVIRTUAL,
            1,
            Some(StackValue::Primitive(StackTy::Int)),
            Vec::new(),
            None,
        );
    }

    #[test]
    #[should_panic(expected = "invokestatic must not have a receiver")]
    fn typed_emission_rejects_receiver_on_invokestatic() {
        Emission::invoke(
            INVOKESTATIC,
            1,
            Some(StackValue::Class(ClassType::String)),
            Vec::new(),
            None,
        );
    }

    #[test]
    #[should_panic(expected = "invocation receiver must be a reference")]
    fn typed_emission_rejects_uninitialized_this_on_invokevirtual() {
        Emission::invoke(
            INVOKEVIRTUAL,
            1,
            Some(StackValue::UninitializedThis),
            Vec::new(),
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

    fn fill_emitter_words(words: u16) -> Emitter<'static> {
        let mut emitter = new_emitter();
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
        let receiver = StackValue::Class(ClassType::Object);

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
            at_max.emit(Emission::get_static(1, receiver)),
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
        at_65534.emit(Emission::get_static(1, receiver)).unwrap();
        assert_eq!(at_65534.stack.words, 65_535);
        at_65534.set_pending_line(43);
        let insn_count_inv = at_65534.instructions.len();
        let line_count_inv = at_65534.line_events.len();
        assert_eq!(
            at_65534.emit(Emission::invoke(
                INVOKEVIRTUAL,
                2,
                Some(receiver),
                Vec::new(),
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
        invoke_ok.emit(Emission::get_static(1, receiver)).unwrap();
        assert_eq!(invoke_ok.stack.words, 65_534);
        invoke_ok
            .emit(Emission::invoke(
                INVOKEVIRTUAL,
                2,
                Some(receiver),
                Vec::new(),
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
            .emit(Emission::get_static(1, receiver))
            .unwrap();
        invoke_param_ok.emit(Instruction::Simple(ICONST_0)).unwrap();
        assert_eq!(invoke_param_ok.stack.words, 65_535);
        invoke_param_ok
            .emit(Emission::invoke(
                INVOKEVIRTUAL,
                2,
                Some(receiver),
                vec![StackValue::Primitive(StackTy::Int)],
                Some(StackValue::Primitive(StackTy::Double)),
            ))
            .unwrap();
        assert_eq!(invoke_param_ok.stack.words, 65_535);
        assert_eq!(invoke_param_ok.max_stack, 65_535);
        assert_eq!(
            invoke_param_ok.stack.peek_from_top(0),
            Some(&StackValue::Primitive(StackTy::Double))
        );

        // 0-arg INVOKESTATIC returning Double at 65_534, 0-arg returning Int at 65_535, and
        // 1-arg Int -> Double at 65_535 all fail atomically without mutating stack, lines, or max_stack.
        let mut static_overflow = fill_emitter_words(65_534);
        static_overflow.set_pending_line(50);
        let before = static_overflow.instructions.len();
        let before_lines = static_overflow.line_events.len();
        assert_eq!(
            static_overflow.emit(Emission::invoke(
                INVOKESTATIC,
                3,
                None,
                Vec::new(),
                Some(StackValue::Primitive(StackTy::Double)),
            )),
            Err(CodegenError::MaxStackOverflow)
        );
        assert_eq!(static_overflow.stack.words, 65_534);
        assert_eq!(static_overflow.max_stack, 65_534);
        assert_eq!(static_overflow.instructions.len(), before);
        assert_eq!(static_overflow.line_events.len(), before_lines);
        assert_eq!(static_overflow.pending_line, Some(50));

        static_overflow.emit(Instruction::Simple(ICONST_0)).unwrap();
        static_overflow.set_pending_line(51);
        let before_at_max = static_overflow.instructions.len();
        let before_lines_at_max = static_overflow.line_events.len();
        assert_eq!(
            static_overflow.emit(Emission::invoke(
                INVOKESTATIC,
                4,
                None,
                Vec::new(),
                Some(StackValue::Primitive(StackTy::Int)),
            )),
            Err(CodegenError::MaxStackOverflow)
        );
        assert_eq!(static_overflow.stack.words, 65_535);
        assert_eq!(static_overflow.max_stack, 65_535);
        assert_eq!(static_overflow.instructions.len(), before_at_max);
        assert_eq!(static_overflow.line_events.len(), before_lines_at_max);
        assert_eq!(static_overflow.pending_line, Some(51));

        assert_eq!(
            static_overflow.emit(Emission::invoke(
                INVOKESTATIC,
                4,
                None,
                vec![StackValue::Primitive(StackTy::Int)],
                Some(StackValue::Primitive(StackTy::Double)),
            )),
            Err(CodegenError::MaxStackOverflow)
        );
        assert_eq!(static_overflow.stack.words, 65_535);
        assert_eq!(static_overflow.max_stack, 65_535);
        assert_eq!(
            static_overflow.stack.peek_from_top(0),
            Some(&StackValue::Primitive(StackTy::Int))
        );
        assert_eq!(static_overflow.instructions.len(), before_at_max);
        assert_eq!(static_overflow.line_events.len(), before_lines_at_max);
        assert_eq!(static_overflow.pending_line, Some(51));

        // Multi-arg INVOKESTATIC pops in reverse order and checks stack atomically.
        let mut multi = new_emitter();
        multi.emit(Instruction::Simple(ICONST_0)).unwrap();
        multi.emit(Instruction::Simple(LCONST_0)).unwrap();
        multi.emit(Instruction::Simple(FCONST_0)).unwrap();
        multi
            .emit(Emission::invoke(
                INVOKESTATIC,
                5,
                None,
                vec![
                    StackValue::Primitive(StackTy::Int),
                    StackValue::Primitive(StackTy::Long),
                    StackValue::Primitive(StackTy::Float),
                ],
                Some(StackValue::Primitive(StackTy::Double)),
            ))
            .unwrap();
        assert_eq!(multi.stack.words, 2);
        assert_eq!(multi.max_stack, 4);
        multi.emit(Instruction::Simple(POP2)).unwrap();
        assert!(multi.stack.is_empty());

        multi.emit(Instruction::Simple(ICONST_1)).unwrap();
        multi.emit(Instruction::Simple(POP)).unwrap();
        assert!(multi.stack.is_empty());

        multi.emit(Instruction::Simple(LCONST_0)).unwrap();
        multi
            .emit(Emission::put_static(
                6,
                StackValue::Primitive(StackTy::Long),
            ))
            .unwrap();
        assert!(multi.stack.is_empty());

        for (push_op, ret_op) in [
            (ICONST_0, IRETURN),
            (LCONST_0, LRETURN),
            (FCONST_0, FRETURN),
            (DCONST_0, DRETURN),
        ] {
            let mut em = new_emitter();
            em.emit(Instruction::Simple(push_op)).unwrap();
            em.emit(Instruction::Simple(ret_op)).unwrap();
            assert!(em.stack.is_empty());
        }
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
            Some(StackValue::Class(ClassType::Object)),
            Vec::new(),
            Some(StackValue::Primitive(StackTy::Double)),
        ));
    }

    #[test]
    #[should_panic(expected = "value return with non-empty operand stack")]
    fn value_return_panics_with_non_empty_operand_stack() {
        let mut emitter = new_emitter();
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter.emit(Instruction::Simple(ICONST_1)).unwrap();
        let _ = emitter.emit(Instruction::Simple(IRETURN));
    }

    #[test]
    #[should_panic(expected = "pop requires a category-1 value")]
    fn pop_panics_on_category_two_value() {
        let mut emitter = new_emitter();
        emitter.emit(Instruction::Simple(LCONST_0)).unwrap();
        let _ = emitter.emit(Instruction::Simple(POP));
    }

    #[test]
    #[should_panic(expected = "pop2 requires a category-2 value")]
    fn pop2_panics_on_category_one_value() {
        let mut emitter = new_emitter();
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        let _ = emitter.emit(Instruction::Simple(POP2));
    }

    #[test]
    fn set_pending_line_over_65535_clears_earlier_pending_line() {
        let mut emitter = new_emitter();
        emitter.set_pending_line(65_535);
        emitter.set_pending_line(65_536);
        emitter.emit(Instruction::Simple(RETURN)).unwrap();
        let assembled = emitter.finish(&[&[]], EMPTY_LOCALS).unwrap();
        assert!(assembled.line_numbers.is_empty());
    }

    #[test]
    fn relax_branches_handles_exact_forward_and_backward_signed_boundaries() {
        let sema_locals: [&[FrameLocal]; 1] = [&[]];

        // Forward conditional: +32_767 stays narrow (0 fallthrough frames); +32_768 widens (+32_770 GOTO_W, 1 fallthrough).
        for (pad_bytes, expect_widened) in [(32_764usize, false), (32_765usize, true)] {
            let mut emitter = new_emitter();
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
            let mut emitter = new_emitter();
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
            let mut emitter = new_emitter();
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
            let mut emitter = new_emitter();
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
        let sema_locals: [&[FrameLocal]; 1] = [&[]];

        // Cascading forward: A at pc 1 (+32_767 narrow), B at pc 5 (+32_768 narrow).
        // The first relaxation pass widens B (+5), shifting label_a to +32_772;
        // the next pass widens A (+5).
        let mut fwd = new_emitter();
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
        let mut bwd = new_emitter();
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
        let sema_locals: [&[FrameLocal]; 3] = [
            &[],
            &[FrameLocal::Long, FrameLocal::Integer],
            &[FrameLocal::Double, FrameLocal::Integer],
        ];
        let long_int = FrameLocalsId::for_test(1);
        let double_int = FrameLocalsId::for_test(2);

        let mut emitter = new_emitter();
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
        assert_eq!(smt.frames[0].stack, StackId::EMPTY);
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
        let sema_locals: [&[FrameLocal]; 1] = [&[]];

        // Straight-line exact 65_535 succeeds; 65_536 fails with exact len.
        let mut ok_narrow = new_emitter();
        emit_stack_neutral_bytes(&mut ok_narrow, 65_534);
        ok_narrow.emit(Instruction::Simple(RETURN)).unwrap();
        let assembled = ok_narrow.finish(&[&[]], EMPTY_LOCALS).unwrap();
        assert_eq!(assembled.code.len(), 65_535);

        let mut over_narrow = new_emitter();
        emit_stack_neutral_bytes(&mut over_narrow, 65_535);
        over_narrow.emit(Instruction::Simple(RETURN)).unwrap();
        assert_eq!(
            over_narrow.finish(&[&[]], EMPTY_LOCALS).err(),
            Some(ClassfileError::CodeTooLarge { len: 65_536 })
        );

        // Multi-instruction overflow reports the full accumulated byte length, not an early loop stop.
        let mut over_multi = new_emitter();
        emit_stack_neutral_bytes(&mut over_multi, 65_541);
        over_multi.emit(Instruction::Simple(RETURN)).unwrap();
        assert_eq!(
            over_multi.finish(&[&[]], EMPTY_LOCALS).err(),
            Some(ClassfileError::CodeTooLarge { len: 65_542 })
        );

        // Post-widening exact 65_535 (narrow 65_530 + 5) succeeds.
        let mut ok_widened = new_emitter();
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
        let mut over_widened = new_emitter();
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
        let _ = new_emitter().finish(&[&[]], EMPTY_LOCALS);
    }

    #[test]
    #[should_panic(expected = "conditional branch cannot be the final instruction")]
    fn trailing_conditional_branch_panics() {
        let sema_locals: [&[FrameLocal]; 1] = [&[]];
        let mut emitter = new_emitter();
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
        let sema_locals: [&[FrameLocal]; 1] = [&[]];
        let mut emitter = new_emitter();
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
        let mut emitter = new_emitter();
        let target = emitter.new_label();
        let _ = emitter.emit_cond_branch(GOTO, target, EMPTY_LOCALS);
    }

    #[test]
    fn dup_and_dup2_preserve_types_hit_exact_ceilings_and_overflow_atomically() {
        // DUP preserves Float and Reference; DUP2 preserves Double.
        let mut typed = new_emitter();
        let receiver = StackValue::Class(ClassType::String);
        typed.emit(Instruction::Simple(FCONST_0)).unwrap();
        typed.emit(Instruction::Simple(DUP)).unwrap();
        typed.emit(Emission::get_static(1, receiver)).unwrap();
        typed.emit(Instruction::Simple(DUP)).unwrap();
        typed.emit(Instruction::Simple(DCONST_0)).unwrap();
        typed.emit(Instruction::Simple(DUP2)).unwrap();
        assert_eq!(
            typed.stack.iter().cloned().collect::<Vec<_>>(),
            vec![
                StackValue::Primitive(StackTy::Float),
                StackValue::Primitive(StackTy::Float),
                receiver,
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
            assert_overflow_is_atomic(&mut em, dup_op);
        }
    }

    #[test]
    #[should_panic(expected = "operand-stack underflow")]
    fn dup_panics_on_empty_stack() {
        let mut emitter = new_emitter();
        let _ = emitter.emit(Instruction::Simple(DUP));
    }

    #[test]
    #[should_panic(expected = "operand-stack underflow")]
    fn dup2_panics_on_empty_stack() {
        let mut emitter = new_emitter();
        let _ = emitter.emit(Instruction::Simple(DUP2));
    }

    #[test]
    #[should_panic(expected = "dup requires a category-1 value")]
    fn dup_wrong_width_panics_before_overflow_at_65535() {
        let mut emitter = fill_emitter_words(65_533);
        emitter.emit(Instruction::Simple(LCONST_0)).unwrap();
        let _ = emitter.emit(Instruction::Simple(DUP));
    }

    fn assert_overflow_is_atomic(emitter: &mut Emitter, opcode: u8) {
        emitter.set_pending_line(42);
        let instructions = emitter.instructions.len();
        let lines = emitter.line_events.len();
        let max_stack = emitter.max_stack;
        let stack = emitter.stack.clone();
        assert_eq!(
            emitter.emit(Instruction::Simple(opcode)),
            Err(CodegenError::MaxStackOverflow)
        );
        assert_eq!(emitter.instructions.len(), instructions);
        assert_eq!(emitter.line_events.len(), lines);
        assert_eq!(emitter.pending_line, Some(42));
        assert_eq!(emitter.max_stack, max_stack);
        assert_eq!(emitter.stack.words, stack.words);
        assert!(emitter.stack == stack);
    }

    /// A `words`-word stack whose only single-word values are the lowest one (for
    /// an odd count) and the given `tops`.
    fn emitter_with_tops(words: u16, tops: &[u8]) -> Emitter<'static> {
        let mut emitter = new_emitter();
        let top_words: u16 = tops
            .iter()
            .map(|&op| if op == LCONST_0 { 2 } else { 1 })
            .sum();
        let base = words - top_words;
        if base % 2 == 1 {
            emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        }
        for _ in 0..base / 2 {
            emitter.emit(Instruction::Simple(LCONST_0)).unwrap();
        }
        for &op in tops {
            emitter.emit(Instruction::Simple(op)).unwrap();
        }
        assert_eq!(emitter.stack.words, words);
        emitter
    }

    #[test]
    fn dup_forms_place_copies_and_check_ceilings_atomically() {
        let int = StackValue::Primitive(StackTy::Int);
        let float = StackValue::Primitive(StackTy::Float);
        let long = StackValue::Primitive(StackTy::Long);
        let values: &[(u8, &[u8], &[&StackValue])] = &[
            (DUP2, &[ICONST_0, FCONST_0], &[&int, &float, &int, &float]),
            (DUP2, &[LCONST_0], &[&long, &long]),
            (
                DUP_X2,
                &[ICONST_0, ACONST_NULL, FCONST_0],
                &[&float, &int, &StackValue::Null, &float],
            ),
            (
                DUP2_X2,
                &[ACONST_NULL, ICONST_0, LCONST_0],
                &[&long, &StackValue::Null, &int, &long],
            ),
        ];
        for &(opcode, operands, expected) in values {
            // Deeper values move the result across the inline slots into the overflow vector.
            for below in 0..4u16 {
                let mut emitter = new_emitter();
                for _ in 0..below {
                    emitter.emit(Instruction::Simple(DCONST_0)).unwrap();
                }
                for &op in operands {
                    emitter.emit(Instruction::Simple(op)).unwrap();
                }
                emitter.emit(Instruction::Simple(opcode)).unwrap();
                let top: Vec<_> = emitter.stack.iter().skip(usize::from(below)).collect();
                assert_eq!(top, expected, "opcode {opcode:#x} above {below} values");
                let words: u16 = expected.iter().map(|value| value.width()).sum();
                assert_eq!(emitter.stack.words, words + below * 2);
                assert_eq!(emitter.max_stack, words + below * 2);
            }
        }

        let int_pair: &[u8] = &[ICONST_0, ICONST_0];
        let int_triple: &[u8] = &[ICONST_0, ICONST_0, ICONST_0];
        let long_triple: &[u8] = &[ICONST_0, ICONST_0, LCONST_0];
        for (opcode, operands, added) in [
            (DUP2, int_pair, 2),
            (DUP_X2, int_triple, 1),
            (DUP2_X2, long_triple, 2),
        ] {
            let mut fits = emitter_with_tops(u16::MAX - added, operands);
            fits.emit(Instruction::Simple(opcode)).unwrap();
            assert_eq!(fits.stack.words, u16::MAX);
            assert_eq!(fits.max_stack, u16::MAX);
            for words in u16::MAX - added + 1..=u16::MAX {
                assert_overflow_is_atomic(&mut emitter_with_tops(words, operands), opcode);
            }
        }
    }

    fn caught<T>(run: impl FnOnce() -> T + std::panic::UnwindSafe) -> Result<T, String> {
        std::panic::catch_unwind(run).map_err(|payload| {
            payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .expect("panic payload is a string")
        })
    }

    #[test]
    fn dup_forms_reject_wrong_widths_before_overflow() {
        let dup2 = "dup2 requires one category-2 or two category-1 values";
        let dup_x2 = "dup_x2 operand widths mismatch";
        let dup2_x2 = "dup2_x2 operand widths mismatch";
        let cases: &[(u8, u16, &[u8], &str)] = &[
            (DUP2, 1, &[ICONST_0], dup2),
            (DUP2, 65_534, &[LCONST_0, ICONST_0], dup2),
            (DUP2, 65_535, &[LCONST_0, ICONST_0], dup2),
            (DUP_X2, 0, &[], dup_x2),
            (DUP_X2, 2, &[ICONST_0, ICONST_0], dup_x2),
            (DUP_X2, 65_535, &[LCONST_0, ICONST_0], dup_x2),
            (DUP_X2, 65_535, &[ICONST_0, LCONST_0, ICONST_0], dup_x2),
            (DUP_X2, 65_535, &[ICONST_0, ICONST_0, LCONST_0], dup_x2),
            (DUP2_X2, 3, &[ICONST_0, LCONST_0], dup2_x2),
            (DUP2_X2, 65_535, &[LCONST_0, LCONST_0], dup2_x2),
            (DUP2_X2, 65_535, &[LCONST_0, ICONST_0, LCONST_0], dup2_x2),
            (DUP2_X2, 65_535, &[ICONST_0, ICONST_0, ICONST_0], dup2_x2),
        ];
        for &(opcode, words, tops, expected) in cases {
            let message = caught(move || {
                let _ = emitter_with_tops(words, tops).emit(Instruction::Simple(opcode));
            })
            .unwrap_err();
            assert!(
                message.contains(expected),
                "opcode {opcode:#x} at {words} words over {tops:?}: {message}"
            );
        }
    }

    fn array_type(element: impl Into<ArrayElement>, dims: u8) -> ArrayType {
        ArrayType::new(element.into(), NonZeroU8::new(dims).unwrap())
    }

    fn array_value(element: impl Into<ArrayElement>, dims: u8) -> StackValue {
        StackValue::Array(StackArrayType::new(array_type(element, dims)))
    }

    /// Emit `instruction` over exactly `operands`, returning the resulting stack
    /// or the panic text of the operand check.
    fn transfer(
        operands: &[StackValue],
        emission: impl FnOnce() -> Emission + std::panic::UnwindSafe,
    ) -> Result<Vec<StackValue>, String> {
        let operands = operands.to_vec();
        caught(move || {
            let mut emitter = new_emitter();
            for value in operands {
                emitter.stack.push(value).unwrap();
            }
            emitter.emit(emission()).unwrap();
            emitter.stack.iter().copied().collect()
        })
    }

    #[test]
    fn array_element_instructions_accept_only_matching_arrays_or_null() {
        use PrimitiveType::{Boolean, Byte, Char, Double, Float, Int, Long, Short};

        let int = StackValue::Primitive(StackTy::Int);
        let elements = [Boolean, Byte, Char, Short, Int, Long, Float, Double];
        let mut receivers: Vec<StackValue> =
            elements.iter().map(|&ty| array_value(ty, 1)).collect();
        receivers.extend([
            array_value(Int, 2),
            array_value(ClassType::String, 1),
            StackValue::Null,
            StackValue::Class(ClassType::Object),
            int,
        ]);
        for (load, store, accepted) in [
            (IALOAD, IASTORE, &[Int][..]),
            (LALOAD, LASTORE, &[Long]),
            (FALOAD, FASTORE, &[Float]),
            (DALOAD, DASTORE, &[Double]),
            (BALOAD, BASTORE, &[Byte, Boolean]),
            (CALOAD, CASTORE, &[Char]),
            (SALOAD, SASTORE, &[Short]),
        ] {
            let value = StackValue::Primitive(accepted[0].stack());
            for &receiver in &receivers {
                let valid = receiver == StackValue::Null
                    || accepted.iter().any(|&ty| receiver == array_value(ty, 1));
                let loaded = transfer(&[receiver, int], move || Instruction::Simple(load).into());
                let stored = transfer(&[receiver, int, value], move || {
                    Instruction::Simple(store).into()
                });
                if valid {
                    assert_eq!(loaded, Ok(vec![value]), "{load:#x} on {receiver:?}");
                    assert_eq!(stored, Ok(vec![]), "{store:#x} on {receiver:?}");
                } else {
                    assert!(loaded.is_err(), "{load:#x} on {receiver:?}");
                    assert!(stored.is_err(), "{store:#x} on {receiver:?}");
                }
            }
            let wrong_value = StackValue::Null;
            assert!(
                transfer(&[StackValue::Null, int, wrong_value], move || {
                    Instruction::Simple(store).into()
                })
                .is_err()
            );
            assert!(
                transfer(&[StackValue::Null, StackValue::Null, value], move || {
                    Instruction::Simple(store).into()
                })
                .is_err()
            );
            let long = StackValue::Primitive(StackTy::Long);
            assert!(
                transfer(&[StackValue::Null, long], move || {
                    Instruction::Simple(load).into()
                })
                .is_err()
            );
        }
    }

    #[test]
    fn reference_array_instructions_follow_verifier_rules() {
        let int = StackValue::Primitive(StackTy::Int);
        let object = StackValue::Class(ClassType::Object);
        let load = || Instruction::Simple(AALOAD).into();
        let store = || Instruction::Simple(AASTORE).into();
        let length = || Instruction::Simple(ARRAYLENGTH).into();
        let component = |receiver: StackValue| transfer(&[receiver, int], load);

        assert_eq!(component(StackValue::Null), Ok(vec![StackValue::Null]));
        assert_eq!(
            component(array_value(PrimitiveType::Int, 2)),
            Ok(vec![array_value(PrimitiveType::Int, 1)])
        );
        assert_eq!(
            component(array_value(ClassType::String, 1)),
            Ok(vec![StackValue::Class(ClassType::String)])
        );
        assert_eq!(
            component(array_value(ClassType::Serializable, 1)),
            Ok(vec![object])
        );
        assert!(component(array_value(PrimitiveType::Int, 1)).is_err());
        assert!(component(object).is_err());
        assert!(transfer(&[StackValue::Null, object], load).is_err());

        let strings = array_value(ClassType::String, 1);
        for value in [StackValue::Null, object, array_value(PrimitiveType::Int, 1)] {
            for receiver in [StackValue::Null, strings] {
                let operands = [receiver, int, value];
                assert_eq!(transfer(&operands, store), Ok(vec![]));
            }
        }
        for operands in [
            [array_value(PrimitiveType::Int, 1), int, object],
            [object, int, object],
            [strings, int, int],
            [strings, object, object],
            [strings, int, StackValue::UninitializedThis],
        ] {
            assert!(transfer(&operands, store).is_err(), "{operands:?}");
        }

        for receiver in [
            StackValue::Null,
            array_value(PrimitiveType::Int, 1),
            strings,
        ] {
            assert_eq!(transfer(&[receiver], length), Ok(vec![int]));
        }
        assert!(transfer(std::slice::from_ref(&object), length).is_err());

        let target = array_type(PrimitiveType::Int, 1);
        let cast = move || Emission::check_cast(7, StackValue::Array(StackArrayType::new(target)));
        for value in [StackValue::Null, object, strings] {
            assert_eq!(
                transfer(&[value], cast),
                Ok(vec![StackValue::Array(StackArrayType::new(target))])
            );
        }
        assert!(transfer(&[int], cast).is_err());
        assert!(transfer(&[StackValue::UninitializedThis], cast).is_err());
    }

    #[test]
    fn interface_calls_count_their_argument_words() {
        let int = StackValue::Primitive(StackTy::Int);
        let receiver = StackValue::Class(ClassType::Object);
        let mut emitter = new_emitter();
        for value in [
            Instruction::Simple(ACONST_NULL),
            Instruction::Simple(LCONST_0),
            Instruction::Simple(ICONST_1),
        ] {
            emitter.emit(value).unwrap();
        }
        let parameters = vec![StackValue::Primitive(StackTy::Long), int];
        emitter
            .emit(Emission::invoke(
                INVOKEINTERFACE,
                0x0102,
                Some(receiver),
                parameters,
                None,
            ))
            .unwrap();
        emitter.emit(Instruction::Simple(RETURN)).unwrap();
        assert_eq!(
            emitter.finish(&[&[]], EMPTY_LOCALS).unwrap().code,
            [0x01, 0x09, 0x04, 0xb9, 1, 2, 4, 0, 0xb1]
        );
    }

    #[test]
    fn array_creation_checks_operands_and_encodes_every_form() {
        let int = StackValue::Primitive(StackTy::Int);
        let cube = array_type(PrimitiveType::Int, 3);
        let created = StackValue::Array(StackArrayType::new(cube));
        let multi = move |dimensions| {
            move || Emission::new_multi_array(3, dimensions, StackArrayType::new(cube))
        };
        let ints = |count: usize| vec![int; count];
        for dimensions in 1..=3u8 {
            assert_eq!(
                transfer(&ints(usize::from(dimensions)), multi(dimensions)),
                Ok(vec![created])
            );
        }
        assert!(transfer(&ints(2), multi(3)).is_err());
        assert!(transfer(&[StackValue::Null, int], multi(2)).is_err());
        for dimensions in [0, 4] {
            let message = caught(move || drop(multi(dimensions)())).unwrap_err();
            assert!(message.contains("dimension count"), "{message}");
        }
        assert_eq!(
            transfer(&ints(1), move || {
                Emission::new_reference_array(3, StackArrayType::new(cube))
            }),
            Ok(vec![created])
        );
        let message = caught(|| {
            let vector = StackArrayType::new(array_type(PrimitiveType::Int, 1));
            drop(Emission::new_reference_array(3, vector));
        })
        .unwrap_err();
        assert!(
            message.contains("one-dimensional primitive array"),
            "{message}"
        );

        let mut emitter = new_emitter();
        let emissions: [Emission; 4] = [
            Instruction::NewArray(PrimitiveArrayCode::Long).into(),
            Emission::new_reference_array(0x0102, StackArrayType::new(cube)),
            Emission::new_multi_array(0x0304, 1, StackArrayType::new(cube)),
            Emission::check_cast(0x0506, StackValue::Array(StackArrayType::new(cube))),
        ];
        for (index, emission) in emissions.into_iter().enumerate() {
            if index < 3 {
                emitter.emit(Instruction::Simple(ICONST_1)).unwrap();
            }
            emitter.emit(emission).unwrap();
            if index != 2 {
                emitter.emit(Instruction::Simple(POP)).unwrap();
            }
        }
        emitter.emit(Instruction::Simple(RETURN)).unwrap();
        assert_eq!(
            emitter.finish(&[&[]], EMPTY_LOCALS).unwrap().code,
            [
                0x04, 0xbc, 11, 0x57, 0x04, 0xbd, 1, 2, 0x57, 0x04, 0xc5, 3, 4, 1, 0xc0, 5, 6,
                0x57, 0xb1
            ]
        );
    }

    #[test]
    fn frame_stacks_are_shared_and_merges_reuse_equal_entries() {
        let strings = array_value(ClassType::String, 1);
        let objects = array_value(ClassType::Object, 1);
        let ints2 = array_value(PrimitiveType::Int, 2);
        let object_array = VerificationType::Object("[Ljava/lang/Object;".into());

        // Many branches over one unchanged stack need one entry besides the empty stack.
        let mut shared = new_emitter();
        shared.stack.push(strings).unwrap();
        for _ in 0..50 {
            let label = shared.new_label();
            shared.emit(Instruction::Simple(ICONST_0)).unwrap();
            shared.emit_cond_branch(IFEQ, label, EMPTY_LOCALS).unwrap();
            emit_stack_neutral_bytes(&mut shared, 3);
            shared.place_label_with_frame(label, EMPTY_LOCALS);
        }
        shared.emit(Instruction::Simple(POP)).unwrap();
        shared.emit(Instruction::Simple(RETURN)).unwrap();
        let map = shared
            .finish(&[&[]], EMPTY_LOCALS)
            .unwrap()
            .stack_map
            .unwrap();
        assert_eq!(map.frames.len(), 50);
        assert_eq!(map.stack_table.len(), 2);
        assert!(map.stack_table[StackId::EMPTY.0].is_empty());

        // Two labels at one position, each reached with a different stack.
        let last_of_two_stacks = |stacks: [StackValue; 2]| {
            let mut emitter = new_emitter();
            let labels = [emitter.new_label(), emitter.new_label()];
            for (label, value) in labels.into_iter().zip(stacks) {
                emitter.stack.push(value).unwrap();
                emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
                emitter.emit_cond_branch(IFEQ, label, EMPTY_LOCALS).unwrap();
                emitter.emit(Instruction::Simple(POP)).unwrap();
            }
            for (label, value) in labels.into_iter().zip(stacks) {
                emitter.stack.push(value).unwrap();
                emitter.place_label_with_frame(label, EMPTY_LOCALS);
                emitter.stack.pop_raw(InstructionAnchor(0));
            }
            emitter.emit(Instruction::Simple(RETURN)).unwrap();
            let map = emitter
                .finish(&[&[]], EMPTY_LOCALS)
                .unwrap()
                .stack_map
                .unwrap();
            let last = map.frames.last().unwrap().stack;
            (map.stack_table[last.0].clone(), map.stack_table.len())
        };
        assert_eq!(
            last_of_two_stacks([ints2, objects]),
            (vec![object_array], 3)
        );
        assert_eq!(
            last_of_two_stacks([strings, strings]),
            (
                vec![VerificationType::Object("[Ljava/lang/String;".into())],
                2
            )
        );
    }

    fn reference_universe(source: ClassId) -> Vec<Type> {
        let mut types = vec![
            Type::object(),
            Type::string(),
            Type::serializable(),
            Type::cloneable_serializable(),
            Type::Class(ClassType::Source(source)),
        ];
        for dims in [1, 2, 3, 254, 255] {
            types.extend(
                [
                    PrimitiveType::Int,
                    PrimitiveType::Long,
                    PrimitiveType::Boolean,
                ]
                .map(|ty| Type::Array(array_type(ty, dims))),
            );
            types.extend(
                [
                    ClassType::Object,
                    ClassType::String,
                    ClassType::Serializable,
                    ClassType::CloneableSerializable,
                    ClassType::Source(source),
                ]
                .map(|class| Type::Array(array_type(class, dims))),
            );
        }
        types
    }

    #[test]
    fn verifier_merge_matches_assignability_and_conditional_types() {
        let mut classes = ClassTable::default();
        let source = classes.declare("", "C", 0).unwrap();
        let universe = reference_universe(source);
        let verifier = |ty: Type| {
            VerificationType::Object(match ty {
                Type::Class(class) => class.internal_name(&classes).to_owned(),
                Type::Array(array) => array.internal_name(&classes),
                Type::Void | Type::Null | Type::Primitive(_) => panic!("not a reference type"),
            })
        };
        for &a in &universe {
            for &b in &universe {
                let merged = meet_verification_type(&verifier(a), &verifier(b));
                assert_eq!(
                    merged,
                    conditional_reference_type(&classes, a, b)
                        .unwrap()
                        .map(verifier),
                    "{a:?} with {b:?}"
                );
                let (from, to) = (
                    StackValue::from_type(a).unwrap(),
                    StackValue::from_type(b).unwrap(),
                );
                assert_eq!(
                    from.is_assignable_to(&to, &classes),
                    merged == Some(verifier(b)),
                    "{a:?} to {b:?}"
                );
            }
        }

        for (a, b, expected) in [
            ("[I", "[J", "java/lang/Object"),
            ("[I", "[Ljava/lang/Object;", "java/lang/Object"),
            ("[I", "java/lang/String", "java/lang/Object"),
            ("[[I", "[[J", "[Ljava/lang/Object;"),
            ("[[I", "[J", "java/lang/Object"),
            ("[[I", "[Ljava/lang/String;", "[Ljava/lang/Object;"),
            ("[[[I", "[[[J", "[[Ljava/lang/Object;"),
            ("[[[I", "[[Ljava/lang/String;", "[[Ljava/lang/Object;"),
            (
                "[Ljava/lang/String;",
                "[Ljava/lang/Object;",
                "[Ljava/lang/Object;",
            ),
            (
                "[[Ljava/lang/String;",
                "[Ljava/lang/Object;",
                "[Ljava/lang/Object;",
            ),
        ] {
            assert_eq!(common_supertype(a, b), expected, "{a} with {b}");
            assert_eq!(common_supertype(b, a), expected, "{b} with {a}");
        }
    }

    #[test]
    fn switch_instructions_align_across_all_four_pc_residues() {
        let sema_locals: [&[FrameLocal]; 1] = [&[]];
        // Prefixes of lengths 3, 0, 5, 2 before ICONST_0 (1B) place the switch at
        // PCs 4, 1, 6, 3 covering all four pc % 4 residues (0, 1, 2, 3).
        for (prefix_bytes, expected_res) in [(3usize, 0usize), (0, 1), (5, 2), (2, 3)] {
            for is_table in [true, false] {
                let mut emitter = new_emitter();
                if prefix_bytes > 0 {
                    emit_stack_neutral_bytes(&mut emitter, prefix_bytes);
                }
                emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
                let switch_pc = prefix_bytes + 1;
                assert_eq!(switch_pc % 4, expected_res);
                let l0 = emitter.new_label();
                let l1 = emitter.new_label();
                let def = emitter.new_label();
                if is_table {
                    emitter
                        .emit_table_switch(-1, 1, def, vec![l0, def, l1])
                        .unwrap();
                } else {
                    emitter
                        .emit_lookup_switch(def, vec![(-10, l0), (10, l1)])
                        .unwrap();
                }
                emitter.place_label_with_frame(l0, EMPTY_LOCALS);
                emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
                emitter.emit(Instruction::Simple(ISTORE_0)).unwrap();
                emitter.place_label_with_frame(l1, EMPTY_LOCALS);
                emitter.emit(Instruction::Simple(ICONST_1)).unwrap();
                emitter.emit(Instruction::Simple(ISTORE_0)).unwrap();
                emitter.place_label_with_frame(def, EMPTY_LOCALS);
                emitter.emit(Instruction::Simple(RETURN)).unwrap();

                let assembled = emitter.finish(&sema_locals, EMPTY_LOCALS).unwrap();
                let code = &assembled.code;
                let expected_op = if is_table { TABLESWITCH } else { LOOKUPSWITCH };
                assert_eq!(code[switch_pc], expected_op);
                let pad = 3 - (switch_pc & 3);
                assert_eq!((switch_pc + 1 + pad) % 4, 0);
                assert!(
                    code[switch_pc + 1..switch_pc + 1 + pad]
                        .iter()
                        .all(|&b| b == 0),
                    "non-zero switch pad byte for res {expected_res}"
                );
                let payload = switch_pc + 1 + pad;
                let default_off = i32::from_be_bytes([
                    code[payload],
                    code[payload + 1],
                    code[payload + 2],
                    code[payload + 3],
                ]);
                let default_pc = (switch_pc as i32 + default_off) as usize;
                assert_eq!(code[default_pc], RETURN);
                let frame_pcs: Vec<u16> = assembled
                    .stack_map
                    .expect("expected stack map")
                    .frames
                    .iter()
                    .map(|f| f.offset)
                    .collect();
                assert_eq!(frame_pcs.len(), 3);
                assert_eq!(usize::from(frame_pcs[2]), default_pc);
            }
        }
    }

    #[test]
    fn relax_branches_converges_across_switch_padding_shrinkage_and_growth() {
        let sema_locals: [&[FrameLocal]; 1] = [&[]];

        for is_table in [true, false] {
            // Padding shrinkage (3 -> 0): preceding GOTO (+2) and conditional (+5) widen
            // by +7 total, shifting the switch from narrow pc 12 (pad 3) to widened pc 19 (pad 0).
            let mut shrink = new_emitter();
            let far1 = shrink.new_label();
            let far2 = shrink.new_label();
            let def = shrink.new_label();
            let case0 = shrink.new_label();
            shrink.emit_goto(far1).unwrap(); // narrow 0 (3B -> 5B)
            shrink.emit(Instruction::Simple(ICONST_0)).unwrap(); // narrow 3
            shrink.emit_cond_branch(IFEQ, far2, EMPTY_LOCALS).unwrap(); // narrow 4 (3B -> 8B)
            emit_stack_neutral_bytes(&mut shrink, 4); // narrow 7..11
            shrink.emit(Instruction::Simple(ICONST_0)).unwrap(); // narrow 11
            // Switch at narrow pc 12 (12 % 4 == 0 -> pad 3), widened pc 19 (19 % 4 == 3 -> pad 0).
            if is_table {
                shrink.emit_table_switch(0, 0, def, vec![case0]).unwrap();
            } else {
                shrink.emit_lookup_switch(def, vec![(0, case0)]).unwrap();
            }
            emit_stack_neutral_bytes(&mut shrink, 32_760);
            shrink.place_label_with_frame(case0, EMPTY_LOCALS);
            shrink.emit(Instruction::Simple(ICONST_1)).unwrap();
            shrink.emit(Instruction::Simple(ISTORE_0)).unwrap();
            shrink.place_label_with_frame(far1, EMPTY_LOCALS);
            shrink.place_label_with_frame(far2, EMPTY_LOCALS);
            shrink.place_label_with_frame(def, EMPTY_LOCALS);
            shrink.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = shrink.finish(&sema_locals, EMPTY_LOCALS).unwrap();
            let code = &assembled.code;
            let expected_op = if is_table { TABLESWITCH } else { LOOKUPSWITCH };
            assert_eq!(code[0], GOTO_W);
            assert_eq!(code[19], expected_op);
            // At pc 19 (pad 0), default offset sits at 20..24 and case0 offset sits at 32..36.
            let def_off = i32::from_be_bytes([code[20], code[21], code[22], code[23]]);
            let case_off = i32::from_be_bytes([code[32], code[33], code[34], code[35]]);
            assert!(
                case_off > i32::from(i16::MAX),
                "expected 32-bit case displacement > i16::MAX, got {case_off}"
            );
            let case_pc = (19i32 + case_off) as usize;
            let def_pc = (19i32 + def_off) as usize;
            assert!(case_pc < def_pc);
            assert_eq!(code[case_pc], ICONST_1);
            assert_eq!(code[def_pc], RETURN);

            // Forward padding growth (0 -> 3) cascading a spanning narrow GOTO at exact +32_767
            // across 32_767 into GOTO_W.
            let mut fwd_grow = new_emitter();
            let far = fwd_grow.new_label();
            let outer_target = fwd_grow.new_label();
            let def = fwd_grow.new_label();
            let case0 = fwd_grow.new_label();
            fwd_grow.emit(Instruction::Simple(ICONST_0)).unwrap(); // narrow 0
            fwd_grow.emit_cond_branch(IFEQ, far, EMPTY_LOCALS).unwrap(); // narrow 1 (3B -> 8B, +5)
            fwd_grow.emit_goto(outer_target).unwrap(); // narrow 4 (widens to pc 9 after far widens)
            emit_stack_neutral_bytes(&mut fwd_grow, 3); // narrow 7..10
            fwd_grow.emit(Instruction::Simple(ICONST_0)).unwrap(); // narrow 10
            // Switch at narrow pc 11 (11 % 4 == 3 -> pad 0, len 17).
            // After far widens (+5): outer at 9, switch at 16 (pad 3 -> len 20, +3 growth!),
            // pushing outer's narrow distance from 32_767 to 32_770 (> i16::MAX), forcing outer to widen!
            if is_table {
                fwd_grow.emit_table_switch(0, 0, def, vec![case0]).unwrap();
            } else {
                fwd_grow.emit_lookup_switch(def, vec![(0, case0)]).unwrap();
            }
            fwd_grow.place_label_with_frame(case0, EMPTY_LOCALS);
            // narrow outer at 4 -> narrow switch ends at 11 + 17 = 28.
            // Want narrow outer_target at 4 + 32_767 = 32_771 -> pad 32_771 - 28 = 32_743 bytes.
            emit_stack_neutral_bytes(&mut fwd_grow, 32_743);
            fwd_grow.place_label_with_frame(outer_target, EMPTY_LOCALS);
            emit_stack_neutral_bytes(&mut fwd_grow, 10);
            fwd_grow.place_label_with_frame(far, EMPTY_LOCALS);
            fwd_grow.place_label_with_frame(def, EMPTY_LOCALS);
            fwd_grow.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = fwd_grow.finish(&sema_locals, EMPTY_LOCALS).unwrap();
            let code = &assembled.code;
            // far widened at pc 1 (+5), so outer sits at pc 9 and MUST have cascaded to GOTO_W.
            assert_eq!(code[1], IFNE);
            assert_eq!(code[4], GOTO_W);
            assert_eq!(code[9], GOTO_W);
            let outer_off = i32::from_be_bytes([code[10], code[11], code[12], code[13]]);
            let outer_dst = (9i32 + outer_off) as usize;
            // After outer widens (+2), switch sits at 18 (pad 1, len 18): outer_dst = 18 + 18 + 32_743 = 32_779.
            assert_eq!(code[18], expected_op);
            assert_eq!(code[19], 0);
            assert_eq!(outer_dst, 32_779);

            // Backward padding growth (0 -> 3) cascading a spanning narrow backward GOTO at exact
            // -32_768 across -32_768 into GOTO_W.
            let mut bwd_grow = new_emitter();
            let far = bwd_grow.new_label();
            let loop_head = bwd_grow.new_label();
            let def = bwd_grow.new_label();
            let case0 = bwd_grow.new_label();
            bwd_grow.emit(Instruction::Simple(ICONST_0)).unwrap(); // narrow 0
            bwd_grow.emit_cond_branch(IFEQ, far, EMPTY_LOCALS).unwrap(); // narrow 1 (3B -> 8B, +5)
            bwd_grow.place_label_with_frame(loop_head, EMPTY_LOCALS); // narrow 4 (widens to 9)
            emit_stack_neutral_bytes(&mut bwd_grow, 6); // narrow 4..10
            bwd_grow.emit(Instruction::Simple(ICONST_0)).unwrap(); // narrow 10
            // Switch at narrow pc 11 (pad 0, len 17) -> widened pc 16 (pad 3, len 20, +3 growth!).
            if is_table {
                bwd_grow.emit_table_switch(0, 0, def, vec![case0]).unwrap();
            } else {
                bwd_grow.emit_lookup_switch(def, vec![(0, case0)]).unwrap();
            }
            bwd_grow.place_label_with_frame(case0, EMPTY_LOCALS);
            // Narrow loop_head at 4, switch ends at 28. Want narrow back GOTO at 4 + 32_768 = 32_772
            // -> pad 32_772 - 28 = 32_744 bytes. After far widens (+5), switch grows +3 so back GOTO
            // lands at 9 + 32_771 = 32_780 (offset -32_771 < -32_768), cascading to GOTO_W!
            emit_stack_neutral_bytes(&mut bwd_grow, 32_744);
            bwd_grow.emit_goto(loop_head).unwrap();
            bwd_grow.place_label_with_frame(far, EMPTY_LOCALS);
            bwd_grow.place_label_with_frame(def, EMPTY_LOCALS);
            bwd_grow.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = bwd_grow.finish(&sema_locals, EMPTY_LOCALS).unwrap();
            let code = &assembled.code;
            assert_eq!(code[1], IFNE);
            assert_eq!(code[16], expected_op);
            assert_eq!(&code[17..20], &[0, 0, 0]);
            assert_eq!(code[32_780], GOTO_W);
            let back_off =
                i32::from_be_bytes([code[32_781], code[32_782], code[32_783], code[32_784]]);
            assert_eq!(back_off, -32_771);
        }
    }

    #[test]
    fn switch_payload_exceeding_u16_max_returns_code_too_large() {
        let sema_locals: [&[FrameLocal]; 1] = [&[]];
        for is_table in [true, false] {
            let mut emitter = new_emitter();
            let def = emitter.new_label();
            let case0 = emitter.new_label();
            emit_stack_neutral_bytes(&mut emitter, 65_519);
            emitter.emit(Instruction::Simple(ICONST_0)).unwrap(); // pc 65_519 -> switch at 65_520 (pad 3, len 20 -> 65_540 > 65_535)
            if is_table {
                emitter.emit_table_switch(0, 0, def, vec![case0]).unwrap();
            } else {
                emitter.emit_lookup_switch(def, vec![(0, case0)]).unwrap();
            }
            emitter.place_label_with_frame(case0, EMPTY_LOCALS);
            emitter.place_label_with_frame(def, EMPTY_LOCALS);
            emitter.emit(Instruction::Simple(RETURN)).unwrap();
            assert!(matches!(
                emitter.finish(&sema_locals, EMPTY_LOCALS),
                Err(ClassfileError::CodeTooLarge { len }) if len > 65_535
            ));
        }
    }

    #[test]
    fn reference_lattice_meets_and_null_stack_assignability() {
        let str_vt = VerificationType::Object("java/lang/String".into());
        let arr_vt = VerificationType::Object("[Ljava/lang/String;".into());
        let obj_vt = VerificationType::Object(JAVA_LANG_OBJECT.into());

        for (left, right, expected) in [
            (VerificationType::Null, str_vt.clone(), str_vt.clone()),
            (str_vt.clone(), VerificationType::Null, str_vt.clone()),
            (str_vt, arr_vt, obj_vt),
            (
                VerificationType::Null,
                VerificationType::Null,
                VerificationType::Null,
            ),
        ] {
            assert_eq!(meet_verification_type(&left, &right), Some(expected));
        }

        let classes = ClassTable::default();
        let str_sv = StackValue::Class(ClassType::String);
        let obj_sv = StackValue::Class(ClassType::Object);
        assert!(StackValue::Null.is_assignable_to(&str_sv, &classes));
        assert!(StackValue::Null.is_assignable_to(&obj_sv, &classes));
        assert!(StackValue::Null.is_assignable_to(&StackValue::Null, &classes));
        assert!(str_sv.is_assignable_to(&obj_sv, &classes));
        assert!(!obj_sv.is_assignable_to(&str_sv, &classes));
        assert!(!str_sv.is_assignable_to(&StackValue::Null, &classes));
        assert!(!StackValue::UninitializedThis.is_assignable_to(&obj_sv, &classes));
        assert!(
            StackValue::UninitializedThis
                .is_assignable_to(&StackValue::UninitializedThis, &classes)
        );

        let mut emitter = new_emitter();
        emitter
            .emit(Instruction::Simple(
                crate::codegen::instruction::ACONST_NULL,
            ))
            .unwrap();
        emitter.widen_stack_top(str_sv);
        assert_eq!(emitter.stack.peek_from_top(0), Some(&str_sv));
        emitter.widen_stack_top(obj_sv);
        assert_eq!(emitter.stack.peek_from_top(0), Some(&obj_sv));
    }

    /// The final frame of a method where the code after a widened branch is reached
    /// through labels with these stacks, in this order.
    fn frame_of_labels_at_one_offset(
        classes: &'static ClassTable<'static>,
        widened: StackValue,
        stacks: [StackValue; 2],
    ) -> Vec<VerificationType> {
        let mut emitter = Emitter::new(classes, ClassType::Object);
        let labels = stacks.map(|_| emitter.new_label());
        for (label, value) in labels.into_iter().zip(stacks) {
            emitter.stack.push(value).unwrap();
            emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
            emitter.emit_cond_branch(IFEQ, label, EMPTY_LOCALS).unwrap();
            emitter.emit(Instruction::Simple(POP)).unwrap();
        }
        let far = emitter.new_label();
        emitter.stack.push(widened).unwrap();
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter.emit_cond_branch(IFEQ, far, EMPTY_LOCALS).unwrap();
        for (label, value) in labels.into_iter().zip(stacks) {
            emitter.stack.pop_raw(InstructionAnchor(0));
            emitter.stack.push(value).unwrap();
            emitter.place_label_with_frame(label, EMPTY_LOCALS);
        }
        emit_stack_neutral_bytes(&mut emitter, 32_770);
        emitter.place_label_with_frame(far, EMPTY_LOCALS);
        emitter.emit(Instruction::Simple(POP)).unwrap();
        emitter.emit(Instruction::Simple(RETURN)).unwrap();
        let map = emitter
            .finish(&[&[]], EMPTY_LOCALS)
            .unwrap()
            .stack_map
            .unwrap();
        assert_eq!(map.frames.len(), 2);
        map.stack_table[map.frames[0].stack.0].clone()
    }

    /// A table with `RuntimeException` and its superclass `Exception`.
    fn exceptions() -> (&'static ClassTable<'static>, [StackValue; 2]) {
        let classes: &ClassTable<'_> = Box::leak(Box::new(ClassTable::new(standard())));
        let values = ["java/lang/RuntimeException", "java/lang/Exception"].map(|name| {
            let class = classes.library().require(name).unwrap();
            StackValue::Class(ClassType::Library(class))
        });
        (classes, values)
    }

    #[test]
    fn the_last_label_at_an_offset_has_the_final_stack() {
        let (classes, [sub, sup]) = exceptions();
        for widened in [sub, sup] {
            assert_eq!(
                frame_of_labels_at_one_offset(classes, widened, [sub, sup]),
                [VerificationType::Object("java/lang/Exception".into())]
            );
        }
    }

    #[test]
    #[should_panic(expected = "conflicting operand stacks requested")]
    fn a_label_cannot_narrow_the_stack_of_an_earlier_one() {
        let (classes, [sub, sup]) = exceptions();
        frame_of_labels_at_one_offset(classes, sub, [sup, sub]);
    }

    #[test]
    #[should_panic(expected = "cannot widen operand-stack top")]
    fn widen_stack_top_panics_on_narrowing_reference() {
        let mut emitter = new_emitter();
        emitter
            .emit(Emission::push(
                Instruction::Simple(crate::codegen::instruction::ALOAD_0),
                StackValue::Class(ClassType::Object),
            ))
            .unwrap();
        emitter.widen_stack_top(StackValue::Class(ClassType::String));
    }
}
