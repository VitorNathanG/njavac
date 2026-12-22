mod array;
mod body;
mod concat;
mod condition;
mod emit;

#[cfg(test)]
pub(super) use concat::concat_operand_spec;

use crate::ast::{
    ArrayInitArena, ClassMember, CompilationUnit, ExprArena, MethodBody, MethodDecl, Type,
    Visibility,
};
use crate::classfile::{
    BootstrapMethod, ClassfileError, CodeAttribute, ConstantPool, Method as CfMethod, TableKind,
};
use crate::diagnostic::CompileResult;
use crate::fxhash::FxHashMap;
use crate::sema::{
    Analysis, FrameLocalsId, InvocationKind, MethodHeader, MethodInfo, ResolvedInvocation,
};
use crate::span::Span;

use super::CodegenError;
use super::assembler::Emitter;
use super::instruction::*;
use super::stack::StackValue;

/// Class-wide constant pool and deduplicated `BootstrapMethods` table shared
/// deterministically across all lowered methods and `<clinit>`.
pub(super) struct ClassLowering {
    pub(super) cp: ConstantPool,
    bootstrap_methods: Vec<BootstrapMethod>,
    bootstrap_index: FxHashMap<BootstrapMethod, u16>,
}

impl ClassLowering {
    pub(super) fn new() -> Self {
        Self {
            cp: ConstantPool::new(),
            bootstrap_methods: Vec::new(),
            bootstrap_index: FxHashMap::default(),
        }
    }

    pub(super) fn intern_bootstrap_method(
        &mut self,
        method: BootstrapMethod,
    ) -> Result<u16, CodegenError> {
        if let Some(&idx) = self.bootstrap_index.get(&method) {
            return Ok(idx);
        }
        let next_len = self.bootstrap_methods.len() + 1;
        u16::try_from(next_len).map_err(|_| ClassfileError::TableTooLarge {
            kind: TableKind::BootstrapMethods,
            len: next_len,
        })?;
        let idx = self.bootstrap_methods.len() as u16;
        self.bootstrap_methods.push(method.clone());
        self.bootstrap_index.insert(method, idx);
        Ok(idx)
    }

    pub(super) fn into_parts(self) -> (ConstantPool, Vec<BootstrapMethod>) {
        (self.cp, self.bootstrap_methods)
    }
}

pub(super) fn visibility_flags(visibility: Visibility) -> u16 {
    match visibility {
        Visibility::Public => 0x0001,
        Visibility::Private => 0x0002,
        Visibility::Protected => 0x0004,
        Visibility::PackagePrivate => 0x0000,
    }
}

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
    let params = invocation
        .parameter_types()
        .iter()
        .copied()
        .map(stack_value)
        .collect();
    emitter.emit(Emission::invoke(
        invocation_opcode(invocation.kind()),
        init_ref,
        Some(StackValue::UninitializedThis),
        params,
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
        InvocationKind::Static => INVOKESTATIC,
    }
}

fn stack_value(ty: Type) -> StackValue {
    StackValue::from_type(ty).expect("void used as an operand-stack value")
}

fn stack_value_or_void(ty: Type) -> Option<StackValue> {
    StackValue::from_type(ty)
}

/// Emit one static method body.
pub(super) fn gen_method(
    lowering: &mut ClassLowering,
    unit: &CompilationUnit,
    method: &MethodDecl,
    header: &MethodHeader,
    analysis: &Analysis,
    info: &MethodInfo,
) -> CompileResult<CfMethod> {
    let MethodBody::Block {
        stmts, close_line, ..
    } = &method.body
    else {
        unreachable!("non-block method reached codegen");
    };
    let mut g = Gen {
        lowering,
        class_name: &unit.class.name,
        return_type: header.return_type,
        analysis,
        info,
        exprs: &unit.exprs,
        array_inits: &unit.array_inits,
        emitter: Emitter::new(),
        control_stack: Vec::new(),
        codegen_reachable: true,
    };

    for stmt in stmts {
        g.gen_stmt(stmt)?;
    }
    debug_assert!(g.control_stack.is_empty());

    if header.return_type.is_void() {
        // Emit the trailing `return` mapped to the closing brace only when method
        // fallthrough is bytecode-reachable; diverging bodies omit unreachable tails.
        if g.codegen_reachable {
            g.mark_line(*close_line);
            g.emit_op(RETURN)
                .map_err(|err| err.into_diagnostic(method.name.span))?;
        }
    } else {
        assert!(
            !g.codegen_reachable,
            "non-void method `{}` reached end of bytecode without returning",
            header.name
        );
    }

    let assembled = g
        .emitter
        .finish(info.frame_locals_table(), info.entry_frame_locals_id())
        .map_err(|err| CodegenError::from(err).into_diagnostic(method.name.span))?;

    let access_flags = visibility_flags(header.visibility)
        | 0x0008 // ACC_STATIC
        | if header.is_final { 0x0010 } else { 0 };

    Ok(CfMethod::with_code(
        access_flags,
        header.name.clone(),
        header.descriptor.clone(),
        CodeAttribute::new(
            assembled.max_stack,
            info.max_locals,
            assembled.code,
            assembled.line_numbers,
            assembled.stack_map,
        ),
    ))
}

/// Synthesize `<clinit>()V` in exact textual member order, omitting `<clinit>`
/// completely if no runtime initializer or `static {}` block emits instructions.
pub(super) fn gen_clinit(
    lowering: &mut ClassLowering,
    unit: &CompilationUnit,
    analysis: &Analysis,
    info: &MethodInfo,
) -> CompileResult<Option<CfMethod>> {
    let mut g = Gen {
        lowering,
        class_name: &unit.class.name,
        return_type: Type::Void,
        analysis,
        info,
        exprs: &unit.exprs,
        array_inits: &unit.array_inits,
        emitter: Emitter::new(),
        control_stack: Vec::new(),
        codegen_reachable: true,
    };

    let mut field_idx = 0usize;
    let mut last_contributing_line: Option<u32> = None;

    for member in &unit.class.members {
        match member {
            ClassMember::Field(field_decl) => {
                for decl in &field_decl.declarators {
                    let field_info = &analysis.fields[field_idx];
                    field_idx += 1;
                    if let Some(init) = decl.init
                        && field_info.constant_value().is_none()
                        && g.codegen_reachable
                    {
                        g.emitter.assert_stack_empty();
                        let before = g.emitter.instruction_count();
                        g.mark_line(decl.line);
                        let conv = field_info.init_conversion();
                        g.gen_var_init(init, conv, field_info.ty)
                            .and_then(|()| g.emit_put_static(field_info.id))
                            .map_err(|err| err.into_diagnostic(decl.span))?;
                        if g.emitter.instruction_count() > before {
                            last_contributing_line = Some(decl.line);
                        }
                    }
                }
            }
            ClassMember::StaticInit(block) => {
                let before = g.emitter.instruction_count();
                for stmt in &block.body {
                    g.gen_stmt(stmt)?;
                }
                if g.emitter.instruction_count() > before {
                    last_contributing_line = Some(block.close_line);
                }
            }
            ClassMember::Method(_) => {}
        }
    }
    assert_eq!(field_idx, analysis.fields.len());
    debug_assert!(g.control_stack.is_empty());

    if g.emitter.instruction_count() == 0 {
        return Ok(None);
    }

    if g.codegen_reachable {
        g.mark_line(last_contributing_line.expect("non-empty clinit has no contributing line"));
        g.emit_op(RETURN)
            .map_err(|err| err.into_diagnostic(unit.class.name_span))?;
    }

    let assembled = g
        .emitter
        .finish(info.frame_locals_table(), info.entry_frame_locals_id())
        .map_err(|err| CodegenError::from(err).into_diagnostic(unit.class.name_span))?;

    Ok(Some(CfMethod::with_code(
        0x0008, // ACC_STATIC
        "<clinit>",
        "()V",
        CodeAttribute::new(
            assembled.max_stack,
            info.max_locals,
            assembled.code,
            assembled.line_numbers,
            assembled.stack_map,
        ),
    )))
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
    lowering: &'a mut ClassLowering,
    class_name: &'a str,
    return_type: Type,
    analysis: &'a Analysis,
    info: &'a MethodInfo,
    exprs: &'a ExprArena,
    array_inits: &'a ArrayInitArena,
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
