use crate::ast::{
    ArrayInitId, ArrayType, ExprId, ExprKind, NewArrayExpr, NewArrayKind, Type, VarInit,
};
use crate::sema::{ResolvedVar, ValueConversion};

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::{array_load_op, array_store_op};
use super::super::stack::{StackArrayType, StackValue};
use super::Gen;

/// Resolved left-hand side of an assignment, compound assignment, or update.
#[derive(Clone, Copy)]
pub(super) enum MutationTarget {
    Var(ResolvedVar),
    ArrayElement { array: ExprId, index: ExprId },
}

impl Gen<'_, '_> {
    /// Emit a declarator or element initializer, leaving its value on the stack.
    pub(super) fn gen_var_init(
        &mut self,
        init: VarInit,
        conversion: ValueConversion,
        expected: Type,
    ) -> Result<(), CodegenError> {
        match init {
            VarInit::Expr(expr) => self.gen_converted_value(expr, conversion, expected),
            VarInit::ArrayInit(id) => self.gen_array_init(id),
        }
    }

    pub(super) fn gen_new_array(
        &mut self,
        expr: ExprId,
        new_array: &NewArrayExpr,
    ) -> Result<(), CodegenError> {
        let dim_exprs = match &new_array.kind {
            NewArrayKind::Init { init, .. } => return self.gen_array_init(*init),
            NewArrayKind::Dims { dim_exprs, .. } => dim_exprs,
        };
        let array = self.expr_array_type(expr);
        for &dim in dim_exprs {
            self.gen_value(dim)?;
        }
        if dim_exprs.len() == 1 {
            return self.emit_new_array(array);
        }
        let dimensions =
            u8::try_from(dim_exprs.len()).expect("array dimension expressions exceed array type");
        let result = StackArrayType::new(array);
        let index = self.lowering.cp.class(&result.verifier_name())?;
        self.emitter
            .emit(Emission::new_multi_array(index, dimensions, result))?;
        Ok(())
    }

    fn gen_array_init(&mut self, id: ArrayInitId) -> Result<(), CodegenError> {
        let analysis = self.analysis;
        let facts = analysis.array_init(id);
        let array = facts.array_type();
        let component = array.component_type();
        let elements = &self.array_inits[id].elements;
        let conversions = facts.element_conversions();
        assert_eq!(
            elements.len(),
            conversions.len(),
            "array initializer length changed"
        );
        let length = i32::try_from(elements.len()).expect("array initializer length exceeds i32");
        self.emit_int_const(length)?;
        self.emit_new_array(array)?;
        for (index, (&element, &conversion)) in (0..).zip(elements.iter().zip(conversions)) {
            self.emit_op(DUP)?;
            self.emit_int_const(index)?;
            self.gen_var_init(element, conversion, component)?;
            self.emit_op(array_store_op(component))?;
        }
        Ok(())
    }

    /// Create an array of type `array` whose outer length is on the stack.
    fn emit_new_array(&mut self, array: ArrayType) -> Result<(), CodegenError> {
        let component = array.component_type();
        if let Some(primitive) = component.as_primitive() {
            self.emitter.emit(Instruction::NewArray(primitive.into()))?;
            return Ok(());
        }
        let component_name = component
            .verifier_name()
            .expect("reference component has a verifier name");
        let index = self.lowering.cp.class(&component_name)?;
        self.emitter.emit(Emission::new_reference_array(
            index,
            StackArrayType::new(array),
        ))?;
        Ok(())
    }

    pub(super) fn gen_array_read(
        &mut self,
        expr: ExprId,
        array: ExprId,
        index: ExprId,
    ) -> Result<(), CodegenError> {
        self.gen_value(array)?;
        self.gen_value(index)?;
        self.emit_op(array_load_op(self.analysis.expr_type(expr)))
    }

    pub(super) fn gen_array_length(&mut self, array: ExprId) -> Result<(), CodegenError> {
        self.gen_value(array)?;
        self.emit_op(ARRAYLENGTH)
    }

    /// Emit `call`, whose callee is the selection `array.clone`, and cast the
    /// `Object` result back to the array type.
    pub(super) fn gen_array_clone(
        &mut self,
        call: ExprId,
        callee: ExprId,
    ) -> Result<(), CodegenError> {
        let ExprKind::Select { qualifier, .. } = &self.exprs[callee] else {
            panic!("array clone callee must be a member selection");
        };
        let array = *qualifier;
        self.gen_value(array)?;
        let ty = StackArrayType::new(self.expr_array_type(array));
        let name = ty.verifier_name();
        let method = self
            .lowering
            .cp
            .methodref(&name, "clone", "()Ljava/lang/Object;")?;
        self.mark_line(self.exprs.line(call));
        self.emitter.emit(Emission::invoke(
            INVOKEVIRTUAL,
            method,
            Some(StackValue::Array(ty)),
            Vec::new(),
            StackValue::from_type(Type::object()),
        ))?;
        let class = self.lowering.cp.class(&name)?;
        self.emitter.emit(Emission::check_cast(class, ty))?;
        Ok(())
    }

    fn expr_array_type(&self, expr: ExprId) -> ArrayType {
        self.analysis
            .expr_type(expr)
            .as_array()
            .expect("validated array expression lost its array type")
    }

    pub(super) fn target_type(&self, target: MutationTarget) -> Type {
        match target {
            MutationTarget::Var(var) => self.var_type(var),
            MutationTarget::ArrayElement { array, .. } => {
                self.expr_array_type(array).component_type()
            }
        }
    }

    /// Emit the operands that stay below the stored value: nothing for a
    /// variable, the array and index for an array element.
    pub(super) fn gen_target_operands(
        &mut self,
        target: MutationTarget,
    ) -> Result<(), CodegenError> {
        match target {
            MutationTarget::Var(_) => Ok(()),
            MutationTarget::ArrayElement { array, index } => {
                self.gen_value(array)?;
                self.gen_value(index)
            }
        }
    }

    /// Load the target's current value, keeping its operands for the store.
    pub(super) fn emit_target_load(&mut self, target: MutationTarget) -> Result<(), CodegenError> {
        match target {
            MutationTarget::Var(var) => self.emit_load_var(var),
            MutationTarget::ArrayElement { .. } => {
                self.emit_op(DUP2)?;
                self.emit_op(array_load_op(self.target_type(target)))
            }
        }
    }

    /// Duplicate the value on top of the stack below the target's operands.
    pub(super) fn emit_target_dup(&mut self, target: MutationTarget) -> Result<(), CodegenError> {
        let is_wide = self.target_type(target).width() == 2;
        self.emit_op(match (target, is_wide) {
            (MutationTarget::Var(_), false) => DUP,
            (MutationTarget::Var(_), true) => DUP2,
            (MutationTarget::ArrayElement { .. }, false) => DUP_X2,
            (MutationTarget::ArrayElement { .. }, true) => DUP2_X2,
        })
    }

    pub(super) fn emit_target_store(&mut self, target: MutationTarget) -> Result<(), CodegenError> {
        match target {
            MutationTarget::Var(var) => self.emit_store_var(var),
            MutationTarget::ArrayElement { .. } => {
                self.emit_op(array_store_op(self.target_type(target)))
            }
        }
    }
}
