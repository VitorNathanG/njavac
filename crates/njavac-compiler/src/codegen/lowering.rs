mod body;
mod condition;
mod emit;

use crate::ast::{ExprArena, Method, Type};
use crate::classfile::{CodeAttribute, ConstantPool, Method as CfMethod};
use crate::diagnostic::CompileResult;
use crate::sema::{Analysis, FrameLocalsId, InvocationKind, MethodInfo, ResolvedInvocation};
use crate::span::Span;

use super::CodegenError;
use super::assembler::Emitter;
use super::instruction::*;
use super::stack::StackValue;

/// The implicit default constructor: `aload_0; invokespecial super.<init>; return`.
pub(super) fn gen_init(
    cp: &mut ConstantPool,
    invocation: &ResolvedInvocation,
    class_line: u32,
    class_span: Span,
) -> CompileResult<CfMethod> {
    gen_init_inner(cp, invocation, class_line).map_err(|err| err.into_diagnostic(class_span))
}

fn gen_init_inner(
    cp: &mut ConstantPool,
    invocation: &ResolvedInvocation,
    class_line: u32,
) -> Result<CfMethod, CodegenError> {
    let mut emitter = Emitter::new();
    emitter.set_pending_line(class_line);
    emitter.emit(Emission::push(
        Instruction::Simple(ALOAD_0),
        StackValue::UninitializedThis,
    ))?;
    let init_ref = cp.methodref(
        invocation.owner(),
        invocation.member(),
        invocation.descriptor(),
    )?;
    emitter.emit(Emission::invoke(
        invocation_opcode(invocation.kind()),
        init_ref,
        StackValue::UninitializedThis,
        invocation.parameter_types().next().map(stack_value),
        stack_value_or_void(invocation.return_type()),
    ))?;
    emitter.emit(Instruction::Simple(RETURN))?;
    let assembled = emitter.finish_straight_line()?;

    Ok(CfMethod::with_code(
        0x0001, // ACC_PUBLIC
        "<init>",
        "()V",
        CodeAttribute::new(
            assembled.max_stack,
            1,
            assembled.code,
            assembled.line_numbers,
            assembled.stack_map,
        ),
    ))
}

fn invocation_opcode(kind: InvocationKind) -> u8 {
    match kind {
        InvocationKind::Virtual => INVOKEVIRTUAL,
        InvocationKind::Special => INVOKESPECIAL,
    }
}

fn stack_value(ty: &Type) -> StackValue {
    StackValue::from_type(ty).expect("void used as an operand-stack value")
}

fn stack_value_or_void(ty: &Type) -> Option<StackValue> {
    StackValue::from_type(ty)
}

/// Emit one method body.
pub(super) fn gen_method(
    cp: &mut ConstantPool,
    method: &Method,
    analysis: &Analysis,
    info: &MethodInfo,
    exprs: &ExprArena,
) -> CompileResult<CfMethod> {
    let mut g = Gen {
        cp,
        analysis,
        info,
        exprs,
        emitter: Emitter::new(),
        control_stack: Vec::new(),
        codegen_reachable: true,
    };

    for stmt in &method.body {
        g.gen_stmt(stmt)?;
    }
    debug_assert!(g.control_stack.is_empty());

    // Emit the trailing `return` mapped to the closing brace only when method
    // fallthrough is bytecode-reachable; diverging bodies omit unreachable tails.
    if g.codegen_reachable {
        g.mark_line(method.close_line);
        g.emit_op(RETURN)
            .map_err(|err| err.into_diagnostic(method.name_span))?;
    }
    let assembled = g
        .emitter
        .finish(info.frame_locals_table(), info.entry_frame_locals_id())
        .map_err(|err| CodegenError::from(err).into_diagnostic(method.name_span))?;

    Ok(CfMethod::with_code(
        0x0009, // ACC_PUBLIC | ACC_STATIC
        method.name.clone(),
        descriptor_of(method),
        CodeAttribute::new(
            assembled.max_stack,
            info.max_locals,
            assembled.code,
            assembled.line_numbers,
            assembled.stack_map,
        ),
    ))
}

/// Build the JVM method descriptor from the parsed signature.
fn descriptor_of(method: &Method) -> String {
    let mut d = String::from("(");
    for parameter in &method.params {
        parameter.ty.write_descriptor(&mut d);
    }
    d.push(')');
    method.return_type.write_descriptor(&mut d);
    d
}

enum ContinueTarget {
    Unreachable,
    Direct(Label),
    Lazy(Option<Label>),
}

enum ControlLabels<'m> {
    Labeled {
        name: &'m str,
        break_label: Option<Label>,
    },
    Loop {
        immediate_label: Option<&'m str>,
        continue_target: ContinueTarget,
        break_label: Option<Label>,
    },
    Switch {
        break_label: Option<Label>,
    },
}

/// Per-method lowering state. The emitter owns the ordered computational operand
/// stack and its verifier projection; lowering passes explicit per-target
/// `FrameLocalsId` snapshots from `Analysis` and `MethodInfo`.
struct Gen<'a, 'm> {
    cp: &'a mut ConstantPool,
    analysis: &'a Analysis,
    info: &'a MethodInfo,
    exprs: &'a ExprArena,
    emitter: Emitter,
    control_stack: Vec<ControlLabels<'m>>,
    codegen_reachable: bool,
}

impl<'m> Gen<'_, 'm> {
    /// Replace the pending `LineNumberTable` line for the next emitted
    /// instruction; lines above 65,535 clear the pending line.
    fn mark_line(&mut self, line: u32) {
        self.emitter.set_pending_line(line);
    }

    /// Emit one fixed, operand-free instruction through the physical chokepoint.
    fn emit_op(&mut self, opcode: u8) -> Result<(), CodegenError> {
        self.emitter.emit(Instruction::Simple(opcode))?;
        Ok(())
    }

    /// Reserve a fresh, not-yet-placed label.
    fn new_label(&mut self) -> Label {
        self.emitter.new_label()
    }

    /// Bind a label at the current instruction boundary and record its frame.
    fn place_label_with_frame(&mut self, label: Label, locals: FrameLocalsId) {
        self.emitter.place_label_with_frame(label, locals);
    }

    /// Emit an unconditional `goto` whose target remains symbolic until final layout.
    fn emit_goto(&mut self, label: Label) -> Result<(), CodegenError> {
        self.emitter.emit_goto(label)?;
        Ok(())
    }

    /// Emit a conditional branch whose target remains symbolic until final layout.
    fn emit_cond_branch(
        &mut self,
        opcode: u8,
        label: Label,
        locals: FrameLocalsId,
    ) -> Result<(), CodegenError> {
        self.emitter.emit_cond_branch(opcode, label, locals)?;
        Ok(())
    }

    fn resolve_break_label(&mut self, label: Option<&str>) -> Label {
        let target_idx = match label {
            None => self
                .control_stack
                .iter()
                .rposition(|entry| {
                    matches!(
                        entry,
                        ControlLabels::Loop { .. } | ControlLabels::Switch { .. }
                    )
                })
                .expect("validated unlabeled break lost its enclosing loop or switch"),
            Some(target_name) => self
                .control_stack
                .iter()
                .rposition(|entry| {
                    matches!(entry, ControlLabels::Labeled { name, .. } if *name == target_name)
                })
                .expect("validated labeled break lost its enclosing label"),
        };
        match &mut self.control_stack[target_idx] {
            ControlLabels::Labeled { break_label, .. }
            | ControlLabels::Loop { break_label, .. }
            | ControlLabels::Switch { break_label } => {
                *break_label.get_or_insert_with(|| self.emitter.new_label())
            }
        }
    }

    fn resolve_continue_label(&mut self, label: Option<&str>) -> Label {
        let target_idx = match label {
            None => self
                .control_stack
                .iter()
                .rposition(|entry| matches!(entry, ControlLabels::Loop { .. }))
                .expect("validated unlabeled continue lost its enclosing loop"),
            Some(target_name) => self
                .control_stack
                .iter()
                .rposition(|entry| {
                    matches!(
                        entry,
                        ControlLabels::Loop {
                            immediate_label: Some(name),
                            ..
                        } if *name == target_name
                    )
                })
                .expect("validated labeled continue lost its enclosing loop"),
        };
        match &mut self.control_stack[target_idx] {
            ControlLabels::Loop {
                continue_target: ContinueTarget::Direct(lbl),
                ..
            } => *lbl,
            ControlLabels::Loop {
                continue_target: ContinueTarget::Lazy(slot),
                ..
            } => *slot.get_or_insert_with(|| self.emitter.new_label()),
            ControlLabels::Loop {
                continue_target: ContinueTarget::Unreachable,
                ..
            } => panic!("reachable continue targeted an unreachable loop header"),
            _ => unreachable!(),
        }
    }
}
