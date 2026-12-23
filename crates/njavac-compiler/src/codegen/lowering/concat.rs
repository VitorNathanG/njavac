use crate::ast::{BinOp, ClassType, ExprId, ExprKind, PrimitiveType, Type};
use crate::classfile::{
    BootstrapArg, BootstrapMethod, ClassfileError, ReferenceKind, modified_utf8_len,
};
use crate::java_string::JavaString;
use crate::library::JAVA_LANG_STRING;
use crate::sema::compile_constant_to_utf16;

use super::super::CodegenError;
use super::super::instruction::{Emission, INVOKESTATIC};
use super::super::stack::{StackTy, StackValue};
use super::Gen;

const MAX_CONCAT_DYNAMIC_SLOTS: usize = 200;
const MAX_CONCAT_BSM_CONSTANTS: usize = 200;
const MAX_RECIPE_MUTF8_BYTES: usize = 65_535;
const STRING_CONCAT_FACTORY: &str = "java/lang/invoke/StringConcatFactory";
const MAKE_CONCAT_WITH_CONSTANTS: &str = "makeConcatWithConstants";
const MAKE_CONCAT_BSM_DESC: &str = "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/invoke/CallSite;";

enum PendingConst {
    Empty,
    Single(JavaString, usize),
    Merged(Vec<u16>, usize),
}

/// Whether an operand of type `ty` becomes a `String` as soon as it is evaluated,
/// so that a later operand cannot change its text (JLS 25 §15.18.1).
fn needs_string_conversion(ty: Type) -> bool {
    ty.is_reference() && !ty.is_string()
}

/// Map one runtime concatenation operand type to its `invokedynamic` parameter
/// descriptor, expected stack value, and JVM slot width. A reference operand is a
/// `String` by then, and `null` is passed as an `Object`.
pub(in crate::codegen) fn concat_operand_spec(ty: Type) -> (&'static str, StackValue, usize) {
    match ty {
        Type::Primitive(PrimitiveType::Boolean) => ("Z", StackValue::Primitive(StackTy::Int), 1),
        Type::Primitive(PrimitiveType::Byte) => ("B", StackValue::Primitive(StackTy::Int), 1),
        Type::Primitive(PrimitiveType::Short) => ("S", StackValue::Primitive(StackTy::Int), 1),
        Type::Primitive(PrimitiveType::Char) => ("C", StackValue::Primitive(StackTy::Int), 1),
        Type::Primitive(PrimitiveType::Int) => ("I", StackValue::Primitive(StackTy::Int), 1),
        Type::Primitive(PrimitiveType::Long) => ("J", StackValue::Primitive(StackTy::Long), 2),
        Type::Primitive(PrimitiveType::Float) => ("F", StackValue::Primitive(StackTy::Float), 1),
        Type::Primitive(PrimitiveType::Double) => ("D", StackValue::Primitive(StackTy::Double), 2),
        Type::Class(_) | Type::Array(_) => (
            "Ljava/lang/String;",
            StackValue::Class(ClassType::String),
            1,
        ),
        Type::Null => (
            "Ljava/lang/Object;",
            StackValue::Class(ClassType::Object),
            1,
        ),
        Type::Void => panic!("void operand in String concatenation"),
    }
}

struct ConcatChunk {
    recipe: Vec<u16>,
    recipe_mutf8_bytes: usize,
    bsm_constants: Vec<BootstrapArg>,
    param_desc: String,
    param_stack: Vec<StackValue>,
    dynamic_slots: usize,
    pending: PendingConst,
}

impl ConcatChunk {
    fn new() -> Self {
        Self {
            recipe: Vec::new(),
            recipe_mutf8_bytes: 0,
            bsm_constants: Vec::new(),
            param_desc: String::new(),
            param_stack: Vec::new(),
            dynamic_slots: 0,
            pending: PendingConst::Empty,
        }
    }

    fn push_dynamic_spec(&mut self, desc: &str, stack: StackValue, width: usize) {
        self.recipe.push(0x0001);
        self.recipe_mutf8_bytes += 1;
        self.param_desc.push_str(desc);
        self.param_stack.push(stack);
        self.dynamic_slots += width;
    }

    fn flush(&mut self, g: &mut Gen<'_, '_>, carry_result: bool) -> Result<(), CodegenError> {
        debug_assert!(matches!(self.pending, PendingConst::Empty));
        assert!(
            !self.recipe.is_empty() && self.dynamic_slots <= MAX_CONCAT_DYNAMIC_SLOTS,
            "invalid StringConcatFactory chunk state (recipe len {}, slots {})",
            self.recipe.len(),
            self.dynamic_slots
        );
        let recipe = JavaString::from_units(std::mem::take(&mut self.recipe));
        let mut arguments = Vec::with_capacity(1 + self.bsm_constants.len());
        arguments.push(BootstrapArg::String(recipe));
        arguments.append(&mut self.bsm_constants);

        let bsm = BootstrapMethod {
            kind: ReferenceKind::InvokeStatic,
            owner: STRING_CONCAT_FACTORY.to_owned(),
            name: MAKE_CONCAT_WITH_CONSTANTS.to_owned(),
            descriptor: MAKE_CONCAT_BSM_DESC.to_owned(),
            arguments,
        };
        let bsm_idx = g.lowering.intern_bootstrap_method(bsm)?;
        let mut call_desc = String::with_capacity(self.param_desc.len() + 20);
        call_desc.push('(');
        call_desc.push_str(&self.param_desc);
        call_desc.push_str(")Ljava/lang/String;");
        let indy_idx =
            g.lowering
                .cp
                .invoke_dynamic(bsm_idx, MAKE_CONCAT_WITH_CONSTANTS, &call_desc)?;
        let params = std::mem::take(&mut self.param_stack);
        let string_ref = StackValue::Class(ClassType::String);
        g.emitter
            .emit(Emission::invoke_dynamic(indy_idx, params, string_ref))?;

        self.recipe_mutf8_bytes = 0;
        self.param_desc.clear();
        self.dynamic_slots = 0;
        if carry_result {
            self.push_dynamic_spec("Ljava/lang/String;", string_ref, 1);
        }
        Ok(())
    }

    fn emit_constant_piece(
        &mut self,
        g: &mut Gen<'_, '_>,
        value: JavaString,
        piece_bytes: usize,
    ) -> Result<(), CodegenError> {
        let units = value.units();
        debug_assert!(!units.is_empty());
        let has_recipe_tag = units.iter().any(|&u| u == 0x0001 || u == 0x0002);
        // Keep at least 1 byte of headroom so an exact 65,535-byte constant
        // spills cleanly to `\u0002` + `BootstrapArg::String` in one chunk.
        if !has_recipe_tag
            && self.recipe_mutf8_bytes.saturating_add(piece_bytes) < MAX_RECIPE_MUTF8_BYTES
        {
            self.recipe.extend_from_slice(units);
            self.recipe_mutf8_bytes += piece_bytes;
            return Ok(());
        }
        u16::try_from(piece_bytes)
            .map_err(|_| ClassfileError::ModifiedUtf8TooLong { len: piece_bytes })?;
        if self.recipe_mutf8_bytes + 1 > MAX_RECIPE_MUTF8_BYTES
            || self.bsm_constants.len() >= MAX_CONCAT_BSM_CONSTANTS
        {
            self.flush(g, true)?;
        }
        self.recipe.push(0x0002);
        self.recipe_mutf8_bytes += 1;
        self.bsm_constants.push(BootstrapArg::String(value));
        Ok(())
    }

    fn flush_pending_constant(&mut self, g: &mut Gen<'_, '_>) -> Result<(), CodegenError> {
        match std::mem::replace(&mut self.pending, PendingConst::Empty) {
            PendingConst::Empty => Ok(()),
            PendingConst::Single(value, bytes) => self.emit_constant_piece(g, value, bytes),
            PendingConst::Merged(units, bytes) => {
                self.emit_constant_piece(g, JavaString::from_units(units), bytes)
            }
        }
    }

    fn push_constant(
        &mut self,
        g: &mut Gen<'_, '_>,
        value: JavaString,
    ) -> Result<(), CodegenError> {
        if value.units().is_empty() {
            return Ok(());
        }
        let bytes = modified_utf8_len(value.units());
        match &mut self.pending {
            PendingConst::Empty => self.pending = PendingConst::Single(value, bytes),
            PendingConst::Single(prev, prev_bytes)
                if prev_bytes.saturating_add(bytes) <= MAX_RECIPE_MUTF8_BYTES =>
            {
                let mut units = Vec::with_capacity(prev.units().len() + value.units().len());
                units.extend_from_slice(prev.units());
                units.extend_from_slice(value.units());
                self.pending = PendingConst::Merged(units, *prev_bytes + bytes);
            }
            PendingConst::Merged(units, prev_bytes)
                if prev_bytes.saturating_add(bytes) <= MAX_RECIPE_MUTF8_BYTES =>
            {
                units.extend_from_slice(value.units());
                *prev_bytes += bytes;
            }
            _ => {
                self.flush_pending_constant(g)?;
                self.pending = PendingConst::Single(value, bytes);
            }
        }
        Ok(())
    }

    fn add_dynamic(&mut self, g: &mut Gen<'_, '_>, expr: ExprId) -> Result<(), CodegenError> {
        self.flush_pending_constant(g)?;
        let ty = g.analysis.expr_type(expr);
        let (desc, stack, width) = concat_operand_spec(ty);
        if self.dynamic_slots + width > MAX_CONCAT_DYNAMIC_SLOTS
            || self.recipe_mutf8_bytes + 1 > MAX_RECIPE_MUTF8_BYTES
        {
            self.flush(g, true)?;
        }
        g.gen_value(expr)?;
        g.emit_string_conversion(ty)?;
        self.push_dynamic_spec(desc, stack, width);
        Ok(())
    }

    fn finish(mut self, g: &mut Gen<'_, '_>) -> Result<(), CodegenError> {
        self.flush_pending_constant(g)?;
        self.flush(g, false)
    }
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

    fn emit_concat_expr(
        &mut self,
        mut chunk: ConcatChunk,
        root: ExprId,
    ) -> Result<(), CodegenError> {
        let mut work = vec![root];
        while let Some(expr) = work.pop() {
            if let Some(constant) = self.analysis.expr_constant(expr) {
                let value = compile_constant_to_utf16(constant);
                chunk.push_constant(self, value)?;
                continue;
            }
            match &self.exprs[expr] {
                ExprKind::Paren(inner) => work.push(*inner),
                ExprKind::Binary {
                    op: BinOp::Add,
                    left,
                    right,
                } if self.analysis.is_string_concat(expr) => {
                    work.push(*right);
                    work.push(*left);
                }
                _ => chunk.add_dynamic(self, expr)?,
            }
        }
        chunk.finish(self)
    }

    pub(super) fn gen_string_concat(&mut self, expr: ExprId) -> Result<(), CodegenError> {
        self.emit_concat_expr(ConcatChunk::new(), expr)
    }

    pub(super) fn gen_string_compound_assign(
        &mut self,
        target: ExprId,
        value: ExprId,
        keep_value: bool,
    ) -> Result<(), CodegenError> {
        let target = self.resolve_variable_target(target);
        self.gen_target_operands(target)?;
        self.emit_target_load(target)?;
        let target_ty = self.target_type(target);
        self.emit_string_conversion(target_ty)?;
        let mut chunk = ConcatChunk::new();
        let (desc, stack, width) = concat_operand_spec(target_ty);
        chunk.push_dynamic_spec(desc, stack, width);
        self.emit_concat_expr(chunk, value)?;
        if keep_value {
            self.emit_target_dup(target)?;
        }
        self.emit_target_store(target)
    }
}
