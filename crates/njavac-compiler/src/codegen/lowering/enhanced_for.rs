//! Enhanced `for` statements.

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::array_load_op;
use super::{ControlScope, Gen};
use crate::ast::EnhancedFor;
use crate::diagnostic::CompileResult;
use crate::primitive::PrimitiveType;
use crate::span::Span;
use crate::types::Type;

impl<'m> Gen<'_, 'm> {
    /// Emit a loop over the elements of an array. The array, its length, and the index are in
    /// slots before that of the variable. The instructions outside the expression and the body
    /// have the line on which the expression begins.
    pub(super) fn gen_enhanced_for(
        &mut self,
        span: Span,
        statement: &'m EnhancedFor,
        immediate_label: Option<&'m str>,
    ) -> CompileResult<()> {
        let at_name = |err: CodegenError| err.into_diagnostic(statement.name.span);
        let at_statement = |err: CodegenError| err.into_diagnostic(span);
        let line = self.exprs.first_line(statement.array);
        let array_type = self.analysis.expr_type(statement.array);
        let int = Type::from(PrimitiveType::Int);
        let first_free = self.emitter.first_free_local();
        let array = self.emitter.take_local(array_type).map_err(at_name)?;
        let length = self.emitter.take_local(int).map_err(at_name)?;
        let index = self.emitter.take_local(int).map_err(at_name)?;

        self.mark_line(line);
        self.gen_value(statement.array).map_err(at_statement)?;
        self.mark_line(line);
        self.emit_store(array, array_type).map_err(at_statement)?;
        self.emit_load(array, array_type).map_err(at_statement)?;
        self.emit_op(ARRAYLENGTH).map_err(at_statement)?;
        self.emit_store(length, int).map_err(at_statement)?;
        self.emit_op(ICONST_0).map_err(at_statement)?;
        self.emit_store(index, int).map_err(at_statement)?;

        let head = self.new_label();
        let continue_label = self.new_label();
        let break_label = self.new_label();
        self.place_label(head);
        self.emit_load(index, int).map_err(at_statement)?;
        self.emit_load(length, int).map_err(at_statement)?;
        self.emit_cond_branch(IF_ICMPGE, break_label)
            .map_err(at_statement)?;

        let variable = self.analysis.declared_local(statement.id);
        let variable_type = self.info.local_by_id(variable).ty;
        let slot = self.emitter.take_local(variable_type).map_err(at_name)?;
        self.slots[variable.index()] = Some(slot);
        self.emit_load(array, array_type).map_err(at_statement)?;
        self.emit_load(index, int).map_err(at_statement)?;
        let Type::Array(array_type) = array_type else {
            unreachable!("the analysis has found an array")
        };
        self.emit_op(array_load_op(array_type.component_type()))
            .map_err(at_statement)?;
        if let Some(conversion) = self.info.element_conversion(statement.id) {
            self.emit_use_conversion(conversion, line)
                .map_err(at_statement)?;
        }
        self.emit_store(slot, variable_type).map_err(at_statement)?;

        self.control_stack.push(ControlScope::Loop {
            immediate_label,
            continue_label,
            break_label,
        });
        self.gen_stmt(&statement.body)?;
        self.control_stack.pop();
        self.place_label(continue_label);
        if self.emitter.is_reachable() {
            self.mark_line(line);
            let emitted = self.emit_iinc(index, 1).map_err(at_statement)?;
            debug_assert!(emitted);
            self.emit_goto(head).map_err(at_statement)?;
        }
        self.place_label(break_label);
        self.emitter.free_locals_from(first_free);
        Ok(())
    }
}
