//! The code that the compiler adds to a class.

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::stack::StackValue;
use super::Gen;
use super::variable::{FieldReference, SelectedField};
use crate::desugar::{Body, Field, GeneratedField, Operation, Parameter, Target, Value};
use crate::library::{ACC_STATIC, JAVA_LANG_CLASS};
use crate::source_type::ClassType;
use crate::types::Type;

impl<'m> Gen<'_, 'm> {
    /// Emit an operation of `body`.
    pub(super) fn gen_operation(
        &mut self,
        operation: &Operation<'m>,
        body: &Body<'_>,
    ) -> Result<(), CodegenError> {
        match operation {
            Operation::CheckNotNull(value) => {
                self.gen_generated_value(value, body)?;
                self.emit_null_check()
            }
            Operation::Assign {
                object,
                field,
                value,
            } => {
                let field = self.generated_reference(field);
                assert_eq!(object.is_none(), field.is_static);
                if let Some(object) = object {
                    self.gen_generated_value(object, body)?;
                }
                self.gen_generated_value(value, body)?;
                self.emit_put(field)
            }
            Operation::Return(value) => {
                self.gen_generated_value(value, body)?;
                if body.return_type.is_void() {
                    assert!(matches!(value, Value::Call { .. }));
                    self.emit_op(RETURN)
                } else {
                    self.emit_return_value(body.return_type)
                }
            }
        }
    }

    fn gen_generated_value(
        &mut self,
        value: &Value<'m>,
        body: &Body<'_>,
    ) -> Result<(), CodegenError> {
        match value {
            Value::This => self.emit_this(),
            Value::Parameter(parameter) => self.emit_parameter(*parameter, body),
            Value::ClassLiteral(class) => {
                let index = self.class_index(Type::Class(ClassType::Source(*class)))?;
                let class = self.analysis.classes().class_type(JAVA_LANG_CLASS);
                let class = class.expect("the analysis has found `Class`");
                self.emit_ldc(index, StackValue::Class(class))
            }
            Value::Not(value) => {
                self.gen_generated_value(value, body)?;
                self.emit_op(ICONST_1)?;
                self.emit_op(IXOR)
            }
            Value::Cast { value, target } => {
                self.gen_generated_value(value, body)?;
                self.emit_check_cast(*target)
            }
            Value::Read { object, field } => {
                let field = self.generated_reference(field);
                assert_eq!(object.is_none(), field.is_static);
                if let Some(object) = object {
                    self.gen_generated_value(object, body)?;
                }
                self.emit_get(field)
            }
            Value::Call {
                target,
                method,
                args,
            } => {
                let opcode = match target {
                    Target::Static => INVOKESTATIC,
                    Target::Direct(object) => {
                        self.gen_generated_value(object, body)?;
                        INVOKESPECIAL
                    }
                    Target::Virtual(object) => {
                        self.gen_generated_value(object, body)?;
                        if method.has_interface_owner() {
                            INVOKEINTERFACE
                        } else {
                            INVOKEVIRTUAL
                        }
                    }
                };
                for arg in args {
                    self.gen_generated_value(arg, body)?;
                }
                self.emit_method_call(opcode, method)
            }
        }
    }

    /// Load a parameter of the method with `body`.
    pub(super) fn emit_parameter(
        &mut self,
        parameter: Parameter,
        body: &Body<'_>,
    ) -> Result<(), CodegenError> {
        let (slot, ty) = match parameter {
            Parameter::Outer => {
                let outer = body.outer.map(|it| Type::Class(ClassType::Source(it)));
                (
                    self.outer_slot,
                    outer.expect("the method has the parameter"),
                )
            }
            Parameter::Declared(index) => (self.slots[index], body.parameters[index]),
            Parameter::Captured(index) => (Some(self.captured_slots[index]), body.captured[index]),
        };
        self.emit_load(slot.expect("a parameter has a slot"), ty)
    }

    fn generated_reference(&self, field: &Field<'m>) -> FieldReference<'m> {
        match field {
            Field::Generated(field) => self.generated_field(*field),
            Field::Resolved(variable) => self.field_reference(SelectedField::of(*variable).0),
        }
    }

    /// The reference to a field that the compiler adds to the emitted class.
    pub(super) fn generated_field(&self, field: GeneratedField<'m>) -> FieldReference<'m> {
        FieldReference {
            owner: self.this_class,
            name: field.name,
            ty: field.ty,
            is_static: field.flags & ACC_STATIC != 0,
            constant: None,
        }
    }
}
