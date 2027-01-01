//! Decoding of the declarations in a class file (JVMS 25 §4).

use super::generic::{GenericElement, GenericType};
use super::signature::{
    ClassSignature, Element, ErasedType, MethodSignature, ParsedMethod, TypeParameter, TypeUse,
    parse_class, parse_field, parse_method,
};
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use super::{CLONEABLE, MemberClass, SERIALIZABLE};
use crate::primitive::PrimitiveType;
use crate::source_type::{ClassId, JAVA_LANG_OBJECT, JAVA_LANG_STRING};

pub(crate) const ACC_PUBLIC: u16 = 0x0001;
pub(crate) const ACC_PRIVATE: u16 = 0x0002;
pub(crate) const ACC_PROTECTED: u16 = 0x0004;
pub(crate) const ACC_STATIC: u16 = 0x0008;
pub(crate) const ACC_FINAL: u16 = 0x0010;
pub(crate) const ACC_SYNCHRONIZED: u16 = 0x0020;
/// Of a method. The same bit of a field is `ACC_VOLATILE`.
pub(crate) const ACC_BRIDGE: u16 = 0x0040;
pub(crate) const ACC_VOLATILE: u16 = 0x0040;
/// Of a method. The same bit of a field is `ACC_TRANSIENT`.
pub(crate) const ACC_VARARGS: u16 = 0x0080;
pub(crate) const ACC_TRANSIENT: u16 = 0x0080;
pub(crate) const ACC_NATIVE: u16 = 0x0100;
pub(crate) const ACC_INTERFACE: u16 = 0x0200;
pub(crate) const ACC_ABSTRACT: u16 = 0x0400;
pub(crate) const ACC_SYNTHETIC: u16 = 0x1000;
const ACC_ANNOTATION: u16 = 0x2000;
pub(crate) const ACC_MANDATED: u16 = 0x8000;
const MAGIC: u32 = 0xcafe_babe;
/// The major version of the class files of JDK 25.
const MAJOR_VERSION: u16 = 69;
/// The oldest version, major and minor, that the reference compiler reads.
const FIRST_VERSION: (u16, u16) = (45, 3);
/// The minor version of a class file that uses preview features (JVMS 25 §4.1).
const PREVIEW_MINOR_VERSION: u16 = 65535;
/// The major version from which the flags of an interface must include `ACC_ABSTRACT`.
const STRICT_INTERFACE_VERSION: u16 = 50;
const PREVIEW_MARK: &str = "Ljdk/internal/javac/PreviewFeature;";
/// How many times the size of a class file its decoded strings can have in total.
const MAX_TEXT_FACTOR: usize = 16;
/// The deepest nesting that is read in signatures and annotations.
pub(super) const MAX_NESTING: u32 = 255;

/// Where a class comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Jdk,
    ClassPath,
    /// The source files that are compiled, which declare this class. The identifier is valid only in
    /// the table of classes that issued it.
    Source(ClassId),
    /// An intersection type, which induces a class without members of its own (JLS 25 §4.9).
    Induced,
}

/// The declarations of one class. The record of a source class lacks the values of its constants,
/// the constructor of an anonymous class, and the parameters of constructors for captured
/// variables.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ClassFileRecord {
    pub(crate) origin: Origin,
    pub(crate) flags: u16,
    pub(crate) name: String,
    pub(crate) superclass: Option<String>,
    pub(crate) interfaces: Vec<String>,
    pub(crate) signature: Option<ClassSignature>,
    /// Those of a source class are not known before its supertypes.
    members: OnceLock<DeclaredMembers>,
    /// The synthetic fields, which source code cannot name but the JVM finds.
    pub(crate) synthetic_fields: Vec<FieldRecord>,
    /// The synthetic methods, which source code cannot name but the JVM finds.
    pub(crate) synthetic_methods: Vec<MethodRecord>,
    /// The bridges of a source class, once they are known.
    pub(crate) source_bridges: OnceLock<Vec<MethodRecord>>,
    pub(crate) inner_classes: Vec<InnerClassRecord>,
    /// The top-level class that contains the class, or the class itself, if the source declares
    /// it.
    pub(crate) top_level: Option<String>,
    /// The permitted direct subclasses and subinterfaces. Only a sealed one has any.
    pub(crate) permitted: Vec<String>,
    /// The names in the declarations of a class on the class path that have the form of one of a
    /// local or anonymous class, or of one inside it (JLS 25 §13.1).
    pub(super) local_names: Vec<String>,
    pub(crate) preview: bool,
}

/// The members that a class declares.
#[derive(Debug, PartialEq, Eq)]
struct DeclaredMembers {
    /// Those that are not synthetic.
    fields: Vec<FieldRecord>,
    /// The methods and the constructors that are not synthetic.
    methods: Vec<MethodRecord>,
    method_names: MethodNames,
}

impl DeclaredMembers {
    fn new(fields: Vec<FieldRecord>, methods: Vec<MethodRecord>) -> Self {
        Self {
            fields,
            methods,
            method_names: MethodNames::default(),
        }
    }
}

/// The positions of the methods of a class, sorted by the names of the methods and then by
/// declaration. They are found when the class is first searched for a method.
#[derive(Debug, Default)]
struct MethodNames(OnceLock<Vec<usize>>);

impl PartialEq for MethodNames {
    /// The methods decide the positions.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for MethodNames {}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FieldRecord {
    pub(crate) flags: u16,
    pub(crate) name: String,
    pub(crate) descriptor: String,
    pub(crate) ty: TypeUse,
    /// Present for a constant variable. The attribute of a class file can also belong to a field
    /// that is none.
    pub(crate) constant: Option<ConstantRecord>,
    pub(crate) preview: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MethodRecord {
    pub(crate) flags: u16,
    pub(crate) name: String,
    pub(crate) descriptor: String,
    pub(crate) signature: MethodSignature,
    /// Whether `descriptor` begins with the enclosing instance of an inner class, which
    /// `signature` does not have.
    pub(crate) takes_enclosing: bool,
    pub(crate) exceptions: Vec<DeclaredException>,
    /// Known for a bridge that only calls another method.
    pub(crate) call: Option<BridgeCall>,
    pub(crate) preview: bool,
}

/// An exception that a method declares (JLS 25 §8.4.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeclaredException {
    /// The binary name of the class, or of the erasure of the type parameter.
    pub(crate) class: String,
    /// The type parameter of a class that the declaration of an instance method names.
    parameter: Option<Arc<str>>,
}

/// The method with its own name that a bridge calls with its own arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BridgeCall {
    pub(crate) start: SearchStart,
    pub(crate) descriptor: String,
}

/// Where the JVM starts to search for a method that is called on `this`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SearchStart {
    /// In the class of the object, for a method that replaces the one that is found in the
    /// class with this binary name.
    Object(String),
    /// In the superclass of the class with the call.
    Superclass,
    /// In the interface with this binary name.
    Interface(String),
}

impl DeclaredException {
    pub(crate) fn of_class(class: String) -> Self {
        Self {
            class,
            parameter: None,
        }
    }

    /// The type parameter of a class that the declaration of an instance method names. The type
    /// arguments of the class can give it another class.
    pub(crate) fn type_parameter(&self) -> Option<GenericType> {
        let name = Arc::clone(self.parameter.as_ref()?);
        let element = GenericElement::Named(name);
        Some(GenericType { element, dims: 0 })
    }
}

impl FieldRecord {
    /// A field that the source declares with the type that `descriptor` has.
    pub(crate) fn declared(flags: u16, name: String, descriptor: String, ty: ErasedType) -> Self {
        Self {
            flags,
            name,
            ty: TypeUse::erased(ty),
            descriptor,
            constant: None,
            preview: false,
        }
    }

    pub(crate) fn is_static(&self) -> bool {
        self.flags & ACC_STATIC != 0
    }
}

impl MethodRecord {
    /// A method or constructor that the source declares with the types that `descriptor` has.
    pub(crate) fn declared(
        flags: u16,
        name: String,
        descriptor: String,
        signature: MethodSignature,
        exceptions: Vec<DeclaredException>,
    ) -> Self {
        Self {
            flags,
            name,
            signature,
            takes_enclosing: false,
            descriptor,
            exceptions,
            call: None,
            preview: false,
        }
    }

    /// A bridge of a source class.
    pub(crate) fn bridge(
        access: u16,
        name: String,
        descriptor: String,
        signature: MethodSignature,
        call: BridgeCall,
    ) -> Self {
        let flags = access | ACC_SYNTHETIC | ACC_BRIDGE;
        Self {
            call: Some(call),
            ..Self::declared(flags, name, descriptor, signature, Vec::new())
        }
    }

    pub(crate) fn is_public(&self) -> bool {
        self.flags & ACC_PUBLIC != 0
    }

    pub(crate) fn is_static(&self) -> bool {
        self.flags & ACC_STATIC != 0
    }

    pub(crate) fn is_abstract(&self) -> bool {
        self.flags & ACC_ABSTRACT != 0
    }

    pub(crate) fn throws_type_parameter(&self) -> bool {
        let mut exceptions = self.exceptions.iter();
        exceptions.any(|it| it.type_parameter().is_some())
    }

    /// A class file can have the flag without an array as the last parameter.
    pub(crate) fn is_variable_arity(&self) -> bool {
        let last = self.signature.parameters.last();
        self.flags & ACC_VARARGS != 0 && last.is_some_and(|it| it.erased.dims != 0)
    }
}

/// How a class of the source is nested in others.
#[derive(Debug)]
pub(crate) struct Nesting {
    /// The top-level class that contains it, or the class itself.
    pub(crate) top_level: String,
    /// The entries of the `InnerClasses` attribute for the nested classes that enclose it, for
    /// itself, and for its member classes.
    pub(crate) inner_classes: Vec<InnerClassRecord>,
}

/// An entry of the `InnerClasses` attribute. A local or anonymous class has no
/// outer class or no name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InnerClassRecord {
    pub(crate) class: String,
    pub(crate) outer: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) flags: u16,
}

#[derive(Clone, Copy, Debug)]
enum Constant {
    /// Entry zero, the second slot of a `long` or `double`, and the kinds of which
    /// only the length matters.
    Other,
    Utf8 {
        start: usize,
        len: usize,
    },
    Integer(i32),
    Float(u32),
    Long(i64),
    Double(u64),
    Class(u16),
    String(u16),
    Method {
        is_of_interface: bool,
        class: u16,
        name_and_type: u16,
    },
    NameAndType {
        name: u16,
        descriptor: u16,
    },
    Module(u16),
    Package(u16),
}

/// The value of a `ConstantValue` attribute. The bits of floating-point values are
/// kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConstantRecord {
    Integer(i32),
    Float(u32),
    Long(i64),
    Double(u64),
    String(Vec<u16>),
}

impl ClassFileRecord {
    /// The members that an interface without direct superinterfaces implicitly declares, where
    /// this is the class `Object` (JLS 25 §9.2).
    pub(super) fn members_of_interfaces(&self) -> Self {
        let methods = self
            .methods()
            .iter()
            .filter(|it| it.flags & ACC_PUBLIC != 0 && !it.is_static() && it.name != "<init>");
        let methods = methods.map(|it| MethodRecord {
            flags: it.flags | ACC_ABSTRACT,
            ..it.clone()
        });
        Self {
            origin: self.origin,
            flags: ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT,
            name: self.name.clone(),
            superclass: None,
            interfaces: Vec::new(),
            signature: None,
            members: DeclaredMembers::new(Vec::new(), methods.collect()).into(),
            synthetic_fields: Vec::new(),
            synthetic_methods: Vec::new(),
            source_bridges: OnceLock::new(),
            inner_classes: Vec::new(),
            top_level: None,
            permitted: Vec::new(),
            local_names: Vec::new(),
            preview: false,
        }
    }

    /// The names of classes that the declarations of the class and of its members have.
    fn names_in_declarations(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.superclass.iter().map(String::as_str).collect();
        names.extend(self.interfaces.iter().map(String::as_str));
        names.extend(self.permitted.iter().map(String::as_str));
        let entries = self.inner_classes.iter();
        names.extend(entries.filter_map(|it| it.outer.as_deref()));
        if let Some(signature) = &self.signature {
            let parameters = signature.parameters.iter();
            let bounds = parameters.flat_map(|it| &it.bounds);
            bounds.for_each(|it| it.add_names(&mut names));
            let arguments = signature.supertypes.iter().flatten();
            arguments.for_each(|it| it.add_names(&mut names));
        }
        let methods = || self.methods().iter().chain(&self.synthetic_methods);
        for method in methods() {
            names.extend(method.exceptions.iter().map(|it| it.class.as_str()));
            let parameters = method.signature.type_parameters.iter();
            let bounds = parameters.flat_map(|it| &it.bounds);
            bounds.for_each(|it| it.add_names(&mut names));
        }
        let signatures = methods().map(|it| &it.signature);
        let of_methods = signatures.flat_map(|it| it.parameters.iter().chain(&it.result));
        let fields = self.fields().iter().chain(&self.synthetic_fields);
        for ty in fields.map(|it| &it.ty).chain(of_methods) {
            if let Element::Class(name) = &ty.erased.element {
                names.push(name);
            }
            if let Some(generic) = &ty.generic {
                generic.add_names(&mut names);
            }
        }
        names
    }

    fn members(&self) -> &DeclaredMembers {
        let members = self.members.get();
        members.expect("the members of the class are known")
    }

    pub(crate) fn fields(&self) -> &[FieldRecord] {
        &self.members().fields
    }

    /// The methods and the constructors.
    pub(crate) fn methods(&self) -> &[MethodRecord] {
        &self.members().methods
    }

    /// Set the members, once.
    pub(crate) fn set_members(&self, fields: Vec<FieldRecord>, methods: Vec<MethodRecord>) {
        let set = self.members.set(DeclaredMembers::new(fields, methods));
        set.expect("the members are set once");
    }

    /// The methods named `name` and their positions, in the order of the declarations.
    pub(crate) fn methods_named(
        &self,
        name: &str,
    ) -> impl Iterator<Item = (usize, &MethodRecord)> + Clone + use<'_> {
        let DeclaredMembers {
            methods,
            method_names,
            ..
        } = self.members();
        let positions = method_names.0.get_or_init(|| {
            let mut positions: Vec<usize> = (0..methods.len()).collect();
            positions.sort_by_key(|&it| &methods[it].name);
            positions
        });
        let name_of = |it: usize| methods[it].name.as_str();
        let start = positions.partition_point(|&it| name_of(it) < name);
        let from_start = &positions[start..];
        let count = from_start.partition_point(|&it| name_of(it) == name);
        let positions = from_start[..count].iter();
        positions.map(|&it| (it, &methods[it]))
    }

    /// Whether this is the record of the same class: each class has one.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }

    /// The method that the JVM finds in the class for `name` and `descriptor`, and its position if
    /// the class declares it.
    pub(crate) fn jvm_method(
        &self,
        name: &str,
        descriptor: &str,
    ) -> Option<(Option<usize>, &MethodRecord)> {
        let mut declared = self.methods_named(name);
        let declared = declared.find(|(_, it)| it.descriptor == descriptor);
        let declared = declared.map(|(position, method)| (Some(position), method));
        declared.or_else(|| {
            let mut others = self.undeclared_methods();
            let found = others.find(|it| it.name == name && it.descriptor == descriptor);
            found.map(|method| (None, method))
        })
    }

    /// Every method that the JVM can find in the class.
    pub(crate) fn jvm_methods(&self) -> impl Iterator<Item = &MethodRecord> {
        self.methods().iter().chain(self.undeclared_methods())
    }

    /// The synthetic methods and the bridges of a source class.
    pub(crate) fn undeclared_methods(&self) -> impl Iterator<Item = &MethodRecord> {
        let source_bridges = self.source_bridges.get().into_iter().flatten();
        self.synthetic_methods.iter().chain(source_bridges)
    }

    /// A source class or an induced one, whose members are not set yet.
    pub(crate) fn declared(
        origin: Origin,
        name: String,
        flags: u16,
        superclass: String,
        interfaces: Vec<String>,
        nesting: Nesting,
    ) -> Self {
        Self {
            origin,
            flags,
            name,
            superclass: Some(superclass),
            interfaces,
            signature: None,
            members: OnceLock::new(),
            synthetic_fields: Vec::new(),
            synthetic_methods: Vec::new(),
            source_bridges: OnceLock::new(),
            inner_classes: nesting.inner_classes,
            top_level: Some(nesting.top_level),
            permitted: Vec::new(),
            local_names: Vec::new(),
            preview: false,
        }
    }

    /// The class with these type parameters.
    pub(crate) fn with_parameters(mut self, parameters: Vec<TypeParameter>) -> Self {
        self.signature = Some(ClassSignature {
            parameters,
            supertypes: Vec::new(),
        });
        self
    }

    /// The access and other flags of the declaration, which for a nested class differ from
    /// those of its class file.
    pub(crate) fn declared_flags(&self) -> u16 {
        self.own_inner_class().map_or(self.flags, |it| it.flags)
    }

    /// The class of the source that this describes. Another record can describe it, too, while its
    /// supertypes are not known.
    pub(crate) fn source_class(&self) -> Option<ClassId> {
        match self.origin {
            Origin::Source(class) => Some(class),
            Origin::Jdk | Origin::ClassPath | Origin::Induced => None,
        }
    }

    pub(crate) fn is_generic(&self) -> bool {
        let signature = self.signature.as_ref();
        signature.is_some_and(|it| !it.parameters.is_empty())
    }

    pub(crate) fn is_interface(&self) -> bool {
        self.flags & ACC_INTERFACE != 0
    }

    pub(crate) fn is_annotation_interface(&self) -> bool {
        self.is_interface() && self.flags & ACC_ANNOTATION != 0
    }

    pub(crate) fn is_public_top_level(&self) -> bool {
        self.flags & ACC_PUBLIC != 0 && self.own_inner_class().is_none()
    }

    /// The entry for this class, if it is not a top-level class.
    pub(crate) fn own_inner_class(&self) -> Option<&InnerClassRecord> {
        self.inner_classes.iter().find(|it| it.class == self.name)
    }

    /// The class of `entry`, one of this record, unless that is a local or anonymous one.
    pub(super) fn member_class<'t>(
        &'t self,
        entry: &'t InnerClassRecord,
    ) -> Option<MemberClass<'t>> {
        MemberClass::new(entry, self.origin, self.top_level.as_deref())
    }

    /// The member class `name` that the class declares. One that a compiler added does not count.
    pub(crate) fn declared_member_class(&self, name: &str) -> Option<MemberClass<'_>> {
        let mut entries = self.inner_classes.iter();
        let entry = entries.find(|it| {
            it.outer.as_ref() == Some(&self.name)
                && it.name.as_deref() == Some(name)
                && it.flags & ACC_SYNTHETIC == 0
        })?;
        self.member_class(entry)
    }

    /// The class of the immediately enclosing instance, if this is an inner member class (JLS 25
    /// §8.1.3).
    pub(crate) fn enclosing_instance(&self) -> Option<&str> {
        let own = self.own_inner_class().filter(|_| !self.is_interface())?;
        own.outer.as_deref().filter(|_| own.flags & ACC_STATIC == 0)
    }

    /// The name as in source, with the package and the enclosing classes.
    pub(crate) fn source_name(&self) -> String {
        let mut names = Vec::new();
        let mut outermost = self.name.as_str();
        // A malformed class file can make a class its own outer class.
        for _ in 0..self.inner_classes.len() {
            let entry = self.inner_classes.iter().find(|it| it.class == outermost);
            let Some((outer, name)) = entry.and_then(|it| it.outer.as_ref().zip(it.name.as_ref()))
            else {
                break;
            };
            names.push(name.as_str());
            outermost = outer;
        }
        let mut full = outermost.replace('/', ".");
        for name in names.into_iter().rev() {
            full.push('.');
            full.push_str(name);
        }
        full
    }

    pub(crate) fn package(&self) -> &str {
        self.name
            .rsplit_once('/')
            .map_or("", |(package, _)| package)
    }
}

type Decoded<T> = Result<T, String>;

fn malformed<T>(what: &str) -> Decoded<T> {
    Err(format!("the class file has a malformed {what}"))
}

/// The part of a class file that is still to be read.
#[derive(Clone)]
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Decoded<&'a [u8]> {
        let Some((part, rest)) = self.bytes.split_at_checked(len) else {
            return Err("the class file is cut off".into());
        };
        self.bytes = rest;
        Ok(part)
    }

    fn array<const N: usize>(&mut self) -> Decoded<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("the length is N"))
    }

    fn u1(&mut self) -> Decoded<u8> {
        Ok(self.array::<1>()?[0])
    }

    fn u2(&mut self) -> Decoded<u16> {
        self.array().map(u16::from_be_bytes)
    }

    fn u4(&mut self) -> Decoded<u32> {
        self.array().map(u32::from_be_bytes)
    }

    /// The content of the next attribute, table, or other part with a length.
    fn sized(&mut self) -> Decoded<Reader<'a>> {
        let len = usize::try_from(self.u4()?).or_else(|_| malformed("length"))?;
        Ok(Reader {
            bytes: self.take(len)?,
        })
    }

    fn end(&self, what: &str) -> Decoded<()> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            malformed(what)
        }
    }
}

struct Pool<'a> {
    file: &'a [u8],
    entries: Vec<Constant>,
    /// The bytes of text that can still be decoded.
    text_budget: Cell<usize>,
}

impl<'a> Pool<'a> {
    fn read(file: &'a [u8], reader: &mut Reader<'a>) -> Decoded<Self> {
        let count = usize::from(reader.u2()?);
        let mut entries = Vec::with_capacity(count.min(reader.bytes.len()));
        entries.push(Constant::Other);
        while entries.len() < count {
            let entry = match reader.u1()? {
                1 => {
                    let len = usize::from(reader.u2()?);
                    let start = file.len() - reader.bytes.len();
                    reader.take(len)?;
                    Constant::Utf8 { start, len }
                }
                3 => Constant::Integer(i32::from_be_bytes(reader.array()?)),
                4 => Constant::Float(reader.u4()?),
                5 => Constant::Long(i64::from_be_bytes(reader.array()?)),
                6 => Constant::Double(u64::from_be_bytes(reader.array()?)),
                7 => Constant::Class(reader.u2()?),
                8 => Constant::String(reader.u2()?),
                19 => Constant::Module(reader.u2()?),
                20 => Constant::Package(reader.u2()?),
                16 => {
                    reader.take(2)?;
                    Constant::Other
                }
                15 => {
                    reader.take(3)?;
                    Constant::Other
                }
                tag @ (10 | 11) => Constant::Method {
                    is_of_interface: tag == 11,
                    class: reader.u2()?,
                    name_and_type: reader.u2()?,
                },
                12 => Constant::NameAndType {
                    name: reader.u2()?,
                    descriptor: reader.u2()?,
                },
                9 | 17 | 18 => {
                    reader.take(4)?;
                    Constant::Other
                }
                _ => return malformed("constant pool"),
            };
            entries.push(entry);
            if matches!(entry, Constant::Long(_) | Constant::Double(_)) {
                entries.push(Constant::Other);
            }
        }
        if entries.len() != count {
            return malformed("constant pool");
        }
        Ok(Self {
            file,
            entries,
            text_budget: Cell::new(MAX_TEXT_FACTOR * file.len()),
        })
    }

    fn get(&self, index: u16) -> Constant {
        self.entries
            .get(usize::from(index))
            .copied()
            .unwrap_or(Constant::Other)
    }

    fn utf8_bytes(&self, index: u16) -> Decoded<&'a [u8]> {
        match self.get(index) {
            Constant::Utf8 { start, len } => Ok(&self.file[start..start + len]),
            _ => malformed("string index"),
        }
    }

    /// The bytes of a string that is to be copied. Entries can share a string, so the
    /// copies could otherwise take much more memory than the file.
    fn copied_bytes(&self, index: u16) -> Decoded<&'a [u8]> {
        let bytes = self.utf8_bytes(index)?;
        let Some(rest) = self.text_budget.get().checked_sub(bytes.len()) else {
            return Err("the class file repeats its strings too often".into());
        };
        self.text_budget.set(rest);
        Ok(bytes)
    }

    fn units(&self, index: u16) -> Decoded<Vec<u16>> {
        decode_modified_utf8(self.copied_bytes(index)?)
    }

    fn text(&self, index: u16) -> Decoded<String> {
        let bytes = self.copied_bytes(index)?;
        if bytes.is_ascii() && !bytes.contains(&0) {
            return Ok(bytes.iter().copied().map(char::from).collect());
        }
        String::from_utf16(&decode_modified_utf8(bytes)?).or_else(|_| malformed("name"))
    }

    fn class(&self, index: u16) -> Decoded<String> {
        match self.get(index) {
            Constant::Class(name) => self.text(name),
            _ => malformed("class index"),
        }
    }

    fn optional<T>(
        &self,
        index: u16,
        read: impl Fn(&Self, u16) -> Decoded<T>,
    ) -> Decoded<Option<T>> {
        (index != 0).then(|| read(self, index)).transpose()
    }

    fn classes(&self, reader: &mut Reader<'_>) -> Decoded<Vec<String>> {
        let count = reader.u2()?;
        (0..count).map(|_| self.class(reader.u2()?)).collect()
    }
}

/// Decode Modified UTF-8 (JVMS 25 §4.4.7).
fn decode_modified_utf8(bytes: &[u8]) -> Decoded<Vec<u16>> {
    let continuation = |byte: Option<&u8>| match byte {
        Some(&byte) if byte & 0xc0 == 0x80 => Ok(u16::from(byte & 0x3f)),
        _ => malformed("string"),
    };
    let mut units = Vec::with_capacity(bytes.len());
    let mut bytes = bytes.iter();
    while let Some(&first) = bytes.next() {
        units.push(match first {
            0x01..=0x7f => u16::from(first),
            0xc0..=0xdf => u16::from(first & 0x1f) << 6 | continuation(bytes.next())?,
            0xe0..=0xef => {
                let high = continuation(bytes.next())?;
                u16::from(first & 0x0f) << 12 | high << 6 | continuation(bytes.next())?
            }
            _ => return malformed("string"),
        });
    }
    Ok(units)
}

/// Read the header up to the constant pool.
fn open(file: &[u8], origin: Origin) -> Decoded<(Reader<'_>, Pool<'_>, u16)> {
    let mut reader = Reader { bytes: file };
    if reader.u4()? != MAGIC {
        return malformed("header");
    }
    let minor = reader.u2()?;
    let major = reader.u2()?;
    match origin {
        Origin::Jdk if major != MAJOR_VERSION => {
            return Err(format!(
                "the class file has major version {major}, but a JDK 25 with version {MAJOR_VERSION} is needed"
            ));
        }
        Origin::ClassPath if major > MAJOR_VERSION || (major, minor) < FIRST_VERSION => {
            return Err(format!(
                "the class file has version {major}.{minor}, but only {}.{} to {MAJOR_VERSION}.0 are supported",
                FIRST_VERSION.0, FIRST_VERSION.1
            ));
        }
        Origin::ClassPath if minor == PREVIEW_MINOR_VERSION => {
            return Err("the class file uses preview features, which are unsupported".into());
        }
        Origin::Jdk | Origin::ClassPath | Origin::Source(_) | Origin::Induced => {}
    }
    let pool = Pool::read(file, &mut reader)?;
    Ok((reader, pool, major))
}

/// Call `visit` with the name and content of each attribute.
fn attributes<'a>(
    reader: &mut Reader<'a>,
    pool: &Pool<'a>,
    mut visit: impl FnMut(&'a [u8], &mut Reader<'a>) -> Decoded<()>,
) -> Decoded<()> {
    for _ in 0..reader.u2()? {
        let name = pool.utf8_bytes(reader.u2()?)?;
        visit(name, &mut reader.sized()?)?;
    }
    Ok(())
}

fn has_duplicate<'r>(mut members: impl Iterator<Item = (&'r str, &'r str)>) -> bool {
    let mut seen = HashSet::new();
    !members.all(|member| seen.insert(member))
}

pub(super) fn read_class(file: &[u8], origin: Origin) -> Decoded<ClassFileRecord> {
    let (mut reader, pool, major) = open(file, origin)?;
    let mut flags = reader.u2()?;
    if flags & ACC_INTERFACE != 0 && major < STRICT_INTERFACE_VERSION {
        flags |= ACC_ABSTRACT;
    }
    let name = pool.class(reader.u2()?)?;
    let superclass = pool.optional(reader.u2()?, Pool::class)?;
    let is_interface = flags & ACC_INTERFACE != 0;
    if flags & ACC_ABSTRACT == 0 && is_interface
        || flags & (ACC_ABSTRACT | ACC_FINAL) == ACC_ABSTRACT | ACC_FINAL
    {
        return malformed("kind");
    }
    match name.as_str() {
        JAVA_LANG_OBJECT | JAVA_LANG_STRING if is_interface => return malformed("kind"),
        CLONEABLE | SERIALIZABLE if !is_interface => return malformed("kind"),
        _ => {}
    }
    let is_expected = match superclass.as_deref() {
        None => name == JAVA_LANG_OBJECT,
        Some(JAVA_LANG_OBJECT) => name != JAVA_LANG_OBJECT,
        Some(JAVA_LANG_STRING) => false,
        Some(_) => !is_interface && name != JAVA_LANG_STRING,
    };
    if !is_expected {
        return malformed("superclass");
    }
    let interfaces = pool.classes(&mut reader)?;
    let mut fields = Vec::new();
    for _ in 0..reader.u2()? {
        fields.push(read_field(&mut reader, &pool)?);
    }
    if has_duplicate(fields.iter().map(|it| (&*it.name, &*it.descriptor))) {
        return Err("the class file repeats a field".into());
    }
    let mut methods = Vec::new();
    for _ in 0..reader.u2()? {
        methods.push(read_method(&mut reader, &pool, superclass.as_deref())?);
    }
    if has_duplicate(methods.iter().map(|it| (&*it.name, &*it.descriptor))) {
        return Err("the class file repeats a method".into());
    }
    let (synthetic_fields, fields) = fields
        .into_iter()
        .partition(|it| it.flags & ACC_SYNTHETIC != 0);
    let (synthetic_methods, mut methods): (Vec<_>, Vec<_>) = methods
        .into_iter()
        .partition(|it| it.flags & ACC_SYNTHETIC != 0);
    let mut class = ClassFileRecord {
        origin,
        flags,
        name,
        superclass,
        interfaces,
        signature: None,
        members: OnceLock::new(),
        synthetic_fields,
        synthetic_methods,
        source_bridges: OnceLock::new(),
        inner_classes: Vec::new(),
        top_level: None,
        permitted: Vec::new(),
        local_names: Vec::new(),
        preview: false,
    };
    attributes(&mut reader, &pool, |name, content| {
        match name {
            b"Signature" => {
                class.signature = Some(parse_class(&pool.text(content.u2()?)?)?);
            }
            b"InnerClasses" => {
                for _ in 0..content.u2()? {
                    class.inner_classes.push(InnerClassRecord {
                        class: pool.class(content.u2()?)?,
                        outer: pool.optional(content.u2()?, Pool::class)?,
                        name: pool.optional(content.u2()?, Pool::text)?,
                        flags: content.u2()?,
                    });
                }
            }
            b"PermittedSubclasses" => class.permitted = pool.classes(content)?,
            b"RuntimeInvisibleAnnotations" => class.preview |= has_preview_mark(content, &pool)?,
            _ => return Ok(()),
        }
        content.end("attribute")
    })?;
    reader.end("end")?;
    if let Some(outer) = class.enclosing_instance().map(str::to_owned) {
        let constructors = methods.iter_mut().filter(|it| it.name == "<init>");
        for constructor in constructors {
            let parameters = &mut constructor.signature.parameters;
            // JLS 25 §13.1. The parameters have the erasures of the descriptor.
            let is_outer = parameters.first().is_some_and(|it| {
                it.erased.dims == 0
                    && matches!(&it.erased.element, Element::Class(name) if **name == *outer)
            });
            if is_outer {
                parameters.remove(0);
                constructor.takes_enclosing = true;
                // A signature need not have the parameter (JVMS 25 §4.7.9.1).
                constructor.signature.match_parameters();
            }
        }
    }
    class.set_members(fields, methods);
    if origin == Origin::ClassPath {
        let names = class.names_in_declarations().into_iter();
        class.local_names = names.filter(|it| is_local(it)).map(str::to_owned).collect();
    }
    Ok(class)
}

/// Whether the binary name has the form of one of a local or anonymous class, or of one inside it
/// (JLS 25 §13.1). Other classes can have such a name, too.
fn is_local(name: &str) -> bool {
    let mut nested = name.split('$').skip(1);
    nested.any(|it| it.starts_with(|first: char| first.is_ascii_digit()))
}

fn read_field<'a>(reader: &mut Reader<'a>, pool: &Pool<'a>) -> Decoded<FieldRecord> {
    let mut flags = reader.u2()?;
    let name = pool.text(reader.u2()?)?;
    let descriptor = pool.text(reader.u2()?)?;
    let mut signature = None;
    let mut constant = None;
    let mut preview = false;
    attributes(reader, pool, |name, content| {
        match name {
            b"Signature" => signature = Some(pool.text(content.u2()?)?),
            // Before version 49 this attribute was used instead of the flag.
            b"Synthetic" => flags |= ACC_SYNTHETIC,
            b"ConstantValue" => constant = Some(read_constant(content.u2()?, pool, &descriptor)?),
            b"RuntimeInvisibleAnnotations" => preview |= has_preview_mark(content, pool)?,
            _ => return Ok(()),
        }
        content.end("attribute")
    })?;
    let ty = parse_field(&descriptor, signature.as_deref())?;
    // JLS 25 §4.12.4. A type variable with the bound `String` has the same descriptor.
    let can_be_constant = flags & ACC_FINAL != 0 && ty.generic.is_none();
    Ok(FieldRecord {
        flags,
        name,
        ty,
        descriptor,
        constant: constant.filter(|_| can_be_constant),
        preview,
    })
}

/// The constant at `index`, of the kind that a field with `descriptor` has
/// (JVMS 25 §4.7.2).
fn read_constant(index: u16, pool: &Pool<'_>, descriptor: &str) -> Decoded<ConstantRecord> {
    Ok(match (descriptor, pool.get(index)) {
        ("Z" | "B" | "S" | "C" | "I", Constant::Integer(value)) => ConstantRecord::Integer(value),
        ("F", Constant::Float(bits)) => ConstantRecord::Float(bits),
        ("J", Constant::Long(value)) => ConstantRecord::Long(value),
        ("D", Constant::Double(bits)) => ConstantRecord::Double(bits),
        ("Ljava/lang/String;", Constant::String(text)) => ConstantRecord::String(pool.units(text)?),
        _ => return malformed("constant value"),
    })
}

fn read_method<'a>(
    reader: &mut Reader<'a>,
    pool: &Pool<'a>,
    superclass: Option<&str>,
) -> Decoded<MethodRecord> {
    let mut flags = reader.u2()?;
    let name_and_type = (reader.u2()?, reader.u2()?);
    let name = pool.text(name_and_type.0)?;
    let descriptor = pool.text(name_and_type.1)?;
    let mut code = None;
    let mut signature = None;
    let mut exceptions = Vec::new();
    let mut preview = false;
    attributes(reader, pool, |name, content| {
        match name {
            b"Signature" => signature = Some(pool.text(content.u2()?)?),
            b"Synthetic" => flags |= ACC_SYNTHETIC,
            b"Exceptions" => exceptions = pool.classes(content)?,
            b"RuntimeInvisibleAnnotations" => preview |= has_preview_mark(content, pool)?,
            b"Code" => {
                code = Some(content.clone());
                return Ok(());
            }
            _ => return Ok(()),
        }
        content.end("attribute")
    })?;
    let is_bridge = flags & (ACC_SYNTHETIC | ACC_STATIC) == ACC_SYNTHETIC;
    let call = match code.filter(|_| is_bridge) {
        // Other code, also malformed code, makes no difference for the declarations.
        Some(code) => read_bridge_call(code, pool, superclass, &name, &descriptor).ok(),
        None => None,
    };
    let is_static = flags & ACC_STATIC != 0;
    let ParsedMethod { signature, thrown } =
        parse_method(&descriptor, signature.as_deref(), is_static)?;
    if name == "<init>" && (is_static || signature.result.is_some()) {
        return malformed("constructor");
    }
    // The JVM ignores the other flags of an initializer (JVMS 25 §4.6).
    if name == "<clinit>" {
        flags &= ACC_STATIC;
    }
    let exceptions = exceptions.into_iter().map(DeclaredException::of_class);
    let mut exceptions: Vec<DeclaredException> = exceptions.collect();
    // A signature can leave the thrown types out. No subclass inherits a constructor, and a
    // static method keeps its types in each class.
    let is_inherited = !is_static && name != "<init>";
    if is_inherited && thrown.len() == exceptions.len() {
        for (exception, parameter) in exceptions.iter_mut().zip(thrown) {
            exception.parameter = parameter;
        }
    }
    Ok(MethodRecord {
        flags,
        name,
        signature,
        takes_enclosing: false,
        descriptor,
        exceptions,
        call: call.flatten(),
        preview,
    })
}

/// Read the `Code` attribute of an instance method that only calls another method called
/// `name` on `this`, with its own parameters. It can cast them and the result if the
/// other method has another descriptor.
fn read_bridge_call(
    mut attribute: Reader<'_>,
    pool: &Pool<'_>,
    superclass: Option<&str>,
    name: &str,
    descriptor: &str,
) -> Decoded<Option<BridgeCall>> {
    // The sizes of the stack and of the local variables.
    attribute.take(4)?;
    let mut code = attribute.sized()?;
    // A handler can change the result.
    let has_handlers = attribute.u2()? != 0;
    let signature = parse_method(descriptor, None, false)?.signature;
    if has_handlers || !code.skip_load(OperandKind::Reference, 0)? {
        return Ok(None);
    }
    let mut slot = 1;
    let mut has_casts = false;
    for parameter in &signature.parameters {
        let kind = OperandKind::of(&parameter.erased);
        if !code.skip_load(kind, slot)? {
            return Ok(None);
        }
        has_casts |= code.skip_casts()?;
        slot += match kind {
            OperandKind::Long | OperandKind::Double => 2,
            OperandKind::Int | OperandKind::Float | OperandKind::Reference => 1,
        };
    }
    let opcode = code.u1()?;
    let Constant::Method {
        is_of_interface,
        class: target,
        name_and_type,
    } = pool.get(code.u2()?)
    else {
        return Ok(None);
    };
    let (
        Constant::Class(target),
        Constant::NameAndType {
            name: called,
            descriptor: called_descriptor,
        },
    ) = (pool.get(target), pool.get(name_and_type))
    else {
        return Ok(None);
    };
    let target = pool.text(target)?;
    let start = match opcode {
        INVOKEVIRTUAL => SearchStart::Object(target),
        INVOKEINTERFACE => {
            // The number of argument slots, and a zero.
            code.take(2)?;
            SearchStart::Object(target)
        }
        INVOKESPECIAL if is_of_interface => SearchStart::Interface(target),
        INVOKESPECIAL if superclass == Some(&*target) => SearchStart::Superclass,
        _ => return Ok(None),
    };
    has_casts |= code.skip_casts()?;
    let result = signature.result.as_ref();
    let end = result.map_or(RETURN, |it| OperandKind::of(&it.erased).return_opcode());
    if pool.text(called)? != name || code.bytes != [end] {
        return Ok(None);
    }
    let called = pool.text(called_descriptor)?;
    if has_casts && called == descriptor {
        return Ok(None);
    }
    Ok(Some(BridgeCall {
        start,
        descriptor: called,
    }))
}

const WIDE: u8 = 0xc4;
const RETURN: u8 = 0xb1;
const INVOKEVIRTUAL: u8 = 0xb6;
const INVOKESPECIAL: u8 = 0xb7;
const INVOKEINTERFACE: u8 = 0xb9;
const CHECKCAST: u8 = 0xc0;

/// The types that the instructions for local variables distinguish, in the order of the
/// opcodes.
#[derive(Clone, Copy)]
enum OperandKind {
    Int,
    Long,
    Float,
    Double,
    Reference,
}

impl OperandKind {
    fn of(ty: &ErasedType) -> Self {
        match (&ty.element, ty.dims) {
            (Element::Class(_), _) | (_, 1..) => Self::Reference,
            (Element::Primitive(primitive), 0) => match primitive {
                PrimitiveType::Long => Self::Long,
                PrimitiveType::Float => Self::Float,
                PrimitiveType::Double => Self::Double,
                PrimitiveType::Boolean
                | PrimitiveType::Byte
                | PrimitiveType::Short
                | PrimitiveType::Char
                | PrimitiveType::Int => Self::Int,
            },
        }
    }

    /// `iload` and the instructions for the other types.
    fn load_opcode(self) -> u8 {
        0x15 + self as u8
    }

    /// `iload_0` and the instructions for the other types.
    fn first_load_opcode(self) -> u8 {
        0x1a + 4 * self as u8
    }

    /// `ireturn` and the instructions for the other types.
    fn return_opcode(self) -> u8 {
        0xac + self as u8
    }
}

impl Reader<'_> {
    /// Pass over the instruction that loads the local variable `slot`, if it is the next one.
    fn skip_load(&mut self, kind: OperandKind, slot: u16) -> Decoded<bool> {
        let opcode = self.u1()?;
        let load = kind.load_opcode();
        Ok(if opcode == load {
            u16::from(self.u1()?) == slot
        } else if opcode == WIDE {
            self.u1()? == load && self.u2()? == slot
        } else {
            slot < 4 && u16::from(opcode) == u16::from(kind.first_load_opcode()) + slot
        })
    }

    /// Pass over casts of the value on the stack, and tell whether there is one.
    fn skip_casts(&mut self) -> Decoded<bool> {
        let before = self.bytes.len();
        while self.bytes.first() == Some(&CHECKCAST) {
            self.take(3)?;
        }
        Ok(self.bytes.len() != before)
    }
}

fn has_preview_mark(reader: &mut Reader<'_>, pool: &Pool<'_>) -> Decoded<bool> {
    let mut found = false;
    for _ in 0..reader.u2()? {
        found |= skip_annotation(reader, pool, 0)? == PREVIEW_MARK.as_bytes();
    }
    Ok(found)
}

/// Pass over an annotation and return the descriptor of its type.
fn skip_annotation<'a>(
    reader: &mut Reader<'_>,
    pool: &Pool<'a>,
    nesting: u32,
) -> Decoded<&'a [u8]> {
    let name = pool.utf8_bytes(reader.u2()?)?;
    for _ in 0..reader.u2()? {
        reader.take(2)?;
        skip_element_value(reader, pool, nesting + 1)?;
    }
    Ok(name)
}

fn skip_element_value(reader: &mut Reader<'_>, pool: &Pool<'_>, nesting: u32) -> Decoded<()> {
    if nesting > MAX_NESTING {
        return malformed("annotation");
    }
    match reader.u1()? {
        b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b's' | b'c' => {
            reader.take(2)?;
        }
        b'e' => {
            reader.take(4)?;
        }
        b'@' => {
            skip_annotation(reader, pool, nesting)?;
        }
        b'[' => {
            for _ in 0..reader.u2()? {
                skip_element_value(reader, pool, nesting + 1)?;
            }
        }
        _ => return malformed("annotation"),
    }
    Ok(())
}

/// The flag of the attribute `ModuleResolution`, which only the JDK writes.
const DO_NOT_RESOLVE_BY_DEFAULT: u16 = 0x0001;

/// The packages that code outside any module can use of the module named `module`, from
/// its `module-info.class`: those that it exports to every module. `None` stands for a
/// module that is only resolved on request.
pub(super) fn read_visible_packages(file: &[u8], module: &str) -> Decoded<Option<Vec<String>>> {
    let (mut reader, pool, _) = open(file, Origin::Jdk)?;
    let _flags = reader.u2()?;
    if pool.class(reader.u2()?)? != "module-info" {
        return malformed("module descriptor");
    }
    // The superclass, and the counts of interfaces, fields, and methods.
    for _ in 0..4 {
        if reader.u2()? != 0 {
            return malformed("module descriptor");
        }
    }
    let mut exports = None;
    let mut is_on_request = false;
    attributes(&mut reader, &pool, |name, content| {
        match name {
            b"Module" => {}
            b"ModuleResolution" => {
                is_on_request = content.u2()? & DO_NOT_RESOLVE_BY_DEFAULT != 0;
                return Ok(());
            }
            _ => return Ok(()),
        }
        let Constant::Module(name) = pool.get(content.u2()?) else {
            return malformed("module descriptor");
        };
        if pool.text(name)? != module {
            return malformed("module descriptor");
        }
        // The flags and version of the module.
        content.take(4)?;
        for _ in 0..content.u2()? {
            content.take(6)?;
        }
        let mut packages = Vec::new();
        for _ in 0..content.u2()? {
            let Constant::Package(package) = pool.get(content.u2()?) else {
                return malformed("module descriptor");
            };
            content.take(2)?;
            let targets = content.u2()?;
            content.take(2 * usize::from(targets))?;
            if targets == 0 {
                packages.push(pool.text(package)?);
            }
        }
        exports = Some(packages);
        Ok(())
    })?;
    reader.end("end")?;
    match exports {
        Some(exports) => Ok((!is_on_request).then_some(exports)),
        None => malformed("module descriptor"),
    }
}
