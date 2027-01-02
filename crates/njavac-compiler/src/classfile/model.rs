use std::collections::BTreeSet;
use std::rc::Rc;

use super::error::AttributeKind;
use super::modified_utf8;
use super::pool::ReferenceKind;
use crate::fxhash::FxHashMap;
use crate::java_string::JavaString;

/// A `verification_type_info` in a StackMapTable frame: the verifier's view of
/// one local or stack slot. The small integral types (`boolean`, `byte`, `char`,
/// `short`, `int`) map to `Integer`; `Top` preserves an interior physical slot
/// for an uninitialized local; `Null` represents the null reference type.
/// `Object` carries the referenced class's internal name, resolved to its
/// constant-pool `Class` index during serialization. A `Long` or `Double` is a
/// single entry even though it occupies two JVM slots.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum VerificationType {
    Top,     // tag 0
    Integer, // tag 1
    Float,   // tag 2
    Double,  // tag 3
    Long,    // tag 4
    Null,    // tag 5
    /// `this` in a constructor before the constructor it calls returns.
    UninitializedThis, // tag 6
    Object(String), // tag 7 + u2 Class index
    /// An object whose `new` instruction is at this offset.
    Uninitialized(u16), // tag 8 + u2 offset
}

/// Typed index into a method's deduplicated `StackMapTable` locals table.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LocalsId(pub usize);

/// Typed index into a method's `StackMapTable` operand-stack table.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StackId(pub usize);

impl StackId {
    /// The empty operand stack, always the first table entry.
    pub const EMPTY: StackId = StackId(0);
}

/// One stack-map point: the verifier state (indices of its locals and operand
/// stack) at a branch target, keyed by its absolute bytecode offset.
/// Codegen produces these in strictly increasing offset order; serialization
/// derives each JVMS `offset_delta` and selects the compact frame form relative
/// to the previous frame's state.
pub struct StackFrame {
    pub offset: u16,
    pub locals: LocalsId,
    pub stack: StackId,
}

/// Complete verifier stack-map metadata for one method with at least one live
/// branch target.
pub struct StackMapTable {
    pub locals_table: Vec<Vec<VerificationType>>,
    pub entry_locals: LocalsId,
    pub stack_table: Vec<Vec<VerificationType>>,
    pub frames: Vec<StackFrame>,
}

/// Constant-pool entry payload for a JVMS 25 §4.7.2 `ConstantValue` attribute.
/// Floating entries store raw IEEE-754 bit patterns so `-0.0f`/`-0.0` survive
/// round-trips and `NaN` canonicalizes during pool interning.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ConstantValueEntry {
    Integer(i32),
    Long(i64),
    Float(u32),
    Double(u64),
    String(JavaString),
}

/// Static bootstrap argument in a JVMS 25 §4.7.23 `BootstrapMethods` entry.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum BootstrapArg {
    String(JavaString),
}

/// One deduplicable entry in a class's JVMS 25 §4.7.23 `BootstrapMethods` attribute.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct BootstrapMethod {
    pub kind: ReferenceKind,
    pub owner: String,
    pub name: String,
    pub descriptor: String,
    pub arguments: Vec<BootstrapArg>,
}

/// A class that is no member of a package, as an entry of a JVMS 25 §4.7.6
/// `InnerClasses` attribute. A local or anonymous class has no outer class, and an
/// anonymous class has no name.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InnerClass {
    pub class: String,
    pub outer: Option<String>,
    pub name: Option<String>,
    pub flags: u16,
}

/// The nested classes that the classes of a program can name, each after the one that
/// encloses it.
#[derive(Default)]
pub struct NestedClasses {
    entries: Vec<NestedClass>,
    /// The positions of the entries by the names of their classes in Modified UTF-8.
    positions: FxHashMap<Vec<u8>, usize>,
}

struct NestedClass {
    entry: InnerClass,
    /// The position of the entry for the class around it.
    enclosing: Option<usize>,
    /// The positions of the entries for the classes directly in it that the program declares.
    inside: Vec<usize>,
}

impl NestedClasses {
    /// `declared` are the nested classes of the program, each with the name of the class
    /// directly around it, and `referenced` other ones, which class files describe.
    pub fn new<'a>(
        declared: impl Iterator<Item = (InnerClass, &'a str)>,
        referenced: impl Iterator<Item = InnerClass>,
    ) -> Self {
        let mut nested = Self::default();
        for (entry, enclosing) in declared {
            let enclosing = nested.position(enclosing);
            let position = nested.add(entry, enclosing);
            if let Some(enclosing) = enclosing {
                nested.entries[enclosing].inside.push(position);
            }
        }
        for entry in referenced {
            let enclosing = entry.outer.as_ref().and_then(|it| nested.position(it));
            nested.add(entry, enclosing);
        }
        nested
    }

    /// Add `entry`, where `enclosing` is the position of the class around it, and return its
    /// position.
    fn add(&mut self, entry: InnerClass, enclosing: Option<usize>) -> usize {
        let position = self.entries.len();
        // No class file can have a name that is too long.
        if let Ok(name) = modified_utf8::encode_str(&entry.class) {
            self.positions.insert(name, position);
        }
        self.entries.push(NestedClass {
            entry,
            enclosing,
            inside: Vec::new(),
        });
        position
    }

    fn position(&self, class: &str) -> Option<usize> {
        let name = modified_utf8::encode_str(class).ok()?;
        self.positions.get(&name).copied()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries that the class file of `this_class` lists (JVMS 25 §4.7.6): those of the
    /// classes in its constant pool, whose names are `named`, those that enclose them, and
    /// those directly in it. They keep their order.
    pub(super) fn listed(&self, this_class: &str, named: &[&[u8]]) -> Vec<InnerClass> {
        let mut listed = BTreeSet::new();
        if let Some(own) = self.position(this_class) {
            listed.extend(&self.entries[own].inside);
        }
        for &name in named {
            let mut next = self.positions.get(name).copied();
            while let Some(position) = next {
                listed.insert(position);
                next = self.entries[position].enclosing;
            }
        }
        let listed = listed.into_iter();
        listed
            .map(|position| self.entries[position].entry.clone())
            .collect()
    }
}

/// One owned class-file attribute. Vector order is serialization order.
pub enum Attribute {
    ConstantValue(ConstantValueEntry),
    Code(CodeAttribute),
    LineNumberTable(Vec<(u16, u16)>),
    StackMapTable(StackMapTable),
    SourceFile(String),
    BootstrapMethods(Vec<BootstrapMethod>),
    InnerClasses(Vec<InnerClass>),
    /// Where a local or anonymous class is declared.
    EnclosingMethod {
        /// The internal name of the innermost class around the declaration.
        class: String,
        /// The name and the descriptor of the method. None if no method contains the
        /// declaration.
        method: Option<(String, String)>,
    },
    /// The internal names of the exceptions that a method declares.
    Exceptions(Vec<String>),
    /// The internal name of the top-level class that encloses the class.
    NestHost(String),
    /// The internal names of the classes that the body of a top-level class contains.
    NestMembers(Vec<String>),
    /// The flags of the parameters of a method, whose names are not told. There are at most
    /// 255.
    MethodParameters(Vec<u16>),
    /// The type of a field or a method with its type arguments.
    Signature(String),
}

impl Attribute {
    pub fn kind(&self) -> AttributeKind {
        match self {
            Self::ConstantValue(_) => AttributeKind::ConstantValue,
            Self::Code(_) => AttributeKind::Code,
            Self::LineNumberTable(_) => AttributeKind::LineNumberTable,
            Self::StackMapTable(_) => AttributeKind::StackMapTable,
            Self::SourceFile(_) => AttributeKind::SourceFile,
            Self::BootstrapMethods(_) => AttributeKind::BootstrapMethods,
            Self::InnerClasses(_) => AttributeKind::InnerClasses,
            Self::EnclosingMethod { .. } => AttributeKind::EnclosingMethod,
            Self::Exceptions(_) => AttributeKind::Exceptions,
            Self::NestHost(_) => AttributeKind::NestHost,
            Self::NestMembers(_) => AttributeKind::NestMembers,
            Self::MethodParameters(_) => AttributeKind::MethodParameters,
            Self::Signature(_) => AttributeKind::Signature,
        }
    }
}

/// One field with its attributes in class-file order.
pub struct Field {
    pub access_flags: u16,
    pub name: String,
    pub descriptor: String,
    pub attributes: Vec<Attribute>,
}

impl Field {
    pub fn new(access_flags: u16, name: impl Into<String>, descriptor: impl Into<String>) -> Self {
        Field {
            access_flags,
            name: name.into(),
            descriptor: descriptor.into(),
            attributes: Vec::new(),
        }
    }

    pub fn with_constant_value(
        access_flags: u16,
        name: impl Into<String>,
        descriptor: impl Into<String>,
        value: ConstantValueEntry,
    ) -> Self {
        let descriptor = descriptor.into();
        validate_constant_value(&descriptor, &value);
        Field {
            access_flags,
            name: name.into(),
            descriptor,
            attributes: vec![Attribute::ConstantValue(value)],
        }
    }

    pub(super) fn validate_attributes(&self) {
        let mut seen_constant_value = false;
        for attr in &self.attributes {
            if let Attribute::ConstantValue(value) = attr {
                assert!(
                    !seen_constant_value,
                    "field `{}` has duplicate ConstantValue attributes",
                    self.name
                );
                seen_constant_value = true;
                validate_constant_value(&self.descriptor, value);
            }
        }
    }
}

fn validate_constant_value(descriptor: &str, value: &ConstantValueEntry) {
    match (descriptor, value) {
        ("Z", ConstantValueEntry::Integer(v)) => {
            assert!(
                matches!(*v, 0 | 1),
                "boolean ConstantValue {v} out of range 0..=1"
            );
        }
        ("B", ConstantValueEntry::Integer(v)) => {
            assert!(
                i8::try_from(*v).is_ok(),
                "byte ConstantValue {v} out of range"
            );
        }
        ("S", ConstantValueEntry::Integer(v)) => {
            assert!(
                i16::try_from(*v).is_ok(),
                "short ConstantValue {v} out of range"
            );
        }
        ("C", ConstantValueEntry::Integer(v)) => {
            assert!(
                u16::try_from(*v).is_ok(),
                "char ConstantValue {v} out of range"
            );
        }
        ("I", ConstantValueEntry::Integer(_))
        | ("J", ConstantValueEntry::Long(_))
        | ("F", ConstantValueEntry::Float(_))
        | ("D", ConstantValueEntry::Double(_))
        | ("Ljava/lang/String;", ConstantValueEntry::String(_)) => {}
        _ => panic!(
            "ConstantValue entry {value:?} is incompatible with field descriptor `{descriptor}`"
        ),
    }
}

/// A handler for the exceptions that the instructions of a range throw.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ExceptionHandler {
    pub start_pc: u16,
    /// The offset after the range, which is not empty.
    pub end_pc: u16,
    pub handler_pc: u16,
    /// The internal name of the class whose instances and those of its subclasses are handled.
    /// None for all exceptions.
    pub catch_type: Option<String>,
}

/// The body of a `Code` attribute.
pub struct CodeAttribute {
    pub max_stack: u16,
    pub max_locals: u16,
    pub code: Vec<u8>,
    /// The first handler that covers an instruction and catches the exception is taken.
    pub exception_table: Vec<ExceptionHandler>,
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
            exception_table: Vec::new(),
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
    /// A method without attributes.
    pub fn new(access_flags: u16, name: impl Into<String>, descriptor: impl Into<String>) -> Self {
        Method {
            access_flags,
            name: name.into(),
            descriptor: descriptor.into(),
            attributes: Vec::new(),
        }
    }
}

pub struct ClassFile {
    pub access_flags: u16,
    pub this_class: String,
    pub super_class: String,
    pub interfaces: Vec<String>,
    pub fields: Vec<Field>,
    pub methods: Vec<Method>,
    pub attributes: Vec<Attribute>,
    /// Serialization lists those that concern the class.
    pub nested_classes: Rc<NestedClasses>,
}

impl ClassFile {
    pub fn new(
        access_flags: u16,
        this_class: impl Into<String>,
        super_class: impl Into<String>,
        fields: Vec<Field>,
        methods: Vec<Method>,
        source_file: impl Into<String>,
    ) -> Self {
        ClassFile {
            access_flags,
            this_class: this_class.into(),
            super_class: super_class.into(),
            interfaces: Vec::new(),
            fields,
            methods,
            attributes: vec![Attribute::SourceFile(source_file.into())],
            nested_classes: Rc::default(),
        }
    }
}
