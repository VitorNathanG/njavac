//! Lowering of `try` statements with a resource (JLS 25 §14.20.3.1).

use crate::ast::{Resource, TryResource};
use crate::diagnostic::CompileResult;
use crate::types::Type;

use super::super::CodegenError;
use super::super::instruction::{IFNULL, INVOKEINTERFACE, INVOKEVIRTUAL, Label};
use super::{Cleanup, Gen, OpenResource, stack_value};

impl<'m> Gen<'_, 'm> {
    /// Emit a `try` statement with a resource, which starts on `line`.
    #[inline(never)]
    pub(super) fn gen_try_resource(
        &mut self,
        line: u32,
        statement: &'m TryResource,
    ) -> CompileResult<()> {
        let first_free = self.emitter.first_free_local();
        let slot = match &statement.resource {
            Resource::Declaration(decl) => {
                self.gen_local_decl(decl)?;
                self.local_slot(self.analysis.declared_local(statement.id))
            }
            Resource::Variable(expr) => {
                self.mark_line(line);
                let ty = self.info.closed_resource(statement.id).ty;
                self.gen_value(*expr)
                    .and_then(|()| self.store_new_local(ty))
                    .map_err(|err| err.into_diagnostic(statement.span))?
            }
        };
        let resource = OpenResource {
            id: statement.id,
            span: statement.span,
            slot,
            close_line: statement.close_line,
        };
        let cleanup = Cleanup::Close(resource);
        let range = self.gen_try_block(&statement.block, Some(cleanup))?;
        if self.emitter.is_reachable() {
            self.gen_cleanup(cleanup)?;
        }
        if !range.is_empty() {
            let end = self.new_label();
            if self.emitter.is_reachable() {
                self.emit_goto(end)
                    .map_err(|err| err.into_diagnostic(statement.span))?;
            }
            self.mark_line(line);
            let throwable = Type::Class(self.throwable());
            self.start_handler(&range, None, throwable)
                .and_then(|exception| self.gen_close_after(exception, resource))
                .map_err(|err| err.into_diagnostic(statement.span))?;
            self.place_label(end);
        }
        self.emitter.free_locals_from(first_free);
        Ok(())
    }

    /// Close `resource` on a way out of the block without an exception.
    pub(super) fn gen_close(&mut self, resource: OpenResource) -> CompileResult<()> {
        let end = self.new_label();
        self.mark_line(resource.close_line);
        self.emit_close(resource, end)
            .map_err(|err| err.into_diagnostic(resource.span))?;
        self.place_label(end);
        Ok(())
    }

    /// Close `resource` after the block has thrown the exception in the local `exception`, and
    /// throw that again.
    fn gen_close_after(
        &mut self,
        exception: u16,
        resource: OpenResource,
    ) -> Result<(), CodegenError> {
        let throwable = Type::Class(self.throwable());
        let rethrow = self.new_label();
        let mut range = self.emitter.start_try();
        self.emit_close(resource, rethrow)?;
        self.emitter.pause_try(&mut range);
        self.emit_goto(rethrow)?;

        let suppressed = self.start_handler(&range, None, throwable)?;
        self.emit_load(exception, throwable)?;
        self.emit_load(suppressed, throwable)?;
        self.emit_add_suppressed(stack_value(throwable))?;

        self.place_label(rethrow);
        self.emit_load(exception, throwable)?;
        self.emit_throw()
    }

    /// Call `close()` on `resource`, or jump to `if_null`.
    fn emit_close(&mut self, resource: OpenResource, if_null: Label) -> Result<(), CodegenError> {
        let closed = self.info.closed_resource(resource.id);
        let close = closed.call.invocation();
        let opcode = if close.has_interface_owner() {
            INVOKEINTERFACE
        } else {
            INVOKEVIRTUAL
        };
        self.emit_load(resource.slot, closed.ty)?;
        self.emit_cond_branch(IFNULL, if_null)?;
        self.emit_load(resource.slot, closed.ty)?;
        self.emit_method_call(opcode, close)
    }
}
