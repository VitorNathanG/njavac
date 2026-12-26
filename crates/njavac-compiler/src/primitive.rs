//! The primitive types (JLS 25 §4.2).

/// A primitive Java type. This copyable leaf keeps numeric promotion and opcode
/// selection cheap without creating a second semantic type universe.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PrimitiveType {
    Int,
    Long,
    Float,
    Double,
    Boolean,
    Char,
    Byte,
    Short,
}

impl PrimitiveType {
    pub fn width(self) -> u16 {
        match self {
            PrimitiveType::Long | PrimitiveType::Double => 2,
            _ => 1,
        }
    }

    pub fn is_numeric(self) -> bool {
        self != PrimitiveType::Boolean
    }

    pub fn is_integral(self) -> bool {
        matches!(
            self,
            PrimitiveType::Int
                | PrimitiveType::Long
                | PrimitiveType::Char
                | PrimitiveType::Byte
                | PrimitiveType::Short
        )
    }

    /// The binary name of the class that boxes a value (JLS 25 §5.1.7).
    pub(crate) fn wrapper_name(self) -> &'static str {
        match self {
            PrimitiveType::Boolean => "java/lang/Boolean",
            PrimitiveType::Byte => "java/lang/Byte",
            PrimitiveType::Char => "java/lang/Character",
            PrimitiveType::Short => "java/lang/Short",
            PrimitiveType::Int => "java/lang/Integer",
            PrimitiveType::Long => "java/lang/Long",
            PrimitiveType::Float => "java/lang/Float",
            PrimitiveType::Double => "java/lang/Double",
        }
    }

    pub(crate) fn source_name(self) -> &'static str {
        match self {
            PrimitiveType::Int => "int",
            PrimitiveType::Long => "long",
            PrimitiveType::Float => "float",
            PrimitiveType::Double => "double",
            PrimitiveType::Boolean => "boolean",
            PrimitiveType::Char => "char",
            PrimitiveType::Byte => "byte",
            PrimitiveType::Short => "short",
        }
    }

    pub(crate) fn descriptor_str(self) -> &'static str {
        match self {
            PrimitiveType::Int => "I",
            PrimitiveType::Long => "J",
            PrimitiveType::Float => "F",
            PrimitiveType::Double => "D",
            PrimitiveType::Boolean => "Z",
            PrimitiveType::Char => "C",
            PrimitiveType::Byte => "B",
            PrimitiveType::Short => "S",
        }
    }
}
