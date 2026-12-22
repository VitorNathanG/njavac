mod array;
mod body;
mod concat;
mod condition;
mod emit;
mod variable;

#[cfg(test)]
pub(super) use concat::concat_operand_spec;

use crate::ast::{
    ArrayInitArena, ClassMember, CompilationUnit, ConstructorDecl, ExprArena, FieldDeclarator,
    MethodBody, MethodDecl, Stmt, StmtKind, Type, VarInit, Visibility,
};
use crate::classfile::{
    BootstrapMethod, ClassfileError, CodeAttribute, ConstantPool, Method as CfMethod, TableKind,
};
use crate::diagnostic::CompileResult;
use crate::fxhash::FxHashMap;
use crate::sema::{
    Analysis, ConstructorInfo, FieldInfo, FrameLocalsId, MethodHeader, MethodInfo,
    ResolvedInvocation,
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

pub(super) fn static_flag(is_static: bool) -> u16 {
    if is_static { 0x0008 } else { 0 }
}

/// Emit one constructor: the superclass constructor call, every instance field
/// initializer in textual order, then the declared body. Without a declaration,
/// emit the implicit constructor.
pub(super) fn gen_constructor(
    lowering: &mut ClassLowering,
    unit: &CompilationUnit,
    decl: Option<&ConstructorDecl>,
    analysis: &Analysis,
    info: &ConstructorInfo,
) -> CompileResult<CfMethod> {
    let class = &unit.class;
    let span = decl.map_or(class.name_span, |decl| decl.name_span);
    let body = decl.map_or(&[][..], |decl| &decl.body);
    let (super_call, stmts) = match body.split_first() {
        Some((
            Stmt {
                kind: StmtKind::SuperCall { paren_line, .. },
                line,
                ..
            },
            rest,
        )) => (Some((*line, *paren_line)), rest),
        _ => (None, body),
    };
    let mut g = Gen::new(lowering, unit, analysis, &info.body, Type::Void);

    let first_line = match (super_call, decl) {
        (Some((line, _)), _) => line,
        (None, Some(decl)) => decl.open_line,
        (None, None) => class.line,
    };
    g.mark_line(first_line);
    g.gen_super_call(super_call.map(|(_, paren_line)| paren_line))
        .map_err(|err| err.into_diagnostic(span))?;
    g.gen_instance_init(unit, info.initialized_frame)?;
    for stmt in stmts {
        g.gen_stmt(stmt)?;
    }
    if g.codegen_reachable {
        if let Some(decl) = decl {
            g.mark_line(decl.close_line);
        }
        g.emit_op(RETURN).map_err(|err| err.into_diagnostic(span))?;
    }
    let code = g.finish(span)?;
    Ok(CfMethod::with_code(
        visibility_flags(info.header.visibility),
        info.header.name.clone(),
        info.header.descriptor.clone(),
        code,
    ))
}

fn stack_value(ty: Type) -> StackValue {
    StackValue::from_type(ty).expect("void used as an operand-stack value")
}

fn parameter_values(invocation: &ResolvedInvocation) -> Vec<StackValue> {
    invocation
        .parameter_types()
        .iter()
        .copied()
        .map(stack_value)
        .collect()
}

fn stack_value_or_void(ty: Type) -> Option<StackValue> {
    StackValue::from_type(ty)
}

/// Emit one method body.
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
    let mut g = Gen::new(lowering, unit, analysis, info, header.return_type);

    for stmt in stmts {
        g.gen_stmt(stmt)?;
    }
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

    let code = g.finish(method.name.span)?;
    let access_flags = visibility_flags(header.visibility)
        | static_flag(header.is_static)
        | if header.is_final { 0x0010 } else { 0 };

    Ok(CfMethod::with_code(
        access_flags,
        header.name.clone(),
        header.descriptor.clone(),
        code,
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
    let mut g = Gen::new(lowering, unit, analysis, info, Type::Void);

    let mut field_idx = 0usize;
    let mut last_contributing_line: Option<u32> = None;

    for member in &unit.class.members {
        match member {
            ClassMember::Field(field_decl) => {
                for decl in &field_decl.declarators {
                    let field_info = &analysis.fields[field_idx];
                    field_idx += 1;
                    if field_info.is_static
                        && let Some(init) = decl.init
                        && field_info.constant_value().is_none()
                        && g.codegen_reachable
                    {
                        let before = g.emitter.instruction_count();
                        g.gen_field_init(field_info, decl, decl.line, init)?;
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
            ClassMember::Constructor(_) | ClassMember::Method(_) => {}
        }
    }
    assert_eq!(field_idx, analysis.fields.len());

    if g.emitter.instruction_count() == 0 {
        return Ok(None);
    }

    if g.codegen_reachable {
        g.mark_line(last_contributing_line.expect("non-empty clinit has no contributing line"));
        g.emit_op(RETURN)
            .map_err(|err| err.into_diagnostic(unit.class.name_span))?;
    }

    let code = g.finish(unit.class.name_span)?;
    Ok(Some(CfMethod::with_code(
        static_flag(true),
        "<clinit>",
        "()V",
        code,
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
    return_type: Type,
    analysis: &'a Analysis,
    info: &'a MethodInfo,
    exprs: &'a ExprArena,
    array_inits: &'a ArrayInitArena,
    emitter: Emitter,
    control_stack: Vec<ControlLabels<'m>>,
    codegen_reachable: bool,
    shared_locals: Option<SharedLocals>,
}

/// Verifier locals while a constructor emits the shared field initializers,
/// whose analysis knows a single local state.
#[derive(Clone, Copy)]
struct SharedLocals {
    /// The single local state of the initializers, in their own analysis.
    initializer: FrameLocalsId,
    /// The state of the constructor at the same place, in its analysis.
    constructor: FrameLocalsId,
}

impl<'a> Gen<'a, '_> {
    fn new(
        lowering: &'a mut ClassLowering,
        unit: &'a CompilationUnit,
        analysis: &'a Analysis,
        info: &'a MethodInfo,
        return_type: Type,
    ) -> Self {
        Self {
            lowering,
            return_type,
            analysis,
            info,
            exprs: &unit.exprs,
            array_inits: &unit.array_inits,
            emitter: Emitter::new(),
            control_stack: Vec::new(),
            codegen_reachable: true,
            shared_locals: None,
        }
    }

    /// Assemble the body, reporting an error at `span`.
    fn finish(self, span: Span) -> CompileResult<CodeAttribute> {
        debug_assert!(self.control_stack.is_empty());
        let assembled = self
            .emitter
            .finish(
                self.info.frame_locals_table(),
                self.info.entry_frame_locals_id(),
                self.analysis.classes(),
            )
            .map_err(|err| CodegenError::from(err).into_diagnostic(span))?;
        Ok(CodeAttribute::new(
            assembled.max_stack,
            self.info.max_locals,
            assembled.code,
            assembled.line_numbers,
            assembled.stack_map,
        ))
    }

    fn gen_super_call(&mut self, call_line: Option<u32>) -> Result<(), CodegenError> {
        self.emitter.emit(Emission::push(
            Instruction::Simple(ALOAD_0),
            StackValue::UninitializedThis,
        ))?;
        if let Some(line) = call_line {
            self.mark_line(line);
        }
        self.emit_constructor_call(self.analysis.super_constructor())
    }

    /// Emit the instance field initializers in textual order. `initialized` is the
    /// constructor's local state after the superclass constructor call.
    fn gen_instance_init(
        &mut self,
        unit: &'a CompilationUnit,
        initialized: FrameLocalsId,
    ) -> CompileResult<()> {
        let analysis = self.analysis;
        let Some(init_info) = &analysis.instance_init else {
            return Ok(());
        };
        let constructor_info = std::mem::replace(&mut self.info, init_info);
        self.shared_locals = Some(SharedLocals {
            initializer: init_info.entry_frame_locals_id(),
            constructor: initialized,
        });
        let mut fields = analysis.fields.iter();
        for member in &unit.class.members {
            let ClassMember::Field(field_decl) = member else {
                continue;
            };
            for (decl, field) in field_decl.declarators.iter().zip(&mut fields) {
                if !field.is_static
                    && let Some(init) = decl.init
                {
                    self.gen_field_init(field, decl, field_decl.line, init)?;
                }
            }
        }
        self.shared_locals = None;
        self.info = constructor_info;
        Ok(())
    }

    /// Emit the initialization of one field, starting at `line`.
    fn gen_field_init(
        &mut self,
        field: &FieldInfo,
        decl: &FieldDeclarator,
        line: u32,
        init: VarInit,
    ) -> CompileResult<()> {
        self.emitter.assert_stack_empty();
        self.mark_line(line);
        let store = |g: &mut Self| {
            if !field.is_static {
                g.emit_this()?;
            }
            g.gen_var_init(init, field.init_conversion(), field.ty)?;
            g.emit_put_field(field.id)
        };
        store(self).map_err(|err| err.into_diagnostic(decl.span))
    }

    /// The verifier locals of a frame, in the analysis of the emitted body.
    fn frame_locals(&self, locals: FrameLocalsId) -> FrameLocalsId {
        match self.shared_locals {
            None => locals,
            Some(shared) => {
                assert_eq!(
                    locals, shared.initializer,
                    "a field initializer has more than one local state"
                );
                shared.constructor
            }
        }
    }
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
        let locals = self.frame_locals(locals);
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
        let locals = self.frame_locals(locals);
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
