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
        semantic_locals: None,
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
/// stack and its verifier projection; lowering only restores opaque path snapshots.
struct Gen<'a> {
    cp: &'a mut ConstantPool,
    analysis: &'a Analysis,
    info: &'a MethodInfo,
    exprs: &'a ExprArena,
    emitter: Emitter,
    /// Active statement's materialized verifier-local snapshot when the current
    /// lowering point emits control flow; cleared outside statements.
    semantic_locals: Option<FrameLocalsId>,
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
    fn place_label_with_frame(&mut self, label: Label) {
        let locals = self
            .semantic_locals
            .expect("control-flow label emitted without materialized frame locals");
        self.emitter.place_label_with_frame(label, locals);
    }

    /// Emit an unconditional `goto` whose target remains symbolic until final layout.
    fn emit_goto(&mut self, label: Label) -> Result<(), CodegenError> {
        self.emitter.emit_goto(label)?;
        Ok(())
    }

    /// Emit a conditional branch whose target remains symbolic until final layout.
    fn emit_cond_branch(&mut self, opcode: u8, label: Label) -> Result<(), CodegenError> {
        let locals = self
            .semantic_locals
            .expect("conditional branch emitted without materialized frame locals");
        self.emitter.emit_cond_branch(opcode, label, locals)?;
        Ok(())
    }

    fn install_stmt_entry(&mut self, span: Span) {
        self.semantic_locals = self.info.stmt_entry_frame_locals_id(span);
    }

    fn install_stmt_exit(&mut self, span: Span) {
        self.semantic_locals = self.info.stmt_exit_frame_locals_id(span);
    }
}

#[cfg(test)]
mod tests {
    use super::Gen;
    use crate::classfile::ConstantPool;
    use crate::codegen::assembler::Emitter;
    use crate::codegen::instruction::{ICONST_0, IFEQ};

    fn with_lowered_branching_stmt(check: impl FnOnce(&mut Gen<'_>)) {
        let source = "public class X { public static void main(String[] args) { int i0 = 1; int i1 = 2; boolean out = i0 < i1; } }";
        let tokens = crate::lexer::lex(source).unwrap();
        let unit = crate::parser::parse(tokens).unwrap();
        let analysis = crate::sema::analyze(&unit).unwrap();
        let info = &analysis.methods[0];
        let body = &unit.class.methods[0].body;
        assert!(info.stmt_entry_frame_locals_id(body[2].span).is_some());

        let mut cp = ConstantPool::new();
        let mut g = Gen {
            cp: &mut cp,
            analysis: &analysis,
            info,
            exprs: &unit.exprs,
            emitter: Emitter::new(),
            semantic_locals: None,
        };
        assert!(g.semantic_locals.is_none());
        for stmt in body {
            g.gen_stmt(stmt).unwrap();
        }
        check(&mut g);
    }

    #[test]
    fn gen_stmt_clears_semantic_locals_after_branching_statement() {
        with_lowered_branching_stmt(|g| {
            assert!(g.semantic_locals.is_none());
        });
    }

    #[test]
    #[should_panic(expected = "control-flow label emitted without materialized frame locals")]
    fn place_label_with_frame_panics_after_gen_stmt_clears_semantic_locals() {
        with_lowered_branching_stmt(|g| {
            let label = g.new_label();
            g.place_label_with_frame(label);
        });
    }

    #[test]
    #[should_panic(expected = "conditional branch emitted without materialized frame locals")]
    fn emit_cond_branch_panics_after_gen_stmt_clears_semantic_locals() {
        with_lowered_branching_stmt(|g| {
            // Push an Int first so operand-stack underflow cannot mask the missing-locals panic.
            g.emit_op(ICONST_0).unwrap();
            let label = g.new_label();
            let _ = g.emit_cond_branch(IFEQ, label);
        });
    }
}
