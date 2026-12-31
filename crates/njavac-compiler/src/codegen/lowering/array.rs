use crate::ast::{ArrayInitId, ExprId, NewArrayExpr, NewArrayKind, VarInit};
use crate::types::{ArrayType, Type};

use super::super::CodegenError;
use super::super::instruction::*;
use super::super::ops::{array_load_op, array_store_op};
use super::super::stack::StackArrayType;
use super::Gen;

impl Gen<'_, '_> {
    /// Emit a declarator or element initializer, leaving its value on the stack.
    pub(super) fn gen_var_init(
        &mut self,
        init: VarInit,
        expected: Type,
    ) -> Result<(), CodegenError> {
        match init {
            VarInit::Expr(expr) => self.gen_value_as(expr, expected),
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
        self.emit_with(|g| {
            let index = g.lowering.cp.class(&name)?;
            Ok(Emission::new_multi_array(index, dimensions, result))
        })
    }

    fn gen_array_init(&mut self, id: ArrayInitId) -> Result<(), CodegenError> {
        let elements = &self.array_inits[id].elements;
        self.gen_array(self.analysis.array_init(id), elements, Self::gen_var_init)
    }

    /// Create an array of `elements`, each of which `gen_element` emits as a value of the type of
    /// a component.
    pub(super) fn gen_array<T: Copy>(
        &mut self,
        array: ArrayType,
        elements: &[T],
        gen_element: fn(&mut Self, T, Type) -> Result<(), CodegenError>,
    ) -> Result<(), CodegenError> {
        let component = array.component_type();
        let length = i32::try_from(elements.len()).expect("the number of elements exceeds i32");
        self.emit_int_const(length)?;
        self.emit_new_array(array)?;
        for (index, &element) in (0..).zip(elements) {
            self.emit_op(DUP)?;
            self.emit_int_const(index)?;
            gen_element(self, element, component)?;
            self.emit_op(array_store_op(component))?;
        }
        Ok(())
    }

    /// Create an array of type `array` whose outer length is on the stack.
    fn emit_new_array(&mut self, array: ArrayType) -> Result<(), CodegenError> {
        let component = array.component_type();
        if let Some(primitive) = component.as_primitive() {
            return self.emitter.emit(Instruction::NewArray(primitive.into()));
        }
        self.emit_with(|g| {
            let index = g.class_index(component)?;
            Ok(Emission::new_reference_array(
                index,
                StackArrayType::new(array),
            ))
        })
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

    /// The type of the array that `expr` gives, whose elements can lack the class of their type.
    pub(super) fn given_array(&self, expr: ExprId) -> ArrayType {
        self.analysis.given_array(self.exprs.unwrap_parens(expr))
    }

    pub(super) fn expr_array_type(&self, expr: ExprId) -> ArrayType {
        self.analysis
            .expr_type(expr)
            .as_array()
            .expect("validated array expression lost its array type")
    }
}
