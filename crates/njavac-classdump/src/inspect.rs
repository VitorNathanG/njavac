use std::error::Error;
use std::fmt;

/// A structured, independent view of the class-file surfaces used by boundary
/// fuzzing. Constant-pool slots are indexed exactly as they are in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassInspection {
    pub minor_version: u16,
    pub major_version: u16,
    pub constant_pool: Vec<ConstantPoolSlot>,
    pub methods: Vec<MethodInspection>,
}

/// One physical constant-pool slot. Slot zero is `Reserved`; a `Long` or
/// `Double` entry is followed by a `Phantom` slot owned by that entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConstantPoolSlot {
    Reserved,
    Entry(ConstantPoolEntry),
    Phantom { owner_index: u16 },
}

/// One typed `cp_info` entry. Index fields are retained as encoded rather than
/// resolved so pool order and physical references remain directly inspectable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConstantPoolEntry {
    Utf8(Utf8Entry),
    Integer(i32),
    Float {
        bits: u32,
    },
    Long(i64),
    Double {
        bits: u64,
    },
    Class {
        name_index: u16,
    },
    String {
        string_index: u16,
    },
    Fieldref {
        class_index: u16,
        name_and_type_index: u16,
    },
    Methodref {
        class_index: u16,
        name_and_type_index: u16,
    },
    InterfaceMethodref {
        class_index: u16,
        name_and_type_index: u16,
    },
    NameAndType {
        name_index: u16,
        descriptor_index: u16,
    },
    MethodHandle {
        reference_kind: u8,
        reference_index: u16,
    },
    MethodType {
        descriptor_index: u16,
    },
    Dynamic {
        bootstrap_method_attr_index: u16,
        name_and_type_index: u16,
    },
    InvokeDynamic {
        bootstrap_method_attr_index: u16,
        name_and_type_index: u16,
    },
    Module {
        name_index: u16,
    },
    Package {
        name_index: u16,
    },
}

/// A raw `CONSTANT_Utf8` payload. No standard or modified UTF-8 decoding is
/// applied, so the encoded-length boundary is observable without normalization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Utf8Entry {
    pub encoded_length: u16,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MethodInspection {
    pub access_flags: u16,
    pub name_index: u16,
    pub descriptor_index: u16,
    pub code: Option<CodeInspection>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeInspection {
    pub max_stack: u16,
    pub max_locals: u16,
    pub code_length: u32,
    pub instructions: Vec<InstructionRecord>,
    pub lines: Vec<LineRecord>,
    pub stack_map_frames: Vec<StackMapFrameRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstructionRecord {
    pub pc: u32,
    pub opcode: u8,
    pub mnemonic: &'static str,
    pub encoded_length: u32,
    pub operands: InstructionOperands,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperandWidth {
    Implicit,
    U8,
    U16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstructionOperands {
    None,
    ImmediateI8(i8),
    ImmediateI16(i16),
    ConstantPoolIndex {
        index: u16,
        width: OperandWidth,
    },
    LocalIndex {
        index: u16,
        width: OperandWidth,
    },
    Iinc {
        index: u16,
        increment: i16,
        width: OperandWidth,
    },
    Branch {
        relative_offset: i32,
        target: u32,
    },
    MemberReferenceIndex(u16),
    WideLocal {
        modified_opcode: u8,
        modified_mnemonic: &'static str,
        index: u16,
    },
    WideIinc {
        index: u16,
        increment: i16,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRecord {
    pub start_pc: u16,
    pub line_number: u16,
}

/// The physical stack-map frame family selected by the encoded `frame_type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackMapFrameKind {
    Same,
    SameLocalsOneStackItem,
    SameLocalsOneStackItemExtended,
    Chop { removed_locals: u8 },
    SameExtended,
    Append { added_locals: u8 },
    Full,
}

/// One encoded stack-map frame. `absolute_offset` is reconstructed using the
/// JVMS inter-frame `+1` rule. `locals` and `stack` are the entries physically
/// present in this frame; append frames therefore contain only appended locals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackMapFrameRecord {
    pub frame_type: u8,
    pub kind: StackMapFrameKind,
    pub offset_delta: u16,
    pub absolute_offset: u32,
    pub locals: Vec<VerificationType>,
    pub stack: Vec<VerificationType>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerificationType {
    Top,
    Integer,
    Float,
    Double,
    Long,
    Null,
    UninitializedThis,
    Object { cpool_index: u16 },
    Uninitialized { offset: u16 },
}

/// A strict inspection failure. Callers that need best-effort reporting can use
/// this as their signal to retain raw bytes or fall back to a byte-level view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectionError {
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for InspectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at file offset {}", self.message, self.offset)
    }
}

impl Error for InspectionError {}

/// Strictly inspect a class file without using compiler writer types or opcode
/// definitions. Unknown attributes remain safely bounded raw payloads; unknown
/// or truncated bytecode is an error because recovering could desynchronize PCs.
pub fn inspect(bytes: &[u8]) -> Result<ClassInspection, InspectionError> {
    Inspector::new(bytes).parse()
}

struct Inspector<'a> {
    reader: Cursor<'a>,
    constant_pool: Vec<ConstantPoolSlot>,
}

impl<'a> Inspector<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            reader: Cursor::new(bytes, 0),
            constant_pool: Vec::new(),
        }
    }

    fn parse(mut self) -> Result<ClassInspection, InspectionError> {
        let magic_offset = self.reader.absolute_offset();
        let magic = self.reader.u32("class magic")?;
        if magic != 0xCAFE_BABE {
            return Err(error(
                magic_offset,
                format!("bad class magic 0x{magic:08X}"),
            ));
        }
        let minor_version = self.reader.u16("minor version")?;
        let major_version = self.reader.u16("major version")?;
        self.constant_pool = parse_constant_pool(&mut self.reader)?;

        self.reader.u16("class access flags")?;
        self.reader.u16("this_class")?;
        self.reader.u16("super_class")?;
        let interfaces_count = self.reader.u16("interfaces count")?;
        for _ in 0..interfaces_count {
            self.reader.u16("interface index")?;
        }

        let fields_count = self.reader.u16("fields count")?;
        for _ in 0..fields_count {
            skip_member(&mut self.reader, &self.constant_pool)?;
        }

        let methods_count = self.reader.u16("methods count")?;
        let mut methods = Vec::with_capacity(methods_count as usize);
        for _ in 0..methods_count {
            methods.push(parse_method(&mut self.reader, &self.constant_pool)?);
        }
        skip_attributes(&mut self.reader, &self.constant_pool)?;
        self.reader.finish("class file")?;

        Ok(ClassInspection {
            minor_version,
            major_version,
            constant_pool: self.constant_pool,
            methods,
        })
    }
}

fn parse_constant_pool(reader: &mut Cursor<'_>) -> Result<Vec<ConstantPoolSlot>, InspectionError> {
    let count_offset = reader.absolute_offset();
    let count = reader.u16("constant_pool_count")?;
    if count == 0 {
        return Err(error(count_offset, "constant_pool_count must be nonzero"));
    }
    let mut slots = vec![ConstantPoolSlot::Reserved; count as usize];
    let mut index = 1u16;
    while index < count {
        let tag_offset = reader.absolute_offset();
        let tag = reader.u8("constant-pool tag")?;
        let entry = match tag {
            1 => {
                let encoded_length = reader.u16("CONSTANT_Utf8 length")?;
                let payload = reader.bytes(encoded_length as usize, "CONSTANT_Utf8 payload")?;
                ConstantPoolEntry::Utf8(Utf8Entry {
                    encoded_length,
                    payload: payload.to_vec(),
                })
            }
            3 => ConstantPoolEntry::Integer(reader.u32("CONSTANT_Integer bytes")? as i32),
            4 => ConstantPoolEntry::Float {
                bits: reader.u32("CONSTANT_Float bytes")?,
            },
            5 => ConstantPoolEntry::Long(reader.u64("CONSTANT_Long bytes")? as i64),
            6 => ConstantPoolEntry::Double {
                bits: reader.u64("CONSTANT_Double bytes")?,
            },
            7 => ConstantPoolEntry::Class {
                name_index: reader.u16("CONSTANT_Class name_index")?,
            },
            8 => ConstantPoolEntry::String {
                string_index: reader.u16("CONSTANT_String string_index")?,
            },
            9 => ConstantPoolEntry::Fieldref {
                class_index: reader.u16("CONSTANT_Fieldref class_index")?,
                name_and_type_index: reader.u16("CONSTANT_Fieldref name_and_type_index")?,
            },
            10 => ConstantPoolEntry::Methodref {
                class_index: reader.u16("CONSTANT_Methodref class_index")?,
                name_and_type_index: reader.u16("CONSTANT_Methodref name_and_type_index")?,
            },
            11 => ConstantPoolEntry::InterfaceMethodref {
                class_index: reader.u16("CONSTANT_InterfaceMethodref class_index")?,
                name_and_type_index: reader
                    .u16("CONSTANT_InterfaceMethodref name_and_type_index")?,
            },
            12 => ConstantPoolEntry::NameAndType {
                name_index: reader.u16("CONSTANT_NameAndType name_index")?,
                descriptor_index: reader.u16("CONSTANT_NameAndType descriptor_index")?,
            },
            15 => ConstantPoolEntry::MethodHandle {
                reference_kind: reader.u8("CONSTANT_MethodHandle reference_kind")?,
                reference_index: reader.u16("CONSTANT_MethodHandle reference_index")?,
            },
            16 => ConstantPoolEntry::MethodType {
                descriptor_index: reader.u16("CONSTANT_MethodType descriptor_index")?,
            },
            17 => ConstantPoolEntry::Dynamic {
                bootstrap_method_attr_index: reader
                    .u16("CONSTANT_Dynamic bootstrap_method_attr_index")?,
                name_and_type_index: reader.u16("CONSTANT_Dynamic name_and_type_index")?,
            },
            18 => ConstantPoolEntry::InvokeDynamic {
                bootstrap_method_attr_index: reader
                    .u16("CONSTANT_InvokeDynamic bootstrap_method_attr_index")?,
                name_and_type_index: reader.u16("CONSTANT_InvokeDynamic name_and_type_index")?,
            },
            19 => ConstantPoolEntry::Module {
                name_index: reader.u16("CONSTANT_Module name_index")?,
            },
            20 => ConstantPoolEntry::Package {
                name_index: reader.u16("CONSTANT_Package name_index")?,
            },
            _ => {
                return Err(error(
                    tag_offset,
                    format!("unknown constant-pool tag {tag} at index {index}"),
                ));
            }
        };
        slots[index as usize] = ConstantPoolSlot::Entry(entry);
        if matches!(tag, 5 | 6) {
            let phantom = index.checked_add(1).ok_or_else(|| {
                error(
                    tag_offset,
                    format!("constant-pool index overflow after {index}"),
                )
            })?;
            if phantom >= count {
                return Err(error(
                    tag_offset,
                    format!("two-slot constant at index {index} has no phantom slot"),
                ));
            }
            slots[phantom as usize] = ConstantPoolSlot::Phantom { owner_index: index };
            index += 2;
        } else {
            index += 1;
        }
    }
    Ok(slots)
}

fn skip_member(
    reader: &mut Cursor<'_>,
    constant_pool: &[ConstantPoolSlot],
) -> Result<(), InspectionError> {
    reader.u16("field access flags")?;
    reader.u16("field name_index")?;
    reader.u16("field descriptor_index")?;
    skip_attributes(reader, constant_pool)
}

fn parse_method(
    reader: &mut Cursor<'_>,
    constant_pool: &[ConstantPoolSlot],
) -> Result<MethodInspection, InspectionError> {
    let access_flags = reader.u16("method access flags")?;
    let name_index = reader.u16("method name_index")?;
    let descriptor_index = reader.u16("method descriptor_index")?;
    let attributes_count = reader.u16("method attributes count")?;
    let mut code = None;
    for _ in 0..attributes_count {
        let (name, mut payload) = attribute_payload(reader, constant_pool)?;
        if name == b"Code" {
            if code.is_some() {
                return Err(error(payload.base, "method has multiple Code attributes"));
            }
            code = Some(parse_code(&mut payload, constant_pool)?);
            payload.finish("Code attribute")?;
        }
    }
    Ok(MethodInspection {
        access_flags,
        name_index,
        descriptor_index,
        code,
    })
}

fn skip_attributes(
    reader: &mut Cursor<'_>,
    constant_pool: &[ConstantPoolSlot],
) -> Result<(), InspectionError> {
    let count = reader.u16("attributes count")?;
    for _ in 0..count {
        let _ = attribute_payload(reader, constant_pool)?;
    }
    Ok(())
}

fn attribute_payload<'a, 'pool>(
    reader: &mut Cursor<'a>,
    constant_pool: &'pool [ConstantPoolSlot],
) -> Result<(&'pool [u8], Cursor<'a>), InspectionError> {
    let index_offset = reader.absolute_offset();
    let name_index = reader.u16("attribute name_index")?;
    let name = utf8_payload(constant_pool, name_index).ok_or_else(|| {
        error(
            index_offset,
            format!("attribute name index {name_index} is not a CONSTANT_Utf8 entry"),
        )
    })?;
    let length = reader.u32("attribute length")?;
    let length = usize::try_from(length).map_err(|_| {
        error(
            reader.absolute_offset() - 4,
            "attribute length does not fit usize",
        )
    })?;
    let payload = reader.subcursor(length, "attribute payload")?;
    Ok((name, payload))
}

fn utf8_payload(constant_pool: &[ConstantPoolSlot], index: u16) -> Option<&[u8]> {
    match constant_pool.get(index as usize) {
        Some(ConstantPoolSlot::Entry(ConstantPoolEntry::Utf8(entry))) => Some(&entry.payload),
        _ => None,
    }
}

fn parse_code(
    reader: &mut Cursor<'_>,
    constant_pool: &[ConstantPoolSlot],
) -> Result<CodeInspection, InspectionError> {
    let max_stack = reader.u16("Code max_stack")?;
    let max_locals = reader.u16("Code max_locals")?;
    let code_length = reader.u32("Code code_length")?;
    let code_len = usize::try_from(code_length).map_err(|_| {
        error(
            reader.absolute_offset() - 4,
            "code_length does not fit usize",
        )
    })?;
    let code_offset = reader.absolute_offset();
    let code = reader.bytes(code_len, "Code bytecode")?;
    let instructions = decode_instructions(code, code_offset)?;

    let exception_table_length = reader.u16("Code exception_table_length")?;
    for _ in 0..exception_table_length {
        reader.u16("exception start_pc")?;
        reader.u16("exception end_pc")?;
        reader.u16("exception handler_pc")?;
        reader.u16("exception catch_type")?;
    }

    let attributes_count = reader.u16("Code attributes count")?;
    let mut lines = Vec::new();
    let mut stack_map_frames = Vec::new();
    for _ in 0..attributes_count {
        let (name, mut payload) = attribute_payload(reader, constant_pool)?;
        match name {
            b"LineNumberTable" => {
                lines.extend(parse_line_number_table(&mut payload)?);
                payload.finish("LineNumberTable attribute")?;
            }
            b"StackMapTable" => {
                stack_map_frames.extend(parse_stack_map_table(&mut payload)?);
                payload.finish("StackMapTable attribute")?;
            }
            _ => {}
        }
    }

    validate_code_offsets(
        &instructions,
        code_length,
        code_offset,
        &lines,
        &stack_map_frames,
    )?;
    Ok(CodeInspection {
        max_stack,
        max_locals,
        code_length,
        instructions,
        lines,
        stack_map_frames,
    })
}

fn parse_line_number_table(reader: &mut Cursor<'_>) -> Result<Vec<LineRecord>, InspectionError> {
    let count = reader.u16("LineNumberTable length")?;
    let mut lines = Vec::with_capacity(count as usize);
    for _ in 0..count {
        lines.push(LineRecord {
            start_pc: reader.u16("line start_pc")?,
            line_number: reader.u16("line number")?,
        });
    }
    Ok(lines)
}

fn parse_stack_map_table(
    reader: &mut Cursor<'_>,
) -> Result<Vec<StackMapFrameRecord>, InspectionError> {
    let count = reader.u16("StackMapTable number_of_entries")?;
    let mut frames = Vec::with_capacity(count as usize);
    let mut previous_offset: Option<u32> = None;
    for _ in 0..count {
        let frame_offset = reader.absolute_offset();
        let frame_type = reader.u8("stack-map frame_type")?;
        let (kind, offset_delta, locals, stack) = match frame_type {
            0..=63 => (
                StackMapFrameKind::Same,
                frame_type as u16,
                Vec::new(),
                Vec::new(),
            ),
            64..=127 => (
                StackMapFrameKind::SameLocalsOneStackItem,
                (frame_type - 64) as u16,
                Vec::new(),
                vec![parse_verification_type(reader)?],
            ),
            247 => (
                StackMapFrameKind::SameLocalsOneStackItemExtended,
                reader.u16("stack-map offset_delta")?,
                Vec::new(),
                vec![parse_verification_type(reader)?],
            ),
            248..=250 => (
                StackMapFrameKind::Chop {
                    removed_locals: 251 - frame_type,
                },
                reader.u16("stack-map offset_delta")?,
                Vec::new(),
                Vec::new(),
            ),
            251 => (
                StackMapFrameKind::SameExtended,
                reader.u16("stack-map offset_delta")?,
                Vec::new(),
                Vec::new(),
            ),
            252..=254 => {
                let offset_delta = reader.u16("stack-map offset_delta")?;
                let added_locals = frame_type - 251;
                let mut locals = Vec::with_capacity(added_locals as usize);
                for _ in 0..added_locals {
                    locals.push(parse_verification_type(reader)?);
                }
                (
                    StackMapFrameKind::Append { added_locals },
                    offset_delta,
                    locals,
                    Vec::new(),
                )
            }
            255 => {
                let offset_delta = reader.u16("stack-map offset_delta")?;
                let locals_count = reader.u16("stack-map number_of_locals")?;
                let mut locals = Vec::with_capacity(locals_count as usize);
                for _ in 0..locals_count {
                    locals.push(parse_verification_type(reader)?);
                }
                let stack_count = reader.u16("stack-map number_of_stack_items")?;
                let mut stack = Vec::with_capacity(stack_count as usize);
                for _ in 0..stack_count {
                    stack.push(parse_verification_type(reader)?);
                }
                (StackMapFrameKind::Full, offset_delta, locals, stack)
            }
            _ => {
                return Err(error(
                    frame_offset,
                    format!("reserved stack-map frame type {frame_type}"),
                ));
            }
        };
        let absolute_offset = match previous_offset {
            None => u32::from(offset_delta),
            Some(previous) => previous
                .checked_add(u32::from(offset_delta))
                .and_then(|offset| offset.checked_add(1))
                .ok_or_else(|| error(frame_offset, "stack-map absolute offset overflow"))?,
        };
        previous_offset = Some(absolute_offset);
        frames.push(StackMapFrameRecord {
            frame_type,
            kind,
            offset_delta,
            absolute_offset,
            locals,
            stack,
        });
    }
    Ok(frames)
}

fn parse_verification_type(reader: &mut Cursor<'_>) -> Result<VerificationType, InspectionError> {
    let tag_offset = reader.absolute_offset();
    let tag = reader.u8("verification_type_info tag")?;
    match tag {
        0 => Ok(VerificationType::Top),
        1 => Ok(VerificationType::Integer),
        2 => Ok(VerificationType::Float),
        3 => Ok(VerificationType::Double),
        4 => Ok(VerificationType::Long),
        5 => Ok(VerificationType::Null),
        6 => Ok(VerificationType::UninitializedThis),
        7 => Ok(VerificationType::Object {
            cpool_index: reader.u16("Object_variable_info cpool_index")?,
        }),
        8 => Ok(VerificationType::Uninitialized {
            offset: reader.u16("Uninitialized_variable_info offset")?,
        }),
        _ => Err(error(
            tag_offset,
            format!("unknown verification_type_info tag {tag}"),
        )),
    }
}

#[derive(Clone, Copy)]
enum OperandForm {
    None,
    I8,
    I16,
    CpU8,
    CpU16,
    LocalU8,
    LocalImplicit(u16),
    Iinc,
    BranchI16,
    BranchI32,
    MemberU16,
    Wide,
}

#[derive(Clone, Copy)]
struct OpcodeInfo {
    opcode: u8,
    mnemonic: &'static str,
    operands: OperandForm,
}

macro_rules! op {
    ($opcode:expr, $mnemonic:literal, $operands:expr) => {
        OpcodeInfo {
            opcode: $opcode,
            mnemonic: $mnemonic,
            operands: $operands,
        }
    };
}

/// The reader's mechanical opcode authority for current compiler output. It is
/// intentionally local to this crate and shares no constants with emission.
const OPCODE_TABLE: &[OpcodeInfo] = &[
    op!(0x02, "iconst_m1", OperandForm::None),
    op!(0x03, "iconst_0", OperandForm::None),
    op!(0x04, "iconst_1", OperandForm::None),
    op!(0x05, "iconst_2", OperandForm::None),
    op!(0x06, "iconst_3", OperandForm::None),
    op!(0x07, "iconst_4", OperandForm::None),
    op!(0x08, "iconst_5", OperandForm::None),
    op!(0x09, "lconst_0", OperandForm::None),
    op!(0x0a, "lconst_1", OperandForm::None),
    op!(0x0b, "fconst_0", OperandForm::None),
    op!(0x0c, "fconst_1", OperandForm::None),
    op!(0x0d, "fconst_2", OperandForm::None),
    op!(0x0e, "dconst_0", OperandForm::None),
    op!(0x0f, "dconst_1", OperandForm::None),
    op!(0x10, "bipush", OperandForm::I8),
    op!(0x11, "sipush", OperandForm::I16),
    op!(0x12, "ldc", OperandForm::CpU8),
    op!(0x13, "ldc_w", OperandForm::CpU16),
    op!(0x14, "ldc2_w", OperandForm::CpU16),
    op!(0x15, "iload", OperandForm::LocalU8),
    op!(0x16, "lload", OperandForm::LocalU8),
    op!(0x17, "fload", OperandForm::LocalU8),
    op!(0x18, "dload", OperandForm::LocalU8),
    op!(0x1a, "iload_0", OperandForm::LocalImplicit(0)),
    op!(0x1b, "iload_1", OperandForm::LocalImplicit(1)),
    op!(0x1c, "iload_2", OperandForm::LocalImplicit(2)),
    op!(0x1d, "iload_3", OperandForm::LocalImplicit(3)),
    op!(0x1e, "lload_0", OperandForm::LocalImplicit(0)),
    op!(0x1f, "lload_1", OperandForm::LocalImplicit(1)),
    op!(0x20, "lload_2", OperandForm::LocalImplicit(2)),
    op!(0x21, "lload_3", OperandForm::LocalImplicit(3)),
    op!(0x22, "fload_0", OperandForm::LocalImplicit(0)),
    op!(0x23, "fload_1", OperandForm::LocalImplicit(1)),
    op!(0x24, "fload_2", OperandForm::LocalImplicit(2)),
    op!(0x25, "fload_3", OperandForm::LocalImplicit(3)),
    op!(0x26, "dload_0", OperandForm::LocalImplicit(0)),
    op!(0x27, "dload_1", OperandForm::LocalImplicit(1)),
    op!(0x28, "dload_2", OperandForm::LocalImplicit(2)),
    op!(0x29, "dload_3", OperandForm::LocalImplicit(3)),
    op!(0x2a, "aload_0", OperandForm::LocalImplicit(0)),
    op!(0x36, "istore", OperandForm::LocalU8),
    op!(0x37, "lstore", OperandForm::LocalU8),
    op!(0x38, "fstore", OperandForm::LocalU8),
    op!(0x39, "dstore", OperandForm::LocalU8),
    op!(0x3b, "istore_0", OperandForm::LocalImplicit(0)),
    op!(0x3c, "istore_1", OperandForm::LocalImplicit(1)),
    op!(0x3d, "istore_2", OperandForm::LocalImplicit(2)),
    op!(0x3e, "istore_3", OperandForm::LocalImplicit(3)),
    op!(0x3f, "lstore_0", OperandForm::LocalImplicit(0)),
    op!(0x40, "lstore_1", OperandForm::LocalImplicit(1)),
    op!(0x41, "lstore_2", OperandForm::LocalImplicit(2)),
    op!(0x42, "lstore_3", OperandForm::LocalImplicit(3)),
    op!(0x43, "fstore_0", OperandForm::LocalImplicit(0)),
    op!(0x44, "fstore_1", OperandForm::LocalImplicit(1)),
    op!(0x45, "fstore_2", OperandForm::LocalImplicit(2)),
    op!(0x46, "fstore_3", OperandForm::LocalImplicit(3)),
    op!(0x47, "dstore_0", OperandForm::LocalImplicit(0)),
    op!(0x48, "dstore_1", OperandForm::LocalImplicit(1)),
    op!(0x49, "dstore_2", OperandForm::LocalImplicit(2)),
    op!(0x4a, "dstore_3", OperandForm::LocalImplicit(3)),
    op!(0x60, "iadd", OperandForm::None),
    op!(0x61, "ladd", OperandForm::None),
    op!(0x62, "fadd", OperandForm::None),
    op!(0x63, "dadd", OperandForm::None),
    op!(0x64, "isub", OperandForm::None),
    op!(0x65, "lsub", OperandForm::None),
    op!(0x66, "fsub", OperandForm::None),
    op!(0x67, "dsub", OperandForm::None),
    op!(0x68, "imul", OperandForm::None),
    op!(0x69, "lmul", OperandForm::None),
    op!(0x6a, "fmul", OperandForm::None),
    op!(0x6b, "dmul", OperandForm::None),
    op!(0x6c, "idiv", OperandForm::None),
    op!(0x6d, "ldiv", OperandForm::None),
    op!(0x6e, "fdiv", OperandForm::None),
    op!(0x6f, "ddiv", OperandForm::None),
    op!(0x70, "irem", OperandForm::None),
    op!(0x71, "lrem", OperandForm::None),
    op!(0x72, "frem", OperandForm::None),
    op!(0x73, "drem", OperandForm::None),
    op!(0x74, "ineg", OperandForm::None),
    op!(0x75, "lneg", OperandForm::None),
    op!(0x76, "fneg", OperandForm::None),
    op!(0x77, "dneg", OperandForm::None),
    op!(0x78, "ishl", OperandForm::None),
    op!(0x79, "lshl", OperandForm::None),
    op!(0x7a, "ishr", OperandForm::None),
    op!(0x7b, "lshr", OperandForm::None),
    op!(0x7c, "iushr", OperandForm::None),
    op!(0x7d, "lushr", OperandForm::None),
    op!(0x7e, "iand", OperandForm::None),
    op!(0x7f, "land", OperandForm::None),
    op!(0x80, "ior", OperandForm::None),
    op!(0x81, "lor", OperandForm::None),
    op!(0x82, "ixor", OperandForm::None),
    op!(0x83, "lxor", OperandForm::None),
    op!(0x84, "iinc", OperandForm::Iinc),
    op!(0x85, "i2l", OperandForm::None),
    op!(0x86, "i2f", OperandForm::None),
    op!(0x87, "i2d", OperandForm::None),
    op!(0x88, "l2i", OperandForm::None),
    op!(0x89, "l2f", OperandForm::None),
    op!(0x8a, "l2d", OperandForm::None),
    op!(0x8b, "f2i", OperandForm::None),
    op!(0x8c, "f2l", OperandForm::None),
    op!(0x8d, "f2d", OperandForm::None),
    op!(0x8e, "d2i", OperandForm::None),
    op!(0x8f, "d2l", OperandForm::None),
    op!(0x90, "d2f", OperandForm::None),
    op!(0x91, "i2b", OperandForm::None),
    op!(0x92, "i2c", OperandForm::None),
    op!(0x93, "i2s", OperandForm::None),
    op!(0x94, "lcmp", OperandForm::None),
    op!(0x95, "fcmpl", OperandForm::None),
    op!(0x96, "fcmpg", OperandForm::None),
    op!(0x97, "dcmpl", OperandForm::None),
    op!(0x98, "dcmpg", OperandForm::None),
    op!(0x99, "ifeq", OperandForm::BranchI16),
    op!(0x9a, "ifne", OperandForm::BranchI16),
    op!(0x9b, "iflt", OperandForm::BranchI16),
    op!(0x9c, "ifge", OperandForm::BranchI16),
    op!(0x9d, "ifgt", OperandForm::BranchI16),
    op!(0x9e, "ifle", OperandForm::BranchI16),
    op!(0x9f, "if_icmpeq", OperandForm::BranchI16),
    op!(0xa0, "if_icmpne", OperandForm::BranchI16),
    op!(0xa1, "if_icmplt", OperandForm::BranchI16),
    op!(0xa2, "if_icmpge", OperandForm::BranchI16),
    op!(0xa3, "if_icmpgt", OperandForm::BranchI16),
    op!(0xa4, "if_icmple", OperandForm::BranchI16),
    op!(0xa7, "goto", OperandForm::BranchI16),
    op!(0xac, "ireturn", OperandForm::None),
    op!(0xad, "lreturn", OperandForm::None),
    op!(0xae, "freturn", OperandForm::None),
    op!(0xaf, "dreturn", OperandForm::None),
    op!(0xb0, "areturn", OperandForm::None),
    op!(0xb1, "return", OperandForm::None),
    op!(0xb2, "getstatic", OperandForm::MemberU16),
    op!(0xb6, "invokevirtual", OperandForm::MemberU16),
    op!(0xb7, "invokespecial", OperandForm::MemberU16),
    op!(0xc4, "wide", OperandForm::Wide),
    op!(0xc8, "goto_w", OperandForm::BranchI32),
];

fn opcode_info(opcode: u8) -> Option<OpcodeInfo> {
    OPCODE_TABLE
        .iter()
        .copied()
        .find(|info| info.opcode == opcode)
}

fn decode_instructions(
    code: &[u8],
    code_offset: usize,
) -> Result<Vec<InstructionRecord>, InspectionError> {
    let mut reader = Cursor::new(code, code_offset);
    let mut instructions = Vec::new();
    while reader.remaining() != 0 {
        let start = reader.pos;
        let pc = u32::try_from(start)
            .map_err(|_| error(reader.absolute_offset(), "instruction PC does not fit u32"))?;
        let opcode_offset = reader.absolute_offset();
        let opcode = reader.u8("bytecode opcode")?;
        let info = opcode_info(opcode).ok_or_else(|| {
            error(
                opcode_offset,
                format!("unsupported bytecode opcode 0x{opcode:02X} at PC {pc}"),
            )
        })?;
        let operands = match info.operands {
            OperandForm::None => InstructionOperands::None,
            OperandForm::I8 => InstructionOperands::ImmediateI8(reader.u8("bipush operand")? as i8),
            OperandForm::I16 => {
                InstructionOperands::ImmediateI16(reader.u16("sipush operand")? as i16)
            }
            OperandForm::CpU8 => InstructionOperands::ConstantPoolIndex {
                index: u16::from(reader.u8("one-byte constant-pool index")?),
                width: OperandWidth::U8,
            },
            OperandForm::CpU16 => InstructionOperands::ConstantPoolIndex {
                index: reader.u16("two-byte constant-pool index")?,
                width: OperandWidth::U16,
            },
            OperandForm::LocalU8 => InstructionOperands::LocalIndex {
                index: u16::from(reader.u8("local index")?),
                width: OperandWidth::U8,
            },
            OperandForm::LocalImplicit(index) => InstructionOperands::LocalIndex {
                index,
                width: OperandWidth::Implicit,
            },
            OperandForm::Iinc => InstructionOperands::Iinc {
                index: u16::from(reader.u8("iinc local index")?),
                increment: i16::from(reader.u8("iinc increment")? as i8),
                width: OperandWidth::U8,
            },
            OperandForm::BranchI16 => {
                let relative_offset = i32::from(reader.u16("branch offset")? as i16);
                InstructionOperands::Branch {
                    relative_offset,
                    target: branch_target(pc, relative_offset, code.len(), opcode_offset)?,
                }
            }
            OperandForm::BranchI32 => {
                let relative_offset = reader.u32("wide branch offset")? as i32;
                InstructionOperands::Branch {
                    relative_offset,
                    target: branch_target(pc, relative_offset, code.len(), opcode_offset)?,
                }
            }
            OperandForm::MemberU16 => {
                InstructionOperands::MemberReferenceIndex(reader.u16("member reference index")?)
            }
            OperandForm::Wide => decode_wide(&mut reader, pc, opcode_offset)?,
        };
        instructions.push(InstructionRecord {
            pc,
            opcode,
            mnemonic: info.mnemonic,
            encoded_length: (reader.pos - start) as u32,
            operands,
        });
    }
    Ok(instructions)
}

fn decode_wide(
    reader: &mut Cursor<'_>,
    pc: u32,
    wide_offset: usize,
) -> Result<InstructionOperands, InspectionError> {
    let modified_offset = reader.absolute_offset();
    let modified_opcode = reader.u8("wide modified opcode")?;
    if modified_opcode == 0x84 {
        return Ok(InstructionOperands::WideIinc {
            index: reader.u16("wide iinc local index")?,
            increment: reader.u16("wide iinc increment")? as i16,
        });
    }
    let info = opcode_info(modified_opcode).ok_or_else(|| {
        error(
            modified_offset,
            format!("unsupported wide modified opcode 0x{modified_opcode:02X} at PC {pc}"),
        )
    })?;
    if !matches!(info.operands, OperandForm::LocalU8) {
        return Err(error(
            wide_offset,
            format!(
                "opcode {} (0x{modified_opcode:02X}) cannot be modified by wide at PC {pc}",
                info.mnemonic
            ),
        ));
    }
    Ok(InstructionOperands::WideLocal {
        modified_opcode,
        modified_mnemonic: info.mnemonic,
        index: reader.u16("wide local index")?,
    })
}

fn branch_target(
    pc: u32,
    relative_offset: i32,
    code_length: usize,
    file_offset: usize,
) -> Result<u32, InspectionError> {
    let target = i64::from(pc) + i64::from(relative_offset);
    if target < 0 || target >= code_length as i64 {
        return Err(error(
            file_offset,
            format!("branch at PC {pc} targets {target}, outside code_length {code_length}"),
        ));
    }
    Ok(target as u32)
}

fn validate_code_offsets(
    instructions: &[InstructionRecord],
    code_length: u32,
    code_offset: usize,
    lines: &[LineRecord],
    frames: &[StackMapFrameRecord],
) -> Result<(), InspectionError> {
    let boundaries: Vec<u32> = instructions
        .iter()
        .map(|instruction| instruction.pc)
        .collect();
    for instruction in instructions {
        if let InstructionOperands::Branch { target, .. } = &instruction.operands {
            if boundaries.binary_search(target).is_err() {
                return Err(error(
                    code_offset + instruction.pc as usize,
                    format!(
                        "branch at PC {} targets PC {target}, which is not an instruction boundary",
                        instruction.pc
                    ),
                ));
            }
        }
    }
    for line in lines {
        let pc = u32::from(line.start_pc);
        if boundaries.binary_search(&pc).is_err() {
            return Err(error(
                code_offset + line.start_pc as usize,
                format!("line record targets PC {pc}, which is not an instruction boundary"),
            ));
        }
    }
    for frame in frames {
        if frame.absolute_offset >= code_length
            || boundaries.binary_search(&frame.absolute_offset).is_err()
        {
            return Err(error(
                code_offset + frame.absolute_offset as usize,
                format!(
                    "stack-map frame targets PC {}, which is not an instruction boundary",
                    frame.absolute_offset
                ),
            ));
        }
    }
    Ok(())
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    base: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8], base: usize) -> Self {
        Self {
            bytes,
            pos: 0,
            base,
        }
    }

    fn absolute_offset(&self) -> usize {
        self.base + self.pos
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    fn need(&self, count: usize, what: &str) -> Result<(), InspectionError> {
        if count > self.remaining() {
            Err(error(
                self.absolute_offset(),
                format!(
                    "truncated {what}: need {count} bytes, have {}",
                    self.remaining()
                ),
            ))
        } else {
            Ok(())
        }
    }

    fn u8(&mut self, what: &str) -> Result<u8, InspectionError> {
        self.need(1, what)?;
        let value = self.bytes[self.pos];
        self.pos += 1;
        Ok(value)
    }

    fn u16(&mut self, what: &str) -> Result<u16, InspectionError> {
        let bytes = self.bytes(2, what)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self, what: &str) -> Result<u32, InspectionError> {
        let bytes = self.bytes(4, what)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn u64(&mut self, what: &str) -> Result<u64, InspectionError> {
        let bytes = self.bytes(8, what)?;
        Ok(u64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn bytes(&mut self, count: usize, what: &str) -> Result<&'a [u8], InspectionError> {
        self.need(count, what)?;
        let start = self.pos;
        self.pos += count;
        Ok(&self.bytes[start..self.pos])
    }

    fn subcursor(&mut self, count: usize, what: &str) -> Result<Cursor<'a>, InspectionError> {
        let base = self.absolute_offset();
        let bytes = self.bytes(count, what)?;
        Ok(Cursor::new(bytes, base))
    }

    fn finish(&self, what: &str) -> Result<(), InspectionError> {
        if self.remaining() == 0 {
            Ok(())
        } else {
            Err(error(
                self.absolute_offset(),
                format!("{what} has {} trailing bytes", self.remaining()),
            ))
        }
    }
}

fn error(offset: usize, message: impl Into<String>) -> InspectionError {
    InspectionError {
        offset,
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_pool_preserves_raw_utf8_and_two_slot_phantoms() {
        let mut cp = Vec::new();
        cp.extend_from_slice(&[1, 0, 2, 0xc0, 0x80]);
        cp.push(5);
        cp.extend_from_slice(&(-2i64).to_be_bytes());
        cp.push(6);
        cp.extend_from_slice(&0x7ff8_0000_0000_0001u64.to_be_bytes());
        let class = class_with_pool(6, cp);

        let inspected = inspect(&class).unwrap();
        assert_eq!(inspected.constant_pool.len(), 6);
        assert_eq!(
            inspected.constant_pool[1],
            ConstantPoolSlot::Entry(ConstantPoolEntry::Utf8(Utf8Entry {
                encoded_length: 2,
                payload: vec![0xc0, 0x80],
            }))
        );
        assert_eq!(
            inspected.constant_pool[2],
            ConstantPoolSlot::Entry(ConstantPoolEntry::Long(-2))
        );
        assert_eq!(
            inspected.constant_pool[3],
            ConstantPoolSlot::Phantom { owner_index: 2 }
        );
        assert_eq!(
            inspected.constant_pool[5],
            ConstantPoolSlot::Phantom { owner_index: 4 }
        );
    }

    #[test]
    fn constant_pool_decodes_every_supported_entry_layout() {
        let entries = vec![
            vec![3, 0xff, 0xff, 0xff, 0xff],
            vec![4, 0x3f, 0x80, 0, 0],
            vec![7, 0, 1],
            vec![8, 0, 1],
            vec![9, 0, 2, 0, 3],
            vec![10, 0, 2, 0, 3],
            vec![11, 0, 2, 0, 3],
            vec![12, 0, 1, 0, 2],
            vec![15, 5, 0, 2],
            vec![16, 0, 1],
            vec![17, 0, 4, 0, 3],
            vec![18, 0, 4, 0, 3],
            vec![19, 0, 1],
            vec![20, 0, 1],
        ];
        let cp: Vec<u8> = entries.iter().flatten().copied().collect();
        let inspected = inspect(&class_with_pool(15, cp)).unwrap();

        assert!(matches!(
            inspected.constant_pool[1],
            ConstantPoolSlot::Entry(ConstantPoolEntry::Integer(-1))
        ));
        assert!(matches!(
            inspected.constant_pool[9],
            ConstantPoolSlot::Entry(ConstantPoolEntry::MethodHandle {
                reference_kind: 5,
                reference_index: 2
            })
        ));
        assert!(matches!(
            inspected.constant_pool[14],
            ConstantPoolSlot::Entry(ConstantPoolEntry::Package { name_index: 1 })
        ));
    }

    #[test]
    fn code_records_preserve_physical_operands_and_metadata() {
        let code = vec![
            0x12, 5, // ldc
            0x13, 1, 2, // ldc_w
            0x14, 1, 3, // ldc2_w
            0x15, 0xff, // iload
            0x37, 0xfe, // lstore
            0x84, 0xfd, 0xfe, // iinc
            0xc4, 0x15, 1, 0, // wide iload
            0xc4, 0x84, 1, 1, 0xfe, 0xd4, // wide iinc
            0xb2, 0, 2, // getstatic
            0xb6, 0, 3,    // invokevirtual
            0x1d, // iload_3
            0x49, // dstore_2
            0x99, 0, 6, // ifeq -> return
            0xa7, 0, 3,    // goto -> return
            0xb1, // return
        ];
        let lines = line_table(&[(0, 10), (39, 11)]);
        let frames = stack_map_table();
        let class = class_with_code(&code, Some(lines), Some(frames), None);

        let inspected = inspect(&class).unwrap();
        let code = inspected.methods[0].code.as_ref().unwrap();
        assert_eq!(
            (code.max_stack, code.max_locals, code.code_length),
            (3, 300, 40)
        );
        assert_eq!(code.instructions[0].mnemonic, "ldc");
        assert_eq!(
            code.instructions[0].operands,
            InstructionOperands::ConstantPoolIndex {
                index: 5,
                width: OperandWidth::U8
            }
        );
        assert_eq!(code.instructions[6].pc, 15);
        assert_eq!(
            code.instructions[6].operands,
            InstructionOperands::WideLocal {
                modified_opcode: 0x15,
                modified_mnemonic: "iload",
                index: 256
            }
        );
        assert_eq!(
            code.instructions[7].operands,
            InstructionOperands::WideIinc {
                index: 257,
                increment: -300
            }
        );
        assert_eq!(
            code.instructions[5].operands,
            InstructionOperands::Iinc {
                index: 253,
                increment: -2,
                width: OperandWidth::U8
            }
        );
        assert_eq!(
            code.instructions[8].operands,
            InstructionOperands::MemberReferenceIndex(2)
        );
        assert_eq!(
            code.instructions[9].operands,
            InstructionOperands::MemberReferenceIndex(3)
        );
        assert_eq!(
            code.instructions[10].operands,
            InstructionOperands::LocalIndex {
                index: 3,
                width: OperandWidth::Implicit
            }
        );
        assert_eq!(
            code.instructions[12].operands,
            InstructionOperands::Branch {
                relative_offset: 6,
                target: 39
            }
        );
        assert_eq!(
            code.lines[1],
            LineRecord {
                start_pc: 39,
                line_number: 11
            }
        );
        assert_eq!(
            code.stack_map_frames
                .iter()
                .map(|frame| frame.absolute_offset)
                .collect::<Vec<_>>(),
            vec![0, 2, 5, 8, 10, 12, 15]
        );
        assert_eq!(
            code.stack_map_frames
                .iter()
                .map(|frame| frame.kind)
                .collect::<Vec<_>>(),
            vec![
                StackMapFrameKind::Same,
                StackMapFrameKind::SameLocalsOneStackItem,
                StackMapFrameKind::SameLocalsOneStackItemExtended,
                StackMapFrameKind::Chop { removed_locals: 1 },
                StackMapFrameKind::SameExtended,
                StackMapFrameKind::Append { added_locals: 1 },
                StackMapFrameKind::Full,
            ]
        );
        assert_eq!(
            code.stack_map_frames[2].stack,
            vec![VerificationType::Object { cpool_index: 7 }]
        );
        assert_eq!(
            code.stack_map_frames[5].kind,
            StackMapFrameKind::Append { added_locals: 1 }
        );
        assert_eq!(
            code.stack_map_frames[6].locals,
            vec![VerificationType::Object { cpool_index: 7 }]
        );
        assert_eq!(
            code.stack_map_frames[6].stack,
            vec![VerificationType::Uninitialized { offset: 0 }]
        );
    }

    #[test]
    fn wide_branch_and_return_family_are_decoded() {
        let code = [0x03, 0xc8, 0, 0, 0, 5, 0xac];
        let class = class_with_code(&code, None, None, None);
        let inspected = inspect(&class).unwrap();
        let instructions = &inspected.methods[0].code.as_ref().unwrap().instructions;
        assert_eq!(instructions[1].pc, 1);
        assert_eq!(
            instructions[1].operands,
            InstructionOperands::Branch {
                relative_offset: 5,
                target: 6
            }
        );
        assert_eq!(instructions[2].mnemonic, "ireturn");
    }

    #[test]
    fn signed_immediates_are_decoded_without_normalization() {
        let class = class_with_code(
            &[0x10, 0xff, 0x11, 0xff, 0xfe, 0x60, 0xb1],
            None,
            None,
            None,
        );
        let inspected = inspect(&class).unwrap();
        let instructions = &inspected.methods[0].code.as_ref().unwrap().instructions;
        assert_eq!(
            instructions[0].operands,
            InstructionOperands::ImmediateI8(-1)
        );
        assert_eq!(
            instructions[1].operands,
            InstructionOperands::ImmediateI16(-2)
        );
        assert_eq!(instructions[2].mnemonic, "iadd");
    }

    #[test]
    fn every_verification_type_layout_is_retained() {
        let mut stack_map = vec![0, 1, 255, 0, 0, 0, 9];
        stack_map.extend_from_slice(&[0, 1, 2, 3, 4, 5, 6, 7, 0, 8, 8, 0, 0]);
        stack_map.extend_from_slice(&[0, 0]);
        let class = class_with_code(&[0xb1], None, Some(stack_map), None);
        let inspected = inspect(&class).unwrap();
        let frame = &inspected.methods[0].code.as_ref().unwrap().stack_map_frames[0];
        assert_eq!(
            frame.locals,
            vec![
                VerificationType::Top,
                VerificationType::Integer,
                VerificationType::Float,
                VerificationType::Double,
                VerificationType::Long,
                VerificationType::Null,
                VerificationType::UninitializedThis,
                VerificationType::Object { cpool_index: 8 },
                VerificationType::Uninitialized { offset: 0 },
            ]
        );
    }

    #[test]
    fn opcode_table_is_ordered_and_has_no_duplicate_authority() {
        assert!(
            OPCODE_TABLE
                .windows(2)
                .all(|pair| pair[0].opcode < pair[1].opcode)
        );
    }

    #[test]
    fn branch_to_operand_byte_is_rejected() {
        let class = class_with_code(&[0xa7, 0, 2, 0xb1], None, None, None);
        let err = inspect(&class).unwrap_err();
        assert!(err.message.contains("not an instruction boundary"), "{err}");
    }

    #[test]
    fn out_of_range_branch_is_rejected() {
        let class = class_with_code(&[0xa7, 0xff, 0xff], None, None, None);
        let err = inspect(&class).unwrap_err();
        assert!(err.message.contains("outside code_length"), "{err}");
    }

    #[test]
    fn unknown_and_truncated_opcodes_fail_without_recovery() {
        let unknown = class_with_code(&[0xff, 0xb1], None, None, None);
        let err = inspect(&unknown).unwrap_err();
        assert!(
            err.message.contains("unsupported bytecode opcode 0xFF"),
            "{err}"
        );

        let truncated = class_with_code(&[0xc4, 0x15, 1], None, None, None);
        let err = inspect(&truncated).unwrap_err();
        assert!(err.message.contains("truncated wide local index"), "{err}");
    }

    #[test]
    fn wide_rejects_an_invalid_modified_opcode() {
        let class = class_with_code(&[0xc4, 0xb1, 0, 0], None, None, None);
        let err = inspect(&class).unwrap_err();
        assert!(err.message.contains("cannot be modified by wide"), "{err}");
    }

    #[test]
    fn line_and_stack_map_offsets_must_be_instruction_boundaries() {
        let bad_line =
            class_with_code(&[0x11, 0, 1, 0xb1], Some(line_table(&[(1, 7)])), None, None);
        let err = inspect(&bad_line).unwrap_err();
        assert!(err.message.contains("line record targets PC 1"), "{err}");

        let bad_frame = class_with_code(&[0x11, 0, 1, 0xb1], None, Some(vec![0, 1, 1]), None);
        let err = inspect(&bad_frame).unwrap_err();
        assert!(
            err.message.contains("stack-map frame targets PC 1"),
            "{err}"
        );
    }

    #[test]
    fn unknown_attributes_are_bounded_and_ignored() {
        let class = class_with_code(&[0xb1], None, None, Some(vec![0xde, 0xad, 0xbe, 0xef]));
        let inspected = inspect(&class).unwrap();
        assert_eq!(
            inspected.methods[0].code.as_ref().unwrap().instructions[0].mnemonic,
            "return"
        );
    }

    #[test]
    fn malformed_verification_type_is_rejected() {
        let class = class_with_code(&[0xb1], None, Some(vec![0, 1, 64, 9]), None);
        let err = inspect(&class).unwrap_err();
        assert!(
            err.message.contains("unknown verification_type_info tag 9"),
            "{err}"
        );
    }

    #[test]
    fn legacy_dump_keeps_code_as_one_raw_field() {
        let class = class_with_code(&[0x03, 0xb1], None, None, None);
        let fields = crate::dump(&class).unwrap();
        let code_fields: Vec<_> = fields
            .iter()
            .filter(|field| field.path.ends_with(".Code.code"))
            .collect();
        assert_eq!(code_fields.len(), 1);
        assert_eq!(code_fields[0].value, "[2 bytes] 03 b1");
    }

    fn class_with_pool(constant_pool_count: u16, pool: Vec<u8>) -> Vec<u8> {
        let mut class = class_header(constant_pool_count, pool);
        push_u16(&mut class, 0); // access_flags
        push_u16(&mut class, 0); // this_class
        push_u16(&mut class, 0); // super_class
        push_u16(&mut class, 0); // interfaces_count
        push_u16(&mut class, 0); // fields_count
        push_u16(&mut class, 0); // methods_count
        push_u16(&mut class, 0); // attributes_count
        class
    }

    fn class_with_code(
        code: &[u8],
        lines: Option<Vec<u8>>,
        stack_map: Option<Vec<u8>>,
        unknown: Option<Vec<u8>>,
    ) -> Vec<u8> {
        let mut pool = Vec::new();
        for text in [
            "m",
            "()V",
            "Code",
            "LineNumberTable",
            "StackMapTable",
            "X",
            "Unknown",
        ] {
            pool.push(1);
            push_u16(&mut pool, text.len() as u16);
            pool.extend_from_slice(text.as_bytes());
        }
        pool.push(7);
        push_u16(&mut pool, 6);
        let mut class = class_header(9, pool);
        push_u16(&mut class, 0); // access_flags
        push_u16(&mut class, 0); // this_class
        push_u16(&mut class, 0); // super_class
        push_u16(&mut class, 0); // interfaces_count
        push_u16(&mut class, 0); // fields_count
        push_u16(&mut class, 1); // methods_count
        push_u16(&mut class, 0); // method access_flags
        push_u16(&mut class, 1); // method name_index
        push_u16(&mut class, 2); // method descriptor_index
        push_u16(&mut class, 1); // method attributes_count

        let mut body = Vec::new();
        push_u16(&mut body, 3); // max_stack
        push_u16(&mut body, 300); // max_locals
        push_u32(&mut body, code.len() as u32);
        body.extend_from_slice(code);
        push_u16(&mut body, 0); // exception_table_length
        let attribute_count =
            lines.is_some() as u16 + stack_map.is_some() as u16 + unknown.is_some() as u16;
        push_u16(&mut body, attribute_count);
        if let Some(lines) = lines {
            push_attribute(&mut body, 4, &lines);
        }
        if let Some(stack_map) = stack_map {
            push_attribute(&mut body, 5, &stack_map);
        }
        if let Some(unknown) = unknown {
            push_attribute(&mut body, 7, &unknown);
        }
        push_attribute(&mut class, 3, &body);
        push_u16(&mut class, 0); // class attributes_count
        class
    }

    fn class_header(constant_pool_count: u16, pool: Vec<u8>) -> Vec<u8> {
        let mut class = 0xCAFE_BABEu32.to_be_bytes().to_vec();
        push_u16(&mut class, 0);
        push_u16(&mut class, 69);
        push_u16(&mut class, constant_pool_count);
        class.extend_from_slice(&pool);
        class
    }

    fn line_table(lines: &[(u16, u16)]) -> Vec<u8> {
        let mut body = Vec::new();
        push_u16(&mut body, lines.len() as u16);
        for &(pc, line) in lines {
            push_u16(&mut body, pc);
            push_u16(&mut body, line);
        }
        body
    }

    fn stack_map_table() -> Vec<u8> {
        let mut body = Vec::new();
        push_u16(&mut body, 7);
        body.push(0); // same, absolute 0
        body.extend_from_slice(&[65, 1]); // same_locals_1, delta 1, Integer, absolute 2
        body.push(247); // same_locals_1_extended, absolute 5
        push_u16(&mut body, 2);
        body.push(7);
        push_u16(&mut body, 7);
        body.push(250); // chop one, absolute 8
        push_u16(&mut body, 2);
        body.push(251); // same_extended, absolute 10
        push_u16(&mut body, 1);
        body.push(252); // append one, absolute 12
        push_u16(&mut body, 1);
        body.push(1);
        body.push(255); // full, absolute 15
        push_u16(&mut body, 2);
        push_u16(&mut body, 1);
        body.push(7);
        push_u16(&mut body, 7);
        push_u16(&mut body, 1);
        body.push(8);
        push_u16(&mut body, 0);
        body
    }

    fn push_attribute(bytes: &mut Vec<u8>, name_index: u16, payload: &[u8]) {
        push_u16(bytes, name_index);
        push_u32(bytes, payload.len() as u32);
        bytes.extend_from_slice(payload);
    }

    fn push_u16(bytes: &mut Vec<u8>, value: u16) {
        bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn push_u32(bytes: &mut Vec<u8>, value: u32) {
        bytes.extend_from_slice(&value.to_be_bytes());
    }
}
