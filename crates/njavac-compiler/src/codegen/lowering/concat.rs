use crate::ast::ExprId;
use crate::classfile::{BootstrapArg, BootstrapMethod, ClassfileError, ReferenceKind};
use crate::desugar::{ConcatCall, concat_calls};
use crate::java_string::JavaString;
use crate::primitive::PrimitiveType;
use crate::source_type::{ClassType, JAVA_LANG_STRING};
use crate::types::Type;

use super::super::CodegenError;
use super::super::instruction::{Emission, INVOKESTATIC};
use super::super::stack::{StackTy, StackValue};
use super::Gen;

const STRING_CONCAT_FACTORY: &str = "java/lang/invoke/StringConcatFactory";
const MAKE_CONCAT_WITH_CONSTANTS: &str = "makeConcatWithConstants";
const MAKE_CONCAT_BSM_DESC: &str = "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/invoke/CallSite;";

/// Whether an operand of type `ty` becomes a `String` as soon as it is evaluated,
/// so that a later operand cannot change its text.
fn needs_string_conversion(ty: Type) -> bool {
    ty.is_reference() && !ty.is_string()
}

/// Map one runtime concatenation operand type to its `invokedynamic` parameter
/// descriptor and expected stack value. A reference operand is a `String` by then,
/// and `null` is passed as an `Object`.
pub(in crate::codegen) fn concat_operand_spec(ty: Type) -> (&'static str, StackValue) {
    match ty {
        Type::Primitive(PrimitiveType::Boolean) => ("Z", StackValue::Primitive(StackTy::Int)),
        Type::Primitive(PrimitiveType::Byte) => ("B", StackValue::Primitive(StackTy::Int)),
        Type::Primitive(PrimitiveType::Short) => ("S", StackValue::Primitive(StackTy::Int)),
        Type::Primitive(PrimitiveType::Char) => ("C", StackValue::Primitive(StackTy::Int)),
        Type::Primitive(PrimitiveType::Int) => ("I", StackValue::Primitive(StackTy::Int)),
        Type::Primitive(PrimitiveType::Long) => ("J", StackValue::Primitive(StackTy::Long)),
        Type::Primitive(PrimitiveType::Float) => ("F", StackValue::Primitive(StackTy::Float)),
        Type::Primitive(PrimitiveType::Double) => ("D", StackValue::Primitive(StackTy::Double)),
        Type::Class(_) | Type::Array(_) => {
            ("Ljava/lang/String;", StackValue::Class(ClassType::String))
        }
        Type::Null => ("Ljava/lang/Object;", StackValue::Class(ClassType::Object)),
        Type::Void => panic!("void operand in String concatenation"),
    }
}

/// A constant that a class file can have (JVMS 25 §4.4.7).
fn constant_argument(value: JavaString) -> Result<BootstrapArg, CodegenError> {
    let len = value.modified_utf8_len();
    u16::try_from(len).map_err(|_| ClassfileError::ModifiedUtf8TooLong { len })?;
    Ok(BootstrapArg::String(value))
}

impl Gen<'_, '_> {
    /// Convert a concatenation operand of type `ty` on top of the stack.
    fn emit_string_conversion(&mut self, ty: Type) -> Result<(), CodegenError> {
        if !needs_string_conversion(ty) {
            return Ok(());
        }
        let method = self.lowering.cp.methodref(
            JAVA_LANG_STRING,
            "valueOf",
            "(Ljava/lang/Object;)Ljava/lang/String;",
        )?;
        self.emitter.emit(Emission::invoke(
            INVOKESTATIC,
            method,
            None,
            vec![StackValue::Class(ClassType::Object)],
            Some(StackValue::Class(ClassType::String)),
        ))?;
        Ok(())
    }

    fn emit_concat_call(&mut self, call: ConcatCall) -> Result<(), CodegenError> {
        let mut arguments = Vec::with_capacity(1 + call.constants.len());
        arguments.push(BootstrapArg::String(call.recipe));
        for constant in call.constants {
            arguments.push(constant_argument(constant)?);
        }

        let mut descriptor = String::from("(");
        let mut stack = Vec::with_capacity(usize::from(call.appends) + call.operands.len());
        let mut push_parameter = |ty: Type| {
            let (text, value) = concat_operand_spec(ty);
            descriptor.push_str(text);
            stack.push(value);
        };
        if call.appends {
            push_parameter(Type::string());
        }
        for expr in call.operands {
            let ty = self.analysis.given_type(expr);
            self.gen_value(expr)?;
            self.emit_string_conversion(ty)?;
            push_parameter(ty);
        }
        descriptor.push_str(")Ljava/lang/String;");

        let bootstrap = self.lowering.intern_bootstrap_method(BootstrapMethod {
            kind: ReferenceKind::InvokeStatic,
            owner: STRING_CONCAT_FACTORY.to_owned(),
            name: MAKE_CONCAT_WITH_CONSTANTS.to_owned(),
            descriptor: MAKE_CONCAT_BSM_DESC.to_owned(),
            arguments,
        })?;
        let call_site =
            self.lowering
                .cp
                .invoke_dynamic(bootstrap, MAKE_CONCAT_WITH_CONSTANTS, &descriptor)?;
        let result = StackValue::Class(ClassType::String);
        self.emitter
            .emit(Emission::invoke_dynamic(call_site, stack, result))?;
        Ok(())
    }

    /// Emit a concatenation, or with `appends` append `expr` to the `String` on the stack.
    fn emit_concat(&mut self, expr: ExprId, appends: bool) -> Result<(), CodegenError> {
        for call in concat_calls(self.exprs, self.analysis, expr, appends) {
            self.emit_concat_call(call)?;
        }
        Ok(())
    }

    pub(super) fn gen_string_concat(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        self.emit_concat(expr, false)
    }

    pub(super) fn gen_string_compound_assign(
        &mut self,
        assignment: ExprId,
        variable: ExprId,
        value: ExprId,
        keep_value: bool,
    ) -> Result<(), CodegenError> {
        let target = self.resolve_variable_target(variable);
        self.gen_target_operands(target)?;
        self.emit_target_load(target)?;
        self.emit_string_conversion(self.target_type(target))?;
        self.emit_concat(value, true)?;
        if let Some(conversion) = self.analysis.store_conversion(assignment) {
            let line = self.exprs.first_line(self.exprs.unwrap_parens(variable));
            self.emit_use_conversion(conversion, line)?;
        }
        if keep_value {
            self.emit_target_dup(target)?;
        }
        self.emit_target_store(target)
    }
}
