//! `assert` statements and the field that tells whether they are disabled.

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::stack::StackValue;
use super::Gen;
use crate::ast::{ClassType, ExprId, PrimitiveType, Type};
use crate::sema::{ASSERTIONS_DISABLED, BooleanFlow, ResolvedInvocation};

impl Gen<'_, '_> {
    pub(super) fn gen_assert(
        &mut self,
        line: u32,
        condition: ExprId,
        message: Option<ExprId>,
    ) -> Result<(), CodegenError> {
        if !self.analysis.assertion_has_code(condition) {
            return Ok(());
        }
        let flow = self.analysis.boolean_flow(condition);
        self.mark_line(line);
        let end = self.new_label();
        let field = self.assertions_disabled()?;
        self.emitter.emit(Emission::get_static(
            field,
            super::stack_value(PrimitiveType::Boolean.into()),
        ))?;
        self.emit_cond_branch(IFNE, end)?;
        match flow {
            BooleanFlow::CodeFree(_) => {}
            BooleanFlow::Always(value) => self.gen_branch(condition, None, !value)?,
            BooleanFlow::Dynamic => self.gen_branch(condition, Some(end), true)?,
        }
        if flow != BooleanFlow::Always(true) {
            self.mark_line(line);
            let constructor = self.info.assertion_error(condition);
            let class = constructor.owner();
            let index = self.class_index(Type::Class(class))?;
            self.emitter.emit(Emission::new_object(index, class))?;
            self.emit_op(DUP)?;
            if let Some(message) = message {
                self.gen_value(message)?;
            }
            self.emit_constructor_call(constructor)?;
            self.emit_throw()?;
        }
        self.place_label(end);
        Ok(())
    }

    /// Set the field to `!C.class.desiredAssertionStatus()` for the top-level class `C` that
    /// encloses this one (JLS 25 §14.10).
    pub(super) fn gen_assertion_status(
        &mut self,
        desired_status: &ResolvedInvocation,
    ) -> Result<(), CodegenError> {
        let classes = self.analysis.classes();
        let this_class = self.this_class.as_source();
        let this_class = this_class.expect("the class is of the source");
        let outermost = ClassType::Source(classes.outermost(this_class));
        let class = self.class_index(Type::Class(outermost))?;
        self.emit_ldc(class, StackValue::Class(desired_status.owner()))?;
        self.emit_method_call(INVOKEVIRTUAL, desired_status)?;
        self.emit_op(ICONST_1)?;
        self.emit_op(IXOR)?;
        let field = self.assertions_disabled()?;
        self.emitter.emit(Emission::put_static(
            field,
            super::stack_value(PrimitiveType::Boolean.into()),
        ))?;
        Ok(())
    }

    fn assertions_disabled(&mut self) -> Result<u16, CodegenError> {
        let class = self.this_class.internal_name(self.analysis.classes());
        Ok(self.lowering.cp.fieldref(class, ASSERTIONS_DISABLED, "Z")?)
    }
}
