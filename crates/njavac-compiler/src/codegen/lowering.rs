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
    };

    for stmt in &method.body {
        g.gen_stmt(stmt)?;
    }

    // Every void method ends with an appended `return`, mapped to the closing brace.
    g.mark_line(method.close_line);
    g.emit_op(RETURN)
        .map_err(|err| err.into_diagnostic(method.name_span))?;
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

/// Per-method lowering state. The emitter owns the ordered computational operand
/// stack and its verifier projection; lowering passes explicit per-target
/// `FrameLocalsId` snapshots from `Analysis` and `MethodInfo`.
struct Gen<'a> {
    cp: &'a mut ConstantPool,
    analysis: &'a Analysis,
    info: &'a MethodInfo,
    exprs: &'a ExprArena,
    emitter: Emitter,
}

impl<'a> Gen<'a> {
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
}
