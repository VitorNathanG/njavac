//! The code that the compiler adds to a class.

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::stack::StackValue;
use super::Gen;
use super::emit::load_constant;
use super::variable::FieldReference;
use crate::desugar::{Body, Field, GeneratedField, Method, Operation, Value};
use crate::library::{ACC_STATIC, JAVA_LANG_CLASS};
use crate::sema::{InvocationMode, ParameterIndex};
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
                self.gen_generated_value(value)?;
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
                    self.gen_generated_value(object)?;
                }
                self.gen_generated_value(value)?;
                self.emit_put(field)
            }
            Operation::Return(value) => {
                self.gen_generated_value(value)?;
                if body.return_type.is_void() {
                    assert!(matches!(value, Value::Call { .. }));
                    self.emit_op(RETURN)
                } else {
                    self.emit_return_value(body.return_type)
                }
            }
        }
    }

    fn gen_generated_value(&mut self, value: &Value<'m>) -> Result<(), CodegenError> {
        match value {
            Value::This => self.emit_this(),
            Value::Parameter(parameter) => self.emit_parameter(*parameter),
            Value::ClassLiteral(class) => {
                let literal = Type::Class(ClassType::Source(*class));
                self.emit_with(|g| {
                    let index = g.class_index(literal)?;
                    let class = g.analysis.classes().class_type(JAVA_LANG_CLASS)?;
                    Ok(load_constant(index, StackValue::Class(class)))
                })
            }
            Value::Not(value) => {
                self.gen_generated_value(value)?;
                self.emit_op(ICONST_1)?;
                self.emit_op(IXOR)
            }
            Value::Cast { value, target } => {
                self.gen_generated_value(value)?;
                self.emit_check_cast(*target)
            }
            Value::Read { object, field } => {
                let field = self.generated_reference(field);
                assert_eq!(object.is_none(), field.is_static);
                if let Some(object) = object {
                    self.gen_generated_value(object)?;
                }
                self.emit_get(field)
            }
            Value::Call {
                object,
                method,
                args,
            } => {
                let library_call;
                let method = match method {
                    Method::Library(method) => {
                        library_call = method.call(self.analysis.classes())?;
                        &library_call
                    }
                    Method::Resolved(method) => *method,
                };
                assert_eq!(object.is_none(), method.mode() == InvocationMode::Static);
                if let Some(object) = object {
                    self.gen_generated_value(object)?;
                }
                for arg in args {
                    self.gen_generated_value(arg)?;
                }
                self.emit_method_call(method)
            }
        }
    }

    /// Load a parameter of the method.
    pub(super) fn emit_parameter(&mut self, parameter: ParameterIndex) -> Result<(), CodegenError> {
        let before = self.parameters.slots_before(parameter);
        let before = u16::try_from(before).expect("a method has at most 255 parameter slots");
        let slot = self.first_parameter_slot + before;
        self.emit_load(slot, self.parameters.ty(parameter))
    }

    fn generated_reference(&self, field: &Field<'m>) -> FieldReference<'m> {
        match field {
            Field::Generated(field) => self.generated_field(*field),
            Field::Resolved(field) => self.field_reference(*field),
        }
    }

    /// The reference to a field that the compiler adds to the emitted class.
    pub(super) fn generated_field(&self, field: GeneratedField<'m>) -> FieldReference<'m> {
        FieldReference {
            owner: self.this_class,
            name: field.name,
            ty: field.ty,
            is_static: field.flags & ACC_STATIC != 0,
        }
    }
}
