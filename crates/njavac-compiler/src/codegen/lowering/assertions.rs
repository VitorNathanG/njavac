//! `assert` statements.

use super::super::CodegenError;
use super::super::instruction::*;
use super::Gen;
use crate::ast::ExprId;
use crate::sema::{ASSERTIONS_DISABLED, BooleanFlow};
use crate::types::Type;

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
        let mut fields = self.generated_fields.iter();
        let field = fields.find(|it| it.name == ASSERTIONS_DISABLED);
        let field = field.expect("the class has the field, which is read");
        self.emit_get(self.generated_field(*field))?;
        self.emit_cond_branch(IFNE, end)?;
        match flow {
            BooleanFlow::CodeFree(_) => {}
            BooleanFlow::Always(value) => self.gen_branch(condition, None, !value)?,
            BooleanFlow::Dynamic => self.gen_branch(condition, Some(end), true)?,
        }
        if flow != BooleanFlow::Always(true) {
            self.mark_line(line);
            let constructor = self.analysis.statements().assertion_error(condition);
            let class = constructor.constructed_class();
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
}
