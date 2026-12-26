//! Lowering of `synchronized` statements (JLS 25 §14.19).

use crate::ast::Synchronized;
use crate::diagnostic::CompileResult;
use crate::span::Span;
use crate::types::Type;

use super::super::CodegenError;
use super::super::assembler::TryRange;
use super::super::instruction::{DUP, Label, MONITORENTER, MONITOREXIT};
use super::{Cleanup, Gen, stack_value};

impl<'m> Gen<'_, 'm> {
    /// Emit a `synchronized` statement, which starts on `line`.
    #[inline(never)]
    pub(super) fn gen_synchronized(
        &mut self,
        span: Span,
        line: u32,
        statement: &'m Synchronized,
    ) -> CompileResult<()> {
        let first_free = self.emitter.first_free_local();
        self.mark_line(line);
        let lock = self
            .gen_lock(statement)
            .map_err(|err| err.into_diagnostic(span))?;
        let mut range = self.gen_try_block(&statement.block, Some(Cleanup::Unlock { lock }))?;
        let end = self.new_label();
        self.gen_unlocks(&mut range, lock, statement.close_line, end)
            .map_err(|err| err.into_diagnostic(span))?;
        self.place_label(end);
        self.emitter.free_locals_from(first_free);
        Ok(())
    }

    /// Lock the monitor of the object. Return the slot that keeps the object.
    fn gen_lock(&mut self, statement: &Synchronized) -> Result<u16, CodegenError> {
        self.gen_value(statement.object)?;
        self.emit_op(DUP)?;
        let lock = self.store_new_local(Type::object())?;
        self.emit_op(MONITORENTER)?;
        Ok(lock)
    }

    /// Emit the normal end of the block, which jumps to `end`, and the handler that unlocks and
    /// throws the exception again. Both protect the unlocking too, so that no instruction that can
    /// throw runs outside a handler that releases the monitor while it is held.
    fn gen_unlocks(
        &mut self,
        range: &mut TryRange,
        lock: u16,
        close_line: u32,
        end: Label,
    ) -> Result<(), CodegenError> {
        if self.emitter.is_reachable() {
            self.emitter.resume_try(range);
            self.mark_line(close_line);
            self.emit_unlock(lock)?;
            self.emitter.pause_try(range);
            self.emit_goto(end)?;
        }
        let throwable = Type::Class(self.throwable());
        let handler = self
            .emitter
            .start_handler(range, None, stack_value(throwable))?;
        let exception = self.store_new_local(throwable)?;
        let mut unlocking = self.emitter.start_try();
        self.emit_unlock(lock)?;
        self.emitter.pause_try(&mut unlocking);
        self.emitter.add_handler_rows(&unlocking, None, handler)?;
        self.emit_load(exception, throwable)?;
        self.emit_throw()
    }

    pub(super) fn emit_unlock(&mut self, lock: u16) -> Result<(), CodegenError> {
        self.emit_load(lock, Type::object())?;
        self.emit_op(MONITOREXIT)
    }
}
