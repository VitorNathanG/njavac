use super::super::CodegenError;
use super::super::stack::{StackTy, StackValue};
use super::variable::FieldReference;
use crate::ast::{BinOp, ExprId, ExprKind};
use crate::desugar::{LibraryMethod, VariablePlace, variable_place};
use crate::java_string::JavaString;
use crate::library::{JAVA_LANG_THROWABLE, JAVA_LANG_VOID};
use crate::primitive::PrimitiveType;
use crate::sema::{
    CompileConstant, Conversion, FieldRoute, InvocationMode, LocalId, ParameterRole,
    PrimitiveConstant, ResolvedInvocation, SelectedField,
};
use crate::source_type::{ClassId, ClassType};
use crate::types::Type;

use super::super::instruction::*;
use super::super::ops::*;
use super::{Gen, stack_value, stack_value_or_void};

/// The instruction that loads the constant of one word at `index` of the pool.
pub(super) fn load_constant(index: u16, value: StackValue) -> Emission {
    let instruction = match u8::try_from(index) {
        Ok(operand) => Instruction::U8 {
            opcode: LDC,
            operand,
        },
        Err(_) => Instruction::U16 {
            opcode: LDC_W,
            operand: index,
        },
    };
    Emission::push(instruction, value)
}

/// The instruction that loads the constant of two words at `index` of the pool.
fn load_wide_constant(index: u16, value: StackValue) -> Emission {
    let instruction = Instruction::U16 {
        opcode: LDC2_W,
        operand: index,
    };
    Emission::push(instruction, value)
}

impl<'m> Gen<'_, 'm> {
    // -------- emitters --------

    /// Load an already-converted constant onto the stack.
    pub(super) fn load_const(&mut self, c: PrimitiveConstant) -> Result<(), CodegenError> {
        match c {
            PrimitiveConstant::Int(v) => self.emit_int_const(v),
            PrimitiveConstant::Char(v) => self.emit_int_const(i32::from(v)),
            PrimitiveConstant::Long(v) => self.emit_long_const(v),
            PrimitiveConstant::Float(bits) => self.emit_float_const(f32::from_bits(bits)),
            PrimitiveConstant::Double(bits) => self.emit_double_const(f64::from_bits(bits)),
            PrimitiveConstant::Boolean(v) => self.emit_op(if v { ICONST_1 } else { ICONST_0 }),
        }
    }

    /// Load an `int` constant with the tightest JVM encoding.
    pub(super) fn emit_int_const(&mut self, v: i32) -> Result<(), CodegenError> {
        match v {
            -1 => self.emit_op(ICONST_M1),
            0..=5 => self.emit_op(ICONST_0 + v as u8),
            -128..=127 => self.emitter.emit(Instruction::U8 {
                opcode: BIPUSH,
                operand: v as u8,
            }),
            -32768..=32767 => self.emitter.emit(Instruction::U16 {
                opcode: SIPUSH,
                operand: v as u16,
            }),
            _ => self.emit_with(|g| {
                Ok(load_constant(
                    g.lowering.cp.integer(v)?,
                    StackValue::Primitive(StackTy::Int),
                ))
            }),
        }
    }

    fn emit_long_const(&mut self, v: i64) -> Result<(), CodegenError> {
        match v {
            0 => self.emit_op(LCONST_0),
            1 => self.emit_op(LCONST_1),
            _ => self.emit_with(|g| {
                Ok(load_wide_constant(
                    g.lowering.cp.long(v)?,
                    StackValue::Primitive(StackTy::Long),
                ))
            }),
        }
    }

    fn emit_float_const(&mut self, v: f32) -> Result<(), CodegenError> {
        // Compare by bit pattern: only +0.0f/+1.0f/+2.0f get the const opcodes,
        // so -0.0f (and NaN) fall through to the pool.
        match v.to_bits() {
            b if b == 0.0f32.to_bits() => self.emit_op(FCONST_0),
            b if b == 1.0f32.to_bits() => self.emit_op(FCONST_1),
            b if b == 2.0f32.to_bits() => self.emit_op(FCONST_2),
            _ => self.emit_with(|g| {
                Ok(load_constant(
                    g.lowering.cp.float(v)?,
                    StackValue::Primitive(StackTy::Float),
                ))
            }),
        }
    }

    fn emit_double_const(&mut self, v: f64) -> Result<(), CodegenError> {
        match v.to_bits() {
            b if b == 0.0f64.to_bits() => self.emit_op(DCONST_0),
            b if b == 1.0f64.to_bits() => self.emit_op(DCONST_1),
            _ => self.emit_with(|g| {
                Ok(load_wide_constant(
                    g.lowering.cp.double(v)?,
                    StackValue::Primitive(StackTy::Double),
                ))
            }),
        }
    }

    /// Load a UTF-16 `String` constant onto the operand stack via `ldc`/`ldc_w`.
    pub(super) fn emit_string_const(&mut self, s: &JavaString) -> Result<(), CodegenError> {
        self.emit_with(|g| {
            let index = g.lowering.cp.string_utf16(s.units())?;
            Ok(load_constant(index, stack_value(Type::string())))
        })
    }

    /// Outside `gen_nonconst`, whose stack frame repeats for nested expressions.
    #[inline(never)]
    pub(super) fn gen_class_literal(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        self.emit_with(|g| {
            let value = stack_value(g.analysis.expr_type(expr));
            let wrapper = match g.analysis.class_literal_type(expr) {
                Type::Void => JAVA_LANG_VOID,
                Type::Primitive(ty) => ty.wrapper_name(),
                ty => return Ok(load_constant(g.class_index(ty)?, value)),
            };
            // The field is read when the code runs, so the library must have its class.
            g.analysis.classes().class_type(wrapper)?;
            let cp = &mut g.lowering.cp;
            let index = cp.fieldref(wrapper, "TYPE", "Ljava/lang/Class;")?;
            Ok(Emission::get_static(index, value))
        })
    }

    /// Pop a reference and throw `NullPointerException` if it is null.
    pub(super) fn emit_null_check(&mut self) -> Result<(), CodegenError> {
        self.emit_library_call(LibraryMethod::RequireNonNull)?;
        self.emit_op(POP)
    }

    pub(super) fn emit_load(&mut self, slot: u16, ty: Type) -> Result<(), CodegenError> {
        if let Some(prim) = ty.as_primitive() {
            let (short0, indexed) = load_ops(prim);
            self.emitter
                .emit(local_access_instruction(slot, short0, indexed))?;
        } else {
            let instruction = local_access_instruction(slot, ALOAD_0, ALOAD);
            self.emitter
                .emit(Emission::push(instruction, stack_value(ty)))?;
        }
        Ok(())
    }

    pub(super) fn emit_store(&mut self, slot: u16, ty: Type) -> Result<(), CodegenError> {
        let value = stack_value(ty);
        if let Some(prim) = ty.as_primitive() {
            let (short0, indexed) = store_ops(prim);
            let store = local_access_instruction(slot, short0, indexed);
            self.emitter.emit_store(store, slot, value)
        } else {
            let store = local_access_instruction(slot, ASTORE_0, ASTORE);
            self.emitter
                .emit_store(Emission::pop(store, value), slot, value)
        }
    }

    pub(super) fn emit_return_value(&mut self, ty: Type) -> Result<(), CodegenError> {
        if let Some(prim) = ty.as_primitive() {
            self.emit_op(return_op(prim))
        } else {
            self.emitter.emit(Emission::return_ref(stack_value(ty)))
        }
    }

    pub(super) fn emit_throw(&mut self) -> Result<(), CodegenError> {
        self.emit_with(|g| Ok(Emission::throw(g.throwable()?)))
    }

    /// The type of the values that a handler for all exceptions catches.
    pub(super) fn throwable(&self) -> Result<ClassType, CodegenError> {
        Ok(self.analysis.classes().class_type(JAVA_LANG_THROWABLE)?)
    }

    /// Load the current object, which a constructor may not have initialized yet.
    pub(super) fn emit_this(&mut self) -> Result<(), CodegenError> {
        let value = self.emitter.this();
        self.emitter
            .emit(Emission::push(Instruction::Simple(ALOAD_0), value))
    }

    /// The field with the enclosing instance of the inner class `class`, which has the class
    /// `outer`, if there is such a field.
    fn outer_field(&self, class: ClassId, outer: ClassId) -> Option<FieldReference<'m>> {
        let info = &self.analysis.class_analyses()[class.index()];
        Some(FieldReference {
            owner: ClassType::Source(class),
            name: info.outer_field.as_deref()?,
            ty: Type::Class(ClassType::Source(outer)),
            is_static: false,
        })
    }

    /// Load the instance of the class `target`, which is that of the code or encloses it.
    pub(super) fn emit_instance(&mut self, target: ClassId) -> Result<(), CodegenError> {
        let ClassType::Source(mut class) = self.this_class else {
            unreachable!("the emitted class is one of the source")
        };
        let analysis = self.analysis;
        let outer_of = |class| {
            let outer = analysis.classes().instance_outer(class);
            outer.expect("the code has an instance of the class")
        };
        match self.parameters.first(ParameterRole::EnclosingInstance) {
            Some(parameter) if class != target => {
                class = outer_of(class);
                self.emit_parameter(parameter)?;
            }
            _ => self.emit_this()?,
        }
        while class != target {
            let outer = outer_of(class);
            let field = self.outer_field(class, outer);
            self.emit_get(field.expect("the class has the field, which is read"))?;
            class = outer;
        }
        Ok(())
    }

    /// Load a local variable of the body, or one that the emitted class captures.
    pub(super) fn emit_load_local(&mut self, variable: LocalId) -> Result<(), CodegenError> {
        let ClassType::Source(class) = self.this_class else {
            unreachable!("the emitted class is one of the source")
        };
        let locals = self.analysis.locals();
        let class = &self.analysis.class_analyses()[class.index()];
        match variable_place(variable, locals, self.info, class, self.parameters) {
            VariablePlace::Local(position) => {
                self.emit_load(self.slot_at(position), locals[variable].ty)
            }
            VariablePlace::Parameter(parameter) => self.emit_parameter(parameter),
            VariablePlace::Field(field) => {
                self.emit_this()?;
                self.emit_get(self.generated_field(field))
            }
        }
    }

    /// Evaluate the qualifier of a constructor call or object creation, which must not be
    /// null.
    pub(super) fn gen_enclosing_qualifier(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        self.gen_value(expr)?;
        let inner = self.exprs.unwrap_parens(expr);
        if matches!(
            self.exprs[inner],
            ExprKind::This(_) | ExprKind::NewObject(_)
        ) {
            return Ok(());
        }
        self.mark_line(self.exprs.line(expr));
        self.emit_op(DUP)?;
        self.emit_null_check()
    }

    pub(super) fn load_compile_const(
        &mut self,
        constant: &CompileConstant,
    ) -> Result<(), CodegenError> {
        match constant {
            CompileConstant::Primitive(value) => self.load_const(*value),
            CompileConstant::String(value) => self.emit_string_const(value),
        }
    }

    /// What a selected field is in the class file.
    pub(super) fn field_reference(&self, field: SelectedField) -> FieldReference<'m> {
        let facts = self.analysis.field_facts(field.field);
        FieldReference {
            owner: field.owner,
            name: facts.name,
            ty: facts.ty,
            is_static: facts.is_static,
        }
    }

    /// Intern a field and return its pool index.
    fn fieldref(&mut self, field: FieldReference<'_>) -> Result<u16, CodegenError> {
        let classes = self.analysis.classes();
        let mut descriptor = String::new();
        field.ty.write_descriptor(classes, &mut descriptor);
        let owner = field.owner.internal_name(classes);
        Ok(self.lowering.cp.fieldref(owner, field.name, &descriptor)?)
    }

    /// Read the field that `expr` denotes. An instance field takes its object from the stack.
    pub(super) fn emit_get_field(
        &mut self,
        expr: ExprId,
        field: SelectedField,
    ) -> Result<(), CodegenError> {
        match self.analysis.field_route(expr) {
            FieldRoute::Direct => self.emit_get(self.field_reference(field)),
            FieldRoute::Constant => unreachable!("the value replaces the read"),
            FieldRoute::Accessors { read, .. } => {
                self.mark_line(self.exprs.line(expr));
                let accessor = read.expect("the code reads the field");
                self.emit_method_call(&self.analysis.accessor(accessor).method)
            }
        }
    }

    pub(super) fn emit_get(&mut self, field: FieldReference<'_>) -> Result<(), CodegenError> {
        self.emit_with(|g| {
            let index = g.fieldref(field)?;
            let value = stack_value(field.ty);
            Ok(if field.is_static {
                Emission::get_static(index, value)
            } else {
                Emission::get_field(index, field.owner, value)
            })
        })
    }

    /// Store into the field that `expr` denotes. An instance field takes its object from below the
    /// value.
    pub(super) fn emit_put_field(
        &mut self,
        expr: ExprId,
        field: SelectedField,
    ) -> Result<(), CodegenError> {
        match self.analysis.field_route(expr) {
            FieldRoute::Direct => self.emit_put(self.field_reference(field)),
            FieldRoute::Constant => unreachable!("the code assigns the field"),
            FieldRoute::Accessors { write, .. } => {
                self.mark_line(self.exprs.line(expr));
                let accessor = write.expect("the code assigns the field");
                self.emit_method_call(&self.analysis.accessor(accessor).method)
            }
        }
    }

    pub(super) fn emit_put(&mut self, field: FieldReference<'_>) -> Result<(), CodegenError> {
        self.emit_with(|g| {
            let index = g.fieldref(field)?;
            let value = stack_value(field.ty);
            Ok(if field.is_static {
                Emission::put_static(index, value)
            } else {
                Emission::put_field(index, field.owner, value)
            })
        })
    }

    /// Intern the method or constructor that `invocation` selects. The result is its index and
    /// the values that it takes from the stack for its parameters.
    ///
    /// Outside `emit_constructor_call`, which can become part of functions whose stack frame
    /// repeats for nested calls.
    #[inline(never)]
    fn callee(
        &mut self,
        invocation: &ResolvedInvocation,
    ) -> Result<(u16, Vec<StackValue>), CodegenError> {
        let parameters = self.analysis.parameters(invocation);
        let owner = invocation.owner().internal_name(self.analysis.classes());
        let member = invocation.member();
        let descriptor = self.analysis.descriptor(invocation, &parameters);
        let pool = &mut self.lowering.cp;
        let index = if invocation.has_interface_owner() {
            pool.interface_methodref(&owner, member, &descriptor)?
        } else {
            pool.methodref(&owner, member, &descriptor)?
        };
        let values = parameters.types().iter().copied().map(stack_value);
        Ok((index, values.collect()))
    }

    /// Call a method whose object and arguments are on the stack.
    ///
    /// Outside its callers, some of whose stack frames repeat for nested expressions.
    #[inline(never)]
    pub(super) fn emit_method_call(
        &mut self,
        invocation: &ResolvedInvocation,
    ) -> Result<(), CodegenError> {
        self.emit_with(|g| g.method_call(invocation))
    }

    /// The instruction that calls a method.
    pub(super) fn method_call(
        &mut self,
        invocation: &ResolvedInvocation,
    ) -> Result<Emission, CodegenError> {
        let (method, parameters) = self.callee(invocation)?;
        let mode = invocation.mode();
        let opcode = match mode {
            InvocationMode::Static => INVOKESTATIC,
            InvocationMode::Special => INVOKESPECIAL,
            InvocationMode::Virtual if invocation.has_interface_owner() => INVOKEINTERFACE,
            InvocationMode::Virtual => INVOKEVIRTUAL,
        };
        let receiver =
            (mode != InvocationMode::Static).then(|| stack_value(invocation.owner().into()));
        Ok(Emission::invoke(
            opcode,
            method,
            receiver,
            parameters,
            stack_value_or_void(invocation.return_type()),
        ))
    }

    /// Call a method of the runtime library whose object and arguments are on the stack.
    ///
    /// Outside its callers, some of whose stack frames repeat for nested expressions.
    #[inline(never)]
    pub(super) fn emit_library_call(&mut self, method: LibraryMethod) -> Result<(), CodegenError> {
        self.emit_with(|g| g.library_call(method))
    }

    /// The instruction that calls a method of the runtime library.
    pub(super) fn library_call(&mut self, method: LibraryMethod) -> Result<Emission, CodegenError> {
        let call = method.call(self.analysis.classes())?;
        self.method_call(&call)
    }

    /// Cast the reference on top of the stack.
    pub(super) fn emit_check_cast(&mut self, target: Type) -> Result<(), CodegenError> {
        self.emit_with(|g| {
            let index = g.class_index(target)?;
            Ok(Emission::check_cast(index, stack_value(target)))
        })
    }

    /// Create an object whose constructor has not run yet.
    pub(super) fn emit_new_object(&mut self, class: ClassType) -> Result<(), CodegenError> {
        self.emit_with(|g| {
            let index = g.class_index(Type::Class(class))?;
            Ok(Emission::new_object(index, class))
        })
    }

    /// Call a constructor whose object and arguments are on the stack.
    pub(super) fn emit_constructor_call(
        &mut self,
        constructor: &ResolvedInvocation,
    ) -> Result<(), CodegenError> {
        self.emit_with(|g| {
            let class = constructor.constructed_class();
            let (index, parameters) = g.callee(constructor)?;
            Ok(Emission::construct(index, class, parameters))
        })
    }

    pub(super) fn emit_binop(&mut self, p: PrimitiveType, op: BinOp) -> Result<(), CodegenError> {
        self.emit_op(binop_op(p.stack(), op))
    }

    pub(super) fn emit_shift(
        &mut self,
        result: PrimitiveType,
        op: BinOp,
    ) -> Result<(), CodegenError> {
        self.emit_op(shift_op(result.stack(), op))
    }

    /// `~x` == `x ^ -1`, with the `-1` loaded per the value's type.
    pub(super) fn emit_bitnot(&mut self, p: PrimitiveType) -> Result<(), CodegenError> {
        match p.stack() {
            StackTy::Long => {
                self.emit_long_const(-1)?;
                self.emit_op(LXOR)
            }
            _ => {
                self.emit_op(ICONST_M1)?;
                self.emit_op(IXOR)
            }
        }
    }

    /// Emit the physical JVM sequence for a conversion selected by attribution.
    pub(super) fn emit_conversion(&mut self, conversion: Conversion) -> Result<(), CodegenError> {
        let from = conversion.source();
        let to = conversion.target();
        if from == to {
            return Ok(());
        }
        let fs = from.stack();
        if matches!(
            to,
            PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
        ) {
            // Bring the value to the `int` computational type first.
            match fs {
                StackTy::Long => self.emit_op(L2I)?,
                StackTy::Float => self.emit_op(F2I)?,
                StackTy::Double => self.emit_op(D2I)?,
                StackTy::Int => {}
            }
            let cur_ty = if fs == StackTy::Int {
                from
            } else {
                PrimitiveType::Int
            };
            if let Some(op) = subint_narrow_op(cur_ty, to) {
                self.emit_op(op)?;
            }
        } else if fs != to.stack() {
            self.emit_op(cross_conv_op(fs, to.stack()))?;
        }
        Ok(())
    }
}

/// Select the local access form: short through slot 3, indexed through 255,
/// and `wide` from 256.
fn local_access_instruction(slot: u16, short0: u8, indexed: u8) -> Instruction {
    match slot {
        0..=3 => Instruction::Simple(short0 + slot as u8),
        4..=255 => Instruction::U8 {
            opcode: indexed,
            operand: slot as u8,
        },
        _ => Instruction::WideLocal {
            opcode: indexed,
            slot,
        },
    }
}
