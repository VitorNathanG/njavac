mod array;
mod assertions;
mod body;
mod concat;
mod condition;
mod emit;
mod exceptions;
mod resources;
mod synchronized;
mod variable;

#[cfg(test)]
pub(super) use concat::concat_operand_spec;

use crate::ast::{
    ArrayInitArena, ClassType, ExprArena, ExprId, LocalDeclId, Program, Stmt, Type, VarInit,
};
use crate::classfile::{
    Attribute, BootstrapMethod, ClassfileError, CodeAttribute, ConstantPool, Method as CfMethod,
    TableKind,
};
use crate::desugar::{
    Body, BodyKind, ConstructorArguments, End, Initializer, LoweredClass, LoweredMethod, Step,
};
use crate::diagnostic::CompileResult;
use crate::fxhash::FxHashMap;
use crate::sema::{
    Accessor, AccessorOperation, Analysis, Bridge, CallReceiver, EnclosingInstance, FieldInfo,
    MethodInfo, ResolvedCall, ResolvedInvocation, all_parameter_types,
};
use crate::span::Span;

use self::variable::SelectedField;
use super::CodegenError;
use super::assembler::{Emitter, TryRange};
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

/// The class whose methods are emitted, with the program that contains it.
#[derive(Clone, Copy)]
pub(super) struct ClassSource<'a> {
    pub(super) program: &'a Program,
    pub(super) analysis: &'a Analysis<'a>,
    pub(super) lowered: &'a LoweredClass<'a>,
}

impl ClassSource<'_> {
    fn this_class(self) -> ClassType {
        ClassType::Source(self.lowered.info.id)
    }
}

fn stack_value(ty: Type) -> StackValue {
    StackValue::from_type(ty).expect("void used as an operand-stack value")
}

fn parameter_values(invocation: &ResolvedInvocation) -> Vec<StackValue> {
    invocation.all_parameter_types().map(stack_value).collect()
}

fn stack_value_or_void(ty: Type) -> Option<StackValue> {
    StackValue::from_type(ty)
}

/// Emit one method. None if it has no code and is only needed for its code.
pub(super) fn gen_method(
    lowering: &mut ClassLowering,
    source: ClassSource<'_>,
    method: &LoweredMethod<'_>,
) -> CompileResult<Option<CfMethod>> {
    let mut emitted = CfMethod::new(method.access, method.name, method.descriptor);
    if let Some(body) = &method.body {
        let Some(code) = gen_body(lowering, source, method.name, body)? else {
            return Ok(None);
        };
        emitted.attributes.push(Attribute::Code(code));
    }
    if !method.parameter_flags.is_empty() {
        let parameters = Attribute::MethodParameters(method.parameter_flags.clone());
        emitted.attributes.push(parameters);
    }
    if !method.exceptions.is_empty() {
        let exceptions = Attribute::Exceptions(method.exceptions.to_vec());
        emitted.attributes.push(exceptions);
    }
    Ok(Some(emitted))
}

/// Emit the code of the method `name`. None if there is no code and it is not needed.
fn gen_body(
    lowering: &mut ClassLowering,
    source: ClassSource<'_>,
    name: &str,
    body: &Body<'_>,
) -> CompileResult<Option<CodeAttribute>> {
    let this = match body.kind {
        BodyKind::Static => None,
        BodyKind::Instance => Some(StackValue::Class(source.this_class())),
        BodyKind::Constructor => Some(StackValue::UninitializedThis),
    };
    let no_locals = MethodInfo::default();
    let info = body.info.unwrap_or(&no_locals);
    let mut g = Gen::new(lowering, source, info, this, body);
    let into_diagnostic = |err: CodegenError| err.into_diagnostic(body.span);

    let mut initializer_line = None;
    for step in &body.steps {
        if !g.emitter.is_reachable() {
            break;
        }
        match step {
            Step::OuterInstance { line } => {
                g.mark_line(*line);
                g.gen_outer_instance().map_err(into_diagnostic)?;
            }
            Step::CapturedVariables { line } => {
                g.mark_line(*line);
                g.gen_captured_variables().map_err(into_diagnostic)?;
            }
            Step::ConstructorCall {
                call,
                qualifier,
                args,
                line,
                paren_line,
                span,
            } => {
                g.mark_line(*line);
                g.gen_constructor_call(call, *qualifier, args, *paren_line)
                    .map_err(|err| err.into_diagnostic(*span))?;
            }
            Step::InstanceInitializers => g.gen_instance_initializers()?,
            Step::AssertionStatus { query, line } => {
                g.mark_line(*line);
                g.gen_assertion_status(query).map_err(into_diagnostic)?;
                initializer_line = Some(*line);
            }
            Step::StaticInitializer(initializer) => {
                let before = g.emitter.instruction_count();
                g.gen_initializer(initializer)?;
                if g.emitter.instruction_count() > before {
                    initializer_line = Some(match initializer {
                        Initializer::Field { line, .. } => *line,
                        Initializer::Block(block) => block.close_line,
                    });
                }
            }
            Step::Statements(stmts) => g.gen_stmts(stmts)?,
            Step::Access { accessor, line } => {
                g.mark_line(*line);
                g.gen_access(accessor).map_err(into_diagnostic)?;
            }
            Step::Forward { bridge, line } => {
                g.mark_line(*line);
                g.gen_forward(bridge).map_err(into_diagnostic)?;
            }
        }
    }

    let return_line = match body.end {
        End::Return(line) => line,
        End::ReturnAfterInitializers if g.emitter.instruction_count() == 0 => return Ok(None),
        End::ReturnAfterInitializers => initializer_line,
        End::Unreachable => {
            assert!(
                !g.emitter.is_reachable(),
                "method `{name}` reached the end of its code without returning"
            );
            None
        }
    };
    if g.emitter.is_reachable() {
        if let Some(line) = return_line {
            g.mark_line(line);
        }
        g.emit_op(RETURN).map_err(into_diagnostic)?;
    }
    g.finish().map(Some)
}

/// A statement around the current position that a jump can target or leave.
enum ControlScope<'m> {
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
    /// The block of a `try` or `synchronized` statement.
    Try {
        range: TryRange,
        /// What runs on each way out. None for a statement with `catch` clauses.
        cleanup: Option<Cleanup<'m>>,
    },
}

/// The code that runs on each way out of the block of a `try` or `synchronized` statement.
#[derive(Clone, Copy)]
enum Cleanup<'m> {
    /// The statements of the `finally` clause.
    Finally(&'m [Stmt]),
    Close(OpenResource),
    /// Unlock the monitor of the object in the slot `lock`.
    Unlock {
        lock: u16,
    },
}

/// A resource that a `try` statement closes.
#[derive(Clone, Copy)]
struct OpenResource {
    id: LocalDeclId,
    span: Span,
    slot: u16,
    /// The line of the closing brace of the block.
    close_line: u32,
}

/// The target of a `break` or `continue`.
struct JumpTarget {
    label: Label,
    /// The number of control scopes that the jump does not leave.
    depth: usize,
}

/// Per-method lowering state. The emitter owns the operand stack, the local slots with
/// their verifier types, and the reachability of the current position.
struct Gen<'a, 'm> {
    lowering: &'a mut ClassLowering,
    /// The position of errors that concern the whole method.
    span: Span,
    return_type: Type,
    this_class: ClassType,
    instance_initializers: &'m [Initializer<'m>],
    /// The analysis of the instance initializers.
    instance_init: &'m MethodInfo,
    analysis: &'m Analysis<'m>,
    info: &'a MethodInfo,
    exprs: &'m ExprArena,
    array_inits: &'m ArrayInitArena,
    emitter: Emitter<'m>,
    control_stack: Vec<ControlScope<'m>>,
    /// The slot of the parameter with the enclosing instance, where the code uses it: in a
    /// constructor of an inner class outside its initializers.
    outer_slot: Option<u16>,
    /// The slots of the parameters with the captured variables of the class, where the code
    /// uses them: in a constructor outside its initializers.
    captured_slots: Vec<u16>,
    /// The slot of each local of `info` whose declaration was reached.
    slots: Vec<Option<u16>>,
}

impl<'a, 'm: 'a> Gen<'a, 'm> {
    fn new(
        lowering: &'a mut ClassLowering,
        source: ClassSource<'m>,
        info: &'a MethodInfo,
        this: Option<StackValue>,
        body: &Body<'_>,
    ) -> Self {
        let (emitter, parameter_slots) = Emitter::new(
            source.analysis.classes(),
            source.this_class(),
            this,
            all_parameter_types(
                body.outer.map(ClassType::Source),
                body.parameters,
                body.captured,
            ),
        );
        let mut parameter_slots = parameter_slots.into_iter();
        let outer_slot = body.outer.and_then(|_| parameter_slots.next());
        let declared = parameter_slots.by_ref().take(body.parameters.len());
        let mut slots: Vec<Option<u16>> = declared.map(Some).collect();
        let captured_slots = parameter_slots.collect();
        slots.resize(slots.len().max(info.locals.len()), None);
        Self {
            lowering,
            span: body.span,
            return_type: body.return_type,
            this_class: source.this_class(),
            instance_initializers: &source.lowered.instance_initializers,
            instance_init: &source.lowered.info.instance_init,
            analysis: source.analysis,
            info,
            exprs: &source.program.exprs,
            array_inits: &source.program.array_inits,
            emitter,
            control_stack: Vec::new(),
            outer_slot,
            captured_slots,
            slots,
        }
    }

    /// Assemble the body.
    fn finish(self) -> CompileResult<CodeAttribute> {
        debug_assert!(self.control_stack.is_empty());
        let assembled = self
            .emitter
            .finish()
            .map_err(|err| CodegenError::from(err).into_diagnostic(self.span))?;
        let mut code = CodeAttribute::new(
            assembled.max_stack,
            assembled.max_locals,
            assembled.code,
            assembled.line_numbers,
            assembled.stack_map,
        );
        code.exception_table = assembled.exception_table;
        Ok(code)
    }

    /// Check that the enclosing instance is not null, and store it in the field for it, if
    /// the class has one.
    fn gen_outer_instance(&mut self) -> Result<(), CodegenError> {
        let ClassType::Source(class) = self.this_class else {
            unreachable!("the emitted class is one of the source")
        };
        let outer = self.analysis.classes().instance_outer(class);
        let outer = outer.expect("the class is an inner class");
        self.emit_instance(outer)?;
        self.emit_null_check()?;
        if let Some(field) = self.outer_field(class, outer) {
            self.emit_this()?;
            self.emit_instance(outer)?;
            self.emit_put(field)?;
        }
        Ok(())
    }

    /// Store the captured variables of the class in the fields for them.
    fn gen_captured_variables(&mut self) -> Result<(), CodegenError> {
        for variable in self.captured_variables() {
            self.emit_this()?;
            self.emit_captured(variable.id)?;
            self.emit_put(self.captured_field(variable))?;
        }
        Ok(())
    }

    /// Call the constructor that initializes `this`.
    fn gen_constructor_call(
        &mut self,
        call: &ResolvedCall,
        qualifier: Option<ExprId>,
        args: &ConstructorArguments<'_>,
        paren_line: Option<u32>,
    ) -> Result<(), CodegenError> {
        self.emit_this()?;
        match call.enclosing() {
            Some(EnclosingInstance::Current(class)) => self.emit_instance(class)?,
            Some(EnclosingInstance::Qualifier) => {
                self.gen_enclosing_qualifier(qualifier.expect("the call has a qualifier"))?
            }
            Some(EnclosingInstance::Parameter) => {
                let outer = call.invocation().outer();
                let outer = outer.expect("the superclass is an inner class");
                self.emit_parameter(0, Type::Class(outer))?;
            }
            None => {}
        }
        match args {
            ConstructorArguments::Expressions(args) => self.gen_arguments(call, args)?,
            ConstructorArguments::Parameters => {
                let first = usize::from(call.enclosing() == Some(EnclosingInstance::Parameter));
                for (index, &ty) in call.invocation().parameter_types().iter().enumerate() {
                    self.emit_parameter(first + index, ty)?;
                }
                self.emit_captured_arguments(call.invocation())?;
            }
        }
        if let Some(line) = paren_line {
            self.mark_line(line);
        }
        self.emit_constructor_call(call.invocation())
    }

    /// Load the declared parameter at `index` of a method whose body the source does not have.
    fn emit_parameter(&mut self, index: usize, ty: Type) -> Result<(), CodegenError> {
        let slot = self.slots[index].expect("a parameter has a slot");
        self.emit_load(slot, ty)
    }

    /// Call the target of `bridge` with the parameters, and return its result.
    fn gen_forward(&mut self, bridge: &Bridge) -> Result<(), CodegenError> {
        let Bridge { method, target, .. } = bridge;
        self.emit_this()?;
        let parameters = method.parameter_types().iter();
        for (index, (&ty, &expected)) in parameters.zip(target.parameter_types()).enumerate() {
            self.emit_parameter(index, ty)?;
            if ty != expected {
                self.emit_check_cast(expected)?;
            }
        }
        let opcode = match bridge.receiver {
            CallReceiver::Super => INVOKESPECIAL,
            _ if target.has_interface_owner() => INVOKEINTERFACE,
            _ => INVOKEVIRTUAL,
        };
        self.emit_method_call(opcode, target)?;
        if bridge.casts_result {
            self.emit_check_cast(method.return_type())?;
        }
        self.emit_return(method.return_type())
    }

    /// Perform the operation of `accessor` with the parameters, and return its result.
    fn gen_access(&mut self, accessor: &Accessor) -> Result<(), CodegenError> {
        if !accessor.is_static {
            self.emit_this()?;
        }
        if let Some(class) = accessor.cast {
            self.emit_check_cast(Type::Class(class))?;
        }
        let parameters = accessor.method.parameter_types().iter();
        for (index, &ty) in parameters.enumerate() {
            self.emit_parameter(index, ty)?;
        }
        match &accessor.operation {
            AccessorOperation::Read(variable) => {
                self.emit_get_field(SelectedField::of(*variable).0)?;
            }
            AccessorOperation::Write(variable) => {
                self.emit_put_field(SelectedField::of(*variable).0)?;
            }
            AccessorOperation::Call { method, is_super } => {
                let opcode = if *is_super {
                    INVOKESPECIAL
                } else if accessor.is_static {
                    INVOKESTATIC
                } else {
                    INVOKEVIRTUAL
                };
                self.emit_method_call(opcode, method)?;
            }
        }
        self.emit_return(accessor.method.return_type())
    }

    fn emit_return(&mut self, ty: Type) -> Result<(), CodegenError> {
        if ty.is_void() {
            self.emit_op(RETURN)
        } else {
            self.emit_return_value(ty)
        }
    }
}

impl<'a, 'm: 'a> Gen<'a, 'm> {
    /// Emit the instance initializers of the class. Their locals follow the parameters of
    /// the constructor.
    fn gen_instance_initializers(&mut self) -> CompileResult<()> {
        let info = self.instance_init;
        let constructor_info = std::mem::replace(&mut self.info, info);
        let slots = vec![None; info.locals.len()];
        let constructor_slots = std::mem::replace(&mut self.slots, slots);
        let outer_slot = self.outer_slot.take();
        let captured_slots = std::mem::take(&mut self.captured_slots);
        for initializer in self.instance_initializers {
            if !self.emitter.is_reachable() {
                break;
            }
            self.gen_initializer(initializer)?;
        }
        self.info = constructor_info;
        self.slots = constructor_slots;
        self.outer_slot = outer_slot;
        self.captured_slots = captured_slots;
        Ok(())
    }
}

impl<'m> Gen<'_, 'm> {
    fn gen_initializer(&mut self, initializer: &Initializer<'m>) -> CompileResult<()> {
        match *initializer {
            Initializer::Field {
                field,
                value,
                line,
                span,
            } => {
                self.mark_line(line);
                self.gen_field_init(field, value)
                    .map_err(|err| err.into_diagnostic(span))
            }
            Initializer::Block(block) => self.gen_block(&block.body),
        }
    }

    fn gen_field_init(&mut self, field: &FieldInfo, value: VarInit) -> Result<(), CodegenError> {
        self.emitter.assert_stack_empty();
        if !field.is_static {
            self.emit_this()?;
        }
        self.gen_var_init(value, field.init_conversion(), field.ty)?;
        self.emit_put_field(SelectedField::Source {
            id: field.id,
            owner: ClassType::Source(field.owner),
        })
    }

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

    /// The end of the statement that a `break` ends.
    fn break_target(&self, name: Option<&str>) -> JumpTarget {
        self.jump_target(|scope| match (scope, name) {
            (
                ControlScope::Loop { break_label, .. } | ControlScope::Switch { break_label },
                None,
            ) => Some(*break_label),
            (ControlScope::Labeled { name, break_label }, Some(target)) if *name == target => {
                Some(*break_label)
            }
            _ => None,
        })
    }

    /// The end of the body of the loop that a `continue` continues.
    fn continue_target(&self, name: Option<&str>) -> JumpTarget {
        self.jump_target(|scope| match scope {
            ControlScope::Loop {
                immediate_label,
                continue_label,
                ..
            } if name.is_none() || *immediate_label == name => Some(*continue_label),
            _ => None,
        })
    }

    /// The innermost scope for which `label` returns the label of the target.
    fn jump_target(&self, label: impl Fn(&ControlScope<'m>) -> Option<Label>) -> JumpTarget {
        let mut scopes = self.control_stack.iter().enumerate().rev();
        let target = scopes.find_map(|(index, scope)| {
            label(scope).map(|label| JumpTarget {
                label,
                depth: index + 1,
            })
        });
        target.expect("a validated jump has a target")
    }
}
