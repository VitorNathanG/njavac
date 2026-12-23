use crate::ast::{ExprId, ExprKind, Type};
use crate::sema::{FieldAccess, FieldId, LocalId, ResolvedVar};

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::{array_load_op, array_store_op};
use super::Gen;

/// The local variable, field, or array element that an expression denotes.
#[derive(Clone, Copy)]
pub(super) enum VariableTarget {
    Local(LocalId),
    Field {
        id: FieldId,
        /// The evaluated qualifier. Without one, an instance field is a field of
        /// `this`.
        qualifier: Option<ExprId>,
    },
    ArrayElement {
        array: ExprId,
        index: ExprId,
    },
}

impl Gen<'_, '_> {
    pub(super) fn target_type(&self, target: VariableTarget) -> Type {
        match target {
            VariableTarget::Local(id) => self.info.local_by_id(id).ty,
            VariableTarget::Field { id, .. } => self.analysis.field(id).ty,
            VariableTarget::ArrayElement { array, .. } => {
                self.expr_array_type(array).component_type()
            }
        }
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
            VariableTarget::Field { id, qualifier } => self.gen_field_object(id, qualifier),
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
        id: FieldId,
        qualifier: Option<ExprId>,
    ) -> Result<(), CodegenError> {
        match (self.analysis.field(id).is_static, qualifier) {
            (true, None) => Ok(()),
            (true, Some(qualifier)) => self.gen_discarded_object(qualifier),
            (false, None) => self.emit_this(),
            (false, Some(qualifier)) => self.gen_value(qualifier),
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
            VariableTarget::Field { id, qualifier } => {
                let analysis = self.analysis;
                let field = analysis.field(id);
                let Some(constant) = field.constant_value() else {
                    self.gen_target_operands(target)?;
                    return self.emit_get_field(id);
                };
                match qualifier {
                    None => {}
                    Some(qualifier) if field.is_static => self.gen_discarded_object(qualifier)?,
                    Some(qualifier) => self.gen_null_check(qualifier)?,
                }
                self.load_compile_const(constant)
            }
            VariableTarget::ArrayElement { .. } => {
                panic!("array element read as a named variable")
            }
        }
    }

    pub(super) fn resolve_variable_target(&self, target: ExprId) -> VariableTarget {
        let inner = self.exprs.unwrap_parens(target);
        let (name, qualifier) = match &self.exprs[inner] {
            ExprKind::Name(name) => (name, None),
            ExprKind::Select { qualifier, name } => (name, Some(*qualifier)),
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
        match self.info.var_resolution(name.span) {
            ResolvedVar::Local(id) => VariableTarget::Local(id),
            ResolvedVar::Field { id, access } => VariableTarget::Field {
                id,
                qualifier: match access {
                    FieldAccess::Direct => None,
                    FieldAccess::Expression => qualifier,
                },
            },
        }
    }

    /// Load the target's current value, keeping its operands for the store.
    pub(super) fn emit_target_load(&mut self, target: VariableTarget) -> Result<(), CodegenError> {
        match target {
            VariableTarget::Local(id) => self.emit_load_local(id),
            VariableTarget::Field { id, .. } => {
                if !self.analysis.field(id).is_static {
                    self.emit_op(DUP)?;
                }
                self.emit_get_field(id)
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
            VariableTarget::Field { id, .. } => usize::from(!self.analysis.field(id).is_static),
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
                let local = self.info.local_by_id(id);
                self.emit_store(local.slot, local.ty)
            }
            VariableTarget::Field { id, .. } => self.emit_put_field(id),
            VariableTarget::ArrayElement { .. } => {
                self.emit_op(array_store_op(self.target_type(target)))
            }
        }
    }
}
