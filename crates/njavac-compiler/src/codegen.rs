//! Code generation: typed AST -> the bytes of each class, via the `classfile` backend.
//!
//! This stage consumes attributed semantic facts (types, conversions, constants,
//! boolean outcome flows, and verifier-local snapshots) and lowers each method
//! directly to symbolic JVM instructions, operand-stack accounting, line
//! metadata, and stack-map frames.
//!
//! Boolean expressions lower either as control-flow branches (emitting
//! conditional jumps directly to target labels) or as materialized `0`/`1`
//! stack values over an empty or live operand stack. Code-free static verdicts
//! fold away without emitting branches or dead arms.

mod assembler;
mod instruction;
mod lowering;
mod ops;
mod stack;

use std::fmt;

use crate::ast::{ClassMember, Program};
use crate::classfile::{
    Attribute, ClassFile, ClassfileError, ConstantPool, ConstantValueEntry, Field,
};
use crate::diagnostic::{CompileResult, Diagnostic, UnitDiagnostic};
use crate::sema::{Analysis, CompileConstant, PrimitiveConstant};
use crate::span::Span;

use lowering::ClassSource;

#[cfg(test)]
pub(crate) use test_decoder::{DecodedInsn, decode_instructions_with_pc};

/// Internal codegen failure convertible into `DiagnosticCode::CodegenError` at
/// statement, method, or class boundaries where the source `Span` is known.
#[derive(Clone, Debug, PartialEq, Eq)]
enum CodegenError {
    MaxStackOverflow,
    TooManyLocals,
    Classfile(ClassfileError),
}

impl From<ClassfileError> for CodegenError {
    fn from(err: ClassfileError) -> Self {
        Self::Classfile(err)
    }
}

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MaxStackOverflow => write!(f, "operand stack depth exceeds 65535 words"),
            Self::TooManyLocals => write!(f, "method requires too many local slots"),
            Self::Classfile(err) => err.fmt(f),
        }
    }
}

impl CodegenError {
    fn into_diagnostic(self, span: Span) -> Diagnostic {
        Diagnostic::codegen(span, self.to_string())
    }
}

/// One class of the compiled source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledClass {
    pub binary_name: String,
    /// The class file.
    pub bytes: Vec<u8>,
}

/// A complete class-file plan plus the constant pool built while lowering
/// bytecode. Serialization completes structural interning and class-file layout.
pub struct ClassPlan {
    /// The position of the source unit that declares the class.
    unit: usize,
    name: String,
    class_span: Span,
    class_file: ClassFile,
    constant_pool: ConstantPool,
}

impl ClassPlan {
    pub fn unit(&self) -> usize {
        self.unit
    }

    pub fn into_class(self) -> Result<CompiledClass, UnitDiagnostic> {
        let bytes = self
            .class_file
            .to_bytes(self.constant_pool)
            .map_err(|err| {
                CodegenError::Classfile(err)
                    .into_diagnostic(self.class_span)
                    .in_unit(self.unit)
            })?;
        Ok(CompiledClass {
            binary_name: self.name,
            bytes,
        })
    }
}

/// Build the typed bytecode and class-file model of each class, in the order of
/// the program, without serializing them.
pub fn plan(program: &Program, analysis: &Analysis) -> Result<Vec<ClassPlan>, UnitDiagnostic> {
    assert_eq!(
        program.exprs.identity(),
        analysis.arena_identity(),
        "analysis belongs to a different expression arena"
    );
    let class_analyses = analysis.class_analyses();
    assert_eq!(program.classes.len(), class_analyses.len());
    program
        .classes
        .iter()
        .zip(class_analyses)
        .map(|(class, info)| {
            plan_class(ClassSource {
                program,
                class,
                analysis,
                info,
            })
            .map_err(|diagnostic| diagnostic.in_unit(class.unit))
        })
        .collect()
}

fn plan_class(source: ClassSource<'_>) -> CompileResult<ClassPlan> {
    let ClassSource {
        class,
        analysis,
        info,
        ..
    } = source;
    let mut lowering = lowering::ClassLowering::new();

    let class_fields = analysis.class_fields(info);
    let mut fields = Vec::with_capacity(class_fields.len());
    for field in class_fields {
        let access_flags = lowering::visibility_flags(field.visibility)
            | lowering::static_flag(field.is_static)
            | if field.is_final() { 0x0010 } else { 0 };
        let mut descriptor = String::new();
        field
            .ty
            .write_descriptor(analysis.classes(), &mut descriptor);
        let cf_field = if let Some(constant) = field.constant_value() {
            let entry = match constant {
                CompileConstant::Primitive(PrimitiveConstant::Int(v)) => {
                    ConstantValueEntry::Integer(*v)
                }
                CompileConstant::Primitive(PrimitiveConstant::Char(v)) => {
                    ConstantValueEntry::Integer(i32::from(*v))
                }
                CompileConstant::Primitive(PrimitiveConstant::Boolean(v)) => {
                    ConstantValueEntry::Integer(i32::from(*v))
                }
                CompileConstant::Primitive(PrimitiveConstant::Long(v)) => {
                    ConstantValueEntry::Long(*v)
                }
                CompileConstant::Primitive(PrimitiveConstant::Float(bits)) => {
                    ConstantValueEntry::Float(*bits)
                }
                CompileConstant::Primitive(PrimitiveConstant::Double(bits)) => {
                    ConstantValueEntry::Double(*bits)
                }
                CompileConstant::String(s) => ConstantValueEntry::String(s.clone()),
            };
            Field::with_constant_value(access_flags, field.name.clone(), descriptor, entry)
        } else {
            Field::new(access_flags, field.name.clone(), descriptor)
        };
        fields.push(cf_field);
    }

    let mut methods = Vec::with_capacity(info.constructors.len() + info.methods.len() + 1);
    let mut constructors = info.constructors.iter();
    let has_implicit_constructor = !class
        .members
        .iter()
        .any(|member| matches!(member, ClassMember::Constructor(_)));
    if has_implicit_constructor {
        let constructor = constructors.next().expect("implicit constructor analysis");
        methods.push(lowering::gen_constructor(
            &mut lowering,
            source,
            None,
            constructor,
        )?);
    }
    let mut method_idx = 0usize;
    for member in &class.members {
        match member {
            ClassMember::Constructor(decl) => {
                let constructor = constructors.next().expect("declared constructor analysis");
                methods.push(lowering::gen_constructor(
                    &mut lowering,
                    source,
                    Some(decl),
                    constructor,
                )?);
            }
            ClassMember::Method(m) => {
                let header = &info.method_headers[method_idx];
                let body = &info.methods[method_idx];
                method_idx += 1;
                methods.push(lowering::gen_method(
                    &mut lowering,
                    source,
                    m,
                    header,
                    body,
                )?);
            }
            ClassMember::Field(_) | ClassMember::StaticInit(_) | ClassMember::InstanceInit(_) => {}
        }
    }
    assert!(
        constructors.next().is_none(),
        "analysis constructor count does not match the class"
    );
    assert_eq!(
        method_idx,
        info.methods.len(),
        "analysis method count does not match the class"
    );

    if let Some(clinit_info) = &info.clinit
        && let Some(clinit) = lowering::gen_clinit(&mut lowering, source, clinit_info)?
    {
        methods.push(clinit);
    }

    let (cp, bootstrap_methods) = lowering.into_parts();
    let acc_super = 0x0020;
    let mut class_file = ClassFile::new(
        lowering::visibility_flags(class.visibility()) | acc_super,
        class.name.clone(),
        analysis
            .super_constructor()
            .owner()
            .internal_name(analysis.classes()),
        fields,
        methods,
        analysis.source_file(class),
    );
    if !bootstrap_methods.is_empty() {
        class_file
            .attributes
            .push(Attribute::BootstrapMethods(bootstrap_methods));
    }
    Ok(ClassPlan {
        unit: class.unit,
        name: class.name.clone(),
        class_span: class.name_span,
        class_file,
        constant_pool: cp,
    })
}

#[cfg(test)]
mod test_decoder {
    use super::instruction::{INVOKEDYNAMIC, LOOKUPSWITCH, MULTIANEWARRAY, NEWARRAY, TABLESWITCH};

    #[derive(Debug, PartialEq, Eq)]
    pub(crate) enum DecodedInsn {
        Ldc(u8),
        LdcW(u16),
        InvokeDynamic(u16),
        NewArray(u8),
        Class {
            op: u8,
            index: u16,
        },
        MultiANewArray {
            index: u16,
            dimensions: u8,
        },
        Wide {
            op: u8,
            slot: u16,
        },
        Branch16 {
            op: u8,
            offset: i16,
        },
        Branch32 {
            op: u8,
            offset: i32,
        },
        TableSwitch {
            pad: usize,
            default: i32,
            low: i32,
            high: i32,
            offsets: Vec<i32>,
        },
        LookupSwitch {
            pad: usize,
            default: i32,
            entries: Vec<(i32, i32)>,
        },
        Other(u8),
    }

    impl DecodedInsn {
        pub(crate) fn opcode(&self) -> u8 {
            match *self {
                Self::Ldc(_) => 0x12,
                Self::LdcW(_) => 0x13,
                Self::InvokeDynamic(_) => INVOKEDYNAMIC,
                Self::NewArray(_) => NEWARRAY,
                Self::Class { op, .. } => op,
                Self::MultiANewArray { .. } => MULTIANEWARRAY,
                Self::Wide { .. } => 0xc4,
                Self::Branch16 { op, .. } | Self::Branch32 { op, .. } | Self::Other(op) => op,
                Self::TableSwitch { .. } => TABLESWITCH,
                Self::LookupSwitch { .. } => LOOKUPSWITCH,
            }
        }
    }

    fn take_bytes<'a>(code: &'a [u8], pc: &mut usize, count: usize) -> Result<&'a [u8], String> {
        let end = pc
            .checked_add(count)
            .filter(|&end| end <= code.len())
            .ok_or_else(|| format!("truncated bytecode at pc {} (need {count} bytes)", *pc))?;
        let slice = &code[*pc..end];
        *pc = end;
        Ok(slice)
    }

    fn read_u8(code: &[u8], pc: &mut usize) -> Result<u8, String> {
        Ok(take_bytes(code, pc, 1)?[0])
    }

    fn read_u16(code: &[u8], pc: &mut usize) -> Result<u16, String> {
        let b = take_bytes(code, pc, 2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn read_i16(code: &[u8], pc: &mut usize) -> Result<i16, String> {
        let b = take_bytes(code, pc, 2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }

    fn read_i32(code: &[u8], pc: &mut usize) -> Result<i32, String> {
        let b = take_bytes(code, pc, 4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_switch_header(
        code: &[u8],
        pc: &mut usize,
        insn_pc: u16,
        kind: &str,
    ) -> Result<(usize, i32), String> {
        let pad = 3 - (usize::from(insn_pc) & 3);
        let pad_bytes = take_bytes(code, pc, pad)?;
        if pad_bytes.iter().any(|&b| b != 0) {
            return Err(format!("non-zero {kind} pad byte at pc {insn_pc}"));
        }
        debug_assert!(pc.is_multiple_of(4));
        let default = read_i32(code, pc)?;
        Ok((pad, default))
    }

    /// Fail-closed JVM bytecode instruction decoder for compiler tests.
    pub(crate) fn decode_instructions_with_pc(
        code: &[u8],
    ) -> Result<Vec<(u16, DecodedInsn)>, String> {
        let mut out = Vec::new();
        let mut pc = 0usize;
        while pc < code.len() {
            let insn_pc =
                u16::try_from(pc).map_err(|_| format!("instruction pc {pc} exceeds u16::MAX"))?;
            let op = read_u8(code, &mut pc)?;
            let insn = match op {
                0x12 => DecodedInsn::Ldc(read_u8(code, &mut pc)?),
                0x13 => DecodedInsn::LdcW(read_u16(code, &mut pc)?),
                0xc4 => {
                    let wide_op = read_u8(code, &mut pc)?;
                    let slot = read_u16(code, &mut pc)?;
                    match wide_op {
                        0x84 => {
                            let _ = take_bytes(code, &mut pc, 2)?;
                        }
                        0x15..=0x19 | 0x36..=0x3a => {}
                        other => {
                            return Err(format!(
                                "unexpected wide sub-opcode 0x{other:02x} at pc {insn_pc}"
                            ));
                        }
                    }
                    DecodedInsn::Wide { op: wide_op, slot }
                }
                0x99..=0xa7 | 0xc6 | 0xc7 => DecodedInsn::Branch16 {
                    op,
                    offset: read_i16(code, &mut pc)?,
                },
                0xc8 => DecodedInsn::Branch32 {
                    op,
                    offset: read_i32(code, &mut pc)?,
                },
                TABLESWITCH => {
                    let (pad, default) = read_switch_header(code, &mut pc, insn_pc, "tableswitch")?;
                    let low = read_i32(code, &mut pc)?;
                    let high = read_i32(code, &mut pc)?;
                    if low > high {
                        return Err(format!(
                            "tableswitch low ({low}) > high ({high}) at pc {insn_pc}"
                        ));
                    }
                    let count_i64 = i64::from(high) - i64::from(low) + 1;
                    let byte_len = count_i64
                        .checked_mul(4)
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or_else(|| {
                            format!(
                                "tableswitch target count {count_i64} overflows at pc {insn_pc}"
                            )
                        })?;
                    if byte_len > code.len() - pc {
                        return Err(format!(
                            "truncated tableswitch payload at pc {insn_pc} (need {byte_len} bytes)"
                        ));
                    }
                    let count = usize::try_from(count_i64).unwrap();
                    let mut offsets = Vec::with_capacity(count);
                    for _ in 0..count {
                        offsets.push(read_i32(code, &mut pc)?);
                    }
                    DecodedInsn::TableSwitch {
                        pad,
                        default,
                        low,
                        high,
                        offsets,
                    }
                }
                LOOKUPSWITCH => {
                    let (pad, default) =
                        read_switch_header(code, &mut pc, insn_pc, "lookupswitch")?;
                    let npairs = read_i32(code, &mut pc)?;
                    if npairs < 0 {
                        return Err(format!(
                            "negative lookupswitch npairs {npairs} at pc {insn_pc}"
                        ));
                    }
                    let byte_len = i64::from(npairs)
                        .checked_mul(8)
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or_else(|| {
                            format!("lookupswitch npairs {npairs} overflows at pc {insn_pc}")
                        })?;
                    if byte_len > code.len() - pc {
                        return Err(format!(
                            "truncated lookupswitch payload at pc {insn_pc} (need {byte_len} bytes)"
                        ));
                    }
                    let count = usize::try_from(npairs).unwrap();
                    let mut entries = Vec::with_capacity(count);
                    let mut prev_key: Option<i32> = None;
                    for _ in 0..count {
                        let key = read_i32(code, &mut pc)?;
                        if prev_key.is_some_and(|prev| key <= prev) {
                            return Err(format!(
                                "lookupswitch keys not strictly ascending at pc {insn_pc}"
                            ));
                        }
                        prev_key = Some(key);
                        let offset = read_i32(code, &mut pc)?;
                        entries.push((key, offset));
                    }
                    DecodedInsn::LookupSwitch {
                        pad,
                        default,
                        entries,
                    }
                }
                // 2-byte instructions: bipush, narrow local loads/stores.
                0x10 | 0x15..=0x19 | 0x36..=0x3a => {
                    let _ = take_bytes(code, &mut pc, 1)?;
                    DecodedInsn::Other(op)
                }
                // 3-byte instructions: sipush, ldc2_w, iinc, field/method refs.
                0x11 | 0x14 | 0x84 | 0xb2..=0xb8 => {
                    let _ = take_bytes(code, &mut pc, 2)?;
                    DecodedInsn::Other(op)
                }
                NEWARRAY => {
                    let element = read_u8(code, &mut pc)?;
                    if !(4..=11).contains(&element) {
                        return Err(format!("invalid newarray type {element} at pc {insn_pc}"));
                    }
                    DecodedInsn::NewArray(element)
                }
                0xbb | 0xbd | 0xc0 => DecodedInsn::Class {
                    op,
                    index: read_u16(code, &mut pc)?,
                },
                MULTIANEWARRAY => {
                    let index = read_u16(code, &mut pc)?;
                    let dimensions = read_u8(code, &mut pc)?;
                    if dimensions == 0 {
                        return Err(format!("multianewarray without dimensions at pc {insn_pc}"));
                    }
                    DecodedInsn::MultiANewArray { index, dimensions }
                }
                // 5-byte invokedynamic: u2 CP index followed by two mandatory zero bytes.
                INVOKEDYNAMIC => {
                    let index = read_u16(code, &mut pc)?;
                    let zeros = take_bytes(code, &mut pc, 2)?;
                    if zeros != [0, 0] {
                        return Err(format!(
                            "non-zero invokedynamic trailing bytes {zeros:?} at pc {insn_pc}"
                        ));
                    }
                    DecodedInsn::InvokeDynamic(index)
                }
                // 1-byte instructions emitted by this compiler.
                0x00..=0x0f
                | 0x1a..=0x35
                | 0x3b..=0x56
                | 0x57..=0x5f
                | 0x60..=0x83
                | 0x85..=0x98
                | 0xac..=0xb1
                | 0xbe => DecodedInsn::Other(op),
                other => return Err(format!("unexpected opcode 0x{other:02x} at pc {insn_pc}")),
            };
            out.push((insn_pc, insn));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::instruction::{
        DUP, DUP2, GETSTATIC, GOTO, GOTO_W, ICONST_0, ICONST_1, ICONST_3, IDIV, IF_ICMPGE,
        IF_ICMPLT, IF_ICMPNE, IFEQ, IFNE, IINC, INVOKEVIRTUAL, ISTORE, ISTORE_0, LOOKUPSWITCH,
        RETURN, TABLESWITCH,
    };
    use super::{ClassPlan, DecodedInsn, decode_instructions_with_pc, plan};
    use crate::classfile::{Attribute, CodeAttribute, StackMapTable, VerificationType};

    fn main_code(class_plan: ClassPlan) -> CodeAttribute {
        let main = class_plan
            .class_file
            .methods
            .into_iter()
            .find(|method| method.name == "main")
            .expect("planned class has no main method");
        main.attributes
            .into_iter()
            .find_map(|attribute| match attribute {
                Attribute::Code(code) => Some(code),
                _ => None,
            })
            .expect("main method has no Code attribute")
    }

    fn single_plan(program: &crate::ast::Program, analysis: &crate::sema::Analysis) -> ClassPlan {
        let mut plans = plan(program, analysis).unwrap();
        assert_eq!(plans.len(), 1);
        plans.pop().unwrap()
    }

    fn plan_class(source: &str) -> ClassPlan {
        let tokens = crate::lexer::lex(source).unwrap();
        let program = crate::parser::parse(vec![tokens]).unwrap();
        let analysis = crate::sema::analyze(&program, &["X.java"]).unwrap();
        single_plan(&program, &analysis)
    }

    fn plan_source(source: &str) -> CodeAttribute {
        main_code(plan_class(source))
    }

    fn plan_main(body: &str) -> CodeAttribute {
        let source =
            format!("public class X {{ public static void main(String[] args) {{ {body} }} }}");
        plan_source(&source)
    }

    fn stack_map(code: &CodeAttribute) -> Option<&StackMapTable> {
        code.attributes
            .iter()
            .find_map(|attribute| match attribute {
                Attribute::StackMapTable(stack_map) => Some(stack_map),
                _ => None,
            })
    }

    fn line_numbers(code: &CodeAttribute) -> &[(u16, u16)] {
        code.attributes
            .iter()
            .find_map(|attribute| match attribute {
                Attribute::LineNumberTable(entries) => Some(entries.as_slice()),
                _ => None,
            })
            .unwrap_or(&[])
    }

    fn decode_opcodes(code: &[u8]) -> Vec<(u16, u8)> {
        decode_instructions_with_pc(code)
            .expect("valid generated bytecode")
            .into_iter()
            .map(|(pc, insn)| (pc, insn.opcode()))
            .collect()
    }

    #[test]
    fn switch_decoder_handles_max_range_and_rejects_malformed_encodings() {
        // Valid 2-entry TABLESWITCH with low == i32::MAX - 1 and high == i32::MAX.
        let mut valid_max = vec![TABLESWITCH, 0, 0, 0];
        valid_max.extend_from_slice(&24i32.to_be_bytes());
        valid_max.extend_from_slice(&(i32::MAX - 1).to_be_bytes());
        valid_max.extend_from_slice(&i32::MAX.to_be_bytes());
        valid_max.extend_from_slice(&24i32.to_be_bytes());
        valid_max.extend_from_slice(&24i32.to_be_bytes());
        valid_max.push(RETURN);
        let decoded = decode_instructions_with_pc(&valid_max).expect("valid i32::MAX tableswitch");
        assert_eq!(
            decoded[0],
            (
                0,
                DecodedInsn::TableSwitch {
                    pad: 3,
                    default: 24,
                    low: i32::MAX - 1,
                    high: i32::MAX,
                    offsets: vec![24, 24],
                }
            )
        );

        // Valid 2-entry LOOKUPSWITCH with negative and positive ascending keys.
        let mut valid_lookup = vec![LOOKUPSWITCH, 0, 0, 0];
        valid_lookup.extend_from_slice(&28i32.to_be_bytes());
        valid_lookup.extend_from_slice(&2i32.to_be_bytes());
        valid_lookup.extend_from_slice(&(-5i32).to_be_bytes());
        valid_lookup.extend_from_slice(&28i32.to_be_bytes());
        valid_lookup.extend_from_slice(&7i32.to_be_bytes());
        valid_lookup.extend_from_slice(&28i32.to_be_bytes());
        valid_lookup.push(RETURN);
        let decoded_lookup =
            decode_instructions_with_pc(&valid_lookup).expect("valid lookupswitch");
        assert_eq!(
            decoded_lookup[0],
            (
                0,
                DecodedInsn::LookupSwitch {
                    pad: 3,
                    default: 28,
                    entries: vec![(-5, 28), (7, 28)],
                }
            )
        );

        let mut non_zero_pad = vec![TABLESWITCH, 0, 1, 0];
        non_zero_pad.extend_from_slice(&20i32.to_be_bytes());
        non_zero_pad.extend_from_slice(&0i32.to_be_bytes());
        non_zero_pad.extend_from_slice(&0i32.to_be_bytes());
        non_zero_pad.extend_from_slice(&20i32.to_be_bytes());

        let truncated_header = vec![TABLESWITCH, 0, 0, 0, 0, 0];

        let mut low_gt_high = vec![TABLESWITCH, 0, 0, 0];
        low_gt_high.extend_from_slice(&16i32.to_be_bytes());
        low_gt_high.extend_from_slice(&5i32.to_be_bytes());
        low_gt_high.extend_from_slice(&4i32.to_be_bytes());

        let mut min_to_max = vec![TABLESWITCH, 0, 0, 0];
        min_to_max.extend_from_slice(&16i32.to_be_bytes());
        min_to_max.extend_from_slice(&i32::MIN.to_be_bytes());
        min_to_max.extend_from_slice(&i32::MAX.to_be_bytes());

        let mut neg_npairs = vec![LOOKUPSWITCH, 0, 0, 0];
        neg_npairs.extend_from_slice(&12i32.to_be_bytes());
        neg_npairs.extend_from_slice(&(-1i32).to_be_bytes());

        let mut max_npairs = vec![LOOKUPSWITCH, 0, 0, 0];
        max_npairs.extend_from_slice(&12i32.to_be_bytes());
        max_npairs.extend_from_slice(&i32::MAX.to_be_bytes());

        let mut dup_key = vec![LOOKUPSWITCH, 0, 0, 0];
        dup_key.extend_from_slice(&28i32.to_be_bytes());
        dup_key.extend_from_slice(&2i32.to_be_bytes());
        dup_key.extend_from_slice(&1i32.to_be_bytes());
        dup_key.extend_from_slice(&28i32.to_be_bytes());
        dup_key.extend_from_slice(&1i32.to_be_bytes());
        dup_key.extend_from_slice(&28i32.to_be_bytes());

        let mut signed_desc = vec![LOOKUPSWITCH, 0, 0, 0];
        signed_desc.extend_from_slice(&28i32.to_be_bytes());
        signed_desc.extend_from_slice(&2i32.to_be_bytes());
        signed_desc.extend_from_slice(&0i32.to_be_bytes());
        signed_desc.extend_from_slice(&28i32.to_be_bytes());
        signed_desc.extend_from_slice(&(-1i32).to_be_bytes());
        signed_desc.extend_from_slice(&28i32.to_be_bytes());

        let truncated_branch = vec![GOTO, 0];

        for (label, bytes, expected_err) in [
            ("non-zero pad", non_zero_pad, "non-zero tableswitch pad"),
            ("truncated header", truncated_header, "truncated bytecode"),
            ("low > high", low_gt_high, "tableswitch low"),
            ("i32::MIN..=i32::MAX", min_to_max, "truncated tableswitch"),
            ("npairs == -1", neg_npairs, "negative lookupswitch npairs"),
            ("npairs == i32::MAX", max_npairs, "truncated lookupswitch"),
            ("duplicate key (1, 1)", dup_key, "not strictly ascending"),
            (
                "signed-descending (0, -1)",
                signed_desc,
                "not strictly ascending",
            ),
            ("truncated branch", truncated_branch, "truncated bytecode"),
        ] {
            let err = decode_instructions_with_pc(&bytes)
                .expect_err(&format!("expected Err for malformed bytecode `{label}`"));
            assert!(
                err.contains(expected_err),
                "malformed bytecode `{label}` returned unexpected error `{err}`"
            );
        }
    }

    #[test]
    fn code_free_shortcuts_emit_no_diamonds_or_stack_maps() {
        let shortcut_print = plan_main("boolean value = false; System.out.println(true || value);");
        let literal_print = plan_main("boolean value = false; System.out.println(true);");
        assert_eq!(shortcut_print.code, literal_print.code);
        assert!(
            stack_map(&shortcut_print).is_none(),
            "code-free shortcut should not emit branches or stack-map frames"
        );

        let plain_assign = plan_main("boolean b = true; b = b;");
        for body in [
            "boolean b = true; b = true && b;",
            "boolean b = true; b = false || b;",
        ] {
            let lowered = plan_main(body);
            assert_eq!(
                lowered.code, plain_assign.code,
                "unexpected code for {body}"
            );
            assert!(
                stack_map(&lowered).is_none(),
                "branchless shortcut emitted a stack map for {body}"
            );
        }
    }

    #[test]
    fn direct_lowering_uses_zero_branch_and_omits_dead_else_gotos() {
        let rhs_shortcut = plan_main("boolean b = true; if (b == (false && b)) {}");
        let rhs_literal = plan_main("boolean b = true; if (b == false) {}");
        assert_eq!(rhs_shortcut.code, rhs_literal.code);
        let rhs_ops: Vec<u8> = decode_opcodes(&rhs_shortcut.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(
            rhs_ops.contains(&IFNE) && !rhs_ops.contains(&IF_ICMPNE),
            "expected compare-with-zero branch for code-free false RHS, got {rhs_ops:x?}"
        );

        let one_arm = plan_main("int a = 1; int b = 2; if (a < b) {}");
        let one_arm_ops: Vec<u8> = decode_opcodes(&one_arm.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(
            one_arm_ops.contains(&IF_ICMPGE)
                && !one_arm_ops.contains(&GOTO)
                && !one_arm_ops.contains(&GOTO_W),
            "one-arm if should emit a single conditional jump without trailing goto"
        );
        for dead_else in [
            "int a = 1; int b = 2; if (a < b) {} else {}",
            "int a = 1; int b = 2; if (a < b) {} else ;",
            "int a = 1; int b = 2; if (a < b) {} else { int c; }",
            "int a = 1; int b = 2; if (a < b) {} else { if (true) {} }",
            "int a = 1; int b = 2; if (a < b) {} else { if (false) { a = 3; } }",
            "int a = 1; int b = 2; if (a < b) {} else { do {} while (false); }",
            "int a = 1; int b = 2; if (a < b) {} else { L: ; }",
        ] {
            assert_eq!(
                plan_main(dead_else).code,
                one_arm.code,
                "dead else emitted extra code: {dead_else}"
            );
        }

        let one_arm_with_r = plan_main("int a = 1; int b = 2; boolean r = false; if (a < b) {}");
        for dead_else_r in [
            "int a = 1; int b = 2; boolean r = false; if (a < b) {} else { while (false && r) {} }",
            "int a = 1; int b = 2; boolean r = false; if (a < b) {} else { for (; false && r; ) {} }",
            "int a = 1; int b = 2; boolean r = false; if (a < b) {} else { for (int i; false && r; i++) {} }",
        ] {
            assert_eq!(
                plan_main(dead_else_r).code,
                one_arm_with_r.code,
                "dead loop else emitted extra code: {dead_else_r}"
            );
        }

        // Live else arms covering every positive branch of stmt_emits_code must emit
        // a trailing GOTO plus the else body's side effect, branch, or switch opcode.
        for (body, expected_op) in [
            (
                "int a = 1; int b = 2; if (a < b) {} else { int c, d = 3; }",
                ISTORE,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { int c = 3, d; }",
                ISTORE_0 + 3,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { if (true) { a = 3; } }",
                ICONST_3,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { if (false) {} else { a = 3; } }",
                ICONST_3,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { if ((a = 3) > 0) {} }",
                ICONST_3,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { if ((1 / 0 == 0) && false) {} }",
                IDIV,
            ),
            (
                "int a = 1; int b = 2; boolean r = false; if (a < b) {} else { for (a = 3; false && r; ) {} }",
                ICONST_3,
            ),
            (
                "int a = 1; int b = 2; boolean r = false; if (a < b) {} else { for (int d = 3; false && r; ) {} }",
                ISTORE,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { for (; (a = 3) < 0 && false; ) {} }",
                ICONST_3,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { for (int i; ; ) { a = 3; break; } }",
                ICONST_3,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { do { a = 3; } while (false); }",
                ICONST_3,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { L: a = 3; }",
                ICONST_3,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { while ((a = 3) < 0 && false) {} }",
                ICONST_3,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { do {} while ((a = 3) < 0 && false); }",
                ICONST_3,
            ),
            (
                "int a = 1; int b = 2; if (a < b) {} else { switch (a) {} }",
                LOOKUPSWITCH,
            ),
            ("int a = 1; int b = 2; if (a < b) {} else return;", RETURN),
        ] {
            let ops: Vec<u8> = decode_opcodes(&plan_main(body).code)
                .into_iter()
                .map(|(_, op)| op)
                .collect();
            assert!(
                ops.contains(&GOTO) && ops.contains(&expected_op),
                "expected GOTO and 0x{expected_op:02x} for live else `{body}`, got {ops:x?}"
            );
        }

        // Loop-wrapped Break and Continue live else checks: baseline do-while has 0 GOTOs,
        // while live else { break; } and else { continue; } emit exactly 2 GOTOs with exact targets.
        let do_baseline = decode_instructions_with_pc(
            &plan_main("int a = 1; int b = 2; do { if (a < b) {} } while (a < b);").code,
        )
        .unwrap();
        assert_eq!(
            do_baseline
                .iter()
                .filter(|(_, i)| i.opcode() == GOTO)
                .count(),
            0
        );
        for (body, expect_return_target) in [
            (
                "int a = 1; int b = 2; do { if (a < b) {} else { break; } } while (a < b);",
                true,
            ),
            (
                "int a = 1; int b = 2; do { if (a < b) {} else { continue; } } while (a < b);",
                false,
            ),
        ] {
            let decoded = decode_instructions_with_pc(&plan_main(body).code).unwrap();
            let gotos: Vec<(u16, i16)> = decoded
                .iter()
                .filter_map(|&(pc, ref insn)| match *insn {
                    DecodedInsn::Branch16 { op: GOTO, offset } => Some((pc, offset)),
                    _ => None,
                })
                .collect();
            assert_eq!(gotos.len(), 2, "expected 2 GOTOs for `{body}`");
            let first_target = (i32::from(gotos[0].0) + i32::from(gotos[0].1)) as u16;
            let second_target = (i32::from(gotos[1].0) + i32::from(gotos[1].1)) as u16;
            let &(ret_pc, _) = decoded.last().unwrap();
            assert_eq!(decoded.last().unwrap().1.opcode(), RETURN);
            if expect_return_target {
                assert_eq!(second_target, ret_pc, "break GOTO should target RETURN");
                // Fallthrough from the live then arm must still reach the do-while condition.
                assert!(
                    first_target < ret_pc && first_target > gotos[1].0,
                    "then GOTO should target do condition, got {first_target} (ret {ret_pc})"
                );
                assert!(
                    decoded
                        .iter()
                        .any(|&(pc, ref insn)| pc >= first_target && insn.opcode() == IF_ICMPLT),
                    "missing do-while back-edge IF_ICMPLT after one-sided diverging else"
                );
            } else {
                // Continue targets the do-while condition (before the final RETURN, after else).
                assert!(
                    second_target < ret_pc && second_target > gotos[1].0,
                    "continue GOTO should target do condition, got {second_target} (ret {ret_pc})"
                );
            }
        }
    }

    #[test]
    fn switch_encoding_selects_tableswitch_or_lookupswitch_at_exact_byte_threshold() {
        // npairs == 3 -> threshold span == 2 * 3 - 1 == 5 (keys 0, 1, 4 -> span 5 -> TABLESWITCH;
        // keys 0, 1, 5 -> span 6 -> LOOKUPSWITCH). Verify every stacked case key targets the
        // group body offset rather than default, while holes target default.
        let table_code = plan_main("int k = 0; switch (k) { case 0: case 1: case 4: k = 1; }");
        let table_decoded = decode_instructions_with_pc(&table_code.code).unwrap();
        assert!(table_decoded.iter().any(|(_, insn)| matches!(
            insn,
            DecodedInsn::TableSwitch { default, low: 0, high: 4, offsets, .. }
                if offsets.len() == 5
                    && offsets[0] != *default
                    && offsets[1] == offsets[0]
                    && offsets[2] == *default
                    && offsets[3] == *default
                    && offsets[4] == offsets[0]
        )));
        assert!(
            table_decoded
                .iter()
                .all(|(_, insn)| insn.opcode() != LOOKUPSWITCH)
        );

        let lookup_code = plan_main("int k = 0; switch (k) { case 0: case 1: case 5: k = 1; }");
        let lookup_decoded = decode_instructions_with_pc(&lookup_code.code).unwrap();
        assert!(lookup_decoded.iter().any(|(_, insn)| matches!(
            insn,
            DecodedInsn::LookupSwitch { default, entries, .. }
                if entries.len() == 3
                    && entries[0].0 == 0
                    && entries[1].0 == 1
                    && entries[2].0 == 5
                    && entries[0].1 != *default
                    && entries[1].1 == entries[0].1
                    && entries[2].1 == entries[0].1
        )));
        assert!(
            lookup_decoded
                .iter()
                .all(|(_, insn)| insn.opcode() != TABLESWITCH)
        );

        // 0-case switch emits 0-pair LOOKUPSWITCH.
        let empty_code = plan_main("int k = 0; switch (k) {}");
        let empty_decoded = decode_instructions_with_pc(&empty_code.code).unwrap();
        assert!(empty_decoded.iter().any(|(_, insn)| matches!(
            insn,
            DecodedInsn::LookupSwitch { entries, .. } if entries.is_empty()
        )));

        // Full i32::MIN..=i32::MAX range selects LOOKUPSWITCH without overflow.
        let extreme_code =
            plan_main("int k = 0; switch (k) { case -2147483648: case 2147483647: k = 1; }");
        let extreme_decoded = decode_instructions_with_pc(&extreme_code.code).unwrap();
        assert!(extreme_decoded.iter().any(|(_, insn)| matches!(
            insn,
            DecodedInsn::LookupSwitch { default, entries, .. }
                if entries.len() == 2
                    && entries[0].0 == i32::MIN
                    && entries[1].0 == i32::MAX
                    && entries[0].1 != *default
                    && entries[1].1 == entries[0].1
        )));
    }

    #[test]
    fn empty_infinite_loops_emit_goto_zero_with_pc_zero_frame_and_exact_line() {
        for (source, expected_line) in [
            (
                "public class X {\npublic static void main(String[] args) {\nwhile (true)\n{\n}\n}\n}",
                3u16,
            ),
            (
                "public class X {\npublic static void main(String[] args) {\nfor (;;)\n{\n}\n}\n}",
                3u16,
            ),
            (
                "public class X {\npublic static void main(String[] args) {\ndo\n{\n}\nwhile (true);\n}\n}",
                6u16,
            ),
        ] {
            let code = plan_source(source);
            assert_eq!(code.code, vec![GOTO, 0x00, 0x00]);
            let map = stack_map(&code).expect("expected pc == 0 StackMapTable");
            assert_eq!(map.frames.len(), 1);
            assert_eq!(map.frames[0].offset, 0);
            assert_eq!(line_numbers(&code), &[(0, expected_line)]);
        }
    }

    #[test]
    fn folded_diverging_methods_omit_dead_tails_and_trailing_return() {
        for (without_tail, with_tail) in [
            (
                "if (true) { while (true) {} }",
                "if (true) { while (true) {} } int dead = 999_999;",
            ),
            (
                "if (false) {} else { while (true) {} }",
                "if (false) {} else { while (true) {} } int dead = 999_999;",
            ),
            (
                "boolean r = false; while (true || r) {}",
                "boolean r = false; while (true || r) {} int dead = 999_999;",
            ),
            (
                "while (true) { if (false) { break; } }",
                "while (true) { if (false) { break; } } int dead = 999_999;",
            ),
            (
                "boolean r = false; for (; true || r; ) {}",
                "boolean r = false; for (; true || r; ) {} int dead = 999_999;",
            ),
            (
                "for (;;) { if (false) { break; } }",
                "for (;;) { if (false) { break; } } int dead = 999_999;",
            ),
            (
                "boolean r = false; do {} while (true || r);",
                "boolean r = false; do {} while (true || r); int dead = 999_999;",
            ),
            (
                "do { if (true) { while (true) {} } } while (false);",
                "do { if (true) { while (true) {} } } while (false); int dead = 999_999;",
            ),
            (
                "do { if (false) { break; } } while (true);",
                "do { if (false) { break; } } while (true); int dead = 999_999;",
            ),
            (
                "L: { if (false) { break L; } while (true) {} }",
                "L: { if (false) { break L; } while (true) {} } int dead = 999_999;",
            ),
            (
                "L: { if (true) { while (true) {} } }",
                "L: { if (true) { while (true) {} } } int dead = 999_999;",
            ),
            (
                "do { if (false) { continue; } while (true) {} } while (false);",
                "do { if (false) { continue; } while (true) {} } while (false); int dead = 999_999;",
            ),
            (
                "int k = 1; switch (k) { case 1: if (false) { break; } while (true) {} default: while (true) {} }",
                "int k = 1; switch (k) { case 1: if (false) { break; } while (true) {} default: while (true) {} } int dead = 999_999;",
            ),
            (
                "int k = 1; switch (k) { default: if (true) { while (true) {} } }",
                "int k = 1; switch (k) { default: if (true) { while (true) {} } int deadInGroup = 1; } int dead = 999_999;",
            ),
            (
                "int k = 1; switch (k) { default: k = 2; case 1: if (true) { while (true) {} } }",
                "int k = 1; switch (k) { default: k = 2; case 1: if (true) { while (true) {} } } int dead = 999_999;",
            ),
        ] {
            let base_code = plan_main(without_tail);
            let tail_code = plan_main(with_tail);
            assert_eq!(
                tail_code.code, base_code.code,
                "dead tail emitted extra bytecode for `{with_tail}`"
            );
            let ops: Vec<u8> = decode_opcodes(&tail_code.code)
                .into_iter()
                .map(|(_, op)| op)
                .collect();
            assert!(
                !ops.contains(&RETURN),
                "unexpected RETURN for `{with_tail}`"
            );
        }

        let both_arms =
            plan_main("boolean c = true; if (c) { while (true) {} } else { for (;;) {} }");
        let both_ops: Vec<u8> = decode_opcodes(&both_arms.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(!both_ops.contains(&RETURN));

        // Always(true) do-while evaluates its condition before the trailing GOTO and omits RETURN.
        let do_always = plan_main("int i = 0; do { i++; } while ((i < 5) || true);");
        let do_ops: Vec<u8> = decode_opcodes(&do_always.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(!do_ops.contains(&RETURN));
        assert!(do_ops.contains(&IF_ICMPLT));
        assert_eq!(*do_ops.last().unwrap(), GOTO);
    }

    #[test]
    fn unreachable_for_update_and_do_cond_are_omitted_from_bytecode() {
        let for_code = plan_main("for (int i = 0; i < 10; i++) { break; }");
        let for_ops: Vec<u8> = decode_opcodes(&for_code.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(
            !for_ops.contains(&IINC),
            "unreachable for update emitted IINC"
        );
        // Only the break GOTO exists (no back-edge GOTO).
        assert_eq!(for_ops.iter().filter(|&&op| op == GOTO).count(), 1);

        let do_code = plan_main("boolean cond = true; do { break; } while (cond);");
        let do_ops: Vec<u8> = decode_opcodes(&do_code.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(!do_ops.contains(&IFNE) && !do_ops.contains(&IFEQ));
        assert_eq!(do_ops.iter().filter(|&&op| op == GOTO).count(), 1);
    }

    #[test]
    fn truncate_above_invalidates_cached_frame_locals_across_all_control_exits() {
        let args = VerificationType::Object("[Ljava/lang/String;".into());
        let int = VerificationType::Integer;

        // Asymmetric dynamic `if (c)` wrapping loops, labeled break, and switch break:
        // the `if` exit frame (final frame in each method) must exclude the inner local.
        let expected_c = vec![args.clone(), int.clone()];
        for body in [
            "boolean c = true; if (c) { for (int i = 0; i < 3; i++) {} }",
            "boolean c = true; if (c) { for (int i = 0; ; i++) { if (i > 0) {} break; } }",
            "boolean c = true; if (c) { while (true) { int a = 1; if (a > 0) {} break; } }",
            "boolean c = true; if (c) { do { int a = 1; if (a > 0) {} break; } while (c); }",
            "boolean c = true; if (c) { L: { int a = 1; if (a > 0) {} break L; } }",
        ] {
            let code = plan_main(body);
            let map = stack_map(&code).expect("expected StackMapTable");
            let last = map.frames.last().unwrap();
            assert_eq!(
                map.locals_table[last.locals.0], expected_c,
                "stale inner local leaked into if exit frame for `{body}`"
            );
        }

        let switch_code = plan_main(
            "boolean c = true; int k = 1; if (c) { switch (k) { case 1: int a = 1; if (a > 0) {} break; default: break; } }",
        );
        let switch_map = stack_map(&switch_code).expect("expected StackMapTable");
        let switch_last = switch_map.frames.last().unwrap();
        assert_eq!(
            switch_map.locals_table[switch_last.locals.0],
            vec![args.clone(), int.clone(), int.clone()],
            "stale switch local leaked into if exit frame"
        );

        // `for` and `do` loops whose body terminates on every path via `continue` or `break`
        // with a frame-caching `long` local block first: the `cont` frame must exclude `long`.
        for body in [
            "for (int i = 0; i < 3; i++) { if (i == 0) { long tmp = 1L; if (tmp > 0L) {} continue; } else { break; } }",
            "int i = 0; do { if (i == 0) { long tmp = 1L; if (tmp > 0L) {} continue; } else { break; } } while (i < 3);",
        ] {
            let code = plan_main(body);
            let map = stack_map(&code).expect("expected StackMapTable");
            // Frames in order: loop_head, inner `if (tmp > 0L)` exit, `else { break; }`,
            // `cont` target (just before update/condition), and loop `exit`.
            assert_eq!(map.frames.len(), 5, "unexpected frame count for `{body}`");
            let cont_frame = &map.frames[3];
            assert_eq!(
                map.locals_table[cont_frame.locals.0],
                vec![args.clone(), int.clone()],
                "stale long local leaked into continue frame for `{body}`"
            );
        }
    }

    #[test]
    fn statically_decided_runtime_conditions_keep_prefix_and_frames() {
        for (body, expected_branch, expected_tail_const) in [
            ("if ((1 / 0 == 0) || true) {}", IFEQ, None),
            ("if (((1 / 0 == 0) || true) && false) {}", IFEQ, None),
            ("boolean x = (1 / 0 == 0) && false;", IFNE, Some(ICONST_0)),
            ("boolean x = (1 / 0 == 0) || true;", IFEQ, Some(ICONST_1)),
        ] {
            let lowered = plan_main(body);
            let decoded = decode_opcodes(&lowered.code);
            let ops: Vec<u8> = decoded.iter().map(|&(_, op)| op).collect();
            assert!(ops.contains(&IDIV), "missing runtime division for {body}");
            let (branch_pc, _) = decoded
                .iter()
                .copied()
                .find(|&(_, op)| op == expected_branch)
                .unwrap_or_else(|| panic!("missing expected branch for {body}"));
            let branch_offset = i16::from_be_bytes([
                lowered.code[usize::from(branch_pc) + 1],
                lowered.code[usize::from(branch_pc) + 2],
            ]);
            let target_pc = (i32::from(branch_pc) + i32::from(branch_offset)) as u16;
            let map = stack_map(&lowered).expect("expected StackMapTable for runtime prefix");
            assert_eq!(map.frames.len(), 1, "unexpected frame count for {body}");
            assert_eq!(
                map.frames[0].offset, target_pc,
                "stack-map frame does not match branch target for {body}"
            );
            if let Some(const_op) = expected_tail_const {
                assert!(
                    decoded.contains(&(target_pc, const_op)),
                    "expected constant materialization at target PC for {body}"
                );
            } else {
                assert!(
                    decoded.contains(&(target_pc, RETURN)),
                    "expected branch target to land on return for {body}"
                );
            }
        }
    }

    #[test]
    fn codegen_error_and_class_plan_map_limits_to_njc0001_with_exact_spans() {
        use crate::diagnostic::{DiagnosticCode, ErrorKind};
        use crate::span::Span;

        let span = Span::new(10, 20);
        let stack_diag = super::CodegenError::MaxStackOverflow.into_diagnostic(span);
        assert_eq!(stack_diag.code, DiagnosticCode::CodegenError);
        assert_eq!(stack_diag.kind(), ErrorKind::SyntaxError);
        assert_eq!(stack_diag.span, span);
        assert_eq!(
            stack_diag.message,
            "operand stack depth exceeds 65535 words"
        );

        let source = "public class Overflow { public static void main(String[] args) {} }";
        let tokens = crate::lexer::lex(source).unwrap();
        let program = crate::parser::parse(vec![tokens]).unwrap();
        let analysis = crate::sema::analyze(&program, &["Overflow.java"]).unwrap();
        let mut class_plan = single_plan(&program, &analysis);
        let mut val = 0i32;
        while class_plan.constant_pool.count() < u16::MAX {
            class_plan.constant_pool.integer(val).unwrap();
            val += 1;
        }
        let err = class_plan.into_class().unwrap_err().diagnostic;
        assert_eq!(err.code, DiagnosticCode::CodegenError);
        assert_eq!(err.kind(), ErrorKind::SyntaxError);
        assert_eq!(err.span, program.classes[0].name_span);
        assert_eq!(err.message, "constant pool count exceeds 65535");
    }

    #[test]
    fn lazy_frame_locals_emits_exact_stack_map_frames_for_value_branches_and_if_goto() {
        let args = VerificationType::Object("[Ljava/lang/String;".into());
        let int = VerificationType::Integer;
        let ps = VerificationType::Object("java/io/PrintStream".into());

        let frame_pairs = |body: &str| -> Vec<(Vec<VerificationType>, Vec<VerificationType>)> {
            let code = plan_main(body);
            let map = stack_map(&code).expect("expected StackMapTable");
            map.frames
                .iter()
                .map(|frame| {
                    (
                        map.locals_table[frame.locals.0].clone(),
                        map.stack_table[frame.stack.0].clone(),
                    )
                })
                .collect()
        };

        let two_ints = vec![args.clone(), int.clone(), int.clone()];
        let three_ints = vec![args.clone(), int.clone(), int.clone(), int.clone()];

        // LocalDecl and first-assignment Assign both exclude the uninitialized LHS local.
        for body in [
            "int i0 = 1; int i1 = 2; boolean out = i0 < i1;",
            "int i0 = 1; int i1 = 2; boolean out; out = i0 < i1;",
            "int i0 = 1; int i1 = 2; boolean out = (boolean) (i0 < i1);",
        ] {
            assert_eq!(
                frame_pairs(body),
                vec![
                    (two_ints.clone(), vec![]),
                    (two_ints.clone(), vec![int.clone()]),
                ],
                "unexpected frames for `{body}`"
            );
        }

        // CompoundAssign and asymmetric Binary preserve the live Int operand stack.
        for body in [
            "int i0 = 1; int i1 = 2; boolean flag = true; flag &= i0 < i1;",
            "int i0 = 1; int i1 = 2; boolean p = true; boolean out = p & (i0 < i1);",
        ] {
            assert_eq!(
                frame_pairs(body),
                vec![
                    (three_ints.clone(), vec![int.clone()]),
                    (three_ints.clone(), vec![int.clone(), int.clone()]),
                ],
                "unexpected live-Int frames for `{body}`"
            );
        }

        // Call argument preserves the live PrintStream receiver on the operand stack.
        assert_eq!(
            frame_pairs("int i0 = 1; int i1 = 2; System.out.println(i0 < i1);"),
            vec![
                (two_ints.clone(), vec![ps.clone()]),
                (two_ints.clone(), vec![ps, int.clone()]),
            ]
        );

        // Non-throwing Always in value position emits a single empty-stack fallthrough frame.
        assert_eq!(
            frame_pairs("int i0 = 1; int i1 = 2; boolean out = (i0 < i1) && false;"),
            vec![(two_ints.clone(), vec![])]
        );

        // if/else with straight-line arms records distinct else and exit frames.
        assert_eq!(
            frame_pairs("int i0 = 1; int i1 = 2; int r; if (i0 < i1) { r = 10; } else { r = 20; }",),
            vec![(two_ints.clone(), vec![]), (three_ints, vec![])]
        );

        // Value-position asymmetric Logical and Conditional merge_label frames exclude
        // arm-only assignments (`x`) so verifier joins use `expr_after`.
        let one_int = vec![args, int.clone()];
        assert_eq!(
            frame_pairs("boolean c = true; int x; boolean r = c && (x = 1) > 0;"),
            vec![
                (one_int.clone(), vec![]),
                (one_int.clone(), vec![int.clone()]),
            ]
        );
        assert_eq!(
            frame_pairs("boolean c = true; int x; boolean r = c || (x = 1) < 0;"),
            vec![
                (one_int.clone(), vec![]),
                (two_ints.clone(), vec![]),
                (one_int.clone(), vec![int.clone()]),
            ]
        );
        assert_eq!(
            frame_pairs("boolean c = true; int x; boolean r = c ? (x = 1) > 0 : false;"),
            vec![
                (two_ints.clone(), vec![]),
                (two_ints, vec![int.clone()]),
                (one_int.clone(), vec![]),
                (one_int, vec![int]),
            ]
        );
    }

    #[test]
    fn straight_line_500_locals_and_500_calls_emits_no_stack_map() {
        use std::fmt::Write as _;

        let mut body = String::new();
        for i in 0..500usize {
            match i % 4 {
                0 => writeln!(body, "int v{i} = {i};").unwrap(),
                1 => writeln!(body, "long v{i} = {i}L;").unwrap(),
                2 => writeln!(body, "double v{i} = {i}.5;").unwrap(),
                _ => writeln!(body, "float v{i} = {i}.25f;").unwrap(),
            }
        }
        for i in 0..500usize {
            writeln!(body, "System.out.println(v{i});").unwrap();
        }
        let code = plan_main(&body);
        assert!(stack_map(&code).is_none());
        assert_eq!(code.max_locals, 1 + 125 * (1 + 2 + 2 + 1));
    }

    #[test]
    fn out_of_order_expr_ids_compile_without_stack_map() {
        use crate::ast::{
            Class, ClassMember, ExprArena, ExprKind, LocalDecl, LocalDeclarator, MethodBody,
            MethodDecl, MethodModifiers, Name, Param, PrimitiveType, ReturnTypeSyntax, Stmt,
            StmtKind, Type, TypeBase, TypeSyntax,
        };
        use crate::sema::PrimitiveConstant;
        use crate::span::Span;

        // Allocate statement 2's call expression before statement 1's initializer.
        let mut exprs = ExprArena::default();
        let arg = exprs.alloc(ExprKind::IntLit(0), 1);
        let sys = exprs.alloc(
            ExprKind::Name(Name {
                text: "System".into(),
                span: Span::new(10, 16),
            }),
            1,
        );
        let out = exprs.alloc(
            ExprKind::Select {
                qualifier: sys,
                name: Name {
                    text: "out".into(),
                    span: Span::new(17, 20),
                },
            },
            1,
        );
        let prn = exprs.alloc(
            ExprKind::Select {
                qualifier: out,
                name: Name {
                    text: "println".into(),
                    span: Span::new(21, 28),
                },
            },
            1,
        );
        let call_expr = exprs.alloc(
            ExprKind::Call {
                target: prn,
                args: vec![arg],
            },
            1,
        );
        let init_expr = exprs.alloc(ExprKind::IntLit(1), 1);
        assert!(call_expr.index() < init_expr.index());

        let program = crate::ast::Program {
            classes: vec![Class {
                unit: 0,
                span: Span::new(0, 90),
                is_public: true,
                name: "OutOfOrder".into(),
                name_span: Span::new(0, 10),
                line: 1,
                members: vec![ClassMember::Method(MethodDecl {
                    span: Span::new(0, 80),
                    modifiers: MethodModifiers::public_static(),
                    name: Name {
                        text: "main".into(),
                        span: Span::new(1, 5),
                    },
                    return_type: ReturnTypeSyntax::Void(Span::new(0, 1)),
                    params: vec![Param {
                        span: Span::new(6, 15),
                        is_final: false,
                        name: Name {
                            text: "args".into(),
                            span: Span::new(11, 15),
                        },
                        ty: TypeSyntax {
                            base: TypeBase::Named(Name {
                                text: "String".into(),
                                span: Span::new(6, 12),
                            }),
                            dims: 1,
                            span: Span::new(6, 14),
                        },
                    }],
                    body: MethodBody::Block {
                        is_strictfp: false,
                        stmts: vec![
                            Stmt {
                                span: Span::new(20, 30),
                                line: 2,
                                kind: StmtKind::LocalDecl(LocalDecl {
                                    is_final: false,
                                    ty: TypeSyntax {
                                        base: TypeBase::Primitive(PrimitiveType::Int),
                                        dims: 0,
                                        span: Span::new(20, 23),
                                    },
                                    declarators: vec![LocalDeclarator {
                                        span: Span::new(24, 30),
                                        line: 2,
                                        name: Name {
                                            text: "a".into(),
                                            span: Span::new(24, 25),
                                        },
                                        extra_dims: 0,
                                        init: Some(crate::ast::VarInit::Expr(init_expr)),
                                    }],
                                }),
                            },
                            Stmt {
                                span: Span::new(31, 60),
                                line: 3,
                                kind: StmtKind::Expr(call_expr),
                            },
                        ],
                        close_line: 4,
                    },
                })],
            }],
            exprs,
            array_inits: crate::ast::ArrayInitArena::default(),
        };

        let analysis = crate::sema::analyze(&program, &["OutOfOrder.java"]).unwrap();
        assert_eq!(
            analysis.expr_type(init_expr),
            Type::Primitive(PrimitiveType::Int)
        );
        assert_eq!(
            analysis.expr_primitive_constant(init_expr),
            Some(PrimitiveConstant::Int(1))
        );
        assert_eq!(analysis.call(call_expr).invocation().descriptor(), "(I)V");

        let class_plan = single_plan(&program, &analysis);
        let code = main_code(class_plan);
        assert!(stack_map(&code).is_none());
        assert_eq!(code.max_locals, 2);
        assert_eq!(code.max_stack, 2);
        assert_eq!(code.code.len(), 10);
        assert_eq!(code.code[0], ICONST_1);
        assert_eq!(code.code[1], ISTORE_0 + 1);
        assert_eq!(code.code[2], GETSTATIC);
        assert_eq!(code.code[5], ICONST_0);
        assert_eq!(code.code[6], INVOKEVIRTUAL);
        assert_eq!(code.code[9], RETURN);
    }

    #[test]
    fn statement_updates_omit_dup_and_value_postfix_long_uses_dup2_with_exact_max_stack() {
        let stmt_body = "\
            int i = 1; i = 2; i += 3; i *= 2; i++; ++i;
            byte b = 1; b = 2; b += 3; b *= 2; b++; ++b;
            long l = 1L; l = 2L; l += 3L; l *= 2L; l++; ++l;
            double d = 1.0; d = 2.0; d += 1.0; d *= 1.0; d++; ++d;";
        let stmt_code = plan_main(stmt_body);
        let stmt_ops: Vec<u8> = decode_opcodes(&stmt_code.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(
            !stmt_ops.contains(&DUP) && !stmt_ops.contains(&DUP2),
            "statement-position Assign/CompoundAssign/Update emitted DUP/DUP2: {stmt_ops:x?}"
        );

        let postfix_long = plan_main("long l = 1L; long r = 1L + (l++);");
        let postfix_ops: Vec<u8> = decode_opcodes(&postfix_long.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(
            postfix_ops.contains(&DUP2),
            "missing DUP2 in {postfix_ops:x?}"
        );
        assert_eq!(postfix_long.max_stack, 8);
    }

    #[test]
    fn ternary_short_circuit_folding_and_then_can_fallthrough_emit_exact_bytecode() {
        let folded = plan_main("int x = true ? 1 : 1 / 0;");
        let folded_ops: Vec<u8> = decode_opcodes(&folded.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(folded_ops.contains(&ICONST_1));
        assert!(!folded_ops.contains(&IDIV));
        assert!(stack_map(&folded).is_none());

        let abrupt = plan_main("int x = true ? 1 / 0 : 2;");
        let abrupt_ops: Vec<u8> = decode_opcodes(&abrupt.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(abrupt_ops.contains(&IDIV));

        for (body, expected_cmp_op) in [
            (
                "boolean c = true; int x = 1, y = 2; if (c ? false : x < y) { x = 1; }",
                IF_ICMPGE,
            ),
            (
                "boolean c = true; int x = 1, y = 2; if (!(c ? true : x < y)) { x = 1; }",
                IF_ICMPLT,
            ),
        ] {
            let code = plan_main(body);
            let decoded = decode_opcodes(&code.code);
            let gotos: Vec<(u16, u8)> = decoded
                .iter()
                .copied()
                .filter(|&(_, op)| op == GOTO || op == GOTO_W)
                .collect();
            assert_eq!(gotos.len(), 1, "expected exactly one GOTO for {body}");
            let (goto_pc, goto_op) = gotos[0];
            assert_eq!(goto_op, GOTO);
            let goto_offset = i16::from_be_bytes([
                code.code[usize::from(goto_pc) + 1],
                code.code[usize::from(goto_pc) + 2],
            ]);
            let end_pc = (i32::from(goto_pc) + i32::from(goto_offset)) as u16;
            assert!(decoded.contains(&(end_pc, RETURN)));
            assert!(
                decoded.iter().any(|&(_, op)| op == expected_cmp_op),
                "missing expected comparison branch for {body}"
            );
            let map = stack_map(&code).expect("expected StackMapTable");
            assert_eq!(map.frames.len(), 2, "expected 2 frames for {body}");
            assert_eq!(map.frames[1].offset, end_pc);
        }
    }

    #[test]
    fn reference_bytecode_null_stack_frames_and_null_branches() {
        use super::instruction::{IF_ACMPEQ, IF_ACMPNE, IFNONNULL, IFNULL};

        // Live-null across branch and dynamic `c ? null : null` emit exact VerificationType::Null frames.
        for (src, expected_stacks) in [
            (
                "public class X { static void take(String s, int n) {} public static void main(String[] args) { boolean c = args == null; take(null, c ? 1 : 2); } }",
                vec![
                    vec![],
                    vec![VerificationType::Integer],
                    vec![VerificationType::Null],
                    vec![VerificationType::Null, VerificationType::Integer],
                ],
            ),
            (
                "public class X { static void take(String s) {} public static void main(String[] args) { boolean c = args == null; take(c ? null : null); } }",
                vec![
                    vec![],
                    vec![VerificationType::Integer],
                    vec![],
                    vec![VerificationType::Null],
                ],
            ),
            (
                "public class X { static void take(String s, int n) {} public static void main(String[] args) { boolean c = args == null; take(c ? \"a\" : null, c ? 1 : 2); } }",
                vec![
                    vec![],
                    vec![VerificationType::Integer],
                    vec![],
                    vec![VerificationType::Object("java/lang/String".into())],
                    vec![VerificationType::Object("java/lang/String".into())],
                    vec![
                        VerificationType::Object("java/lang/String".into()),
                        VerificationType::Integer,
                    ],
                ],
            ),
        ] {
            let code = plan_source(src);
            let map = stack_map(&code).expect("expected StackMapTable");
            let stacks: Vec<Vec<VerificationType>> = map
                .frames
                .iter()
                .map(|f| map.stack_table[f.stack.0].clone())
                .collect();
            assert_eq!(stacks, expected_stacks, "unexpected stacks for `{src}`");
        }

        // Left-null and parenthesized-null lower to IFNULL/IFNONNULL without IF_ACMP*,
        // and negated reference comparisons lower with jump_when == true polarity.
        let left_paren_null = plan_main(
            "Object r = args; if (null == r) { r = \"a\"; } if ((null) != r) { r = \"b\"; } if (r == (null)) { r = \"c\"; }",
        );
        let lp_ops: Vec<u8> = decode_opcodes(&left_paren_null.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(lp_ops.contains(&IFNULL) && lp_ops.contains(&IFNONNULL));
        assert!(!lp_ops.contains(&IF_ACMPEQ) && !lp_ops.contains(&IF_ACMPNE));

        let jump_true = plan_main(
            "Object r = args; Object s = \"a\"; if (!(r == s)) { r = \"1\"; } if (!(r != s)) { r = \"2\"; } if (!(r == null)) { r = \"3\"; } if (!(r != null)) { r = \"4\"; } if (!(null == r)) { r = \"5\"; } if (!(null != r)) { r = \"6\"; }",
        );
        let jt_branches: Vec<u8> = decode_instructions_with_pc(&jump_true.code)
            .unwrap()
            .into_iter()
            .filter_map(|(_, insn)| match insn {
                DecodedInsn::Branch16 { op, .. } => Some(op),
                _ => None,
            })
            .collect();
        assert_eq!(
            jt_branches,
            vec![IF_ACMPEQ, IF_ACMPNE, IFNULL, IFNONNULL, IFNULL, IFNONNULL]
        );
    }

    #[test]
    fn print_stream_descriptors_and_string_constant_value_emission() {
        use crate::classfile::ConstantValueEntry;
        use crate::java_string::JavaString;

        let src = "\
public class X {
    static final String C_LIT = \"ok\";
    static final String C_COND = true ? \"ok\" : 1 / 0 == 0 ? \"a\" : \"b\";
    static final boolean C_STR_EQ = \"a\" == \"a\";
    static final boolean C_STR_NE = \"a\" != \"b\";
    static final Object NC_OBJ = \"a\";
    static final String NC_NULL = null;
    static final String NC_COND_NULL = true ? \"a\" : null;
    static final String NC_PAREN_ABRUPT = true ? \"ok\" : (1 / 0 == 0 ? \"a\" : \"b\");
    static final String NC_SELF_CYCLE = true ? \"ok\" : X.NC_SELF_CYCLE;
    static String getStr() { return \"g\"; }
    public static void main(String[] args) {
        String s = \"s\";
        Object o = s;
        boolean c = args == null;
        System.out.println(\"a\");
        System.out.print(\"a\");
        System.out.println(s);
        System.out.print(s);
        System.out.println(getStr());
        System.out.print(c ? \"a\" : null);
        System.out.print(c ? null : \"a\");
        System.out.println(o);
        System.out.println(c ? o : \"a\");
        System.out.println(args);
        System.out.print(o);
        System.out.print(args);
        System.out.println();
    }
}
";
        let tokens = crate::lexer::lex(src).unwrap();
        let program = crate::parser::parse(vec![tokens]).unwrap();
        let analysis = crate::sema::analyze(&program, &["X.java"]).unwrap();

        // Check resolved PrintStream descriptors for every call in main in exact order.
        let mut descriptors = Vec::new();
        for member in &program.classes[0].members {
            if let crate::ast::ClassMember::Method(m) = member
                && m.name.text == "main"
                && let crate::ast::MethodBody::Block { stmts, .. } = &m.body
            {
                for stmt in stmts {
                    if let crate::ast::StmtKind::Expr(expr) = stmt.kind {
                        let inv = analysis.call(expr).invocation();
                        descriptors.push((inv.member().to_owned(), inv.descriptor().to_owned()));
                    }
                }
            }
        }
        assert_eq!(
            descriptors,
            vec![
                ("println".into(), "(Ljava/lang/String;)V".into()),
                ("print".into(), "(Ljava/lang/String;)V".into()),
                ("println".into(), "(Ljava/lang/String;)V".into()),
                ("print".into(), "(Ljava/lang/String;)V".into()),
                ("println".into(), "(Ljava/lang/String;)V".into()),
                ("print".into(), "(Ljava/lang/String;)V".into()),
                ("print".into(), "(Ljava/lang/String;)V".into()),
                ("println".into(), "(Ljava/lang/Object;)V".into()),
                ("println".into(), "(Ljava/lang/Object;)V".into()),
                ("println".into(), "(Ljava/lang/Object;)V".into()),
                ("print".into(), "(Ljava/lang/Object;)V".into()),
                ("print".into(), "(Ljava/lang/Object;)V".into()),
                ("println".into(), "()V".into()),
            ]
        );

        let class_plan = single_plan(&program, &analysis);
        let const_value = |name: &str| {
            class_plan
                .class_file
                .fields
                .iter()
                .find(|f| f.name == name)
                .unwrap()
                .attributes
                .iter()
                .find_map(|a| match a {
                    Attribute::ConstantValue(entry) => Some(entry),
                    _ => None,
                })
        };
        assert!(matches!(
            const_value("C_LIT"),
            Some(ConstantValueEntry::String(s)) if *s == JavaString::from("ok")
        ));
        assert!(matches!(
            const_value("C_COND"),
            Some(ConstantValueEntry::String(s)) if *s == JavaString::from("ok")
        ));
        assert!(matches!(
            const_value("C_STR_EQ"),
            Some(ConstantValueEntry::Integer(1))
        ));
        assert!(matches!(
            const_value("C_STR_NE"),
            Some(ConstantValueEntry::Integer(1))
        ));
        assert!(const_value("NC_OBJ").is_none());
        assert!(const_value("NC_NULL").is_none());
        assert!(const_value("NC_COND_NULL").is_none());
        assert!(const_value("NC_PAREN_ABRUPT").is_none());
        assert!(const_value("NC_SELF_CYCLE").is_none());

        // Class with only ConstantValue and uninitialized reference fields omits <clinit>.
        let no_clinit_src = "public class NoClinit { static final String K = \"hi\"; static String s; static Object o; }";
        let t2 = crate::lexer::lex(no_clinit_src).unwrap();
        let u2 = crate::parser::parse(vec![t2]).unwrap();
        let a2 = crate::sema::analyze(&u2, &["NoClinit.java"]).unwrap();
        let p2 = single_plan(&u2, &a2);
        assert!(p2.class_file.methods.iter().all(|m| m.name != "<clinit>"));
    }

    #[test]
    fn concat_invokedynamic_bsm_dedup_escaping_spills_erasure_and_chunking() {
        use std::fmt::Write as _;

        use super::instruction::INVOKEDYNAMIC;
        use super::lowering::concat_operand_spec;
        use super::stack::StackValue;
        use std::num::NonZeroU8;

        use crate::ast::{ArrayElement, ClassType, PrimitiveType, Type};
        use crate::classfile::{BootstrapArg, ConstantValueEntry, Cursor, DecodedPool};
        use crate::java_string::JavaString;

        // Decoder rejects non-zero invokedynamic trailing bytes in either position.
        for bad_indy in [
            vec![INVOKEDYNAMIC, 0x00, 0x05, 0x00, 0x01],
            vec![INVOKEDYNAMIC, 0x00, 0x05, 0x01, 0x00],
        ] {
            assert!(
                decode_instructions_with_pc(&bad_indy)
                    .unwrap_err()
                    .contains("non-zero invokedynamic trailing bytes")
            );
        }

        for converted in [
            Type::object(),
            Type::string(),
            Type::serializable(),
            Type::cloneable_serializable(),
            Type::Class(ClassType::Source(
                crate::ast::ClassTable::default().declare("C").unwrap(),
            )),
            Type::array(ArrayElement::Class(ClassType::String), NonZeroU8::MIN),
            Type::array(ArrayElement::Primitive(PrimitiveType::Char), NonZeroU8::MIN),
        ] {
            assert_eq!(
                concat_operand_spec(converted),
                (
                    "Ljava/lang/String;",
                    StackValue::Class(ClassType::String),
                    1,
                )
            );
        }
        assert_eq!(
            concat_operand_spec(Type::Null),
            (
                "Ljava/lang/Object;",
                StackValue::Class(ClassType::Object),
                1,
            )
        );

        let field_cv = |cp: &ClassPlan, name: &str| -> Option<ConstantValueEntry> {
            cp.class_file
                .fields
                .iter()
                .find(|f| f.name == name)
                .unwrap()
                .attributes
                .iter()
                .find_map(|a| match a {
                    Attribute::ConstantValue(entry) => Some(entry.clone()),
                    _ => None,
                })
        };

        // Class with only compile-time constant concatenation omits BootstrapMethods
        // completely while emitting ConstantValue on static final constant fields
        // (including folded string-concatenation subtrees paired with unevaluated abrupt operands).
        let no_bsm = plan_class(
            "public class X { static final String S = \"\" + 'A' + 1.0f + true; static final String C = true ? \"ok\" : \"\" + 1 / 0; static final String CPL = true ? \"ok\" : (\"a\" + \"b\") + 1 / 0; static final String CPR = true ? \"ok\" : 1 / 0 + (\"a\" + \"b\"); public static void main(String[] args) { System.out.println(S); System.out.println(C); System.out.println(CPL); System.out.println(CPR); } }",
        );
        assert!(
            no_bsm
                .class_file
                .attributes
                .iter()
                .all(|a| !matches!(a, Attribute::BootstrapMethods(_)))
        );
        assert!(matches!(
            field_cv(&no_bsm, "S"),
            Some(ConstantValueEntry::String(ref s)) if *s == JavaString::from("A1.0true")
        ));
        for name in ["C", "CPL", "CPR"] {
            assert!(matches!(
                field_cv(&no_bsm, name),
                Some(ConstantValueEntry::String(ref s)) if *s == JavaString::from("ok")
            ));
        }

        // Non-constant static final String initializers omit ConstantValue
        // (including folded string-concatenation subtrees paired with null in either order).
        let cv_plan = plan_class(
            "public class X { static final String N1 = \"a\" + null; static final String N2 = true ? \"ok\" : (\"\" + 1 / 0); static final String NPL = true ? \"ok\" : (\"a\" + \"b\") + null; static final String NPR = true ? \"ok\" : null + (\"a\" + \"b\"); public static void main(String[] args) { System.out.println(N1); System.out.println(N2); System.out.println(NPL); System.out.println(NPR); } }",
        );
        for name in ["N1", "N2", "NPL", "NPR"] {
            assert!(field_cv(&cv_plan, name).is_none());
        }

        // Identical runtime concatenations deduplicate BootstrapMethods and InvokeDynamic
        // entries across methods, whatever the static types of the operands were.
        let dedup_plan = plan_class(
            "public class X { static String f(Object a, Object o) { return \"\" + a + o + null; } public static void main(String[] args) { Object o = args; String r1 = \"\" + args + o + null; String r2 = \"p\" + '\\u0001' + o + '\\u0002'; System.out.println(r1); System.out.println(r2); } }",
        );
        let bsm = dedup_plan
            .class_file
            .attributes
            .iter()
            .find_map(|a| match a {
                Attribute::BootstrapMethods(m) => Some(m),
                _ => None,
            })
            .expect("expected BootstrapMethods");
        assert_eq!(bsm.len(), 2);
        assert_eq!(
            bsm[0].arguments,
            vec![BootstrapArg::String(JavaString::from_units(vec![
                0x0001, 0x0001, 0x0001,
            ]))]
        );
        // Entry 1 escapes \u0001 and \u0002 via \u0002 static arguments.
        assert_eq!(
            bsm[1].arguments,
            vec![
                BootstrapArg::String(JavaString::from_units(vec![0x0002, 0x0001, 0x0002])),
                BootstrapArg::String(JavaString::from_units(vec![b'p' as u16, 0x0001])),
                BootstrapArg::String(JavaString::from_units(vec![0x0002])),
            ]
        );
        let method_indys = |cp: &ClassPlan, name: &str| -> Vec<u16> {
            let code = cp
                .class_file
                .methods
                .iter()
                .find(|m| m.name == name)
                .unwrap()
                .attributes
                .iter()
                .find_map(|a| match a {
                    Attribute::Code(c) => Some(c),
                    _ => None,
                })
                .unwrap();
            decode_instructions_with_pc(&code.code)
                .unwrap()
                .into_iter()
                .filter_map(|(_, insn)| match insn {
                    DecodedInsn::InvokeDynamic(idx) => Some(idx),
                    _ => None,
                })
                .collect()
        };
        let f_indys = method_indys(&dedup_plan, "f");
        let main_indys = method_indys(&dedup_plan, "main");
        assert_eq!(f_indys.len(), 1);
        assert_eq!(main_indys.len(), 2);
        assert_eq!(
            f_indys[0], main_indys[0],
            "args concat in main must reuse the exact InvokeDynamic entry for (String, String, Object)String"
        );
        // Every reference operand arrives as a String; only `null` stays an Object.
        let dedup_bytes = dedup_plan.into_class().unwrap().bytes;
        let mut c = Cursor::new(&dedup_bytes);
        assert_eq!(c.u32(), 0xCAFEBABE);
        let _ = c.take(4);
        let pool = DecodedPool::parse(&mut c);
        assert!(pool.contains_utf8(
            b"(Ljava/lang/String;Ljava/lang/String;Ljava/lang/Object;)Ljava/lang/String;"
        ));

        // Exact 65,535-byte constant + x emits 1 invokedynamic with recipe "\u0002\u0001".
        let a65535 = "a".repeat(65_535);
        let exact65k_src = format!(
            "public class X {{ static final String A = \"{a65535}\"; public static void main(String[] args) {{ String x = \"z\"; String r = A + x; System.out.println(r); }} }}"
        );
        let exact65k_plan = plan_class(&exact65k_src);
        let exact_bsm = exact65k_plan
            .class_file
            .attributes
            .iter()
            .find_map(|a| match a {
                Attribute::BootstrapMethods(m) => Some(m.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(exact_bsm.len(), 1);
        assert_eq!(
            exact_bsm[0].arguments[0],
            BootstrapArg::String(JavaString::from_units(vec![0x0002, 0x0001]))
        );
        let exact_indys: Vec<u16> = decode_instructions_with_pc(&main_code(exact65k_plan).code)
            .unwrap()
            .into_iter()
            .filter_map(|(_, insn)| match insn {
                DecodedInsn::InvokeDynamic(idx) => Some(idx),
                _ => None,
            })
            .collect();
        assert_eq!(exact_indys.len(), 1);

        // Multi-piece oversized recipe spill: a40k + x + b40k fits in 1 invokedynamic.
        let a40k = "a".repeat(40_000);
        let b40k = "b".repeat(40_000);
        let spill_src = format!(
            "public class X {{ static final String A = \"{a40k}\"; static final String B = \"{b40k}\"; public static void main(String[] args) {{ String x = \"z\"; String r = A + x + B; System.out.println(r); }} }}"
        );
        let spill_code = plan_source(&spill_src);
        assert_eq!(
            decode_opcodes(&spill_code.code)
                .into_iter()
                .filter(|&(_, op)| op == INVOKEDYNAMIC)
                .count(),
            1
        );

        // Three right-associated 65,534-byte constant pieces before x fill the
        // recipe to 65,535 bytes and flush a zero-arg chunk before the third piece.
        let a65534 = "a".repeat(65_534);
        let b65534 = "b".repeat(65_534);
        let c65534 = "c".repeat(65_534);
        let triple_src = format!(
            "public class X {{ static final String A = \"{a65534}\"; static final String B = \"{b65534}\"; static final String C = \"{c65534}\"; public static void main(String[] args) {{ String x = \"z\"; String r = A + (B + (C + x)); System.out.println(r); }} }}"
        );
        let triple_plan = plan_class(&triple_src);
        let triple_bsm_counts: Vec<usize> = triple_plan
            .class_file
            .attributes
            .iter()
            .find_map(|a| match a {
                Attribute::BootstrapMethods(m) => {
                    Some(m.iter().map(|entry| entry.arguments.len()).collect())
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(triple_bsm_counts, vec![2, 2]);
        let triple_indys = method_indys(&triple_plan, "main");
        assert_eq!(triple_indys.len(), 2);
        let triple_bytes = triple_plan.into_class().unwrap().bytes;
        let mut tc = Cursor::new(&triple_bytes);
        let _ = tc.take(8);
        let tpool = DecodedPool::parse(&mut tc);
        let indy_desc = |pool: &DecodedPool, idx: u16| -> String {
            let crate::classfile::DecodedEntry::InvokeDynamic(_, nat) = *pool.get(idx) else {
                panic!("expected InvokeDynamic at {idx}");
            };
            let crate::classfile::DecodedEntry::NameAndType(_, desc) = *pool.get(nat) else {
                panic!("expected NameAndType at {nat}");
            };
            pool.utf8(desc).to_string()
        };
        assert_eq!(indy_desc(&tpool, triple_indys[0]), "()Ljava/lang/String;");
        assert_eq!(
            indy_desc(&tpool, triple_indys[1]),
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"
        );

        // 202 right-associated 40,000-byte constant pieces before x flush a valid zero-arg ()Ljava/lang/String; chunk.
        let mut nested = String::from("x");
        for _ in 0..202 {
            nested = format!("C + ({nested})");
        }
        let zero_arg_src = format!(
            "public class X {{ static final String C = \"{a40k}\"; public static void main(String[] args) {{ String x = \"z\"; String r = {nested}; System.out.println(r); }} }}"
        );
        let zero_arg_plan = plan_class(&zero_arg_src);
        let zero_bsm = zero_arg_plan
            .class_file
            .attributes
            .iter()
            .find_map(|a| match a {
                Attribute::BootstrapMethods(m) => Some(m.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(zero_bsm.len(), 2);
        assert_eq!(zero_bsm[0].arguments.len(), 201);
        assert_eq!(zero_bsm[1].arguments.len(), 2);
        let zero_bytes = zero_arg_plan.into_class().unwrap().bytes;
        let mut zc = Cursor::new(&zero_bytes);
        let _ = zc.take(8);
        let zpool = DecodedPool::parse(&mut zc);
        assert!(zpool.contains_utf8(b"()Ljava/lang/String;"));
        assert!(zpool.contains_utf8(b"(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"));

        // Exact chunking boundaries: 200 vs 201 int, 100 vs 101 long, 1 int + 99/100 long, and 201 \u0001 pieces.
        let count_indys = |body: &str| {
            decode_opcodes(&plan_main(body).code)
                .into_iter()
                .filter(|&(_, op)| op == INVOKEDYNAMIC)
                .count()
        };
        let make_chain = |decl: &str, prefix: &str, var: &str, n: usize| {
            let mut s = format!("{decl} String r = {prefix}");
            for _ in 0..n {
                let _ = write!(s, " + {var}");
            }
            s.push(';');
            s
        };
        assert_eq!(count_indys(&make_chain("int a = 1;", "\"\"", "a", 200)), 1);
        assert_eq!(count_indys(&make_chain("int a = 1;", "\"\"", "a", 201)), 2);
        assert_eq!(
            count_indys(&make_chain("long l = 1L;", "\"\"", "l", 100)),
            1
        );
        assert_eq!(
            count_indys(&make_chain("long l = 1L;", "\"\"", "l", 101)),
            2
        );
        assert_eq!(
            count_indys(&make_chain("int i = 1; long l = 1L;", "\"\" + i", "l", 99)),
            1
        );
        assert_eq!(
            count_indys(&make_chain("int i = 1; long l = 1L;", "\"\" + i", "l", 100)),
            2
        );

        let mut bsm_cap = String::from("String x = \"a\"; String r = \"\\u0001\"");
        for _ in 0..200 {
            bsm_cap.push_str(" + x + \"\\u0001\"");
        }
        bsm_cap.push(';');
        assert_eq!(count_indys(&bsm_cap), 2);
    }

    #[test]
    fn string_switch_frames_tableswitch_lookupswitch_empty_and_wide_slot() {
        use std::fmt::Write as _;

        use super::instruction::{ALOAD, ASTORE, INVOKESTATIC};
        use crate::classfile::{Cursor, DecodedFrame, DecodedPool, decode_stack_map};

        // Dense single-char keys use TABLESWITCH; preceding long/double and an
        // unassigned outer local emit exact APPEND(1) / CHOP(1) without Top or Full.
        let dense_src = "public class X { static void run(long l, double d, String s) { int unassigned; switch (s) { case \"a\": System.out.println(1); break; case \"b\": System.out.println(2); break; case \"c\": System.out.println(3); break; default: System.out.println(0); } } }";
        let dense_plan = plan_class(dense_src);
        let dense_code = dense_plan
            .class_file
            .methods
            .iter()
            .find(|m| m.name == "run")
            .unwrap()
            .attributes
            .iter()
            .find_map(|a| match a {
                Attribute::Code(c) => Some(c.code.clone()),
                _ => None,
            })
            .unwrap();
        let dense_ops: Vec<u8> = decode_opcodes(&dense_code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(dense_ops.contains(&TABLESWITCH));
        assert!(!dense_ops.contains(&LOOKUPSWITCH));
        // run(long l [0..2], double d [2..4], String s [4]) allocates tmp_slot at physical slot 5.
        let dense_decoded = decode_instructions_with_pc(&dense_code).unwrap();
        assert!(
            dense_decoded.iter().any(|&(pc, ref insn)| {
                matches!(insn, DecodedInsn::Other(op) if *op == ASTORE)
                    && dense_code[usize::from(pc) + 1] == 5
            }),
            "expected ASTORE 5 for tmp_slot in run(long, double, String)"
        );
        assert!(
            dense_decoded.iter().any(|&(pc, ref insn)| {
                matches!(insn, DecodedInsn::Other(op) if *op == ALOAD)
                    && dense_code[usize::from(pc) + 1] == 5
            }),
            "expected ALOAD 5 for tmp_slot in run(long, double, String)"
        );

        // Decode serialized StackMapTable to verify exact APPEND(1) / CHOP(1) without FULL_FRAME or Top padding.
        let dense_bytes = dense_plan.into_class().unwrap().bytes;
        let mut c = Cursor::new(&dense_bytes);
        let _ = c.take(8);
        let pool = DecodedPool::parse(&mut c);
        let _ = c.take(10); // access, this, super, interfaces, fields
        let method_count = usize::from(c.u16());
        let mut smt_frames = None;
        for _ in 0..method_count {
            let _ = c.u16();
            let name = pool.utf8(c.u16()).to_string();
            let _ = c.u16();
            let attr_count = usize::from(c.u16());
            for _ in 0..attr_count {
                let aname = pool.utf8(c.u16()).to_string();
                let alen = c.u32() as usize;
                let abytes = c.take(alen);
                if name == "run" && aname == "Code" {
                    let mut cc = Cursor::new(abytes);
                    let _ = cc.take(4);
                    let clen = cc.u32() as usize;
                    let _ = cc.take(clen);
                    let _ = cc.u16();
                    let sub_count = usize::from(cc.u16());
                    for _ in 0..sub_count {
                        let sname = pool.utf8(cc.u16()).to_string();
                        let slen = cc.u32() as usize;
                        let sbytes = cc.take(slen);
                        if sname == "StackMapTable" {
                            smt_frames = Some(decode_stack_map(sbytes, &pool));
                        }
                    }
                }
            }
        }
        let frames = smt_frames.expect("expected StackMapTable for String switch");
        assert!(
            frames.iter().any(|f| matches!(
                f,
                DecodedFrame::Append(_, added)
                    if added == &vec![VerificationType::Object("java/lang/String".into())]
            )),
            "expected APPEND(1, String) dispatch frame, got {frames:?}"
        );
        assert!(
            frames.iter().any(|f| matches!(f, DecodedFrame::Chop(_, 1))),
            "expected CHOP(1) group entry frame, got {frames:?}"
        );
        assert!(
            frames
                .iter()
                .all(|f| !matches!(f, DecodedFrame::Full(_, _, _))),
            "unexpected FULL_FRAME in String switch: {frames:?}"
        );

        // Sparse String keys select LOOKUPSWITCH.
        let sparse_code = plan_main(
            "String s = \"x\"; switch (s) { case \"alpha\": break; case \"omega\": break; }",
        );
        let sparse_ops: Vec<u8> = decode_opcodes(&sparse_code.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(sparse_ops.contains(&LOOKUPSWITCH));
        assert!(!sparse_ops.contains(&TABLESWITCH));

        // Empty and default-only String switches emit Objects.requireNonNull (INVOKESTATIC) with zero frames.
        for empty_body in [
            "String s = \"a\"; switch (s) {}",
            "String s = \"a\"; switch (s) { default: System.out.println(1); }",
        ] {
            let src = format!(
                "public class X {{ public static void main(String[] args) {{ {empty_body} }} }}"
            );
            let p = plan_class(&src);
            let code = p
                .class_file
                .methods
                .iter()
                .find(|m| m.name == "main")
                .unwrap()
                .attributes
                .iter()
                .find_map(|a| match a {
                    Attribute::Code(c) => Some(c),
                    _ => None,
                })
                .unwrap();
            let ops: Vec<u8> = decode_opcodes(&code.code)
                .into_iter()
                .map(|(_, op)| op)
                .collect();
            assert!(
                ops.contains(&INVOKESTATIC),
                "missing requireNonNull for `{empty_body}`"
            );
            assert!(!ops.contains(&TABLESWITCH) && !ops.contains(&LOOKUPSWITCH));
            assert!(
                stack_map(code).is_none(),
                "unexpected StackMapTable for `{empty_body}`"
            );
            let bytes = p.into_class().unwrap().bytes;
            let mut cur = Cursor::new(&bytes);
            let _ = cur.take(8);
            let pool = DecodedPool::parse(&mut cur);
            assert!(pool.contains_utf8(b"java/util/Objects"));
            assert!(pool.contains_utf8(b"requireNonNull"));
        }

        // PrimitiveConstant::Char(0) preserves the zero-comparison branch peephole (IFNE without IF_ICMPNE).
        let nul_cmp_code = plan_main("char c = 'a'; if (c == '\\0') { System.out.println(1); }");
        let nul_ops: Vec<u8> = decode_opcodes(&nul_cmp_code.code)
            .into_iter()
            .map(|(_, op)| op)
            .collect();
        assert!(nul_ops.contains(&IFNE));
        assert!(!nul_ops.contains(&IF_ICMPNE));

        // tmp_slot >= 256 uses WIDE ASTORE and WIDE ALOAD (s occupies narrow slot 1;
        // 130 longs occupy slots 2..=261, placing tmp_slot at exact slot 262).
        let mut wide_body = String::from("String s = \"a\";\n");
        for i in 0..130 {
            let _ = writeln!(wide_body, "long l{i} = {i}L;");
        }
        wide_body.push_str("switch (s) { case \"a\": System.out.println(l0); break; }");
        let wide_code = plan_main(&wide_body);
        let wide_decoded = decode_instructions_with_pc(&wide_code.code).unwrap();
        assert!(wide_decoded.iter().any(|(_, insn)| matches!(
            insn,
            DecodedInsn::Wide { op, slot: 262 } if *op == ASTORE
        )));
        assert!(wide_decoded.iter().any(|(_, insn)| matches!(
            insn,
            DecodedInsn::Wide { op, slot: 262 } if *op == ALOAD
        )));
    }
}
