use crate::ast::{
    ArrayInitId, ArrayType, ExprId, ExprKind, NewArrayExpr, NewArrayKind, Type, VarInit,
};
use crate::sema::ValueConversion;

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::{array_load_op, array_store_op};
use super::super::stack::{StackArrayType, StackValue};
use super::Gen;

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
        let name = result.internal_name(self.analysis.classes());
        let index = self.lowering.cp.class(&name)?;
        self.emitter
            .emit(Emission::new_multi_array(index, dimensions, result))?;
        Ok(())
    }

    fn gen_array_init(&mut self, id: ArrayInitId) -> Result<(), CodegenError> {
        let analysis = self.analysis;
        let facts = analysis.array_init(id);
        let array = facts.array_type();
        let elements = &self.array_inits[id].elements;
        self.gen_array(
            array,
            elements,
            facts.element_conversions(),
            Self::gen_var_init,
        )
    }

    /// Create an array of `elements`, each of which `gen_element` converts to the type of a
    /// component.
    pub(super) fn gen_array<T: Copy>(
        &mut self,
        array: ArrayType,
        elements: &[T],
        conversions: &[ValueConversion],
        gen_element: fn(&mut Self, T, ValueConversion, Type) -> Result<(), CodegenError>,
    ) -> Result<(), CodegenError> {
        let component = array.component_type();
        assert_eq!(
            elements.len(),
            conversions.len(),
            "the number of elements changed"
        );
        let length = i32::try_from(elements.len()).expect("the number of elements exceeds i32");
        self.emit_int_const(length)?;
        self.emit_new_array(array)?;
        for (index, (&element, &conversion)) in (0..).zip(elements.iter().zip(conversions)) {
            self.emit_op(DUP)?;
            self.emit_int_const(index)?;
            gen_element(self, element, conversion, component)?;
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
        let index = self.class_index(component)?;
        self.emitter.emit(Emission::new_reference_array(
            index,
            StackArrayType::new(array),
        ))?;
        Ok(())
    }

    /// Intern a class, interface, or array type.
    pub(super) fn class_index(&mut self, ty: Type) -> Result<u16, CodegenError> {
        let classes = self.analysis.classes();
        Ok(match ty {
            Type::Class(class) => self.lowering.cp.class(class.internal_name(classes))?,
            Type::Array(array) => self.lowering.cp.class(&array.internal_name(classes))?,
            Type::Void | Type::Null | Type::Primitive(_) => {
                panic!("{ty:?} is no class, interface, or array type")
            }
        })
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
        let name = ty.internal_name(self.analysis.classes());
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
        self.emitter
            .emit(Emission::check_cast(class, StackValue::Array(ty)))?;
        Ok(())
    }

    pub(super) fn expr_array_type(&self, expr: ExprId) -> ArrayType {
        self.analysis
            .expr_type(expr)
            .as_array()
            .expect("validated array expression lost its array type")
    }
}
