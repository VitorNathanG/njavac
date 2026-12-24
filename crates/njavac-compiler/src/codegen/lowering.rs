mod array;
mod body;
mod concat;
mod condition;
mod emit;
mod variable;

#[cfg(test)]
pub(super) use concat::concat_operand_spec;

use crate::ast::{
    ArrayInitArena, Class, ClassMember, ClassType, ConstructorDecl, ExprArena, ExprId,
    FieldDeclarator, MethodBody, MethodDecl, Program, Stmt, StmtKind, Type, VarInit,
};
use crate::classfile::{
    BootstrapMethod, ClassfileError, CodeAttribute, ConstantPool, Method as CfMethod, TableKind,
};
use crate::diagnostic::CompileResult;
use crate::fxhash::FxHashMap;
use crate::library::ACC_STATIC;
use crate::sema::{
    Analysis, Bridge, CallReceiver, ClassAnalysis, ConstructorCall, ConstructorInfo, FieldInfo,
    FrameLocal, FrameLocalsId, MethodHeader, MethodInfo, ResolvedCall, ResolvedInvocation,
};
use crate::span::Span;

use self::variable::SelectedField;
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

/// The class that is lowered, with its analysis.
#[derive(Clone, Copy)]
pub(super) struct ClassSource<'a> {
    pub(super) program: &'a Program,
    pub(super) class: &'a Class,
    pub(super) analysis: &'a Analysis<'a>,
    pub(super) info: &'a ClassAnalysis,
}

/// A `this(...)` or `super(...)` statement.
struct ExplicitCall<'a> {
    line: u32,
    /// The line of the opening parenthesis.
    paren_line: u32,
    args: &'a [ExprId],
    span: Span,
}

/// Emit one constructor: the constructor call, the instance initializers unless
/// it calls a constructor of the same class, then the declared body. Without a
/// declaration, emit the implicit constructor.
pub(super) fn gen_constructor(
    lowering: &mut ClassLowering,
    source: ClassSource<'_>,
    decl: Option<&ConstructorDecl>,
    info: &ConstructorInfo,
) -> CompileResult<CfMethod> {
    let class = source.class;
    let span = decl.map_or(class.name_span, |decl| decl.name_span);
    let body = decl.map_or(&[][..], |decl| &decl.body);
    let (explicit_call, stmts) = match body.split_first() {
        Some((
            Stmt {
                kind:
                    StmtKind::ConstructorCall {
                        args, paren_line, ..
                    },
                line,
                span,
            },
            rest,
        )) => {
            let call = ExplicitCall {
                line: *line,
                paren_line: *paren_line,
                args,
                span: *span,
            };
            (Some(call), rest)
        }
        _ => (None, body),
    };
    let mut g = Gen::new(lowering, source, &info.body, Type::Void);
    g.this_is_initialized = false;

    let first_line = match (&explicit_call, decl) {
        (Some(call), _) => call.line,
        (None, Some(decl)) => decl.open_line,
        (None, None) => class.line,
    };
    g.mark_line(first_line);
    let paren_line = explicit_call.as_ref().map(|call| call.paren_line);
    let (args, call_span) = explicit_call.map_or((&[][..], span), |call| (call.args, call.span));
    let (ConstructorCall::This(call) | ConstructorCall::Super(call)) = &info.call;
    g.gen_constructor_call(call, args, paren_line)
        .map_err(|err| err.into_diagnostic(call_span))?;
    if matches!(info.call, ConstructorCall::Super(_)) {
        g.gen_instance_init(&info.header.params, span)?;
    }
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
        info.header.flags(),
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

/// Emit one method.
pub(super) fn gen_method(
    lowering: &mut ClassLowering,
    source: ClassSource<'_>,
    method: &MethodDecl,
    header: &MethodHeader,
    info: &MethodInfo,
) -> CompileResult<CfMethod> {
    let (stmts, close_line) = match &method.body {
        MethodBody::Block {
            stmts, close_line, ..
        } => (stmts, close_line),
        MethodBody::Abstract => {
            return Ok(CfMethod::new(
                header.flags(),
                header.name.clone(),
                header.descriptor.clone(),
            ));
        }
        MethodBody::Native => unreachable!("native method reached codegen"),
    };
    let mut g = Gen::new(lowering, source, info, header.return_type);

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
    Ok(CfMethod::with_code(
        header.flags(),
        header.name.clone(),
        header.descriptor.clone(),
        code,
    ))
}

/// Emit a method that calls the target of `bridge` with its own arguments. Its only line is
/// that of the class.
pub(super) fn gen_bridge(
    lowering: &mut ClassLowering,
    source: ClassSource<'_>,
    bridge: &Bridge,
) -> CompileResult<CfMethod> {
    const ACC_BRIDGE: u16 = 0x0040;
    const ACC_SYNTHETIC: u16 = 0x1000;
    let Bridge { method, target, .. } = bridge;
    let slots = method.parameter_types().iter().map(|ty| ty.width());
    let body = MethodInfo::without_locals(1 + slots.sum::<u16>());
    let mut g = Gen::new(lowering, source, &body, method.return_type());
    g.mark_line(source.class.line);
    let emit = |g: &mut Gen<'_, '_>| {
        g.emit_this()?;
        let mut slot = 1;
        for (&ty, &expected) in method
            .parameter_types()
            .iter()
            .zip(target.parameter_types())
        {
            g.emit_load(slot, ty)?;
            if ty != expected {
                g.emit_check_cast(expected)?;
            }
            slot += ty.width();
        }
        let opcode = match bridge.receiver {
            CallReceiver::Super => INVOKESPECIAL,
            _ if target.has_interface_owner() => INVOKEINTERFACE,
            _ => INVOKEVIRTUAL,
        };
        g.emit_method_call(opcode, target)?;
        if bridge.casts_result {
            g.emit_check_cast(method.return_type())?;
        }
        if method.return_type().is_void() {
            g.emit_op(RETURN)
        } else {
            g.emit_return_value(method.return_type())
        }
    };
    let span = source.class.name_span;
    emit(&mut g).map_err(|err| err.into_diagnostic(span))?;
    let code = g.finish(span)?;
    Ok(CfMethod::with_code(
        bridge.access | ACC_BRIDGE | ACC_SYNTHETIC,
        method.member().to_owned(),
        method.descriptor().to_owned(),
        code,
    ))
}

/// Synthesize `<clinit>()V` in exact textual member order, omitting `<clinit>`
/// completely if no runtime initializer or `static {}` block emits instructions.
pub(super) fn gen_clinit(
    lowering: &mut ClassLowering,
    source: ClassSource<'_>,
    info: &MethodInfo,
) -> CompileResult<Option<CfMethod>> {
    let mut g = Gen::new(lowering, source, info, Type::Void);

    let class = source.class;
    let mut fields = source.analysis.class_fields(source.info).iter();
    let mut last_contributing_line: Option<u32> = None;

    for member in &class.members {
        match member {
            ClassMember::Field(field_decl) => {
                for (decl, field_info) in field_decl.declarators.iter().zip(&mut fields) {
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
            ClassMember::InstanceInit(_) | ClassMember::Constructor(_) | ClassMember::Method(_) => {
            }
        }
    }
    assert!(fields.next().is_none());

    if g.emitter.instruction_count() == 0 {
        return Ok(None);
    }

    if g.codegen_reachable {
        g.mark_line(last_contributing_line.expect("non-empty clinit has no contributing line"));
        g.emit_op(RETURN)
            .map_err(|err| err.into_diagnostic(class.name_span))?;
    }

    let code = g.finish(class.name_span)?;
    Ok(Some(CfMethod::with_code(
        ACC_STATIC, "<clinit>", "()V", code,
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
    class: &'m Class,
    class_info: &'m ClassAnalysis,
    analysis: &'m Analysis<'m>,
    info: &'a MethodInfo,
    exprs: &'m ExprArena,
    array_inits: &'m ArrayInitArena,
    emitter: Emitter<'m>,
    control_stack: Vec<ControlLabels<'m>>,
    codegen_reachable: bool,
    /// Whether the constructor call has returned; true outside constructors.
    this_is_initialized: bool,
    /// Set while a constructor emits the instance initializers.
    initializer_locals: Option<InitializerLocals>,
    /// Verifier locals of the instance initializers in this constructor. Their
    /// identifiers follow those of `info`.
    initializer_frames: Vec<Vec<FrameLocal>>,
    max_locals: u16,
}

/// How a constructor relocates the locals of the shared instance initializers,
/// whose analysis knows no parameters.
#[derive(Clone, Copy)]
struct InitializerLocals {
    /// The slots that the constructor's parameters take.
    parameter_slots: u16,
    /// The identifier of the first relocated frame.
    first_frame: usize,
}

impl<'a, 'm: 'a> Gen<'a, 'm> {
    fn new(
        lowering: &'a mut ClassLowering,
        source: ClassSource<'m>,
        info: &'a MethodInfo,
        return_type: Type,
    ) -> Self {
        Self {
            lowering,
            return_type,
            class: source.class,
            class_info: source.info,
            analysis: source.analysis,
            info,
            exprs: &source.program.exprs,
            array_inits: &source.program.array_inits,
            emitter: Emitter::new(source.analysis.classes(), ClassType::Source(source.info.id)),
            control_stack: Vec::new(),
            codegen_reachable: true,
            this_is_initialized: true,
            initializer_locals: None,
            initializer_frames: Vec::new(),
            max_locals: info.max_locals,
        }
    }

    /// Assemble the body, reporting an error at `span`.
    fn finish(self, span: Span) -> CompileResult<CodeAttribute> {
        debug_assert!(self.control_stack.is_empty());
        let frame_locals: Vec<&[FrameLocal]> = self
            .info
            .frame_locals_table()
            .iter()
            .chain(&self.initializer_frames)
            .map(Vec::as_slice)
            .collect();
        let assembled = self
            .emitter
            .finish(&frame_locals, self.info.entry_frame_locals_id())
            .map_err(|err| CodegenError::from(err).into_diagnostic(span))?;
        Ok(CodeAttribute::new(
            assembled.max_stack,
            self.max_locals,
            assembled.code,
            assembled.line_numbers,
            assembled.stack_map,
        ))
    }

    /// Call the constructor that initializes `this`.
    fn gen_constructor_call(
        &mut self,
        call: &ResolvedCall,
        args: &[ExprId],
        paren_line: Option<u32>,
    ) -> Result<(), CodegenError> {
        self.emit_this()?;
        self.gen_arguments(call, args)?;
        if let Some(line) = paren_line {
            self.mark_line(line);
        }
        self.emit_constructor_call(call.invocation())?;
        self.this_is_initialized = true;
        Ok(())
    }

    /// Relocate the locals of the instance initializers past the `parameters` of
    /// this constructor, which are its only locals.
    fn relocate_initializer_locals(
        &mut self,
        parameters: &[Type],
    ) -> Result<InitializerLocals, CodegenError> {
        let init_info = &self.class_info.instance_init;
        let parameter_slots = parameters.iter().map(|ty| ty.width()).sum();
        let max_locals = init_info
            .max_locals
            .checked_add(parameter_slots)
            .ok_or(CodegenError::TooManyLocals)?;
        self.max_locals = self.max_locals.max(max_locals);
        let frames = self.info.frame_locals_table();
        // The initializers start with `this`, which is initialized.
        let parameters = &frames[self.info.entry_frame_locals_id().index()][1..];
        self.initializer_frames = init_info
            .frame_locals_table()
            .iter()
            .map(|locals| [&locals[..1], parameters, &locals[1..]].concat())
            .collect();
        Ok(InitializerLocals {
            parameter_slots,
            first_frame: frames.len(),
        })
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
            g.emit_put_field(SelectedField::Source {
                id: field.id,
                owner: ClassType::Source(field.owner),
            })
        };
        store(self).map_err(|err| err.into_diagnostic(decl.span))
    }

    /// The verifier locals of a frame, in the table of the emitted body.
    fn frame_locals(&self, locals: FrameLocalsId) -> FrameLocalsId {
        match self.initializer_locals {
            None => locals,
            Some(relocated) => FrameLocalsId::new(relocated.first_frame + locals.index()),
        }
    }

    /// The slot in the emitted body of a slot of the analyzed one.
    fn body_slot(&self, slot: u16) -> u16 {
        self.initializer_locals
            .map_or(slot, |relocated| slot + relocated.parameter_slots)
    }
}

impl<'a, 'm: 'a> Gen<'a, 'm> {
    /// Emit the instance field initializers and initializer blocks in textual
    /// order, in a constructor with `parameters`.
    fn gen_instance_init(&mut self, parameters: &[Type], span: Span) -> CompileResult<()> {
        let relocated = self
            .relocate_initializer_locals(parameters)
            .map_err(|err| err.into_diagnostic(span))?;
        self.initializer_locals = Some(relocated);
        let constructor_info = std::mem::replace(&mut self.info, &self.class_info.instance_init);
        let mut fields = self.analysis.class_fields(self.class_info).iter();
        for member in &self.class.members {
            match member {
                ClassMember::Field(field_decl) => {
                    for (decl, field) in field_decl.declarators.iter().zip(&mut fields) {
                        if !field.is_static
                            && let Some(init) = decl.init
                            && self.codegen_reachable
                        {
                            self.gen_field_init(field, decl, field_decl.line, init)?;
                        }
                    }
                }
                ClassMember::InstanceInit(block) => {
                    for stmt in &block.body {
                        self.gen_stmt(stmt)?;
                    }
                }
                ClassMember::StaticInit(_)
                | ClassMember::Constructor(_)
                | ClassMember::Method(_) => {}
            }
        }
        self.info = constructor_info;
        self.initializer_locals = None;
        Ok(())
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
