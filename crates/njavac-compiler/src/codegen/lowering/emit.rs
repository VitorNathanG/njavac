use super::super::CodegenError;
use super::super::stack::{StackTy, StackValue};
use super::variable::{FieldReference, SelectedField};
use crate::ast::{BinOp, ExprId, ExprKind};
use crate::desugar::{boxing_call, unboxing_call};
use crate::java_string::JavaString;
use crate::library::JAVA_LANG_THROWABLE;
use crate::primitive::PrimitiveType;
use crate::sema::{
    CapturedVariable, CompileConstant, Conversion, InvocationMode, PrimitiveConstant,
    ResolvedInvocation, VariableId,
};
use crate::source_type::{ClassId, ClassType};
use crate::types::Type;

use super::super::instruction::*;
use super::super::ops::*;
use super::{Gen, stack_value, stack_value_or_void};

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
            -128..=127 => {
                self.emitter.emit(Instruction::U8 {
                    opcode: BIPUSH,
                    operand: v as u8,
                })?;
                Ok(())
            }
            -32768..=32767 => {
                self.emitter.emit(Instruction::U16 {
                    opcode: SIPUSH,
                    operand: v as u16,
                })?;
                Ok(())
            }
            _ => {
                let idx = self.lowering.cp.integer(v)?;
                self.emit_ldc(idx, StackValue::Primitive(StackTy::Int))
            }
        }
    }

    fn emit_long_const(&mut self, v: i64) -> Result<(), CodegenError> {
        match v {
            0 => self.emit_op(LCONST_0),
            1 => self.emit_op(LCONST_1),
            _ => {
                let idx = self.lowering.cp.long(v)?;
                self.emitter.emit(Emission::push(
                    Instruction::U16 {
                        opcode: LDC2_W,
                        operand: idx,
                    },
                    StackValue::Primitive(StackTy::Long),
                ))?;
                Ok(())
            }
        }
    }

    fn emit_float_const(&mut self, v: f32) -> Result<(), CodegenError> {
        // Compare by bit pattern: only +0.0f/+1.0f/+2.0f get the const opcodes,
        // so -0.0f (and NaN) fall through to the pool.
        match v.to_bits() {
            b if b == 0.0f32.to_bits() => self.emit_op(FCONST_0),
            b if b == 1.0f32.to_bits() => self.emit_op(FCONST_1),
            b if b == 2.0f32.to_bits() => self.emit_op(FCONST_2),
            _ => {
                let idx = self.lowering.cp.float(v)?;
                self.emit_ldc(idx, StackValue::Primitive(StackTy::Float))
            }
        }
    }

    fn emit_double_const(&mut self, v: f64) -> Result<(), CodegenError> {
        match v.to_bits() {
            b if b == 0.0f64.to_bits() => self.emit_op(DCONST_0),
            b if b == 1.0f64.to_bits() => self.emit_op(DCONST_1),
            _ => {
                let idx = self.lowering.cp.double(v)?;
                self.emitter.emit(Emission::push(
                    Instruction::U16 {
                        opcode: LDC2_W,
                        operand: idx,
                    },
                    StackValue::Primitive(StackTy::Double),
                ))?;
                Ok(())
            }
        }
    }

    /// Load a UTF-16 `String` constant onto the operand stack via `ldc`/`ldc_w`.
    pub(super) fn emit_string_const(&mut self, s: &JavaString) -> Result<(), CodegenError> {
        let idx = self.lowering.cp.string_utf16(s.units())?;
        self.emit_ldc(idx, stack_value(Type::string()))
    }

    pub(super) fn gen_class_literal(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        let value = stack_value(self.analysis.expr_type(expr));
        let wrapper = match self.analysis.class_literal_type(expr) {
            Type::Void => "java/lang/Void",
            Type::Primitive(ty) => ty.wrapper_name(),
            ty => {
                let index = self.class_index(ty)?;
                return self.emit_ldc(index, value);
            }
        };
        let cp = &mut self.lowering.cp;
        let index = cp.fieldref(wrapper, "TYPE", "Ljava/lang/Class;")?;
        self.emitter.emit(Emission::get_static(index, value))?;
        Ok(())
    }

    /// `ldc`/`ldc_w` of a single-word pool entry (Integer/Float/String/Class).
    pub(super) fn emit_ldc(&mut self, idx: u16, value: StackValue) -> Result<(), CodegenError> {
        if idx <= 0xff {
            self.emitter.emit(Emission::push(
                Instruction::U8 {
                    opcode: LDC,
                    operand: idx as u8,
                },
                value,
            ))?;
        } else {
            self.emitter.emit(Emission::push(
                Instruction::U16 {
                    opcode: LDC_W,
                    operand: idx,
                },
                value,
            ))?;
        }
        Ok(())
    }

    /// Pop a reference and throw `NullPointerException` if it is null.
    pub(super) fn emit_null_check(&mut self) -> Result<(), CodegenError> {
        let method = self.lowering.cp.methodref(
            "java/util/Objects",
            "requireNonNull",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
        )?;
        let object = StackValue::Class(ClassType::Object);
        self.emitter.emit(Emission::invoke(
            INVOKESTATIC,
            method,
            None,
            vec![object],
            Some(object),
        ))?;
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
            self.emitter.emit(Emission::return_ref(stack_value(ty)))?;
            Ok(())
        }
    }

    pub(super) fn emit_throw(&mut self) -> Result<(), CodegenError> {
        self.emitter.emit(Emission::throw(self.throwable()))?;
        Ok(())
    }

    pub(super) fn throwable(&self) -> ClassType {
        let throwable = self.analysis.classes().class_type(JAVA_LANG_THROWABLE);
        throwable.expect("the analysis has found `Throwable`")
    }

    /// Load the current object, which a constructor may not have initialized yet.
    pub(super) fn emit_this(&mut self) -> Result<(), CodegenError> {
        let value = self.emitter.this();
        self.emitter
            .emit(Emission::push(Instruction::Simple(ALOAD_0), value))?;
        Ok(())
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
            constant: None,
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
        match self.outer_slot {
            Some(slot) if class != target => {
                class = outer_of(class);
                self.emit_load(slot, Type::Class(ClassType::Source(class)))?;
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

    /// The variables that the emitted class captures.
    fn captured_variables(&self) -> &'m [CapturedVariable] {
        let ClassType::Source(class) = self.this_class else {
            unreachable!("the emitted class is one of the source")
        };
        &self.analysis.class_analyses()[class.index()].captured
    }

    /// The field of the emitted class for `variable`.
    fn captured_field(&self, variable: &'m CapturedVariable) -> FieldReference<'m> {
        FieldReference {
            owner: self.this_class,
            name: &variable.field,
            ty: variable.ty,
            is_static: false,
            constant: None,
        }
    }

    /// Load a variable that a class captures: from the variable itself, or from the parameter
    /// or the field of a class that captures it, too.
    pub(super) fn emit_captured(&mut self, id: VariableId) -> Result<(), CodegenError> {
        if let Some(local) = self.info.outer_variable(id) {
            return self.emit_load_local(local);
        }
        let captured = self.captured_variables();
        let position = captured.iter().position(|it| it.id == id);
        let position = position.expect("the class captures the variable");
        let variable = &captured[position];
        if let Some(&slot) = self.captured_slots.get(position) {
            return self.emit_load(slot, variable.ty);
        }
        self.emit_this()?;
        self.emit_get(self.captured_field(variable))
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
        match field {
            SelectedField::Accessed(id) => {
                let variable = self.analysis.accessed_field(id).variable;
                self.field_reference(SelectedField::of(variable).0)
            }
            SelectedField::Direct { field, owner } => {
                let facts = self.analysis.field_facts(field);
                FieldReference {
                    owner,
                    name: facts.name,
                    ty: facts.ty,
                    is_static: facts.is_static,
                    constant: self.analysis.field_constant(field),
                }
            }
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

    /// Read a field. An instance field takes its object from the stack.
    pub(super) fn emit_get_field(&mut self, field: SelectedField) -> Result<(), CodegenError> {
        if let SelectedField::Accessed(id) = field {
            let accessed = self.analysis.accessed_field(id);
            self.mark_line(self.exprs.line(accessed.expr));
            let accessor = accessed.read.expect("the code reads the field");
            return self.emit_method_call(&self.analysis.accessor(accessor).method);
        }
        self.emit_get(self.field_reference(field))
    }

    pub(super) fn emit_get(&mut self, field: FieldReference<'_>) -> Result<(), CodegenError> {
        let index = self.fieldref(field)?;
        let value = stack_value(field.ty);
        self.emitter.emit(if field.is_static {
            Emission::get_static(index, value)
        } else {
            Emission::get_field(index, field.owner, value)
        })?;
        Ok(())
    }

    /// Store into a field. An instance field takes its object from below the value.
    pub(super) fn emit_put_field(&mut self, field: SelectedField) -> Result<(), CodegenError> {
        if let SelectedField::Accessed(id) = field {
            let accessed = self.analysis.accessed_field(id);
            self.mark_line(self.exprs.line(accessed.expr));
            let accessor = accessed.write.expect("the code assigns the field");
            return self.emit_method_call(&self.analysis.accessor(accessor).method);
        }
        self.emit_put(self.field_reference(field))
    }

    pub(super) fn emit_put(&mut self, field: FieldReference<'_>) -> Result<(), CodegenError> {
        let index = self.fieldref(field)?;
        let value = stack_value(field.ty);
        self.emitter.emit(if field.is_static {
            Emission::put_static(index, value)
        } else {
            Emission::put_field(index, field.owner, value)
        })?;
        Ok(())
    }

    /// Intern the method or constructor that `invocation` selects. The result is its index and
    /// the values that it takes from the stack for its parameters.
    ///
    /// Outside `emit_method_call` and `emit_constructor_call`, which can become part of functions
    /// whose stack frame repeats for nested calls.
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
    pub(super) fn emit_method_call(
        &mut self,
        invocation: &ResolvedInvocation,
    ) -> Result<(), CodegenError> {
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
        self.emitter.emit(Emission::invoke(
            opcode,
            method,
            receiver,
            parameters,
            stack_value_or_void(invocation.return_type()),
        ))?;
        Ok(())
    }

    /// Box the value on top of the stack.
    pub(super) fn emit_boxing(
        &mut self,
        wrapper: ClassType,
        value: PrimitiveType,
    ) -> Result<(), CodegenError> {
        let call = boxing_call(self.analysis.classes(), wrapper, value);
        self.emit_method_call(&call)
    }

    /// Unbox the reference on top of the stack.
    pub(super) fn emit_unboxing(
        &mut self,
        wrapper: ClassType,
        value: PrimitiveType,
    ) -> Result<(), CodegenError> {
        let call = unboxing_call(self.analysis.classes(), wrapper, value);
        self.emit_method_call(&call)
    }

    /// Call `Throwable.addSuppressed` with an object and an argument of the type `throwable`.
    pub(super) fn emit_add_suppressed(
        &mut self,
        throwable: StackValue,
    ) -> Result<(), CodegenError> {
        let method = self.lowering.cp.methodref(
            JAVA_LANG_THROWABLE,
            "addSuppressed",
            "(Ljava/lang/Throwable;)V",
        )?;
        self.emitter.emit(Emission::invoke(
            INVOKEVIRTUAL,
            method,
            Some(throwable),
            vec![throwable],
            None,
        ))?;
        Ok(())
    }

    /// Cast the reference on top of the stack.
    pub(super) fn emit_check_cast(&mut self, target: Type) -> Result<(), CodegenError> {
        let index = self.class_index(target)?;
        self.emitter
            .emit(Emission::check_cast(index, stack_value(target)))?;
        Ok(())
    }

    /// Call a constructor whose object and arguments are on the stack.
    pub(super) fn emit_constructor_call(
        &mut self,
        constructor: &ResolvedInvocation,
    ) -> Result<(), CodegenError> {
        let class = constructor.constructed_class();
        let (index, parameters) = self.callee(constructor)?;
        self.emitter
            .emit(Emission::construct(index, class, parameters))?;
        Ok(())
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
                let idx = self.lowering.cp.long(-1)?;
                self.emitter.emit(Emission::push(
                    Instruction::U16 {
                        opcode: LDC2_W,
                        operand: idx,
                    },
                    StackValue::Primitive(StackTy::Long),
                ))?;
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
