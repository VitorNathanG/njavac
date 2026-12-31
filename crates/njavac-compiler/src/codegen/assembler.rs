use std::rc::Rc;

use crate::classfile::{
    ClassfileError, ExceptionHandler, LocalsId, StackFrame, StackId, StackMapTable, TableKind,
    VerificationType,
};
use crate::fxhash::FxHashMap;
use crate::primitive::PrimitiveType;
use crate::source_type::ClassType;
use crate::types::{ClassTable, Type};

use super::CodegenError;
use super::instruction::{
    ATHROW, CodePosition, Emission, EmissionTransfer, GOTO, GOTO_W, IINC, INVOKEDYNAMIC,
    INVOKEINTERFACE, IRETURN, Instruction, InstructionAnchor, LOOKUPSWITCH, Label, LookupSwitchId,
    MULTIANEWARRAY, NEWARRAY, RETURN, StackEffect, TABLESWITCH, TableSwitchId, WIDE,
    is_cond_branch_opcode, negate_conditional,
};
use super::locals::{LocalTypes, LocalTypesId, Locals};
use super::stack::{StackArrayType, StackTy, StackValue};

struct LabelBinding {
    position: Option<CodePosition>,
    /// The first slot that was free when the label was created. The locals from there on
    /// do not exist at its position.
    first_free_local: u16,
    /// The types at the position, or before it is known, those on which the branches to the
    /// label agree. None if no code reaches the label.
    entry: Option<LabelEntry>,
}

/// The types of the locals and of the operand stack at the position of a label.
#[derive(Clone, Copy)]
struct LabelEntry {
    locals: LocalTypesId,
    stack: StackId,
}

struct LineEvent {
    instruction: InstructionAnchor,
    line: u16,
}

/// A frame at a final instruction offset.
struct ActiveFrame {
    pc: u16,
    locals: LocalTypesId,
    stack: StackId,
    /// Whether a label requests the frame, not a widened branch.
    is_label: bool,
    /// Whether a path reaches the frame other than from the code before it.
    is_needed: bool,
}

struct LabelFrameReq {
    label: Label,
    locals: LocalTypesId,
    stack: StackId,
}

struct FallthroughFrameReq {
    branch: InstructionAnchor,
    locals: LocalTypesId,
    stack: StackId,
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
        this_class: ThisClass,
        class: ClassType,
        parameters: &[StackValue],
        classes: &ClassTable<'_>,
        anchor: InstructionAnchor,
    ) -> StackValue {
        for parameter in parameters.iter().rev() {
            self.pop(parameter, classes, anchor);
        }
        let object = self.pop_raw(anchor);
        let (is_constructible, constructed) = match object {
            StackValue::Uninitialized { class: created, .. } => (created == class, created),
            StackValue::UninitializedThis => {
                let ThisClass { ty, superclass } = this_class;
                (class == ty || class == superclass, ty)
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
        object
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
            StackEffect::Swap => {
                let (top, below) = (self.pop_raw(anchor), self.pop_raw(anchor));
                assert!(
                    top.width() == 1 && below.width() == 1,
                    "swap of wide values"
                );
                self.push(top)?;
                self.push(below)
            }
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

/// The code that the handlers of a `try` or `synchronized` statement protect.
pub(super) struct TryRange {
    /// The types of the local slots before the code.
    locals: LocalTypesId,
    /// The start and end of each part. Each has an instruction, but perhaps no code.
    parts: Vec<(CodePosition, CodePosition)>,
    /// The start of the current part. None if the current code is not protected.
    start: Option<CodePosition>,
}

impl TryRange {
    pub(super) fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

/// A row of the exception table.
struct HandlerEntry {
    start: CodePosition,
    end: CodePosition,
    handler: Label,
    /// None for a handler of all exceptions.
    catch_type: Option<ClassType>,
}

pub(super) struct AssembledCode {
    pub(super) code: Vec<u8>,
    pub(super) exception_table: Vec<ExceptionHandler>,
    pub(super) line_numbers: Vec<(u16, u16)>,
    pub(super) stack_map: Option<StackMapTable>,
    pub(super) max_stack: u16,
    pub(super) max_locals: u16,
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

/// The class that declares a method.
#[derive(Clone, Copy)]
pub(super) struct ThisClass {
    pub(super) ty: ClassType,
    pub(super) superclass: ClassType,
}

/// Symbolic per-method bytecode state. This is the single path for instruction
/// recording, pending-line consumption, stack accounting, and the types of the locals
/// and the reachability of the current position; `finish` owns
/// per-branch relaxation, final layout, frame resolution, and encoding.
///
/// At a position that no path reaches, instructions, lines, and changes of types have no
/// effect, and the operand stack is empty.
pub(super) struct Emitter<'c> {
    classes: &'c ClassTable<'c>,
    this_class: ThisClass,
    instructions: Vec<Instruction>,
    labels: Vec<LabelBinding>,
    table_switches: Vec<TableSwitchData>,
    lookup_switches: Vec<LookupSwitchData>,
    line_events: Vec<LineEvent>,
    label_frames: Vec<LabelFrameReq>,
    fallthrough_frames: Vec<FallthroughFrameReq>,
    handlers: Vec<HandlerEntry>,
    pending_line: Option<u16>,
    max_stack: u16,
    stack: OperandStack,
    is_reachable: bool,
    locals: Locals,
    /// The types of the locals at the start of the code.
    entry_locals: LocalTypesId,
    /// Distinct non-empty stacks at labels and branches, in first-use order.
    /// `StackId` `n + 1` names entry `n`; `StackId::EMPTY` has no entry.
    frame_stacks: Vec<Rc<OperandStack>>,
    frame_stack_ids: FxHashMap<Rc<OperandStack>, StackId>,
}

impl<'c> Emitter<'c> {
    /// An emitter for a method of `this_class`, and the slots of `parameters`, which follow
    /// that of the current object `this`, if there is one.
    pub(super) fn new(
        classes: &'c ClassTable<'c>,
        this_class: ThisClass,
        this: Option<StackValue>,
        parameters: impl Iterator<Item = Type>,
    ) -> (Self, Vec<u16>) {
        let mut locals = Locals::default();
        let mut take = |value: StackValue| {
            let slot = locals.take(value.width()).expect("at most 255 slots");
            locals.set(slot, value);
            slot
        };
        if let Some(this) = this {
            take(this);
        }
        let parameter_slots = parameters
            .map(|ty| take(StackValue::from_type(ty).expect("no parameter is void")))
            .collect();
        let entry_locals = locals.id();
        let emitter = Emitter {
            classes,
            this_class,
            instructions: Vec::with_capacity(32),
            labels: Vec::new(),
            table_switches: Vec::new(),
            lookup_switches: Vec::new(),
            line_events: Vec::with_capacity(16),
            label_frames: Vec::new(),
            fallthrough_frames: Vec::new(),
            handlers: Vec::new(),
            pending_line: None,
            max_stack: 0,
            stack: OperandStack::new(),
            is_reachable: true,
            locals,
            entry_locals,
            frame_stacks: Vec::new(),
            frame_stack_ids: FxHashMap::default(),
        };
        (emitter, parameter_slots)
    }

    pub(super) fn instruction_count(&self) -> usize {
        self.instructions.len()
    }

    /// Whether code at the current position can run.
    pub(super) fn is_reachable(&self) -> bool {
        self.is_reachable
    }

    pub(super) fn first_free_local(&self) -> u16 {
        self.locals.first_free()
    }

    /// Take the next free local slots for a value of `ty`.
    pub(super) fn take_local(&mut self, ty: Type) -> Result<u16, CodegenError> {
        self.locals.take(ty.width())
    }

    /// Free the local slots from `first_free` on.
    pub(super) fn free_locals_from(&mut self, first_free: u16) {
        self.locals.free_from(first_free);
    }

    /// The current object, which a constructor may not have initialized yet.
    pub(super) fn this(&self) -> StackValue {
        self.locals.get(0).expect("a static method has no `this`")
    }

    /// Emit the store of a value of the declared type `value` into a local slot.
    pub(super) fn emit_store(
        &mut self,
        store: impl Into<Emission>,
        slot: u16,
        value: StackValue,
    ) -> Result<(), CodegenError> {
        self.emit(store)?;
        if self.is_reachable {
            self.locals.set(slot, value);
        }
        Ok(())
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
        self.update_max_stack();
        self.record_control_flow(instruction);
        anchor
    }

    /// Give the current types to the target of a branch, and end the reachable code if
    /// `instruction` does not continue.
    fn record_control_flow(&mut self, instruction: Instruction) {
        let continues = match instruction {
            Instruction::Branch { opcode, target } => {
                self.record_branches([target]);
                opcode != GOTO
            }
            Instruction::TableSwitch(_) | Instruction::LookupSwitch(_) => false,
            Instruction::Simple(opcode) => !matches!(opcode, IRETURN..=RETURN | ATHROW),
            _ => true,
        };
        if !continues {
            self.is_reachable = false;
            self.stack = OperandStack::new();
        }
    }

    fn update_max_stack(&mut self) {
        self.max_stack = self.max_stack.max(self.stack.words);
    }

    pub(super) fn emit(&mut self, emission: impl Into<Emission>) -> Result<(), CodegenError> {
        if !self.is_reachable {
            return Ok(());
        }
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
                let this_class = self.this_class.ty;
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
                let object =
                    self.stack
                        .construct(this_class, class, &parameters, self.classes, anchor);
                if object == StackValue::UninitializedThis {
                    self.locals.set(0, StackValue::Class(this_class.ty));
                }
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
        Ok(())
    }

    fn position(&self) -> CodePosition {
        CodePosition(self.instructions.len())
    }

    /// Create a label whose position has the locals that exist now.
    pub(super) fn new_label(&mut self) -> Label {
        let label = Label(self.labels.len());
        self.labels.push(LabelBinding {
            position: None,
            first_free_local: self.locals.first_free(),
            entry: None,
        });
        label
    }

    /// Bind a label at the current instruction boundary. The position is reachable from the
    /// code before it and from the branches to the label, and has the types of the locals on
    /// which they agree. All have the same operand stack. Labels without a branch are dropped
    /// before PC resolution.
    pub(super) fn place_label(&mut self, label: Label) {
        if self.is_reachable {
            self.record_branches([label]);
        }
        let position = self.position();
        let binding = &mut self.labels[label.0];
        debug_assert!(binding.position.is_none(), "branch label placed twice");
        binding.position = Some(position);
        let Some(LabelEntry { locals, stack }) = binding.entry else {
            return;
        };
        self.locals.enter(locals);
        if !self.is_reachable {
            self.is_reachable = true;
            if stack != StackId::EMPTY {
                self.stack = OperandStack::clone(&self.frame_stacks[stack.0 - 1]);
            }
        }
        self.label_frames.push(LabelFrameReq {
            label,
            locals,
            stack,
        });
    }

    /// Start the code of a `try` block.
    pub(super) fn start_try(&mut self) -> TryRange {
        self.assert_stack_empty();
        TryRange {
            locals: self.locals.id(),
            parts: Vec::new(),
            start: Some(self.position()),
        }
    }

    /// Leave the code from here on out of `range`.
    pub(super) fn pause_try(&self, range: &mut TryRange) {
        let start = range.start.take().expect("the code is protected");
        let end = self.position();
        if start != end {
            range.parts.push((start, end));
        }
    }

    /// Continue `range` with the code from here on.
    pub(super) fn resume_try(&self, range: &mut TryRange) {
        let position = self.position();
        let start = match range.parts.pop_if(|part| part.1 == position) {
            Some((start, _)) => start,
            None => position,
        };
        let previous = range.start.replace(start);
        assert!(previous.is_none(), "the code is already protected");
    }

    /// Start a handler for the exceptions of the classes `caught` that `range` throws, or for
    /// all exceptions if `caught` is None. It has the locals that exist before the range, which
    /// keep their types in it, and an `exception` on the stack (JVMS 25 §4.10.1.6).
    pub(super) fn start_handler(
        &mut self,
        range: &TryRange,
        caught: Option<&[ClassType]>,
        exception: StackValue,
    ) -> Result<Label, CodegenError> {
        assert!(!self.is_reachable, "code runs into an exception handler");
        assert!(range.start.is_none(), "a handler protects itself");
        assert!(!range.is_empty(), "no code reaches the handler");
        let handler = self.new_label();
        self.stack.push(exception)?;
        self.update_max_stack();
        let stack = self.frame_stack_id();
        self.labels[handler.0].entry = Some(LabelEntry {
            locals: range.locals,
            stack,
        });
        self.place_label(handler);
        self.add_handler_rows(range, caught, handler)?;
        Ok(handler)
    }

    /// Let `handler` handle the exceptions of the classes `caught` that `range` throws, or all
    /// exceptions if `caught` is None. The range has the locals of the handler, and can have more.
    pub(super) fn add_handler_rows(
        &mut self,
        range: &TryRange,
        caught: Option<&[ClassType]>,
        handler: Label,
    ) -> Result<(), CodegenError> {
        let added = range.parts.len() * caught.map_or(1, <[ClassType]>::len);
        let len = self.handlers.len() + added;
        if len > usize::from(u16::MAX) {
            let kind = TableKind::ExceptionTable;
            return Err(ClassfileError::TableTooLarge { kind, len }.into());
        }
        let mut add_rows = |catch_type| {
            let rows = range.parts.iter().map(|&(start, end)| HandlerEntry {
                start,
                end,
                handler,
                catch_type,
            });
            self.handlers.extend(rows);
        };
        match caught {
            Some(caught) => caught.iter().for_each(|&it| add_rows(Some(it))),
            None => add_rows(None),
        }
        Ok(())
    }

    pub(super) fn emit_goto(&mut self, target: Label) -> Result<(), CodegenError> {
        self.emit(Instruction::Branch {
            opcode: GOTO,
            target,
        })
    }

    pub(super) fn emit_cond_branch(
        &mut self,
        opcode: u8,
        target: Label,
    ) -> Result<(), CodegenError> {
        assert!(
            is_cond_branch_opcode(opcode),
            "expected conditional branch opcode, got {opcode:#x}"
        );
        if !self.is_reachable {
            return Ok(());
        }
        let anchor = InstructionAnchor(self.instructions.len());
        self.emit(Instruction::Branch { opcode, target })?;
        let locals = self.locals.id();
        let stack = self.frame_stack_id();
        self.fallthrough_frames.push(FallthroughFrameReq {
            branch: anchor,
            locals,
            stack,
        });
        Ok(())
    }

    pub(super) fn emit_table_switch(
        &mut self,
        low: i32,
        high: i32,
        default: Label,
        targets: Vec<Label>,
    ) -> Result<(), CodegenError> {
        assert!(low <= high, "tableswitch low ({low}) exceeds high ({high})");
        let expected_span = i64::from(high) - i64::from(low) + 1;
        assert_eq!(
            i64::try_from(targets.len()),
            Ok(expected_span),
            "tableswitch target count does not match high - low + 1"
        );
        if !self.is_reachable {
            return Ok(());
        }
        let anchor = InstructionAnchor(self.instructions.len());
        self.stack.apply(StackEffect::Pop(StackTy::Int), anchor)?;
        self.record_branches(targets.iter().copied().chain([default]));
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
        Ok(())
    }

    pub(super) fn emit_lookup_switch(
        &mut self,
        default: Label,
        entries: Vec<(i32, Label)>,
    ) -> Result<(), CodegenError> {
        assert!(
            entries.windows(2).all(|w| w[0].0 < w[1].0),
            "lookupswitch keys must be strictly ascending signed i32"
        );
        if !self.is_reachable {
            return Ok(());
        }
        let anchor = InstructionAnchor(self.instructions.len());
        self.stack.apply(StackEffect::Pop(StackTy::Int), anchor)?;
        self.record_branches(entries.iter().map(|&(_, target)| target).chain([default]));
        let id = LookupSwitchId(
            u32::try_from(self.lookup_switches.len()).expect("lookupswitch side table exceeds u32"),
        );
        self.lookup_switches
            .push(LookupSwitchData { default, entries });
        let recorded = self.record(Instruction::LookupSwitch(id));
        debug_assert_eq!(recorded, anchor);
        Ok(())
    }

    pub(super) fn assert_stack_empty(&self) {
        assert!(
            self.stack.is_empty(),
            "statement boundary has a live operand-stack value"
        );
    }

    pub(super) fn widen_stack_top(&mut self, target: StackValue) {
        if self.is_reachable {
            self.stack.widen_top(target, self.classes);
        }
    }

    pub(super) fn set_pending_line(&mut self, line: u32) {
        if self.is_reachable {
            self.pending_line = u16::try_from(line).ok();
        }
    }

    /// Give the current types to labels to which the current position can jump or continue.
    fn record_branches(&mut self, targets: impl IntoIterator<Item = Label>) {
        let stack = self.frame_stack_id();
        for target in targets {
            let label = &mut self.labels[target.0];
            let previous = label.entry;
            if let Some(previous) = previous {
                assert_eq!(previous.stack, stack, "the stacks at a label differ");
            }
            match (label.position, previous) {
                (None, previous) => {
                    let previous = previous.map(|it| it.locals);
                    let locals = self.locals.join(previous, label.first_free_local);
                    label.entry = Some(LabelEntry { locals, stack });
                }
                (Some(_), Some(head)) => self.locals.assert_loop(head.locals),
                (Some(_), None) => panic!("branch back to an unreachable position"),
            }
        }
    }

    /// Intern the current operand stack.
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

    /// Replace each `goto` to the code that follows it anyway.
    fn omit_jumps_to_next(&mut self) {
        // The first instruction with code behind the current one.
        let mut next = self.instructions.len();
        for index in (0..self.instructions.len()).rev() {
            if let Instruction::Branch {
                opcode: GOTO,
                target,
            } = self.instructions[index]
                && (index + 1..=next).contains(&self.label_position(target).0)
            {
                self.instructions[index] = Instruction::JumpToNext { target };
            } else {
                next = index;
            }
        }
    }

    fn encoded_len(&self, instruction: Instruction, pc: usize, widened: bool) -> usize {
        match (widened, instruction) {
            (true, Instruction::Branch { opcode: GOTO, .. }) => 5,
            (true, Instruction::Branch { opcode, .. }) if is_cond_branch_opcode(opcode) => 8,
            (true, _) => unreachable!("non-branch instruction marked widened"),
            (false, Instruction::JumpToNext { .. }) => 0,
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
            Instruction::Branch { target, .. } | Instruction::JumpToNext { target } => f(target),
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

    /// The line at each offset that has an event. The last event at an offset counts.
    fn resolve_lines(&self, pcs: &[u16]) -> Vec<(u16, u16)> {
        let mut lines: Vec<(u16, u16)> = Vec::with_capacity(self.line_events.len());
        for event in &self.line_events {
            let pc = pcs[event.instruction.0];
            lines.pop_if(|last| last.0 == pc);
            lines.push((pc, event.line));
        }
        lines
    }

    /// The exception table, without the rows for a range that has no code.
    fn resolve_handlers(&self, pcs: &[u16]) -> Vec<ExceptionHandler> {
        self.handlers
            .iter()
            .filter(|entry| pcs[entry.start.0] != pcs[entry.end.0])
            .map(|entry| ExceptionHandler {
                start_pc: pcs[entry.start.0],
                end_pc: pcs[entry.end.0],
                handler_pc: pcs[self.label_position(entry.handler).0],
                catch_type: entry
                    .catch_type
                    .map(|it| it.internal_name(self.classes).to_owned()),
            })
            .collect()
    }

    fn resolve_frames(&self, pcs: &[u16], widened: &[bool]) -> Option<StackMapTable> {
        let classes = self.classes;
        // For each label that is the target of something, whether it needs a frame.
        let mut targets: Vec<Option<bool>> = vec![None; self.labels.len()];
        for &instruction in &self.instructions {
            let has_code = !matches!(instruction, Instruction::JumpToNext { .. });
            self.for_each_target(instruction, |target| {
                *targets[target.0].get_or_insert(false) |= has_code;
            });
        }
        for entry in &self.handlers {
            targets[entry.handler.0] = Some(true);
        }

        let mut active = Vec::with_capacity(self.label_frames.len());
        for req in &self.label_frames {
            if let Some(is_needed) = targets[req.label.0] {
                active.push(ActiveFrame {
                    pc: pcs[self.label_position(req.label).0],
                    locals: req.locals,
                    stack: req.stack,
                    is_label: true,
                    is_needed,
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
                        is_needed: true,
                    });
                }
            }
        }
        if !active.iter().any(|frame| frame.is_needed) {
            return None;
        }

        // The code behind a widened branch comes before a label at the same offset. The labels
        // stay in the order of their placement.
        active.sort_by_key(|entry| (entry.pc, entry.is_label));

        let mut locals_table = Vec::new();
        let mut table_ids: FxHashMap<LocalTypesId, LocalsId> = FxHashMap::default();
        let mut table_id = |id: LocalTypesId| {
            *table_ids.entry(id).or_insert_with(|| {
                let types = self.locals.stored(id);
                locals_table.push(verification_locals(types, pcs, classes));
                LocalsId(locals_table.len() - 1)
            })
        };
        let entry_locals = table_id(self.entry_locals);
        let stack_table: Vec<Vec<VerificationType>> = std::iter::once(Vec::new())
            .chain(
                self.frame_stacks
                    .iter()
                    .map(|stack| verification_stack(stack, pcs, classes)),
            )
            .collect();

        let frames = active
            .chunk_by(|first, second| first.pc == second.pc)
            .filter(|group| group.iter().any(|frame| frame.is_needed))
            .map(|group| {
                let frame = self.last_frame(group);
                StackFrame {
                    offset: frame.pc,
                    locals: table_id(frame.locals),
                    stack: frame.stack,
                }
            })
            .collect();
        Some(StackMapTable {
            locals_table,
            entry_locals,
            stack_table,
            frames,
        })
    }

    /// The frame for all that are requested at one offset. Each path through one of them reaches
    /// the last one, on the way to which code only widens the stack and drops locals.
    fn last_frame<'f>(&self, group: &'f [ActiveFrame]) -> &'f ActiveFrame {
        let (last, earlier) = group.split_last().expect("a group has a frame");
        for frame in earlier {
            assert!(
                self.is_stack_assignable(frame.stack, last.stack),
                "conflicting operand stacks requested at pc {}",
                last.pc
            );
            assert!(
                self.locals.is_part_of(last.locals, frame.locals),
                "conflicting locals requested at pc {}",
                last.pc
            );
        }
        last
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
                Instruction::JumpToNext { .. } => {}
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

    pub(super) fn finish(mut self) -> Result<AssembledCode, ClassfileError> {
        self.assert_stack_empty();
        assert!(
            !self.instructions.is_empty(),
            "assembled method must contain at least one instruction"
        );
        debug_assert!(
            self.labels.iter().all(|binding| binding.position.is_some()),
            "allocated branch label was never placed"
        );
        self.omit_jumps_to_next();
        let (widened, pcs) = self.relax_branches()?;
        let line_numbers = self.resolve_lines(&pcs);
        let exception_table = self.resolve_handlers(&pcs);
        let stack_map = self.resolve_frames(&pcs, &widened);
        let code = self.encode(&pcs, &widened);
        Ok(AssembledCode {
            code,
            exception_table,
            line_numbers,
            stack_map,
            max_stack: self.max_stack,
            max_locals: self.locals.max_locals(),
        })
    }
}

fn verification_locals(
    locals: &LocalTypes,
    pcs: &[u16],
    classes: &ClassTable<'_>,
) -> Vec<VerificationType> {
    locals
        .entries()
        .map(|entry| {
            entry.map_or(VerificationType::Top, |value| {
                verification_type(value, pcs, classes)
            })
        })
        .collect()
}

/// Convert a stack requested by a frame.
fn verification_stack(
    stack: &OperandStack,
    pcs: &[u16],
    classes: &ClassTable<'_>,
) -> Vec<VerificationType> {
    stack
        .iter()
        .map(|&value| verification_type(value, pcs, classes))
        .collect()
}

/// `pcs` holds the final instruction offsets, which identify uninitialized objects.
fn verification_type(value: StackValue, pcs: &[u16], classes: &ClassTable<'_>) -> VerificationType {
    match value {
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
    }
}

fn push_u16(code: &mut Vec<u8>, v: u16) {
    code.extend_from_slice(&v.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU8;

    use super::*;
    use crate::codegen::instruction::{
        AALOAD, AASTORE, ACONST_NULL, ALOAD_0, ARRAYLENGTH, BALOAD, BASTORE, CALOAD, CASTORE,
        DALOAD, DASTORE, DCONST_0, DRETURN, DUP, DUP_X2, DUP2, DUP2_X2, FALOAD, FASTORE, FCONST_0,
        FRETURN, I2L, IADD, IALOAD, IASTORE, ICONST_0, ICONST_1, IFEQ, IFNE, INVOKESTATIC,
        INVOKEVIRTUAL, IRETURN, ISTORE, ISTORE_0, LALOAD, LASTORE, LCONST_0, LDC2_W, LNEG, LRETURN,
        LSHL, POP, POP2, PrimitiveArrayCode, RETURN, SALOAD, SASTORE,
    };
    use crate::sema::subtyping::least_upper_bound;
    use crate::source_type::SourceType;
    use crate::test_library::standard;
    use crate::types::{ArrayElement, ArrayType};

    const OBJECT: ThisClass = ThisClass {
        ty: ClassType::Object,
        superclass: ClassType::Object,
    };

    fn new_emitter() -> Emitter<'static> {
        Emitter::new(Box::leak(Box::default()), OBJECT, None, std::iter::empty()).0
    }

    #[test]
    fn a_constructor_calls_that_of_the_given_superclass() {
        let mut classes = ClassTable::default();
        let superclass = ClassType::Source(classes.declare("", "C", 0).unwrap());
        let this_class = ThisClass {
            ty: ClassType::String,
            superclass,
        };
        let this = Some(StackValue::UninitializedThis);
        let mut emitter = Emitter::new(&classes, this_class, this, std::iter::empty()).0;
        emitter
            .emit(Emission::push(Instruction::Simple(ALOAD_0), emitter.this()))
            .unwrap();
        emitter
            .emit(Emission::construct(1, superclass, Vec::new()))
            .unwrap();
        assert_eq!(emitter.this(), StackValue::Class(ClassType::String));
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
        emitter.place_label(target);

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
    fn code_is_reachable_through_a_branch_or_the_instruction_before_it() {
        let mut emitter = new_emitter();
        let unused = emitter.new_label();
        let end = emitter.new_label();
        emitter.emit_goto(end).unwrap();
        assert!(!emitter.is_reachable());
        emitter.place_label(unused);
        assert!(!emitter.is_reachable());
        emitter.place_label(end);
        assert!(emitter.is_reachable());
        emitter.emit(Instruction::Simple(RETURN)).unwrap();
        assert!(!emitter.is_reachable());
    }

    #[test]
    fn nothing_has_an_effect_at_an_unreachable_position() {
        let int = StackValue::Primitive(StackTy::Int);
        let mut emitter = new_emitter();
        let slot = emitter.locals.take(1).unwrap();
        let merge = emitter.new_label();
        let unused = emitter.new_label();
        emitter.set_pending_line(1);
        emitter.emit(Instruction::Simple(ICONST_1)).unwrap();
        emitter.emit(Instruction::Simple(ICONST_1)).unwrap();
        emitter.emit_goto(merge).unwrap();
        emitter.set_pending_line(2);
        emitter
            .emit_store(Instruction::Simple(ISTORE_0), slot, int)
            .unwrap();
        emitter.emit_cond_branch(IFEQ, unused).unwrap();
        emitter
            .emit_table_switch(0, 0, unused, vec![unused])
            .unwrap();
        emitter
            .emit_lookup_switch(unused, vec![(0, unused)])
            .unwrap();
        emitter.widen_stack_top(int);
        emitter.emit(Instruction::Simple(RETURN)).unwrap();
        emitter.place_label(unused);
        assert!(!emitter.is_reachable());
        assert_eq!(emitter.locals.get(slot), None);
        assert!(emitter.fallthrough_frames.is_empty());
        // The label has the stack of the jump to it.
        emitter.place_label(merge);
        emitter.emit(Instruction::Simple(IADD)).unwrap();
        emitter.emit(Instruction::Simple(POP)).unwrap();
        emitter.emit(Instruction::Simple(RETURN)).unwrap();

        let assembled = emitter.finish().unwrap();
        assert_eq!(assembled.code, [ICONST_1, ICONST_1, IADD, POP, RETURN]);
        assert_eq!(assembled.line_numbers, [(0, 1)]);
        assert!(assembled.stack_map.is_none());
    }

    #[test]
    fn a_jump_to_the_code_behind_it_is_omitted() {
        let int = StackValue::Primitive(StackTy::Int);
        let mut emitter = new_emitter();
        let slot = emitter.locals.take(1).unwrap();
        let [other, end] = [(); 2].map(|()| emitter.new_label());
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter.emit(Instruction::Simple(ICONST_1)).unwrap();
        emitter
            .emit_store(Instruction::Simple(ISTORE_0), slot, int)
            .unwrap();
        emitter.emit_cond_branch(IFEQ, other).unwrap();
        emitter.locals.set(slot, StackValue::Null);
        // Between the first jump and its target there is only the second one.
        emitter.set_pending_line(1);
        emitter.emit_goto(end).unwrap();
        emitter.place_label(other);
        assert_eq!(emitter.locals.get(slot), Some(int));
        emitter.set_pending_line(2);
        emitter.emit_goto(end).unwrap();
        emitter.place_label(end);
        emitter.set_pending_line(3);
        emitter.emit(Instruction::Simple(RETURN)).unwrap();

        let assembled = emitter.finish().unwrap();
        assert_eq!(
            assembled.code,
            [ICONST_0, ICONST_1, ISTORE_0, IFEQ, 0, 3, RETURN]
        );
        assert_eq!(assembled.line_numbers, [(6, 3)]);
        // The first path does not have the local variable of the label `other`.
        let stack_map = assembled.stack_map.expect("expected stack map");
        assert_eq!(stack_map.frames.len(), 1);
        assert!(stack_map.locals_table[stack_map.frames[0].locals.0].is_empty());
    }

    #[test]
    #[should_panic(expected = "the stacks at a label differ")]
    fn all_paths_to_a_label_have_the_same_stack() {
        let mut emitter = new_emitter();
        let label = emitter.new_label();
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter.emit_cond_branch(IFEQ, label).unwrap();
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter.place_label(label);
    }

    #[test]
    fn unreferenced_label_at_same_pc_does_not_conflict_with_referenced_label() {
        let mut emitter = new_emitter();
        let unreferenced = emitter.new_label();
        let slot = emitter.locals.take(1).unwrap();
        emitter
            .locals
            .set(slot, StackValue::Primitive(StackTy::Int));
        let referenced = emitter.new_label();
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter.emit_cond_branch(IFEQ, referenced).unwrap();
        // Place the unreferenced label with both fewer locals and a non-empty stack
        // at the same PC as the referenced label; label-bound filtering must drop it.
        emitter.place_label(referenced);
        let after_ref = emitter.stack.clone();
        emitter
            .stack
            .push(StackValue::Primitive(StackTy::Int))
            .unwrap();
        emitter.place_label(unreferenced);
        emitter.stack = after_ref;
        emitter.emit(Instruction::Simple(RETURN)).unwrap();

        let assembled = emitter.finish().unwrap();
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

    /// Padding behind an instruction that does not complete.
    fn emit_padding(emitter: &mut Emitter, len: usize) {
        emitter.is_reachable = true;
        emit_stack_neutral_bytes(emitter, len);
    }

    #[test]
    fn set_pending_line_over_65535_clears_earlier_pending_line() {
        let mut emitter = new_emitter();
        emitter.set_pending_line(65_535);
        emitter.set_pending_line(65_536);
        emitter.emit(Instruction::Simple(RETURN)).unwrap();
        let assembled = emitter.finish().unwrap();
        assert!(assembled.line_numbers.is_empty());
    }

    #[test]
    fn relax_branches_handles_exact_forward_and_backward_signed_boundaries() {
        // Forward conditional: +32_767 stays narrow (0 fallthrough frames); +32_768 widens (+32_770 GOTO_W, 1 fallthrough).
        for (pad_bytes, expect_widened) in [(32_764usize, false), (32_765usize, true)] {
            let mut emitter = new_emitter();
            let target = emitter.new_label();
            emitter.set_pending_line(10);
            emitter.emit(Instruction::Simple(ICONST_0)).unwrap(); // pc 0 (1B)
            emitter.emit_cond_branch(IFEQ, target).unwrap(); // pc 1 (3B narrow -> target at 1 + 3 + pad_bytes)
            emitter.set_pending_line(15);
            emit_stack_neutral_bytes(&mut emitter, pad_bytes);
            emitter.place_label(target);
            emitter.set_pending_line(20);
            emitter.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = emitter.finish().unwrap();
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
            emitter.is_reachable = true;
            emitter.set_pending_line(15);
            emit_stack_neutral_bytes(&mut emitter, pad_bytes);
            emitter.place_label(target);
            emitter.set_pending_line(20);
            emitter.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = emitter.finish().unwrap();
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
            emitter.place_label(loop_head);
            emit_stack_neutral_bytes(&mut emitter, pad_bytes);
            emitter.emit(Instruction::Simple(ICONST_0)).unwrap(); // 1B -> branch at pad_bytes + 1
            let branch_pc = pad_bytes + 1;
            emitter.emit_cond_branch(IFEQ, loop_head).unwrap();
            emitter.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = emitter.finish().unwrap();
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
            emitter.place_label(loop_head);
            emit_stack_neutral_bytes(&mut emitter, pad_bytes);
            emitter.emit_goto(loop_head).unwrap();

            let assembled = emitter.finish().unwrap();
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
        // Cascading forward: A at pc 1 (+32_767 narrow), B at pc 5 (+32_768 narrow).
        // The first relaxation pass widens B (+5), shifting label_a to +32_772;
        // the next pass widens A (+5).
        let mut fwd = new_emitter();
        let label_a = fwd.new_label();
        let label_b = fwd.new_label();
        fwd.emit(Instruction::Simple(ICONST_0)).unwrap(); // pc 0
        fwd.emit_cond_branch(IFEQ, label_a).unwrap(); // pc 1
        fwd.emit(Instruction::Simple(ICONST_0)).unwrap(); // pc 4
        fwd.emit_cond_branch(IFEQ, label_b).unwrap(); // pc 5
        emit_stack_neutral_bytes(&mut fwd, 32_760); // pc 8..32_768
        fwd.place_label(label_a); // narrow 32_768
        emit_stack_neutral_bytes(&mut fwd, 5); // narrow 32_768..32_773
        fwd.place_label(label_b); // narrow 32_773
        fwd.emit(Instruction::Simple(RETURN)).unwrap();

        let assembled = fwd.finish().unwrap();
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
        bwd.place_label(label_head); // pc 0
        bwd.emit(Instruction::Simple(ICONST_0)).unwrap(); // pc 0
        bwd.emit_cond_branch(IFEQ, label_far).unwrap(); // pc 1
        emit_stack_neutral_bytes(&mut bwd, 32_763); // pc 4..32_767
        bwd.emit(Instruction::Simple(ICONST_0)).unwrap(); // pc 32_767
        bwd.emit_cond_branch(IFEQ, label_head).unwrap(); // narrow pc 32_768 (delta_0 = -32_768)
        bwd.place_label(label_far); // narrow pc 32_771 (delta_0(A) = +32_770)
        bwd.emit(Instruction::Simple(RETURN)).unwrap();

        let assembled = bwd.finish().unwrap();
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
        // A label joins [Double, Integer] from its branch with [Long, Integer] from the code
        // before it to [Top, Top, Integer], and its frame replaces that of the widened branch
        // at the same offset. Narrow sibling conditionals emit zero fallthrough frames, and an
        // unreferenced label at the same PC or at end of code is dropped cleanly.
        let mut emitter = new_emitter();
        let long_target = emitter.new_label();
        let colliding_unref = emitter.new_label();
        let end_unref = emitter.new_label();
        let short_target = emitter.new_label();
        let wide = emitter.locals.take(2).unwrap();
        let int = emitter.locals.take(1).unwrap();
        emitter
            .locals
            .set(wide, StackValue::Primitive(StackTy::Double));
        emitter.locals.set(int, StackValue::Primitive(StackTy::Int));
        let colliding_ref = emitter.new_label();

        // Jump to colliding_ref with [Double, Integer].
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter.emit_cond_branch(IFEQ, colliding_ref).unwrap();
        // Widened conditional branch with [Long, Integer] fallthrough.
        emitter
            .locals
            .set(wide, StackValue::Primitive(StackTy::Long));
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter.emit_cond_branch(IFEQ, long_target).unwrap();
        // Immediately place colliding_ref AND colliding_unref (incompatible stack).
        emitter.place_label(colliding_ref);
        let snap = emitter.stack.clone();
        emitter
            .stack
            .push(StackValue::Primitive(StackTy::Float))
            .unwrap();
        emitter.place_label(colliding_unref);
        emitter.stack = snap;
        emit_stack_neutral_bytes(&mut emitter, 32_770);
        emitter.place_label(long_target);
        // Narrow sibling conditional after the long arm.
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter.emit_cond_branch(IFEQ, short_target).unwrap();
        emit_stack_neutral_bytes(&mut emitter, 6);
        emitter.place_label(short_target);
        emitter.emit(Instruction::Simple(RETURN)).unwrap();
        emitter.place_label(end_unref);

        let assembled = emitter.finish().unwrap();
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
        // Straight-line exact 65_535 succeeds; 65_536 fails with exact len.
        let mut ok_narrow = new_emitter();
        emit_stack_neutral_bytes(&mut ok_narrow, 65_534);
        ok_narrow.emit(Instruction::Simple(RETURN)).unwrap();
        let assembled = ok_narrow.finish().unwrap();
        assert_eq!(assembled.code.len(), 65_535);

        let mut over_narrow = new_emitter();
        emit_stack_neutral_bytes(&mut over_narrow, 65_535);
        over_narrow.emit(Instruction::Simple(RETURN)).unwrap();
        assert_eq!(
            over_narrow.finish().err(),
            Some(ClassfileError::CodeTooLarge { len: 65_536 })
        );

        // Multi-instruction overflow reports the full accumulated byte length, not an early loop stop.
        let mut over_multi = new_emitter();
        emit_stack_neutral_bytes(&mut over_multi, 65_541);
        over_multi.emit(Instruction::Simple(RETURN)).unwrap();
        assert_eq!(
            over_multi.finish().err(),
            Some(ClassfileError::CodeTooLarge { len: 65_542 })
        );

        // Post-widening exact 65_535 (narrow 65_530 + 5) succeeds.
        let mut ok_widened = new_emitter();
        let target_ok = ok_widened.new_label();
        ok_widened.emit(Instruction::Simple(ICONST_0)).unwrap(); // 1B
        ok_widened.emit_cond_branch(IFEQ, target_ok).unwrap(); // 3B -> 8B (+5)
        emit_stack_neutral_bytes(&mut ok_widened, 65_525); // 1 + 3 + 65_525 + 1 = 65_530 narrow
        ok_widened.place_label(target_ok);
        ok_widened.emit(Instruction::Simple(RETURN)).unwrap();
        let assembled = ok_widened.finish().unwrap();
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
        over_widened.emit_cond_branch(IFEQ, target_over).unwrap(); // 3B -> 8B (+5)
        emit_stack_neutral_bytes(&mut over_widened, 65_526); // 1 + 3 + 65_526 + 1 = 65_531 narrow
        over_widened.place_label(target_over);
        over_widened.emit(Instruction::Simple(RETURN)).unwrap();
        assert_eq!(
            over_widened.finish().err(),
            Some(ClassfileError::CodeTooLarge { len: 65_536 })
        );
    }

    #[test]
    #[should_panic(expected = "assembled method must contain at least one instruction")]
    fn empty_emitter_finish_panics() {
        let _ = new_emitter().finish();
    }

    #[test]
    #[should_panic(expected = "conditional branch cannot be the final instruction")]
    fn trailing_conditional_branch_panics() {
        let mut emitter = new_emitter();
        let target = emitter.new_label();
        emitter.place_label(target);
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter.emit_cond_branch(IFEQ, target).unwrap();
        let _ = emitter.finish();
    }

    #[test]
    #[should_panic(expected = "branch target cannot land at end of code")]
    fn referenced_end_label_panics_before_code_too_large() {
        let mut emitter = new_emitter();
        let end = emitter.new_label();
        emitter.emit_goto(end).unwrap();
        // Oversized body (> 65_535 bytes) proves upfront invariant panic takes precedence over CodeTooLarge.
        emit_padding(&mut emitter, 66_000);
        emitter.place_label(end);
        let _ = emitter.finish();
    }

    #[test]
    #[should_panic(expected = "expected conditional branch opcode")]
    fn emit_cond_branch_rejects_goto() {
        let mut emitter = new_emitter();
        let target = emitter.new_label();
        let _ = emitter.emit_cond_branch(GOTO, target);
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
            component(array_value(ClassType::Object, 1)),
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
            emitter.finish().unwrap().code,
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
            emitter.finish().unwrap().code,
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
            shared.emit_cond_branch(IFEQ, label).unwrap();
            emit_stack_neutral_bytes(&mut shared, 3);
            shared.place_label(label);
        }
        shared.emit(Instruction::Simple(POP)).unwrap();
        shared.emit(Instruction::Simple(RETURN)).unwrap();
        let map = shared.finish().unwrap().stack_map.unwrap();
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
                emitter.emit_cond_branch(IFEQ, label).unwrap();
                emitter.emit(Instruction::Simple(POP)).unwrap();
            }
            for (label, value) in labels.into_iter().zip(stacks) {
                emitter.stack.push(value).unwrap();
                emitter.place_label(label);
                emitter.stack.pop_raw(InstructionAnchor(0));
            }
            emitter.emit(Instruction::Simple(RETURN)).unwrap();
            let map = emitter.finish().unwrap().stack_map.unwrap();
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

    /// The classes, and the arrays of them.
    fn with_arrays(elements: &[ClassType]) -> Vec<SourceType> {
        let dims = [0, 1, 2, 3, 254, 255].into_iter();
        let arrays = |dims| {
            let elements = elements.iter();
            elements.map(move |&it| SourceType::with_dims(it.into(), dims))
        };
        dims.flat_map(arrays).collect()
    }

    #[test]
    fn assignability_matches_conditional_types() {
        let mut classes = ClassTable::default();
        let source = ClassType::Source(classes.declare("", "C", 0).unwrap());
        let primitives = [
            PrimitiveType::Int,
            PrimitiveType::Long,
            PrimitiveType::Boolean,
        ];
        let array = |element: PrimitiveType, dims| SourceType::with_dims(element.into(), dims);
        let bound = |types: &[SourceType]| {
            let types: Vec<_> = types.iter().map(|&it| classes.upper(it)).collect();
            least_upper_bound(&classes, &types).unwrap().unwrap().ty()
        };
        let value = |ty: SourceType| StackValue::from_type(ty.erasure(&classes)).unwrap();
        let widens =
            |from: SourceType, to: SourceType| value(from).is_assignable_to(&value(to), &classes);

        let mut exact = with_arrays(&[ClassType::Object, ClassType::String, source]);
        for dims in [1, 2, 3, 254, 255] {
            exact.extend(primitives.map(|ty| array(ty, dims)));
        }
        // Every reference widens to an interface, and to the class of an intersection.
        let mut others = with_arrays(&[classes.class_type("java/io/Serializable").unwrap()]);
        others.extend(
            [1, 2].map(|dims| bound(&[array(primitives[0], dims), array(primitives[1], dims)])),
        );
        for &a in exact.iter().chain(&others) {
            for &b in exact.iter().chain(&others) {
                let bound = bound(&[a, b]);
                assert!(widens(a, bound) && widens(b, bound), "{a:?} with {b:?}");
            }
            for &b in &exact {
                let is_bound = value(bound(&[a, b])) == value(b);
                assert_eq!(widens(a, b), is_bound, "{a:?} to {b:?}");
            }
        }
    }

    #[test]
    fn switch_instructions_align_across_all_four_pc_residues() {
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
                emitter.place_label(l0);
                emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
                emitter.emit(Instruction::Simple(ISTORE_0)).unwrap();
                emitter.place_label(l1);
                emitter.emit(Instruction::Simple(ICONST_1)).unwrap();
                emitter.emit(Instruction::Simple(ISTORE_0)).unwrap();
                emitter.place_label(def);
                emitter.emit(Instruction::Simple(RETURN)).unwrap();

                let assembled = emitter.finish().unwrap();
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
        for is_table in [true, false] {
            // Padding shrinkage (3 -> 0): preceding GOTO (+2) and conditional (+5) widen
            // by +7 total, shifting the switch from narrow pc 12 (pad 3) to widened pc 19 (pad 0).
            let mut shrink = new_emitter();
            let far1 = shrink.new_label();
            let far2 = shrink.new_label();
            let def = shrink.new_label();
            let case0 = shrink.new_label();
            shrink.emit_goto(far1).unwrap(); // narrow 0 (3B -> 5B)
            shrink.is_reachable = true;
            shrink.emit(Instruction::Simple(ICONST_0)).unwrap(); // narrow 3
            shrink.emit_cond_branch(IFEQ, far2).unwrap(); // narrow 4 (3B -> 8B)
            emit_stack_neutral_bytes(&mut shrink, 4); // narrow 7..11
            shrink.emit(Instruction::Simple(ICONST_0)).unwrap(); // narrow 11
            // Switch at narrow pc 12 (12 % 4 == 0 -> pad 3), widened pc 19 (19 % 4 == 3 -> pad 0).
            if is_table {
                shrink.emit_table_switch(0, 0, def, vec![case0]).unwrap();
            } else {
                shrink.emit_lookup_switch(def, vec![(0, case0)]).unwrap();
            }
            emit_padding(&mut shrink, 32_760);
            shrink.place_label(case0);
            shrink.emit(Instruction::Simple(ICONST_1)).unwrap();
            shrink.emit(Instruction::Simple(ISTORE_0)).unwrap();
            shrink.place_label(far1);
            shrink.place_label(far2);
            shrink.place_label(def);
            shrink.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = shrink.finish().unwrap();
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
            fwd_grow.emit_cond_branch(IFEQ, far).unwrap(); // narrow 1 (3B -> 8B, +5)
            fwd_grow.emit_goto(outer_target).unwrap(); // narrow 4 (widens to pc 9 after far widens)
            emit_padding(&mut fwd_grow, 3); // narrow 7..10
            fwd_grow.emit(Instruction::Simple(ICONST_0)).unwrap(); // narrow 10
            // Switch at narrow pc 11 (11 % 4 == 3 -> pad 0, len 17).
            // After far widens (+5): outer at 9, switch at 16 (pad 3 -> len 20, +3 growth!),
            // pushing outer's narrow distance from 32_767 to 32_770 (> i16::MAX), forcing outer to widen!
            if is_table {
                fwd_grow.emit_table_switch(0, 0, def, vec![case0]).unwrap();
            } else {
                fwd_grow.emit_lookup_switch(def, vec![(0, case0)]).unwrap();
            }
            fwd_grow.place_label(case0);
            // narrow outer at 4 -> narrow switch ends at 11 + 17 = 28.
            // Want narrow outer_target at 4 + 32_767 = 32_771 -> pad 32_771 - 28 = 32_743 bytes.
            emit_stack_neutral_bytes(&mut fwd_grow, 32_743);
            fwd_grow.place_label(outer_target);
            emit_stack_neutral_bytes(&mut fwd_grow, 10);
            fwd_grow.place_label(far);
            fwd_grow.place_label(def);
            fwd_grow.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = fwd_grow.finish().unwrap();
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
            bwd_grow.emit_cond_branch(IFEQ, far).unwrap(); // narrow 1 (3B -> 8B, +5)
            bwd_grow.place_label(loop_head); // narrow 4 (widens to 9)
            emit_stack_neutral_bytes(&mut bwd_grow, 6); // narrow 4..10
            bwd_grow.emit(Instruction::Simple(ICONST_0)).unwrap(); // narrow 10
            // Switch at narrow pc 11 (pad 0, len 17) -> widened pc 16 (pad 3, len 20, +3 growth!).
            if is_table {
                bwd_grow.emit_table_switch(0, 0, def, vec![case0]).unwrap();
            } else {
                bwd_grow.emit_lookup_switch(def, vec![(0, case0)]).unwrap();
            }
            bwd_grow.place_label(case0);
            // Narrow loop_head at 4, switch ends at 28. Want narrow back GOTO at 4 + 32_768 = 32_772
            // -> pad 32_772 - 28 = 32_744 bytes. After far widens (+5), switch grows +3 so back GOTO
            // lands at 9 + 32_771 = 32_780 (offset -32_771 < -32_768), cascading to GOTO_W!
            emit_stack_neutral_bytes(&mut bwd_grow, 32_744);
            bwd_grow.emit_goto(loop_head).unwrap();
            bwd_grow.place_label(far);
            bwd_grow.place_label(def);
            bwd_grow.emit(Instruction::Simple(RETURN)).unwrap();

            let assembled = bwd_grow.finish().unwrap();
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
            emitter.place_label(case0);
            emitter.place_label(def);
            emitter.emit(Instruction::Simple(RETURN)).unwrap();
            assert!(matches!(
                emitter.finish(),
                Err(ClassfileError::CodeTooLarge { len }) if len > 65_535
            ));
        }
    }

    #[test]
    fn null_is_assignable_to_each_reference_type() {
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
        let mut emitter = Emitter::new(classes, OBJECT, None, std::iter::empty()).0;
        let labels = stacks.map(|_| emitter.new_label());
        for (label, value) in labels.into_iter().zip(stacks) {
            emitter.stack.push(value).unwrap();
            emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
            emitter.emit_cond_branch(IFEQ, label).unwrap();
            emitter.emit(Instruction::Simple(POP)).unwrap();
        }
        let far = emitter.new_label();
        emitter.stack.push(widened).unwrap();
        emitter.emit(Instruction::Simple(ICONST_0)).unwrap();
        emitter.emit_cond_branch(IFEQ, far).unwrap();
        for (label, value) in labels.into_iter().zip(stacks) {
            emitter.stack.pop_raw(InstructionAnchor(0));
            emitter.stack.push(value).unwrap();
            emitter.place_label(label);
        }
        emit_stack_neutral_bytes(&mut emitter, 32_770);
        emitter.stack.pop_raw(InstructionAnchor(0));
        emitter.stack.push(widened).unwrap();
        emitter.place_label(far);
        emitter.emit(Instruction::Simple(POP)).unwrap();
        emitter.emit(Instruction::Simple(RETURN)).unwrap();
        let map = emitter.finish().unwrap().stack_map.unwrap();
        assert_eq!(map.frames.len(), 2);
        map.stack_table[map.frames[0].stack.0].clone()
    }

    /// A table with `RuntimeException` and its superclass `Exception`.
    fn exceptions() -> (&'static ClassTable<'static>, [StackValue; 2]) {
        let classes: &ClassTable<'_> = Box::leak(Box::new(ClassTable::new(standard())));
        let values = ["java/lang/RuntimeException", "java/lang/Exception"].map(|name| {
            let class = classes.library().require(classes.types(), name).unwrap();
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
