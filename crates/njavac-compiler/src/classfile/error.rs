use std::fmt;

/// Class-file tables whose serialized count is a 16-bit unsigned integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableKind {
    Interfaces,
    Fields,
    Methods,
    ClassAttributes,
    FieldAttributes,
    MethodAttributes,
    CodeAttributes,
    ExceptionTable,
    LineNumberTable,
    StackMapFrames,
    StackMapLocals,
    StackMapStack,
    BootstrapMethods,
    BootstrapArguments,
    InnerClasses,
    Exceptions,
    NestMembers,
}

impl TableKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Interfaces => "interfaces",
            Self::Fields => "fields",
            Self::Methods => "methods",
            Self::ClassAttributes => "class attributes",
            Self::FieldAttributes => "field attributes",
            Self::MethodAttributes => "method attributes",
            Self::CodeAttributes => "Code attributes",
            Self::ExceptionTable => "exception table",
            Self::LineNumberTable => "LineNumberTable",
            Self::StackMapFrames => "StackMapTable frames",
            Self::StackMapLocals => "StackMapTable locals",
            Self::StackMapStack => "StackMapTable stack",
            Self::BootstrapMethods => "BootstrapMethods",
            Self::BootstrapArguments => "BootstrapMethods arguments",
            Self::InnerClasses => "InnerClasses",
            Self::Exceptions => "Exceptions",
            Self::NestMembers => "NestMembers",
        }
    }
}

/// Class-file attributes whose serialized body length is a 32-bit unsigned integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributeKind {
    ConstantValue,
    Code,
    LineNumberTable,
    StackMapTable,
    SourceFile,
    BootstrapMethods,
    InnerClasses,
    EnclosingMethod,
    Exceptions,
    NestHost,
    NestMembers,
    MethodParameters,
    Signature,
}

impl AttributeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ConstantValue => "ConstantValue",
            Self::Code => "Code",
            Self::LineNumberTable => "LineNumberTable",
            Self::StackMapTable => "StackMapTable",
            Self::SourceFile => "SourceFile",
            Self::BootstrapMethods => "BootstrapMethods",
            Self::InnerClasses => "InnerClasses",
            Self::EnclosingMethod => "EnclosingMethod",
            Self::Exceptions => "Exceptions",
            Self::NestHost => "NestHost",
            Self::NestMembers => "NestMembers",
            Self::MethodParameters => "MethodParameters",
            Self::Signature => "Signature",
        }
    }
}

/// Structural JVM class-file format limit exceeded during constant-pool
/// interning or serialization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClassfileError {
    ConstantPoolOverflow,
    ModifiedUtf8TooLong { len: usize },
    CodeTooLarge { len: usize },
    TableTooLarge { kind: TableKind, len: usize },
    AttributeTooLarge { kind: AttributeKind, len: usize },
}

impl fmt::Display for ClassfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ConstantPoolOverflow => write!(f, "constant pool count exceeds 65535"),
            Self::ModifiedUtf8TooLong { len } => {
                write!(f, "modified UTF-8 payload length {len} exceeds 65535 bytes")
            }
            Self::CodeTooLarge { len } => {
                write!(f, "method code length {len} exceeds 65535 bytes")
            }
            Self::TableTooLarge { kind, len } => {
                write!(f, "{} count {len} exceeds 65535", kind.as_str())
            }
            Self::AttributeTooLarge { kind, len } => {
                write!(
                    f,
                    "{} attribute length {len} exceeds {} bytes",
                    kind.as_str(),
                    u32::MAX
                )
            }
        }
    }
}

impl std::error::Error for ClassfileError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classfile_error_display_messages_are_pinned() {
        assert_eq!(
            ClassfileError::ConstantPoolOverflow.to_string(),
            "constant pool count exceeds 65535"
        );
        assert_eq!(
            ClassfileError::ModifiedUtf8TooLong { len: 65_536 }.to_string(),
            "modified UTF-8 payload length 65536 exceeds 65535 bytes"
        );
        assert_eq!(
            ClassfileError::CodeTooLarge { len: 65_536 }.to_string(),
            "method code length 65536 exceeds 65535 bytes"
        );

        let table_cases = [
            (
                TableKind::Interfaces,
                "interfaces count 65536 exceeds 65535",
            ),
            (TableKind::Fields, "fields count 65536 exceeds 65535"),
            (TableKind::Methods, "methods count 65536 exceeds 65535"),
            (
                TableKind::ClassAttributes,
                "class attributes count 65536 exceeds 65535",
            ),
            (
                TableKind::FieldAttributes,
                "field attributes count 65536 exceeds 65535",
            ),
            (
                TableKind::MethodAttributes,
                "method attributes count 65536 exceeds 65535",
            ),
            (
                TableKind::CodeAttributes,
                "Code attributes count 65536 exceeds 65535",
            ),
            (
                TableKind::LineNumberTable,
                "LineNumberTable count 65536 exceeds 65535",
            ),
            (
                TableKind::StackMapFrames,
                "StackMapTable frames count 65536 exceeds 65535",
            ),
            (
                TableKind::StackMapLocals,
                "StackMapTable locals count 65536 exceeds 65535",
            ),
            (
                TableKind::StackMapStack,
                "StackMapTable stack count 65536 exceeds 65535",
            ),
            (
                TableKind::BootstrapMethods,
                "BootstrapMethods count 65536 exceeds 65535",
            ),
            (
                TableKind::BootstrapArguments,
                "BootstrapMethods arguments count 65536 exceeds 65535",
            ),
        ];
        for (kind, expected) in table_cases {
            assert_eq!(
                ClassfileError::TableTooLarge { kind, len: 65_536 }.to_string(),
                expected
            );
        }

        let attr_cases = [
            (
                AttributeKind::ConstantValue,
                "ConstantValue",
                "ConstantValue attribute length 4294967296 exceeds 4294967295 bytes",
            ),
            (
                AttributeKind::Code,
                "Code",
                "Code attribute length 4294967296 exceeds 4294967295 bytes",
            ),
            (
                AttributeKind::LineNumberTable,
                "LineNumberTable",
                "LineNumberTable attribute length 4294967296 exceeds 4294967295 bytes",
            ),
            (
                AttributeKind::StackMapTable,
                "StackMapTable",
                "StackMapTable attribute length 4294967296 exceeds 4294967295 bytes",
            ),
            (
                AttributeKind::SourceFile,
                "SourceFile",
                "SourceFile attribute length 4294967296 exceeds 4294967295 bytes",
            ),
            (
                AttributeKind::BootstrapMethods,
                "BootstrapMethods",
                "BootstrapMethods attribute length 4294967296 exceeds 4294967295 bytes",
            ),
        ];
        for (kind, name, expected) in attr_cases {
            assert_eq!(kind.as_str(), name);
            if let Ok(over) = usize::try_from(u64::from(u32::MAX) + 1) {
                assert_eq!(
                    ClassfileError::AttributeTooLarge { kind, len: over }.to_string(),
                    expected
                );
            }
        }
    }
}
