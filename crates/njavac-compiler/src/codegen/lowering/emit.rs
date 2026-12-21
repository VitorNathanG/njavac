use super::super::CodegenError;
use super::super::stack::{StackTy, StackValue};
use crate::ast::{BinOp, PrimitiveType};
use crate::sema::{Conversion, FieldId, PrimitiveConstant};

use super::super::instruction::*;
use super::super::ops::*;
use super::Gen;

impl Gen<'_, '_> {
    // -------- emitters --------

    /// Load an already-converted constant onto the stack.
    pub(super) fn load_const(&mut self, c: PrimitiveConstant) -> Result<(), CodegenError> {
        match c {
            PrimitiveConstant::Int(v) => self.emit_int_const(v),
            PrimitiveConstant::Long(v) => self.emit_long_const(v),
            PrimitiveConstant::Float(bits) => self.emit_float_const(f32::from_bits(bits)),
            PrimitiveConstant::Double(bits) => self.emit_double_const(f64::from_bits(bits)),
            PrimitiveConstant::Boolean(v) => self.emit_op(if v { ICONST_1 } else { ICONST_0 }),
        }
    }

    /// Load an `int` constant with the tightest JVM encoding.
    pub(super) fn emit_int_const(&mut self, v: i32) -> Result<(), CodegenError> {
        match v {
            -1 => self.emit_op(ICONST_M1),
            0..=5 => self.emit_op(ICONST_0 + v as u8),
            -128..=127 => {
                self.emitter.emit(Instruction::U8 {
                    opcode: BIPUSH,
                    operand: v as u8,
                })?;
                Ok(())
            }
            -32768..=32767 => {
                self.emitter.emit(Instruction::U16 {
                    opcode: SIPUSH,
                    operand: v as u16,
                })?;
                Ok(())
            }
            _ => {
                let idx = self.cp.integer(v)?;
                self.emit_ldc(idx, StackValue::Primitive(StackTy::Int))
            }
        }
    }

    fn emit_long_const(&mut self, v: i64) -> Result<(), CodegenError> {
        match v {
            0 => self.emit_op(LCONST_0),
            1 => self.emit_op(LCONST_1),
            _ => {
                let idx = self.cp.long(v)?;
                self.emitter.emit(Emission::push(
                    Instruction::U16 {
                        opcode: LDC2_W,
                        operand: idx,
                    },
                    StackValue::Primitive(StackTy::Long),
                ))?;
                Ok(())
            }
        }
    }

    fn emit_float_const(&mut self, v: f32) -> Result<(), CodegenError> {
        // Compare by bit pattern: only +0.0f/+1.0f/+2.0f get the const opcodes,
        // so -0.0f (and NaN) fall through to the pool.
        match v.to_bits() {
            b if b == 0.0f32.to_bits() => self.emit_op(FCONST_0),
            b if b == 1.0f32.to_bits() => self.emit_op(FCONST_1),
            b if b == 2.0f32.to_bits() => self.emit_op(FCONST_2),
            _ => {
                let idx = self.cp.float(v)?;
                self.emit_ldc(idx, StackValue::Primitive(StackTy::Float))
            }
        }
    }

    fn emit_double_const(&mut self, v: f64) -> Result<(), CodegenError> {
        match v.to_bits() {
            b if b == 0.0f64.to_bits() => self.emit_op(DCONST_0),
            b if b == 1.0f64.to_bits() => self.emit_op(DCONST_1),
            _ => {
                let idx = self.cp.double(v)?;
                self.emitter.emit(Emission::push(
                    Instruction::U16 {
                        opcode: LDC2_W,
                        operand: idx,
                    },
                    StackValue::Primitive(StackTy::Double),
                ))?;
                Ok(())
            }
        }
    }

    /// `ldc`/`ldc_w` of a single-word pool entry (Integer/Float/String).
    pub(super) fn emit_ldc(&mut self, idx: u16, value: StackValue) -> Result<(), CodegenError> {
        if idx <= 0xff {
            self.emitter.emit(Emission::push(
                Instruction::U8 {
                    opcode: LDC,
                    operand: idx as u8,
                },
                value,
            ))?;
        } else {
            self.emitter.emit(Emission::push(
                Instruction::U16 {
                    opcode: LDC_W,
                    operand: idx,
                },
                value,
            ))?;
        }
        Ok(())
    }

    pub(super) fn emit_load(&mut self, slot: u16, ty: PrimitiveType) -> Result<(), CodegenError> {
        let (short0, indexed) = load_ops(ty);
        self.emit_local_access(slot, short0, indexed)
    }

    pub(super) fn emit_store(&mut self, slot: u16, ty: PrimitiveType) -> Result<(), CodegenError> {
        let (short0, indexed) = store_ops(ty);
        self.emit_local_access(slot, short0, indexed)
    }

    fn static_fieldref(&mut self, id: FieldId) -> Result<(u16, PrimitiveType), CodegenError> {
        let field = self.analysis.field(id);
        let idx = self
            .cp
            .fieldref(self.class_name, &field.name, field.ty.descriptor_str())?;
        Ok((idx, field.ty))
    }

    pub(super) fn emit_get_static(&mut self, id: FieldId) -> Result<(), CodegenError> {
        let (idx, ty) = self.static_fieldref(id)?;
        self.emitter.emit(Emission::field(
            GETSTATIC,
            idx,
            StackValue::Primitive(ty.stack()),
        ))?;
        Ok(())
    }

    pub(super) fn emit_put_static(&mut self, id: FieldId) -> Result<(), CodegenError> {
        let (idx, ty) = self.static_fieldref(id)?;
        self.emitter
            .emit(Emission::put_static(idx, StackValue::Primitive(ty.stack())))?;
        Ok(())
    }

    /// Select the local access form: short through slot 3, indexed through 255,
    /// and `wide` from 256.
    fn emit_local_access(
        &mut self,
        slot: u16,
        short0: u8,
        indexed: u8,
    ) -> Result<(), CodegenError> {
        match slot {
            0..=3 => self.emit_op(short0 + slot as u8),
            4..=255 => {
                self.emitter.emit(Instruction::U8 {
                    opcode: indexed,
                    operand: slot as u8,
                })?;
                Ok(())
            }
            _ => {
                self.emitter.emit(Instruction::WideLocal {
                    opcode: indexed,
                    slot,
                })?;
                Ok(())
            }
        }
    }

    pub(super) fn emit_binop(&mut self, p: PrimitiveType, op: BinOp) -> Result<(), CodegenError> {
        self.emit_op(binop_op(p.stack(), op))
    }

    pub(super) fn emit_shift(
        &mut self,
        result: PrimitiveType,
        op: BinOp,
    ) -> Result<(), CodegenError> {
        self.emit_op(shift_op(result.stack(), op))
    }

    /// `~x` == `x ^ -1`, with the `-1` loaded per the value's type.
    pub(super) fn emit_bitnot(&mut self, p: PrimitiveType) -> Result<(), CodegenError> {
        match p.stack() {
            StackTy::Long => {
                let idx = self.cp.long(-1)?;
                self.emitter.emit(Emission::push(
                    Instruction::U16 {
                        opcode: LDC2_W,
                        operand: idx,
                    },
                    StackValue::Primitive(StackTy::Long),
                ))?;
                self.emit_op(LXOR)
            }
            _ => {
                self.emit_op(ICONST_M1)?;
                self.emit_op(IXOR)
            }
        }
    }

    /// Emit the physical JVM sequence for a conversion selected by attribution.
    pub(super) fn emit_conversion(&mut self, conversion: Conversion) -> Result<(), CodegenError> {
        let from = conversion.source();
        let to = conversion.target();
        if from == to {
            return Ok(());
        }
        let fs = from.stack();
        if matches!(
            to,
            PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
        ) {
            // Bring the value to the `int` computational type first.
            match fs {
                StackTy::Long => self.emit_op(L2I)?,
                StackTy::Float => self.emit_op(F2I)?,
                StackTy::Double => self.emit_op(D2I)?,
                StackTy::Int => {}
            }
            let cur_ty = if fs == StackTy::Int {
                from
            } else {
                PrimitiveType::Int
            };
            if let Some(op) = subint_narrow_op(cur_ty, to) {
                self.emit_op(op)?;
            }
        } else if fs != to.stack() {
            self.emit_op(cross_conv_op(fs, to.stack()))?;
        }
        Ok(())
    }
}
