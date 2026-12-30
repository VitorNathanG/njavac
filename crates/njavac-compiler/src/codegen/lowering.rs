mod array;
mod assertions;
mod body;
mod concat;
mod condition;
mod emit;
mod enhanced_for;
mod exceptions;
mod generated;
mod resources;
mod synchronized;
mod variable;

#[cfg(test)]
pub(super) use concat::concat_operand_spec;

use crate::ast::{ArrayInitArena, ExprArena, LocalDeclId, Program, Stmt, VarInit};
use crate::classfile::{
    Attribute, BootstrapMethod, ClassfileError, CodeAttribute, ConstantPool, Method as CfMethod,
    TableKind,
};
use crate::desugar::{
    Body, BodyKind, ConstructorArguments, ConstructorCallStatement, End, GeneratedField,
    Initializer, LoweredClass, LoweredMethod, Parameter, Statement,
};
use crate::diagnostic::CompileResult;
use crate::fxhash::FxHashMap;
use crate::sema::{
    Analysis, DeclaredField, EnclosingInstance, FieldInfo, MethodInfo, ResolvedInvocation,
    all_parameter_types, exception_name,
};
use crate::source_type::ClassType;
use crate::span::Span;
use crate::types::Type;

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
        let classes = source.analysis.classes();
        let names = method
            .exceptions
            .iter()
            .map(|&it| exception_name(classes, it).to_owned());
        let exceptions = Attribute::Exceptions(names.collect());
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
    for statement in &body.statements {
        if !g.emitter.is_reachable() {
            break;
        }
        match statement {
            Statement::Source(stmts) => g.gen_stmts(stmts)?,
            Statement::StaticInitializer(initializer) => {
                let before = g.emitter.instruction_count();
                g.gen_initializer(initializer)?;
                if g.emitter.instruction_count() > before {
                    initializer_line = Some(match initializer {
                        Initializer::Field { line, .. } => *line,
                        Initializer::Block(block) => block.close_line,
                    });
                }
            }
            Statement::InstanceInitializers => g.gen_instance_initializers()?,
            Statement::ConstructorCall(call) => {
                g.mark_line(call.line);
                g.gen_constructor_call(call, body)
                    .map_err(|err| err.into_diagnostic(call.span))?;
            }
            Statement::Generated { line, operation } => {
                g.mark_line(*line);
                g.gen_operation(operation, body).map_err(into_diagnostic)?;
                initializer_line = Some(*line);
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
    generated_fields: &'m [GeneratedField<'m>],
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
            generated_fields: &source.lowered.generated_fields,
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

    /// Call the constructor that initializes `this` in `body`.
    fn gen_constructor_call(
        &mut self,
        statement: &ConstructorCallStatement<'_>,
        body: &Body<'_>,
    ) -> Result<(), CodegenError> {
        let call = statement.call;
        self.emit_this()?;
        match call.enclosing() {
            Some(EnclosingInstance::Current(class)) => self.emit_instance(class)?,
            Some(EnclosingInstance::Qualifier) => {
                let qualifier = statement.qualifier;
                self.gen_enclosing_qualifier(qualifier.expect("the call has a qualifier"))?
            }
            Some(EnclosingInstance::Parameter) => {
                self.emit_parameter(Parameter::Declared(0), body)?
            }
            None => {}
        }
        match &statement.args {
            ConstructorArguments::Expressions(args) => self.gen_arguments(call, args)?,
            ConstructorArguments::Parameters(range) => {
                for index in range.clone() {
                    self.emit_parameter(Parameter::Declared(index), body)?;
                }
                self.emit_captured_arguments(call.invocation())?;
            }
        }
        if let Some(line) = statement.paren_line {
            self.mark_line(line);
        }
        self.emit_constructor_call(call.invocation())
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
        self.gen_var_init(value, field.ty)?;
        self.emit_put_field(SelectedField::Direct {
            field: DeclaredField::Source(field.id),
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
