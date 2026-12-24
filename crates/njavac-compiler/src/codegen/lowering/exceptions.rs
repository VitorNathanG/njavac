//! Lowering of `try` statements and of the jumps that leave them.

use crate::ast::{CatchClause, ClassType, ExprId, Stmt, Type};
use crate::diagnostic::CompileResult;
use crate::span::Span;

use super::super::CodegenError;
use super::super::assembler::TryRange;
use super::super::instruction::RETURN;
use super::condition::block_emits_code;
use super::{Cleanup, ControlScope, Gen, JumpTarget, stack_value};

impl<'m> Gen<'_, 'm> {
    /// Emit a `try` statement with `catch` clauses. If no code of its block is protected, the
    /// clauses have no code.
    #[inline(never)]
    pub(super) fn gen_try(
        &mut self,
        span: Span,
        block: &'m [Stmt],
        catches: &'m [CatchClause],
    ) -> CompileResult<()> {
        let range = self.gen_try_block(block, None)?;
        if range.is_empty() {
            return Ok(());
        }
        let end = self.new_label();
        for clause in catches {
            if self.emitter.is_reachable() {
                self.emit_goto(end)
                    .map_err(|err| err.into_diagnostic(span))?;
            }
            self.gen_catch(&range, clause)?;
        }
        self.place_label(end);
        Ok(())
    }

    fn gen_catch(&mut self, range: &TryRange, clause: &'m CatchClause) -> CompileResult<()> {
        let first_free = self.emitter.first_free_local();
        let parameter = self.analysis.declared_local(clause.id);
        let ty = self.info.local_by_id(parameter).ty;
        let caught = self.info.caught_classes(clause.id);
        self.mark_line(clause.line);
        let slot = self
            .start_handler(range, Some(caught), ty)
            .map_err(|err| err.into_diagnostic(clause.name.span))?;
        self.slots[parameter.index()] = Some(slot);
        self.gen_stmts(&clause.block)?;
        self.emitter.free_locals_from(first_free);
        Ok(())
    }

    /// Emit a `try` statement with a `finally` clause. Each way out of the block has a copy of
    /// the clause.
    #[inline(never)]
    pub(super) fn gen_try_finally(
        &mut self,
        span: Span,
        block: &'m [Stmt],
        finally: &'m [Stmt],
    ) -> CompileResult<()> {
        if !block_emits_code(finally, self.analysis) {
            return self.gen_block(block);
        }
        let cleanup = Cleanup::Finally(finally);
        let range = self.gen_try_block(block, Some(cleanup))?;
        if self.emitter.is_reachable() {
            self.gen_cleanup(cleanup)?;
        }
        if range.is_empty() {
            return Ok(());
        }
        let end = self.new_label();
        if self.emitter.is_reachable() {
            self.emit_goto(end)
                .map_err(|err| err.into_diagnostic(span))?;
        }

        let first_free = self.emitter.first_free_local();
        let throwable = Type::Class(self.throwable());
        let exception = self
            .start_handler(&range, None, throwable)
            .map_err(|err| err.into_diagnostic(span))?;
        self.gen_cleanup(cleanup)?;
        if self.emitter.is_reachable() {
            self.emit_load(exception, throwable)
                .and_then(|()| self.emit_throw())
                .map_err(|err| err.into_diagnostic(span))?;
        }
        self.emitter.free_locals_from(first_free);
        self.place_label(end);
        Ok(())
    }

    /// Emit the block of a `try` or `synchronized` statement. Return the code that its handlers protect.
    pub(super) fn gen_try_block(
        &mut self,
        block: &'m [Stmt],
        cleanup: Option<Cleanup<'m>>,
    ) -> CompileResult<TryRange> {
        let range = self.emitter.start_try();
        self.control_stack
            .push(ControlScope::Try { range, cleanup });
        self.gen_block(block)?;
        let Some(ControlScope::Try { mut range, .. }) = self.control_stack.pop() else {
            unreachable!("the block was entered");
        };
        self.emitter.pause_try(&mut range);
        Ok(range)
    }

    /// Start a handler and store the exception of type `ty` in a new local. Return its slot.
    pub(super) fn start_handler(
        &mut self,
        range: &TryRange,
        caught: Option<&[ClassType]>,
        ty: Type,
    ) -> Result<u16, CodegenError> {
        self.emitter.start_handler(range, caught, stack_value(ty))?;
        self.store_new_local(ty)
    }

    /// Store the value on the stack in a new local. Return its slot.
    pub(super) fn store_new_local(&mut self, ty: Type) -> Result<u16, CodegenError> {
        let slot = self.emitter.take_local(ty)?;
        self.emit_store(slot, ty)?;
        Ok(slot)
    }

    /// Emit a copy of the code for a way out. Copies of nested `finally` blocks multiply, so stop
    /// once the method is too large.
    pub(super) fn gen_cleanup(&mut self, cleanup: Cleanup<'m>) -> CompileResult<()> {
        if self.emitter.instruction_count() > usize::from(u16::MAX) {
            return Err(CodegenError::TooManyInstructions.into_diagnostic(self.span));
        }
        match cleanup {
            Cleanup::Finally(finally) => self.gen_block(finally),
            Cleanup::Close(resource) => self.gen_close(resource),
            Cleanup::Unlock { lock } => self
                .emit_unlock(lock)
                .map_err(|err| err.into_diagnostic(self.span)),
        }
    }

    /// Emit a `break` or `continue`.
    pub(super) fn gen_jump(&mut self, span: Span, target: JumpTarget) -> CompileResult<()> {
        let left = self.leave_scopes(target.depth)?;
        if self.emitter.is_reachable() {
            self.emit_goto(target.label)
                .map_err(|err| err.into_diagnostic(span))?;
        }
        self.enter_scopes(left);
        Ok(())
    }

    /// Emit a `return`. Its value is kept in a local while cleanups run.
    pub(super) fn gen_return(
        &mut self,
        span: Span,
        line: u32,
        value: Option<ExprId>,
    ) -> CompileResult<()> {
        self.mark_line(line);
        let ty = self.return_type;
        if let Some(value) = value {
            let conversion = self.info.return_conversion(value);
            self.gen_converted_value(value, conversion, ty)
                .map_err(|err| err.into_diagnostic(span))?;
        }
        let first_free = self.emitter.first_free_local();
        let slot = if value.is_some() && self.runs_cleanup(0) {
            let slot = self.store_new_local(ty);
            Some(slot.map_err(|err| err.into_diagnostic(span))?)
        } else {
            None
        };
        let left = self.leave_scopes(0)?;
        if self.emitter.is_reachable() {
            slot.map_or(Ok(()), |slot| self.emit_load(slot, ty))
                .and_then(|()| match value {
                    Some(_) => self.emit_return_value(ty),
                    None => self.emit_op(RETURN),
                })
                .map_err(|err| err.into_diagnostic(span))?;
        }
        self.enter_scopes(left);
        self.emitter.free_locals_from(first_free);
        Ok(())
    }

    /// Whether a jump out of the control scopes from `depth` on runs a cleanup.
    fn runs_cleanup(&self, depth: usize) -> bool {
        let mut left = self.control_stack[depth..].iter();
        left.any(|it| {
            matches!(
                it,
                ControlScope::Try {
                    cleanup: Some(_),
                    ..
                }
            )
        })
    }

    /// Leave the control scopes from `depth` on and run their cleanups, until one cannot
    /// complete. Return the scopes that were left, from the innermost on. If there is no
    /// cleanup, leave no scope.
    fn leave_scopes(&mut self, depth: usize) -> CompileResult<Vec<ControlScope<'m>>> {
        let mut left = Vec::new();
        if !self.runs_cleanup(depth) {
            return Ok(left);
        }
        while self.control_stack.len() > depth && self.emitter.is_reachable() {
            let mut scope = self.control_stack.pop().expect("the stack is not empty");
            if let ControlScope::Try { range, cleanup } = &mut scope {
                match *cleanup {
                    // The handler protects the unlocking too, but no other cleanup.
                    Some(unlock @ Cleanup::Unlock { .. }) => {
                        self.gen_cleanup(unlock)?;
                        self.emitter.pause_try(range);
                    }
                    Some(cleanup) => {
                        self.emitter.pause_try(range);
                        self.gen_cleanup(cleanup)?;
                    }
                    None => self.emitter.pause_try(range),
                }
            }
            left.push(scope);
        }
        Ok(left)
    }

    /// Enter the scopes again that a jump has left.
    fn enter_scopes(&mut self, left: Vec<ControlScope<'m>>) {
        for mut scope in left.into_iter().rev() {
            if let ControlScope::Try { range, .. } = &mut scope {
                self.emitter.resume_try(range);
            }
            self.control_stack.push(scope);
        }
    }
}
