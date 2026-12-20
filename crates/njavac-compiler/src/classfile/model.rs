use super::error::AttributeKind;

/// A `verification_type_info` in a StackMapTable frame: the verifier's view of
/// one local or stack slot. The small integral types (`boolean`, `byte`, `char`,
/// `short`, `int`) map to `Integer`; `Top` preserves an interior physical slot
/// for an uninitialized local. `Object` carries the referenced class's internal
/// name, resolved to its constant-pool `Class` index during serialization. A
/// `Long` or `Double` is a single entry even though it occupies two JVM slots.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum VerificationType {
    Top,            // tag 0
    Integer,        // tag 1
    Float,          // tag 2
    Double,         // tag 3
    Long,           // tag 4
    Object(String), // tag 7 + u2 Class index
}

/// Typed index into a method's deduplicated `StackMapTable` locals table.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LocalsId(pub usize);

/// One stack-map point: the verifier state (deduplicated locals index plus
/// operand stack) at a branch target, keyed by its absolute bytecode offset.
/// Codegen produces these in strictly increasing offset order; serialization
/// derives each JVMS `offset_delta` and selects the compact frame form relative
/// to the previous frame's state.
pub struct StackFrame {
    pub offset: u16,
    pub locals: LocalsId,
    pub stack: Vec<VerificationType>,
}

/// Complete verifier stack-map metadata for one method with at least one live
/// branch target.
pub struct StackMapTable {
    pub locals_table: Vec<Vec<VerificationType>>,
    pub entry_locals: LocalsId,
    pub frames: Vec<StackFrame>,
}

/// One owned class-file attribute. Vector order is serialization order.
pub enum Attribute {
    Code(CodeAttribute),
    LineNumberTable(Vec<(u16, u16)>),
    StackMapTable(StackMapTable),
    SourceFile(String),
}

impl Attribute {
    pub fn kind(&self) -> AttributeKind {
        match self {
            Self::Code(_) => AttributeKind::Code,
            Self::LineNumberTable(_) => AttributeKind::LineNumberTable,
            Self::StackMapTable(_) => AttributeKind::StackMapTable,
            Self::SourceFile(_) => AttributeKind::SourceFile,
        }
    }
}

/// The body of a `Code` attribute. Exception handlers are not supported yet, so
/// `exception_table` records the only current state without modeling future rows.
pub struct CodeAttribute {
    pub max_stack: u16,
    pub max_locals: u16,
    pub code: Vec<u8>,
    pub exception_table: (),
    pub attributes: Vec<Attribute>,
}

impl CodeAttribute {
    pub fn new(
        max_stack: u16,
        max_locals: u16,
        code: Vec<u8>,
        line_numbers: Vec<(u16, u16)>,
        stack_map: Option<StackMapTable>,
    ) -> Self {
        assert!(
            !code.is_empty(),
            "Code attribute must contain at least one instruction"
        );
        let mut attributes = Vec::new();
        if !line_numbers.is_empty() {
            attributes.push(Attribute::LineNumberTable(line_numbers));
        }
        if let Some(stack_map) = stack_map {
            assert!(
                !stack_map.frames.is_empty(),
                "StackMapTable must contain at least one frame"
            );
            attributes.push(Attribute::StackMapTable(stack_map));
        }
        CodeAttribute {
            max_stack,
            max_locals,
            code,
            exception_table: (),
            attributes,
        }
    }
}

/// One method with its attributes in class-file order.
pub struct Method {
    pub access_flags: u16,
    pub name: String,
    pub descriptor: String,
    pub attributes: Vec<Attribute>,
}

impl Method {
    pub fn with_code(
        access_flags: u16,
        name: impl Into<String>,
        descriptor: impl Into<String>,
        code: CodeAttribute,
    ) -> Self {
        Method {
            access_flags,
            name: name.into(),
            descriptor: descriptor.into(),
            attributes: vec![Attribute::Code(code)],
        }
    }
}

pub struct ClassFile {
    pub access_flags: u16,
    pub this_class: String,
    pub super_class: String,
    pub methods: Vec<Method>,
    pub attributes: Vec<Attribute>,
}

impl ClassFile {
    pub fn new(
        access_flags: u16,
        this_class: impl Into<String>,
        super_class: impl Into<String>,
        methods: Vec<Method>,
        source_file: impl Into<String>,
    ) -> Self {
        ClassFile {
            access_flags,
            this_class: this_class.into(),
            super_class: super_class.into(),
            methods,
            attributes: vec![Attribute::SourceFile(source_file.into())],
        }
    }
}
