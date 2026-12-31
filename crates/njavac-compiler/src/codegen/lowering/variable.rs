use crate::ast::{ExprId, ExprKind};
use crate::sema::{FieldAccess, FieldRoute, LocalId, ResolvedVar, SelectedField};
use crate::source_type::{ClassId, ClassType};
use crate::types::Type;

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::{array_load_op, array_store_op};
use super::Gen;

/// The facts of a field that its instructions need.
#[derive(Clone, Copy)]
pub(super) struct FieldReference<'m> {
    pub(super) owner: ClassType,
    pub(super) name: &'m str,
    pub(super) ty: Type,
    pub(super) is_static: bool,
}

/// Where the object of a field comes from.
#[derive(Clone, Copy)]
pub(super) enum FieldObject {
    /// It is the current object, or the field is static.
    This,
    /// It is the current instance of this class, which encloses the code.
    Enclosing(ClassId),
    /// It is the value of the qualifier, which is evaluated even if the field is static.
    Qualifier(ExprId),
}

/// The local variable, field, or array element that an expression denotes.
#[derive(Clone, Copy)]
pub(super) enum VariableTarget {
    Local(LocalId),
    Field {
        /// The name or member selection.
        expr: ExprId,
        field: SelectedField,
        object: FieldObject,
    },
    ArrayElement {
        array: ExprId,
        index: ExprId,
    },
}

impl Gen<'_, '_> {
    pub(super) fn target_type(&self, target: VariableTarget) -> Type {
        match target {
            VariableTarget::Local(id) => self.analysis.locals()[id].ty,
            VariableTarget::Field { field, .. } => self.field_reference(field).ty,
            VariableTarget::ArrayElement { array, .. } => self.given_array(array).component_type(),
        }
    }

    /// The slot of a local that the body declares.
    pub(super) fn local_slot(&self, id: LocalId) -> u16 {
        self.slot_at(self.local_position(id))
    }

    /// The slot of the local at `position` of the body.
    pub(super) fn slot_at(&self, position: usize) -> u16 {
        self.slots[position].expect("a used local has a slot")
    }

    fn local_position(&self, id: LocalId) -> usize {
        let position = self.analysis.locals().position(id, self.info);
        position.expect("the body declares the local")
    }

    /// Record the slot of a local whose declaration is reached.
    pub(super) fn set_slot(&mut self, id: LocalId, slot: u16) {
        let position = self.local_position(id);
        self.slots[position] = Some(slot);
    }

    /// Emit the operands that stay below the stored value: nothing for a local or
    /// a static field, the object for an instance field, the array and index for an
    /// array element.
    pub(super) fn gen_target_operands(
        &mut self,
        target: VariableTarget,
    ) -> Result<(), CodegenError> {
        match target {
            VariableTarget::Local(_) => Ok(()),
            VariableTarget::Field { field, object, .. } => self.gen_field_object(field, object),
            VariableTarget::ArrayElement { array, index } => {
                self.gen_value(array)?;
                self.gen_value(index)
            }
        }
    }

    /// Evaluate a field's qualifier and leave the object of an instance field on
    /// the stack.
    fn gen_field_object(
        &mut self,
        field: SelectedField,
        object: FieldObject,
    ) -> Result<(), CodegenError> {
        match (self.field_reference(field).is_static, object) {
            (true, FieldObject::Qualifier(qualifier)) => self.gen_discarded_object(qualifier),
            (true, _) => Ok(()),
            (false, FieldObject::This) => self.emit_this(),
            (false, FieldObject::Enclosing(class)) => self.emit_instance(class),
            (false, FieldObject::Qualifier(qualifier)) => self.gen_value(qualifier),
        }
    }

    /// Evaluate a reference expression only for its effects.
    pub(super) fn gen_discarded_object(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        self.gen_value(expr)?;
        self.emit_op(POP)
    }

    /// Evaluate a reference expression and throw `NullPointerException` if it is
    /// null.
    fn gen_null_check(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        self.gen_value(expr)?;
        self.mark_line(self.exprs.line(expr));
        self.emit_null_check()
    }

    /// Read the variable that a name or member selection denotes.
    pub(super) fn gen_variable_read(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        let target = self.resolve_variable_target(expr);
        match target {
            VariableTarget::Local(id) => self.emit_load_local(id),
            VariableTarget::Field {
                expr,
                field,
                object,
            } => {
                if self.analysis.field_route(expr) != FieldRoute::Constant {
                    self.gen_target_operands(target)?;
                    return self.emit_get_field(expr, field);
                }
                match object {
                    FieldObject::This | FieldObject::Enclosing(_) => {}
                    FieldObject::Qualifier(qualifier) if self.field_reference(field).is_static => {
                        self.gen_discarded_object(qualifier)?
                    }
                    FieldObject::Qualifier(qualifier) => self.gen_null_check(qualifier)?,
                }
                let constant = self.analysis.field_constant(field.field);
                self.load_compile_const(constant.expect("the field is a constant variable"))
            }
            VariableTarget::ArrayElement { .. } => {
                panic!("array element read as a named variable")
            }
        }
    }

    pub(super) fn resolve_variable_target(&self, target: ExprId) -> VariableTarget {
        let inner = self.exprs.unwrap_parens(target);
        let qualifier = match &self.exprs[inner] {
            ExprKind::Name(_) => None,
            ExprKind::Select { qualifier, .. } => Some(*qualifier),
            ExprKind::Index { array, index } => {
                return VariableTarget::ArrayElement {
                    array: *array,
                    index: *index,
                };
            }
            other => {
                panic!("a variable target must be a name, a member, or an array element: {other:?}")
            }
        };
        let field = match self.analysis.variable(inner) {
            ResolvedVar::Local(id) => return VariableTarget::Local(id),
            ResolvedVar::Field(field) => field,
        };
        VariableTarget::Field {
            expr: inner,
            field,
            object: match field.access {
                FieldAccess::Direct | FieldAccess::Super => FieldObject::This,
                FieldAccess::Enclosing(class) | FieldAccess::EnclosingSuper(class) => {
                    FieldObject::Enclosing(class)
                }
                FieldAccess::Expression => {
                    FieldObject::Qualifier(qualifier.expect("a member selection has a qualifier"))
                }
            },
        }
    }

    /// Load the target's current value, keeping its operands for the store.
    pub(super) fn emit_target_load(&mut self, target: VariableTarget) -> Result<(), CodegenError> {
        match target {
            VariableTarget::Local(id) => self.emit_load_local(id),
            VariableTarget::Field { expr, field, .. } => {
                if !self.field_reference(field).is_static {
                    self.emit_op(DUP)?;
                }
                self.emit_get_field(expr, field)
            }
            VariableTarget::ArrayElement { .. } => {
                self.emit_op(DUP2)?;
                self.emit_op(array_load_op(self.target_type(target)))
            }
        }
    }

    /// Duplicate the value on top of the stack below the target's operands.
    pub(super) fn emit_target_dup(&mut self, target: VariableTarget) -> Result<(), CodegenError> {
        let is_wide = self.target_type(target).width() == 2;
        let operand_words = match target {
            VariableTarget::Local(_) => 0,
            VariableTarget::Field { field, .. } => {
                usize::from(!self.field_reference(field).is_static)
            }
            VariableTarget::ArrayElement { .. } => 2,
        };
        self.emit_op(match (operand_words, is_wide) {
            (0, false) => DUP,
            (0, true) => DUP2,
            (1, false) => DUP_X1,
            (1, true) => DUP2_X1,
            (_, false) => DUP_X2,
            (_, true) => DUP2_X2,
        })
    }

    pub(super) fn emit_target_store(&mut self, target: VariableTarget) -> Result<(), CodegenError> {
        match target {
            VariableTarget::Local(id) => {
                self.emit_store(self.local_slot(id), self.analysis.locals()[id].ty)
            }
            VariableTarget::Field { expr, field, .. } => self.emit_put_field(expr, field),
            VariableTarget::ArrayElement { .. } => {
                self.emit_op(array_store_op(self.target_type(target)))
            }
        }
    }
}
