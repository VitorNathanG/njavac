//! `assert` statements.

use super::super::CodegenError;
use super::super::instruction::*;
use super::Gen;
use super::variable::FieldReference;
use crate::ast::ExprId;
use crate::desugar::LibraryMethod;
use crate::primitive::PrimitiveType;
use crate::source_type::ClassType;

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
        self.mark_line(line);
        let end = self.new_label();
        let ClassType::Source(class) = self.this_class else {
            unreachable!("the emitted class is one of the source")
        };
        let class = &self.analysis.class_analyses()[class.index()];
        let name = class.assertion_field.as_deref();
        let name = name.expect("the class has the field, which is read");
        self.emit_get(FieldReference {
            owner: self.this_class,
            name,
            ty: PrimitiveType::Boolean.into(),
            is_static: true,
        })?;
        self.emit_cond_branch(IFNE, end)?;
        let failure = self.new_label();
        self.gen_condition(condition, end, failure, false)?;
        self.place_label(failure);
        if self.emitter.is_reachable() {
            self.mark_line(line);
            let error = LibraryMethod::AssertionError {
                message: message.map(|it| self.analysis.expr_type(it)),
            };
            let constructor = error.call(self.analysis.classes())?;
            self.emit_new_object(constructor.constructed_class())?;
            self.emit_op(DUP)?;
            if let Some(message) = message {
                self.gen_value(message)?;
            }
            self.emit_constructor_call(&constructor)?;
            self.emit_throw()?;
        }
        self.place_label(end);
        Ok(())
    }
}
