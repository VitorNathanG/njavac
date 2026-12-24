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
    MethodHeader, MethodInfo, ResolvedCall, ResolvedInvocation,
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
    let this = StackValue::UninitializedThis;
    let parameters = &info.header.params;
    let mut g = Gen::new(
        lowering,
        source,
        &info.body,
        Some(this),
        parameters,
        Type::Void,
    );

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
        g.gen_instance_init()?;
    }
    g.gen_stmts(stmts)?;
    if g.emitter.is_reachable() {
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

/// The current object of an instance method.
fn this_value(source: ClassSource<'_>) -> StackValue {
    StackValue::Class(ClassType::Source(source.info.id))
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
    let this = (!header.is_static).then(|| this_value(source));
    let mut g = Gen::new(
        lowering,
        source,
        info,
        this,
        &header.params,
        header.return_type,
    );

    g.gen_stmts(stmts)?;
    if header.return_type.is_void() {
        // Emit the trailing `return` mapped to the closing brace only when method
        // fallthrough is bytecode-reachable; diverging bodies omit unreachable tails.
        if g.emitter.is_reachable() {
            g.mark_line(*close_line);
            g.emit_op(RETURN)
                .map_err(|err| err.into_diagnostic(method.name.span))?;
        }
    } else {
        assert!(
            !g.emitter.is_reachable(),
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
    let body = MethodInfo::default();
    let this = Some(this_value(source));
    let parameters = method.parameter_types();
    let mut g = Gen::new(
        lowering,
        source,
        &body,
        this,
        parameters,
        method.return_type(),
    );
    g.mark_line(source.class.line);
    let emit = |g: &mut Gen<'_, '_>| {
        g.emit_this()?;
        let expected_types = target.parameter_types();
        for (index, (&ty, &expected)) in parameters.iter().zip(expected_types).enumerate() {
            g.emit_load(g.slots[index].expect("a parameter has a slot"), ty)?;
            if ty != expected {
                g.emit_check_cast(expected)?;
            }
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
    let mut g = Gen::new(lowering, source, info, None, &[], Type::Void);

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
                        && g.emitter.is_reachable()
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
                g.gen_block(&block.body)?;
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

    if g.emitter.is_reachable() {
        g.mark_line(last_contributing_line.expect("non-empty clinit has no contributing line"));
        g.emit_op(RETURN)
            .map_err(|err| err.into_diagnostic(class.name_span))?;
    }

    let code = g.finish(class.name_span)?;
    Ok(Some(CfMethod::with_code(
        ACC_STATIC, "<clinit>", "()V", code,
    )))
}

enum ControlLabels<'m> {
    Labeled {
        name: &'m str,
        break_label: Label,
    },
    Loop {
        immediate_label: Option<&'m str>,
        continue_label: Label,
        break_label: Label,
    },
    Switch {
        break_label: Label,
    },
}

/// Per-method lowering state. The emitter owns the operand stack, the local slots with
/// their verifier types, and the reachability of the current position.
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
    /// The slot of each local of `info` whose declaration was reached.
    slots: Vec<Option<u16>>,
}

impl<'a, 'm: 'a> Gen<'a, 'm> {
    fn new(
        lowering: &'a mut ClassLowering,
        source: ClassSource<'m>,
        info: &'a MethodInfo,
        this: Option<StackValue>,
        parameters: &[Type],
        return_type: Type,
    ) -> Self {
        let this_class = ClassType::Source(source.info.id);
        let (emitter, parameter_slots) =
            Emitter::new(source.analysis.classes(), this_class, this, parameters);
        let mut slots: Vec<Option<u16>> = parameter_slots.into_iter().map(Some).collect();
        slots.resize(slots.len().max(info.locals.len()), None);
        Self {
            lowering,
            return_type,
            class: source.class,
            class_info: source.info,
            analysis: source.analysis,
            info,
            exprs: &source.program.exprs,
            array_inits: &source.program.array_inits,
            emitter,
            control_stack: Vec::new(),
            slots,
        }
    }

    /// Assemble the body, reporting an error at `span`.
    fn finish(self, span: Span) -> CompileResult<CodeAttribute> {
        debug_assert!(self.control_stack.is_empty());
        let assembled = self
            .emitter
            .finish()
            .map_err(|err| CodegenError::from(err).into_diagnostic(span))?;
        Ok(CodeAttribute::new(
            assembled.max_stack,
            assembled.max_locals,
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
        self.emit_constructor_call(call.invocation())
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
}

impl<'a, 'm: 'a> Gen<'a, 'm> {
    /// Emit the instance field initializers and initializer blocks in textual
    /// order. Their locals follow the parameters of the constructor.
    fn gen_instance_init(&mut self) -> CompileResult<()> {
        let info = &self.class_info.instance_init;
        let constructor_info = std::mem::replace(&mut self.info, info);
        let slots = vec![None; info.locals.len()];
        let constructor_slots = std::mem::replace(&mut self.slots, slots);
        let mut fields = self.analysis.class_fields(self.class_info).iter();
        for member in &self.class.members {
            match member {
                ClassMember::Field(field_decl) => {
                    for (decl, field) in field_decl.declarators.iter().zip(&mut fields) {
                        if !field.is_static
                            && let Some(init) = decl.init
                            && self.emitter.is_reachable()
                        {
                            self.gen_field_init(field, decl, field_decl.line, init)?;
                        }
                    }
                }
                ClassMember::InstanceInit(block) => {
                    self.gen_block(&block.body)?;
                }
                ClassMember::StaticInit(_)
                | ClassMember::Constructor(_)
                | ClassMember::Method(_) => {}
            }
        }
        self.info = constructor_info;
        self.slots = constructor_slots;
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

    fn place_label(&mut self, label: Label) {
        self.emitter.place_label(label);
    }

    /// Emit an unconditional `goto` whose target remains symbolic until final layout.
    fn emit_goto(&mut self, label: Label) -> Result<(), CodegenError> {
        self.emitter.emit_goto(label)?;
        Ok(())
    }

    /// Emit a conditional branch whose target remains symbolic until final layout.
    fn emit_cond_branch(&mut self, opcode: u8, label: Label) -> Result<(), CodegenError> {
        self.emitter.emit_cond_branch(opcode, label)?;
        Ok(())
    }

    /// The label behind the statement that a `break` ends.
    fn break_label(&self, name: Option<&str>) -> Label {
        let mut targets = self.control_stack.iter().rev();
        let target = targets.find_map(|entry| match (entry, name) {
            (
                ControlLabels::Loop { break_label, .. } | ControlLabels::Switch { break_label },
                None,
            ) => Some(*break_label),
            (ControlLabels::Labeled { name, break_label }, Some(target)) if *name == target => {
                Some(*break_label)
            }
            _ => None,
        });
        target.expect("validated break lost its target")
    }

    /// The label at the end of the body of the loop that a `continue` continues.
    fn continue_label(&self, name: Option<&str>) -> Label {
        let mut targets = self.control_stack.iter().rev();
        let target = targets.find_map(|entry| match entry {
            ControlLabels::Loop {
                immediate_label,
                continue_label,
                ..
            } if name.is_none() || *immediate_label == name => Some(*continue_label),
            _ => None,
        });
        target.expect("validated continue lost its loop")
    }
}
