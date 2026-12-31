// ---- opcodes ----
pub(super) const ACONST_NULL: u8 = 0x01;
pub(super) const ICONST_M1: u8 = 0x02;
pub(super) const ICONST_0: u8 = 0x03;
pub(super) const LCONST_0: u8 = 0x09;
pub(super) const LCONST_1: u8 = 0x0a;
pub(super) const FCONST_0: u8 = 0x0b;
pub(super) const FCONST_1: u8 = 0x0c;
pub(super) const FCONST_2: u8 = 0x0d;
pub(super) const DCONST_0: u8 = 0x0e;
pub(super) const DCONST_1: u8 = 0x0f;
pub(super) const BIPUSH: u8 = 0x10;
pub(super) const SIPUSH: u8 = 0x11;
pub(super) const LDC: u8 = 0x12;
pub(super) const LDC_W: u8 = 0x13;
pub(super) const LDC2_W: u8 = 0x14;

// Loads: indexed form (opcode + 1-byte slot) and the slot-0 short form.
pub(super) const ILOAD: u8 = 0x15;
pub(super) const LLOAD: u8 = 0x16;
pub(super) const FLOAD: u8 = 0x17;
pub(super) const DLOAD: u8 = 0x18;
pub(super) const ALOAD: u8 = 0x19;
pub(super) const ILOAD_0: u8 = 0x1a;
pub(super) const LLOAD_0: u8 = 0x1e;
pub(super) const FLOAD_0: u8 = 0x22;
pub(super) const DLOAD_0: u8 = 0x26;
pub(super) const ALOAD_0: u8 = 0x2a;

// Stores.
pub(super) const ISTORE: u8 = 0x36;
pub(super) const LSTORE: u8 = 0x37;
pub(super) const FSTORE: u8 = 0x38;
pub(super) const DSTORE: u8 = 0x39;
pub(super) const ASTORE: u8 = 0x3a;
pub(super) const ISTORE_0: u8 = 0x3b;
pub(super) const LSTORE_0: u8 = 0x3f;
pub(super) const FSTORE_0: u8 = 0x43;
pub(super) const DSTORE_0: u8 = 0x47;
pub(super) const ASTORE_0: u8 = 0x4b;

// Array element loads and stores, in JVMS opcode order.
pub(super) const IALOAD: u8 = 0x2e;
pub(super) const LALOAD: u8 = 0x2f;
pub(super) const FALOAD: u8 = 0x30;
pub(super) const DALOAD: u8 = 0x31;
pub(super) const AALOAD: u8 = 0x32;
pub(super) const BALOAD: u8 = 0x33;
pub(super) const CALOAD: u8 = 0x34;
pub(super) const SALOAD: u8 = 0x35;
pub(super) const IASTORE: u8 = 0x4f;
pub(super) const LASTORE: u8 = 0x50;
pub(super) const FASTORE: u8 = 0x51;
pub(super) const DASTORE: u8 = 0x52;
pub(super) const AASTORE: u8 = 0x53;
pub(super) const BASTORE: u8 = 0x54;
pub(super) const CASTORE: u8 = 0x55;
pub(super) const SASTORE: u8 = 0x56;

// Stack manipulation.
pub(super) const POP: u8 = 0x57;
pub(super) const POP2: u8 = 0x58;
pub(super) const DUP: u8 = 0x59;
pub(super) const DUP_X1: u8 = 0x5a;
pub(super) const DUP_X2: u8 = 0x5b;
pub(super) const DUP2: u8 = 0x5c;
pub(super) const DUP2_X1: u8 = 0x5d;
pub(super) const DUP2_X2: u8 = 0x5e;
pub(super) const SWAP: u8 = 0x5f;

// Arithmetic.
pub(super) const IADD: u8 = 0x60;
pub(super) const LADD: u8 = 0x61;
pub(super) const FADD: u8 = 0x62;
pub(super) const DADD: u8 = 0x63;
pub(super) const ISUB: u8 = 0x64;
pub(super) const LSUB: u8 = 0x65;
pub(super) const FSUB: u8 = 0x66;
pub(super) const DSUB: u8 = 0x67;
pub(super) const IMUL: u8 = 0x68;
pub(super) const LMUL: u8 = 0x69;
pub(super) const FMUL: u8 = 0x6a;
pub(super) const DMUL: u8 = 0x6b;
pub(super) const IDIV: u8 = 0x6c;
pub(super) const LDIV: u8 = 0x6d;
pub(super) const FDIV: u8 = 0x6e;
pub(super) const DDIV: u8 = 0x6f;
pub(super) const IREM: u8 = 0x70;
pub(super) const LREM: u8 = 0x71;
pub(super) const FREM: u8 = 0x72;
pub(super) const DREM: u8 = 0x73;
pub(super) const INEG: u8 = 0x74;
pub(super) const LNEG: u8 = 0x75;
pub(super) const FNEG: u8 = 0x76;
pub(super) const DNEG: u8 = 0x77;

// Shifts and bitwise.
pub(super) const ISHL: u8 = 0x78;
pub(super) const LSHL: u8 = 0x79;
pub(super) const ISHR: u8 = 0x7a;
pub(super) const LSHR: u8 = 0x7b;
pub(super) const IUSHR: u8 = 0x7c;
pub(super) const LUSHR: u8 = 0x7d;
pub(super) const IAND: u8 = 0x7e;
pub(super) const LAND: u8 = 0x7f;
pub(super) const IOR: u8 = 0x80;
pub(super) const LOR: u8 = 0x81;
pub(super) const IXOR: u8 = 0x82;
pub(super) const LXOR: u8 = 0x83;

// iinc + wide prefix.
pub(super) const IINC: u8 = 0x84;
pub(super) const WIDE: u8 = 0xc4;

// Conversions.
pub(super) const I2L: u8 = 0x85;
pub(super) const I2F: u8 = 0x86;
pub(super) const I2D: u8 = 0x87;
pub(super) const L2I: u8 = 0x88;
pub(super) const L2F: u8 = 0x89;
pub(super) const L2D: u8 = 0x8a;
pub(super) const F2I: u8 = 0x8b;
pub(super) const F2L: u8 = 0x8c;
pub(super) const F2D: u8 = 0x8d;
pub(super) const D2I: u8 = 0x8e;
pub(super) const D2L: u8 = 0x8f;
pub(super) const D2F: u8 = 0x90;
pub(super) const I2B: u8 = 0x91;
pub(super) const I2C: u8 = 0x92;
pub(super) const I2S: u8 = 0x93;

// Comparisons and branches.
pub(super) const LCMP: u8 = 0x94;
pub(super) const FCMPL: u8 = 0x95;
pub(super) const FCMPG: u8 = 0x96;
pub(super) const DCMPL: u8 = 0x97;
pub(super) const DCMPG: u8 = 0x98;
pub(super) const IFEQ: u8 = 0x99;
pub(super) const IFNE: u8 = 0x9a;
pub(super) const IFLT: u8 = 0x9b;
pub(super) const IFGE: u8 = 0x9c;
pub(super) const IFGT: u8 = 0x9d;
pub(super) const IFLE: u8 = 0x9e;
pub(super) const IF_ICMPEQ: u8 = 0x9f;
pub(super) const IF_ICMPNE: u8 = 0xa0;
pub(super) const IF_ICMPLT: u8 = 0xa1;
pub(super) const IF_ICMPGE: u8 = 0xa2;
pub(super) const IF_ICMPGT: u8 = 0xa3;
pub(super) const IF_ICMPLE: u8 = 0xa4;
pub(super) const IF_ACMPEQ: u8 = 0xa5;
pub(super) const IF_ACMPNE: u8 = 0xa6;
pub(super) const GOTO: u8 = 0xa7;
pub(super) const TABLESWITCH: u8 = 0xaa;
pub(super) const LOOKUPSWITCH: u8 = 0xab;
pub(super) const IFNULL: u8 = 0xc6;
pub(super) const IFNONNULL: u8 = 0xc7;
pub(super) const GOTO_W: u8 = 0xc8;

pub(super) const ICONST_1: u8 = 0x04;
#[cfg(test)]
pub(super) const ICONST_3: u8 = 0x06;

pub(super) const GETSTATIC: u8 = 0xb2;
pub(super) const PUTSTATIC: u8 = 0xb3;
pub(super) const GETFIELD: u8 = 0xb4;
pub(super) const PUTFIELD: u8 = 0xb5;
pub(super) const INVOKEVIRTUAL: u8 = 0xb6;
pub(super) const INVOKESPECIAL: u8 = 0xb7;
pub(super) const INVOKESTATIC: u8 = 0xb8;
pub(super) const INVOKEINTERFACE: u8 = 0xb9;
pub(super) const INVOKEDYNAMIC: u8 = 0xba;
pub(super) const NEWARRAY: u8 = 0xbc;
pub(super) const ARRAYLENGTH: u8 = 0xbe;
pub(super) const ATHROW: u8 = 0xbf;
pub(super) const MONITORENTER: u8 = 0xc2;
pub(super) const MONITOREXIT: u8 = 0xc3;
pub(super) const MULTIANEWARRAY: u8 = 0xc5;
pub(super) const IRETURN: u8 = 0xac;
pub(super) const LRETURN: u8 = 0xad;
pub(super) const FRETURN: u8 = 0xae;
pub(super) const DRETURN: u8 = 0xaf;
pub(super) const ARETURN: u8 = 0xb0;
pub(super) const RETURN: u8 = 0xb1;

use std::num::NonZeroU8;

use crate::primitive::PrimitiveType;
use crate::source_type::ClassType;
use crate::types::{ArrayElement, ArrayType};

use super::stack::{StackArrayType, StackTy, StackValue};

/// Element type operand of `newarray` (JVMS 25 Table 6.5.newarray-A).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(super) enum PrimitiveArrayCode {
    Boolean = 4,
    Char = 5,
    Float = 6,
    Double = 7,
    Byte = 8,
    Short = 9,
    Int = 10,
    Long = 11,
}

impl From<PrimitiveType> for PrimitiveArrayCode {
    fn from(ty: PrimitiveType) -> Self {
        match ty {
            PrimitiveType::Boolean => Self::Boolean,
            PrimitiveType::Char => Self::Char,
            PrimitiveType::Float => Self::Float,
            PrimitiveType::Double => Self::Double,
            PrimitiveType::Byte => Self::Byte,
            PrimitiveType::Short => Self::Short,
            PrimitiveType::Int => Self::Int,
            PrimitiveType::Long => Self::Long,
        }
    }
}

impl PrimitiveArrayCode {
    /// The one-dimensional array that `newarray` creates for this code.
    pub(super) fn array_value(self) -> StackValue {
        let element = match self {
            Self::Boolean => PrimitiveType::Boolean,
            Self::Char => PrimitiveType::Char,
            Self::Float => PrimitiveType::Float,
            Self::Double => PrimitiveType::Double,
            Self::Byte => PrimitiveType::Byte,
            Self::Short => PrimitiveType::Short,
            Self::Int => PrimitiveType::Int,
            Self::Long => PrimitiveType::Long,
        };
        StackValue::Array(StackArrayType::new(ArrayType::new(
            ArrayElement::Primitive(element),
            NonZeroU8::MIN,
        )))
    }
}

/// Opcodes whose only operand is a `CONSTANT_Class` index.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(super) enum ClassOp {
    New = 0xbb,
    ANewArray = 0xbd,
    CheckCast = 0xc0,
    InstanceOf = 0xc1,
}

#[derive(Clone, Copy)]
pub(super) enum StackEffect {
    None,
    Push(StackTy),
    PushNull,
    Pop(StackTy),
    PopRef,
    PopTwoRefs,
    Pop1,
    Pop2,
    Dup,
    Dup2,
    DupX1,
    DupX2,
    Dup2X1,
    Dup2X2,
    Swap,
    NewPrimitiveArray(PrimitiveArrayCode),
    ArrayLength,
    /// Load an element of this type; `Byte` also accepts `boolean[]`.
    PrimitiveArrayLoad(PrimitiveType),
    /// Store an element of this type; `Byte` also accepts `boolean[]`.
    PrimitiveArrayStore(PrimitiveType),
    ReferenceArrayLoad,
    ReferenceArrayStore,
    Unary {
        input: StackTy,
        output: StackTy,
    },
    Binary {
        input: StackTy,
        output: Option<StackTy>,
    },
    Shift(StackTy),
    ReturnValue(StackTy),
    Return,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct InstructionAnchor(pub(super) usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct CodePosition(pub(super) usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Label(pub(super) usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct TableSwitchId(pub(super) u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct LookupSwitchId(pub(super) u32);

/// One symbolic JVM instruction. Lowering chooses non-branch forms and branch
/// polarity/topology; final layout relaxes individual branches between narrow
/// 16-bit and widened 32-bit encodings and computes dynamic 4-byte alignment
/// padding for `tableswitch` and `lookupswitch`.
#[derive(Clone, Copy)]
pub(super) enum Instruction {
    Simple(u8),
    U8 {
        opcode: u8,
        operand: u8,
    },
    U16 {
        opcode: u8,
        operand: u16,
    },
    Iinc {
        slot: u8,
        delta: i8,
    },
    WideLocal {
        opcode: u8,
        slot: u16,
    },
    WideIinc {
        slot: u16,
        delta: i16,
    },
    Field {
        opcode: u8,
        index: u16,
    },
    Invoke {
        opcode: u8,
        index: u16,
    },
    /// `count` is the number of argument words with the receiver.
    InvokeInterface {
        index: u16,
        count: u8,
    },
    InvokeDynamic {
        index: u16,
    },
    NewArray(PrimitiveArrayCode),
    Class {
        op: ClassOp,
        index: u16,
    },
    MultiANewArray {
        index: u16,
        dimensions: u8,
    },
    Branch {
        opcode: u8,
        target: Label,
    },
    /// A `goto` whose target follows it. It has no code, but a frame at that offset is the
    /// one of the target.
    JumpToNext {
        target: Label,
    },
    TableSwitch(TableSwitchId),
    LookupSwitch(LookupSwitchId),
}

/// One typed emission request. The physical `Instruction` remains compact in the
/// assembler stream; values needed only for its stack transfer are consumed at
/// the single emission chokepoint.
#[derive(Clone)]
pub(super) struct Emission {
    instruction: Instruction,
    transfer: EmissionTransfer,
}

#[derive(Clone)]
pub(super) enum EmissionTransfer {
    Fixed,
    Push(StackValue),
    Pop(StackValue),
    Return(StackValue),
    /// Pop the parameters and the receiver, then push the result. `getfield` has
    /// this transfer too.
    Invoke {
        receiver: Option<StackValue>,
        parameters: Vec<StackValue>,
        result: Option<StackValue>,
    },
    /// Pop the value and the object of `owner` that it is stored into.
    PutField {
        owner: ClassType,
        value: StackValue,
    },
    /// Push the uninitialized object that this `new` creates.
    NewObject(ClassType),
    /// Pop the parameters and an uninitialized object of `class`, and turn every
    /// copy of that object into an initialized one.
    Construct {
        class: ClassType,
        parameters: Vec<StackValue>,
    },
    /// Pop `dimensions` counts and push the created array.
    CreateArray {
        dimensions: u8,
        result: StackArrayType,
    },
    /// Pop a reference and push the class or array value that it is checked to be.
    CheckCast(StackValue),
    /// Pop a reference and push an `int`.
    InstanceOf,
}

impl Emission {
    pub(super) fn push(instruction: Instruction, value: StackValue) -> Self {
        instruction.assert_valid_form();
        assert!(
            instruction.accepts_explicit_push(&value),
            "instruction and explicit stack type are incompatible"
        );
        Emission {
            instruction,
            transfer: EmissionTransfer::Push(value),
        }
    }

    pub(super) fn pop(instruction: Instruction, expected: StackValue) -> Self {
        instruction.assert_valid_form();
        assert!(
            instruction.accepts_explicit_pop(&expected),
            "instruction and explicit pop type are incompatible"
        );
        Emission {
            instruction,
            transfer: EmissionTransfer::Pop(expected),
        }
    }

    pub(super) fn return_ref(expected: StackValue) -> Self {
        assert!(
            expected.is_typed_reference(),
            "areturn expected type must be a reference"
        );
        Emission {
            instruction: Instruction::Simple(ARETURN),
            transfer: EmissionTransfer::Return(expected),
        }
    }

    /// Throw a value of a type that is assignable to `throwable`.
    pub(super) fn throw(throwable: ClassType) -> Self {
        Emission {
            instruction: Instruction::Simple(ATHROW),
            transfer: EmissionTransfer::Return(StackValue::Class(throwable)),
        }
    }

    pub(super) fn get_static(index: u16, value: StackValue) -> Self {
        assert!(
            value.is_declarable(),
            "field value cannot be uninitialized or null"
        );
        Emission {
            instruction: Instruction::Field {
                opcode: GETSTATIC,
                index,
            },
            transfer: EmissionTransfer::Push(value),
        }
    }

    pub(super) fn put_static(index: u16, expected: StackValue) -> Self {
        assert!(
            expected.is_declarable(),
            "field value cannot be uninitialized or null"
        );
        Emission {
            instruction: Instruction::Field {
                opcode: PUTSTATIC,
                index,
            },
            transfer: EmissionTransfer::Pop(expected),
        }
    }

    pub(super) fn get_field(index: u16, owner: ClassType, value: StackValue) -> Self {
        assert!(
            value.is_declarable(),
            "field value cannot be uninitialized or null"
        );
        Emission {
            instruction: Instruction::Field {
                opcode: GETFIELD,
                index,
            },
            transfer: EmissionTransfer::Invoke {
                receiver: Some(StackValue::Class(owner)),
                parameters: Vec::new(),
                result: Some(value),
            },
        }
    }

    pub(super) fn put_field(index: u16, owner: ClassType, value: StackValue) -> Self {
        assert!(
            value.is_declarable(),
            "field value cannot be uninitialized or null"
        );
        Emission {
            instruction: Instruction::Field {
                opcode: PUTFIELD,
                index,
            },
            transfer: EmissionTransfer::PutField { owner, value },
        }
    }

    /// `new` creating an object of `class`, whose pool entry is at `index`.
    pub(super) fn new_object(index: u16, class: ClassType) -> Self {
        Emission {
            instruction: Instruction::Class {
                op: ClassOp::New,
                index,
            },
            transfer: EmissionTransfer::NewObject(class),
        }
    }

    /// `invokespecial` of the constructor of `class` at `index`.
    pub(super) fn construct(index: u16, class: ClassType, parameters: Vec<StackValue>) -> Self {
        assert!(
            parameters.iter().all(StackValue::is_declarable),
            "constructor parameter cannot be uninitialized or null"
        );
        Emission {
            instruction: Instruction::Invoke {
                opcode: INVOKESPECIAL,
                index,
            },
            transfer: EmissionTransfer::Construct { class, parameters },
        }
    }

    pub(super) fn invoke(
        opcode: u8,
        index: u16,
        receiver: Option<StackValue>,
        parameters: Vec<StackValue>,
        result: Option<StackValue>,
    ) -> Self {
        match opcode {
            INVOKESTATIC => {
                assert!(receiver.is_none(), "invokestatic must not have a receiver");
            }
            INVOKEVIRTUAL | INVOKESPECIAL => {
                assert!(
                    receiver
                        .as_ref()
                        .is_some_and(StackValue::is_typed_reference),
                    "invocation receiver must be a reference"
                );
            }
            INVOKEINTERFACE => {
                assert!(
                    matches!(receiver, Some(StackValue::Class(_))),
                    "invokeinterface receiver must have a class or interface type"
                );
            }
            other => panic!("unsupported invocation opcode: {other:#x}"),
        }
        assert!(
            parameters.iter().all(StackValue::is_declarable),
            "invocation parameter cannot be uninitialized or null"
        );
        assert!(
            result.as_ref().is_none_or(StackValue::is_declarable),
            "invocation result cannot be uninitialized or null"
        );
        let instruction = if opcode == INVOKEINTERFACE {
            let words = 1 + parameters.iter().map(StackValue::width).sum::<u16>();
            let count = u8::try_from(words).expect("a method has at most 255 argument words");
            Instruction::InvokeInterface { index, count }
        } else {
            Instruction::Invoke { opcode, index }
        };
        Emission {
            instruction,
            transfer: EmissionTransfer::Invoke {
                receiver,
                parameters,
                result,
            },
        }
    }

    pub(super) fn invoke_dynamic(
        index: u16,
        parameters: Vec<StackValue>,
        result: StackValue,
    ) -> Self {
        assert!(
            parameters.iter().all(StackValue::is_declarable),
            "invokedynamic parameter cannot be uninitialized or null"
        );
        assert!(
            result.is_declarable(),
            "invokedynamic result cannot be uninitialized or null"
        );
        Emission {
            instruction: Instruction::InvokeDynamic { index },
            transfer: EmissionTransfer::Invoke {
                receiver: None,
                parameters,
                result: Some(result),
            },
        }
    }

    /// `anewarray` creating `result`, whose component class is at `index`.
    pub(super) fn new_reference_array(index: u16, result: StackArrayType) -> Self {
        assert!(
            result.primitive_component().is_none(),
            "anewarray cannot create a one-dimensional primitive array"
        );
        Emission {
            instruction: Instruction::Class {
                op: ClassOp::ANewArray,
                index,
            },
            transfer: EmissionTransfer::CreateArray {
                dimensions: 1,
                result,
            },
        }
    }

    /// `multianewarray` creating `result`, whose own class is at `index`.
    pub(super) fn new_multi_array(index: u16, dimensions: u8, result: StackArrayType) -> Self {
        assert!(
            (1..=result.dims()).contains(&dimensions),
            "multianewarray dimension count {dimensions} is outside 1..={}",
            result.dims()
        );
        Emission {
            instruction: Instruction::MultiANewArray { index, dimensions },
            transfer: EmissionTransfer::CreateArray { dimensions, result },
        }
    }

    /// `checkcast` to `target`, whose class is at `index`.
    pub(super) fn check_cast(index: u16, target: StackValue) -> Self {
        assert!(
            target.is_typed_reference(),
            "checkcast needs a class or array type"
        );
        Emission {
            instruction: Instruction::Class {
                op: ClassOp::CheckCast,
                index,
            },
            transfer: EmissionTransfer::CheckCast(target),
        }
    }

    /// `instanceof` of the class at `index`.
    pub(super) fn instance_of(index: u16) -> Self {
        Emission {
            instruction: Instruction::Class {
                op: ClassOp::InstanceOf,
                index,
            },
            transfer: EmissionTransfer::InstanceOf,
        }
    }

    pub(super) fn into_parts(self) -> (Instruction, EmissionTransfer) {
        (self.instruction, self.transfer)
    }
}

impl From<Instruction> for Emission {
    fn from(instruction: Instruction) -> Self {
        instruction.assert_valid_form();
        Emission {
            instruction,
            transfer: EmissionTransfer::Fixed,
        }
    }
}

impl Instruction {
    fn assert_valid_form(self) {
        let short = |base: u8, opcode: u8| (base..=base + 3).contains(&opcode);
        let valid = match self {
            Instruction::Simple(opcode) => {
                (ACONST_NULL..=DCONST_1).contains(&opcode)
                    || short(ILOAD_0, opcode)
                    || short(LLOAD_0, opcode)
                    || short(FLOAD_0, opcode)
                    || short(DLOAD_0, opcode)
                    || short(ALOAD_0, opcode)
                    || short(ISTORE_0, opcode)
                    || short(LSTORE_0, opcode)
                    || short(FSTORE_0, opcode)
                    || short(DSTORE_0, opcode)
                    || short(ASTORE_0, opcode)
                    || opcode == POP
                    || opcode == POP2
                    || (IALOAD..=SALOAD).contains(&opcode)
                    || (IASTORE..=SASTORE).contains(&opcode)
                    || opcode == DUP
                    || opcode == DUP_X1
                    || opcode == DUP_X2
                    || opcode == DUP2_X1
                    || opcode == DUP2
                    || opcode == DUP2_X2
                    || opcode == SWAP
                    || opcode == ARRAYLENGTH
                    || (IADD..=LXOR).contains(&opcode)
                    || (I2L..=I2S).contains(&opcode)
                    || (LCMP..=DCMPG).contains(&opcode)
                    || (IRETURN..=RETURN).contains(&opcode)
                    || matches!(opcode, MONITORENTER | MONITOREXIT)
            }
            Instruction::U8 { opcode, .. } => {
                matches!(
                    opcode,
                    BIPUSH
                        | LDC
                        | ILOAD
                        | LLOAD
                        | FLOAD
                        | DLOAD
                        | ALOAD
                        | ISTORE
                        | LSTORE
                        | FSTORE
                        | DSTORE
                        | ASTORE
                )
            }
            Instruction::U16 { opcode, .. } => matches!(opcode, SIPUSH | LDC_W | LDC2_W),
            Instruction::Iinc { .. } | Instruction::WideIinc { .. } => true,
            Instruction::WideLocal { opcode, .. } => {
                matches!(
                    opcode,
                    ILOAD
                        | LLOAD
                        | FLOAD
                        | DLOAD
                        | ALOAD
                        | ISTORE
                        | LSTORE
                        | FSTORE
                        | DSTORE
                        | ASTORE
                )
            }
            Instruction::Field { opcode, .. } => {
                matches!(opcode, GETSTATIC | PUTSTATIC | GETFIELD | PUTFIELD)
            }
            Instruction::Invoke { opcode, .. } => {
                matches!(opcode, INVOKEVIRTUAL | INVOKESPECIAL | INVOKESTATIC)
            }
            Instruction::InvokeInterface { count, .. } => count >= 1,
            Instruction::InvokeDynamic { .. }
            | Instruction::NewArray(_)
            | Instruction::Class { .. } => true,
            Instruction::MultiANewArray { dimensions, .. } => dimensions >= 1,
            Instruction::Branch { opcode, .. } => opcode == GOTO || is_cond_branch_opcode(opcode),
            Instruction::JumpToNext { .. }
            | Instruction::TableSwitch(_)
            | Instruction::LookupSwitch(_) => false,
        };
        assert!(valid, "opcode is incompatible with its instruction form");
    }

    /// Return the complete typed effect for an opcode whose operands determine
    /// its computational types. Ambiguous pool loads, fields, invocations,
    /// switches, class-operand instructions, and reference local loads/stores and
    /// returns use the emitter's explicit typed entry points instead.
    pub(super) fn stack_effect(self) -> Option<StackEffect> {
        match self {
            Instruction::Simple(opcode)
            | Instruction::U8 { opcode, .. }
            | Instruction::U16 { opcode, .. }
            | Instruction::WideLocal { opcode, .. } => fixed_stack_effect(opcode),
            Instruction::Iinc { .. } | Instruction::WideIinc { .. } => Some(StackEffect::None),
            Instruction::NewArray(code) => Some(StackEffect::NewPrimitiveArray(code)),
            Instruction::Field { .. }
            | Instruction::Invoke { .. }
            | Instruction::InvokeInterface { .. }
            | Instruction::InvokeDynamic { .. }
            | Instruction::Class { .. }
            | Instruction::MultiANewArray { .. }
            | Instruction::JumpToNext { .. }
            | Instruction::TableSwitch(_)
            | Instruction::LookupSwitch(_) => None,
            Instruction::Branch { opcode, .. } if (IF_ICMPEQ..=IF_ICMPLE).contains(&opcode) => {
                Some(StackEffect::Binary {
                    input: StackTy::Int,
                    output: None,
                })
            }
            Instruction::Branch {
                opcode: IF_ACMPEQ | IF_ACMPNE,
                ..
            } => Some(StackEffect::PopTwoRefs),
            Instruction::Branch {
                opcode: IFNULL | IFNONNULL,
                ..
            } => Some(StackEffect::PopRef),
            Instruction::Branch { opcode, .. } if (IFEQ..=IFLE).contains(&opcode) => {
                Some(StackEffect::Pop(StackTy::Int))
            }
            Instruction::Branch { opcode: GOTO, .. } => Some(StackEffect::None),
            Instruction::Branch { opcode, .. } => {
                panic!("unsupported branch opcode: {opcode:#x}")
            }
        }
    }

    fn accepts_explicit_push(self, value: &StackValue) -> bool {
        match self {
            Instruction::Simple(ALOAD_0) => {
                value.is_typed_reference() || *value == StackValue::UninitializedThis
            }
            Instruction::Simple(op) if ((ALOAD_0 + 1)..=(ALOAD_0 + 3)).contains(&op) => {
                value.is_typed_reference()
            }
            Instruction::U8 { opcode: ALOAD, .. }
            | Instruction::WideLocal { opcode: ALOAD, .. } => value.is_typed_reference(),
            Instruction::U8 { opcode: LDC, .. } | Instruction::U16 { opcode: LDC_W, .. } => {
                matches!(
                    value,
                    StackValue::Primitive(StackTy::Int | StackTy::Float)
                        // Any class of the library, of which only `java.lang.Class` has constants.
                        | StackValue::Class(ClassType::String | ClassType::Library(_))
                )
            }
            Instruction::U16 { opcode: LDC2_W, .. } => matches!(
                value,
                StackValue::Primitive(StackTy::Long | StackTy::Double)
            ),
            _ => false,
        }
    }

    fn accepts_explicit_pop(self, value: &StackValue) -> bool {
        match self {
            Instruction::Simple(op) if (ASTORE_0..=ASTORE_0 + 3).contains(&op) => {
                value.is_typed_reference()
            }
            Instruction::U8 { opcode: ASTORE, .. }
            | Instruction::WideLocal { opcode: ASTORE, .. } => value.is_typed_reference(),
            _ => false,
        }
    }
}

pub(super) fn is_cond_branch_opcode(opcode: u8) -> bool {
    (IFEQ..=IF_ACMPNE).contains(&opcode) || matches!(opcode, IFNULL | IFNONNULL)
}

/// Invert one JVM conditional branch. Widened conditional encoding uses the
/// inverse to skip its following `goto_w`.
pub(super) fn negate_conditional(opcode: u8) -> u8 {
    match opcode {
        IFEQ => IFNE,
        IFNE => IFEQ,
        IFLT => IFGE,
        IFGE => IFLT,
        IFGT => IFLE,
        IFLE => IFGT,
        IF_ICMPEQ => IF_ICMPNE,
        IF_ICMPNE => IF_ICMPEQ,
        IF_ICMPLT => IF_ICMPGE,
        IF_ICMPGE => IF_ICMPLT,
        IF_ICMPGT => IF_ICMPLE,
        IF_ICMPLE => IF_ICMPGT,
        IF_ACMPEQ => IF_ACMPNE,
        IF_ACMPNE => IF_ACMPEQ,
        IFNULL => IFNONNULL,
        IFNONNULL => IFNULL,
        other => panic!("not a conditional branch opcode: {other:#x}"),
    }
}

/// Typed stack effect for every current opcode whose physical form determines
/// its computational types. Ambiguous pool loads, fields, invocations,
/// class-operand instructions, and reference local/return opcodes carry their
/// modeled values in `Emission` instead.
fn fixed_stack_effect(opcode: u8) -> Option<StackEffect> {
    let short = |base: u8| (base..=base + 3).contains(&opcode);
    let push = |ty| Some(StackEffect::Push(ty));
    let pop = |ty| Some(StackEffect::Pop(ty));
    let unary = |input, output| Some(StackEffect::Unary { input, output });
    let binary = |input, output| Some(StackEffect::Binary { input, output });
    let load = |ty| Some(StackEffect::PrimitiveArrayLoad(ty));
    let store = |ty| Some(StackEffect::PrimitiveArrayStore(ty));
    match opcode {
        ACONST_NULL => Some(StackEffect::PushNull),
        ICONST_M1..=0x08 | BIPUSH | SIPUSH => push(StackTy::Int),
        LCONST_0..=LCONST_1 => push(StackTy::Long),
        FCONST_0..=FCONST_2 => push(StackTy::Float),
        DCONST_0..=DCONST_1 => push(StackTy::Double),
        LDC | LDC_W | LDC2_W | ALOAD | ASTORE | ARETURN | ATHROW => None,
        ILOAD => push(StackTy::Int),
        LLOAD => push(StackTy::Long),
        FLOAD => push(StackTy::Float),
        DLOAD => push(StackTy::Double),
        ISTORE => pop(StackTy::Int),
        LSTORE => pop(StackTy::Long),
        FSTORE => pop(StackTy::Float),
        DSTORE => pop(StackTy::Double),
        POP => Some(StackEffect::Pop1),
        POP2 => Some(StackEffect::Pop2),
        DUP => Some(StackEffect::Dup),
        DUP2 => Some(StackEffect::Dup2),
        DUP_X1 => Some(StackEffect::DupX1),
        DUP_X2 => Some(StackEffect::DupX2),
        DUP2_X1 => Some(StackEffect::Dup2X1),
        DUP2_X2 => Some(StackEffect::Dup2X2),
        SWAP => Some(StackEffect::Swap),

        ARRAYLENGTH => Some(StackEffect::ArrayLength),
        MONITORENTER | MONITOREXIT => Some(StackEffect::PopRef),
        AALOAD => Some(StackEffect::ReferenceArrayLoad),
        AASTORE => Some(StackEffect::ReferenceArrayStore),
        IALOAD => load(PrimitiveType::Int),
        LALOAD => load(PrimitiveType::Long),
        FALOAD => load(PrimitiveType::Float),
        DALOAD => load(PrimitiveType::Double),
        BALOAD => load(PrimitiveType::Byte),
        CALOAD => load(PrimitiveType::Char),
        SALOAD => load(PrimitiveType::Short),
        IASTORE => store(PrimitiveType::Int),
        LASTORE => store(PrimitiveType::Long),
        FASTORE => store(PrimitiveType::Float),
        DASTORE => store(PrimitiveType::Double),
        BASTORE => store(PrimitiveType::Byte),
        CASTORE => store(PrimitiveType::Char),
        SASTORE => store(PrimitiveType::Short),

        IADD | ISUB | IMUL | IDIV | IREM | IAND | IOR | IXOR => {
            binary(StackTy::Int, Some(StackTy::Int))
        }
        LADD | LSUB | LMUL | LDIV | LREM | LAND | LOR | LXOR => {
            binary(StackTy::Long, Some(StackTy::Long))
        }
        FADD | FSUB | FMUL | FDIV | FREM => binary(StackTy::Float, Some(StackTy::Float)),
        DADD | DSUB | DMUL | DDIV | DREM => binary(StackTy::Double, Some(StackTy::Double)),
        INEG => unary(StackTy::Int, StackTy::Int),
        LNEG => unary(StackTy::Long, StackTy::Long),
        FNEG => unary(StackTy::Float, StackTy::Float),
        DNEG => unary(StackTy::Double, StackTy::Double),
        ISHL | ISHR | IUSHR => Some(StackEffect::Shift(StackTy::Int)),
        LSHL | LSHR | LUSHR => Some(StackEffect::Shift(StackTy::Long)),

        I2L => unary(StackTy::Int, StackTy::Long),
        I2F => unary(StackTy::Int, StackTy::Float),
        I2D => unary(StackTy::Int, StackTy::Double),
        L2I => unary(StackTy::Long, StackTy::Int),
        L2F => unary(StackTy::Long, StackTy::Float),
        L2D => unary(StackTy::Long, StackTy::Double),
        F2I => unary(StackTy::Float, StackTy::Int),
        F2L => unary(StackTy::Float, StackTy::Long),
        F2D => unary(StackTy::Float, StackTy::Double),
        D2I => unary(StackTy::Double, StackTy::Int),
        D2L => unary(StackTy::Double, StackTy::Long),
        D2F => unary(StackTy::Double, StackTy::Float),
        I2B | I2C | I2S => unary(StackTy::Int, StackTy::Int),

        LCMP => binary(StackTy::Long, Some(StackTy::Int)),
        FCMPL | FCMPG => binary(StackTy::Float, Some(StackTy::Int)),
        DCMPL | DCMPG => binary(StackTy::Double, Some(StackTy::Int)),
        IRETURN => Some(StackEffect::ReturnValue(StackTy::Int)),
        LRETURN => Some(StackEffect::ReturnValue(StackTy::Long)),
        FRETURN => Some(StackEffect::ReturnValue(StackTy::Float)),
        DRETURN => Some(StackEffect::ReturnValue(StackTy::Double)),
        RETURN => Some(StackEffect::Return),

        _ if short(ILOAD_0) => push(StackTy::Int),
        _ if short(LLOAD_0) => push(StackTy::Long),
        _ if short(FLOAD_0) => push(StackTy::Float),
        _ if short(DLOAD_0) => push(StackTy::Double),
        _ if short(ISTORE_0) => pop(StackTy::Int),
        _ if short(LSTORE_0) => pop(StackTy::Long),
        _ if short(FSTORE_0) => pop(StackTy::Float),
        _ if short(DSTORE_0) => pop(StackTy::Double),
        _ if short(ALOAD_0) || short(ASTORE_0) => None,
        _ => panic!("opcode has no fixed stack effect: {opcode:#x}"),
    }
}
