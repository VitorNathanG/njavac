//! Class files and images of a small library, for tests without a JDK.

pub(crate) mod class_files;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::diagnostic::{CompileError, Diagnostic};
use crate::library::Library;
use crate::source_type::JAVA_LANG_OBJECT;

pub(crate) const PUBLIC: u16 = 0x0001;
pub(crate) const PRIVATE: u16 = 0x0002;
pub(crate) const PROTECTED: u16 = 0x0004;
pub(crate) const STATIC: u16 = 0x0008;
pub(crate) const FINAL: u16 = 0x0010;
pub(crate) const VARARGS: u16 = 0x0080;
pub(crate) const NATIVE: u16 = 0x0100;
pub(crate) const INTERFACE: u16 = 0x0200;
pub(crate) const ABSTRACT: u16 = 0x0400;
pub(crate) const SYNTHETIC: u16 = 0x1000;
const ANNOTATION: u16 = 0x2000;
const PUBLIC_INTERFACE: u16 = PUBLIC | INTERFACE | ABSTRACT;

/// The value of a `ConstantValue` attribute.
#[derive(Clone, Debug)]
pub(crate) enum Value {
    Int(i32),
    Float(f32),
    Long(i64),
    Double(f64),
    Text(Vec<u16>),
}

#[derive(Clone, Debug)]
struct Member {
    flags: u16,
    name: String,
    descriptor: String,
    signature: Option<String>,
    constant: Option<Value>,
    exceptions: Vec<String>,
    code: Option<Code>,
    preview: bool,
}

/// The code of a method that calls another one.
#[derive(Clone, Debug)]
pub(crate) struct Code {
    /// The instructions before the call.
    pub(crate) loads: Vec<u8>,
    /// That of the call.
    pub(crate) opcode: u8,
    /// Whether the constant names a method of an interface.
    pub(crate) is_of_interface: bool,
    /// The class, name, and descriptor of the called method.
    pub(crate) target: [String; 3],
    /// The instructions after the call.
    pub(crate) end: Vec<u8>,
}

/// The declarations of a class file. Methods that describe a member change the one
/// that was added last, or the class if there is none.
#[derive(Clone, Debug)]
pub(crate) struct ClassSpec {
    flags: u16,
    pub(crate) name: String,
    pub(crate) superclass: Option<String>,
    interfaces: Vec<String>,
    signature: Option<String>,
    fields: Vec<Member>,
    methods: Vec<Member>,
    /// Class, outer class, name, flags.
    inner: Vec<(String, Option<String>, Option<String>, u16)>,
    permitted: Vec<String>,
    preview: bool,
    last_is_field: Option<bool>,
    pub(crate) major: u16,
    /// The depth of the arrays in an annotation of the class.
    pub(crate) annotation_nesting: usize,
}

impl ClassSpec {
    pub(crate) fn new(flags: u16, name: &str) -> Self {
        Self {
            flags,
            name: name.to_owned(),
            superclass: (name != JAVA_LANG_OBJECT).then(|| JAVA_LANG_OBJECT.to_owned()),
            interfaces: Vec::new(),
            signature: None,
            fields: Vec::new(),
            methods: Vec::new(),
            inner: Vec::new(),
            permitted: Vec::new(),
            preview: false,
            last_is_field: None,
            major: 69,
            annotation_nesting: 0,
        }
    }

    pub(crate) fn extends(mut self, name: &str) -> Self {
        self.superclass = Some(name.to_owned());
        self
    }

    pub(crate) fn implements(mut self, names: &[&str]) -> Self {
        self.interfaces = names.iter().map(|&name| name.to_owned()).collect();
        self
    }

    pub(crate) fn inner(
        mut self,
        flags: u16,
        class: &str,
        outer: Option<&str>,
        name: Option<&str>,
    ) -> Self {
        let owned = |text: Option<&str>| text.map(str::to_owned);
        self.inner
            .push((class.to_owned(), owned(outer), owned(name), flags));
        self
    }

    /// Make the class sealed.
    pub(crate) fn permits(mut self, names: &[&str]) -> Self {
        self.permitted = names.iter().map(|&name| name.to_owned()).collect();
        self
    }

    fn member(flags: u16, name: &str, descriptor: &str) -> Member {
        Member {
            flags,
            name: name.to_owned(),
            descriptor: descriptor.to_owned(),
            signature: None,
            constant: None,
            exceptions: Vec::new(),
            code: None,
            preview: false,
        }
    }

    pub(crate) fn field(mut self, flags: u16, name: &str, descriptor: &str) -> Self {
        self.fields.push(Self::member(flags, name, descriptor));
        self.last_is_field = Some(true);
        self
    }

    pub(crate) fn method(mut self, flags: u16, name: &str, descriptor: &str) -> Self {
        self.methods.push(Self::member(flags, name, descriptor));
        self.last_is_field = Some(false);
        self
    }

    /// Let the method, whose parameters have class types, cast them and call the one with
    /// its name and `descriptor` on `this`.
    pub(crate) fn passes_on(mut self, descriptor: &str) -> Self {
        let class = self.name.clone();
        let is_of_interface = self.flags & INTERFACE != 0;
        let method = self.last().expect("a method was added");
        let (parameters, result) = method.descriptor.split_once(')').unwrap();
        let mut loads = vec![0x2a];
        for (_, load) in parameters.matches(';').zip(0x2b..=0x2d) {
            loads.extend([load, 0xc0, 0, 1]);
        }
        // The call through an interface ends with the number of arguments and a zero.
        let arguments = u8::try_from(loads.len().div_ceil(4)).unwrap();
        let mut end = if is_of_interface {
            vec![arguments, 0]
        } else {
            Vec::new()
        };
        end.push(if result == "V" { 0xb1 } else { 0xb0 });
        method.code = Some(Code {
            loads,
            opcode: if is_of_interface { 0xb9 } else { 0xb6 },
            is_of_interface,
            target: [class, method.name.clone(), descriptor.to_owned()],
            end,
        });
        self
    }

    fn last(&mut self) -> Option<&mut Member> {
        match self.last_is_field? {
            true => self.fields.last_mut(),
            false => self.methods.last_mut(),
        }
    }

    pub(crate) fn signed(mut self, signature: &str) -> Self {
        let signature = Some(signature.to_owned());
        match self.last() {
            Some(member) => member.signature = signature,
            None => self.signature = signature,
        }
        self
    }

    pub(crate) fn preview(mut self) -> Self {
        match self.last() {
            Some(member) => member.preview = true,
            None => self.preview = true,
        }
        self
    }

    pub(crate) fn constant(mut self, value: Value) -> Self {
        self.last().expect("a field was added").constant = Some(value);
        self
    }

    pub(crate) fn throws(mut self, names: &[&str]) -> Self {
        self.last().expect("a method was added").exceptions =
            names.iter().map(|&name| name.to_owned()).collect();
        self
    }

    pub(crate) fn code(mut self, code: Code) -> Self {
        self.last().expect("a method was added").code = Some(code);
        self
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut pool = Pool::default();
        let mut body = Vec::new();
        push(&mut body, self.flags);
        push(&mut body, pool.class(&self.name));
        push(&mut body, pool.optional_class(self.superclass.as_deref()));
        pool.push_classes(&mut body, &self.interfaces);
        for members in [&self.fields, &self.methods] {
            push(&mut body, length(members.len()));
            for member in members {
                // Before version 49 an attribute marks a synthetic member.
                let has_mark = self.major < 49 && member.flags & SYNTHETIC != 0;
                push(
                    &mut body,
                    member.flags & !if has_mark { SYNTHETIC } else { 0 },
                );
                push(&mut body, pool.text(&member.name));
                push(&mut body, pool.text(&member.descriptor));
                let mut attributes = pool.common(member.signature.as_deref(), member.preview, 0);
                if let Some(code) = &member.code {
                    attributes.push(("Code", pool.code(code)));
                }
                if has_mark {
                    attributes.push(("Synthetic", Vec::new()));
                }
                if let Some(value) = &member.constant {
                    let index = pool.value(value);
                    attributes.push(("ConstantValue", index.to_be_bytes().to_vec()));
                }
                if !member.exceptions.is_empty() {
                    let mut content = Vec::new();
                    pool.push_classes(&mut content, &member.exceptions);
                    attributes.push(("Exceptions", content));
                }
                pool.push_attributes(&mut body, &attributes);
            }
        }
        let mut attributes = pool.common(
            self.signature.as_deref(),
            self.preview,
            self.annotation_nesting,
        );
        if !self.inner.is_empty() {
            let mut content = length(self.inner.len()).to_be_bytes().to_vec();
            for (class, outer, name, flags) in &self.inner {
                push(&mut content, pool.class(class));
                push(&mut content, pool.optional_class(outer.as_deref()));
                let name = name.as_deref().map_or(0, |name| pool.text(name));
                push(&mut content, name);
                push(&mut content, *flags);
            }
            attributes.push(("InnerClasses", content));
        }
        if !self.permitted.is_empty() {
            let mut content = Vec::new();
            pool.push_classes(&mut content, &self.permitted);
            attributes.push(("PermittedSubclasses", content));
        }
        pool.push_attributes(&mut body, &attributes);
        pool.file(self.major, &body)
    }
}

fn length(len: usize) -> u16 {
    u16::try_from(len).expect("the table fits")
}

fn push(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_be_bytes());
}

type Attributes = Vec<(&'static str, Vec<u8>)>;

/// A constant pool that starts with one entry of every kind.
struct Pool {
    bytes: Vec<u8>,
    count: u16,
    known: BTreeMap<Vec<u8>, u16>,
}

impl Default for Pool {
    fn default() -> Self {
        let mut pool = Self {
            bytes: Vec::new(),
            count: 1,
            known: BTreeMap::new(),
        };
        for (tag, len) in [
            (3, 4),
            (4, 4),
            (5, 8),
            (6, 8),
            (9, 4),
            (10, 4),
            (11, 4),
            (12, 4),
            (15, 3),
            (16, 2),
            (17, 4),
            (18, 4),
            (19, 2),
            (20, 2),
        ] {
            let mut entry = vec![tag];
            entry.resize(1 + len, 0);
            pool.entry(entry);
        }
        pool
    }
}

impl Pool {
    fn entry(&mut self, entry: Vec<u8>) -> u16 {
        if let Some(&index) = self.known.get(&entry) {
            return index;
        }
        let index = self.count;
        self.count += if matches!(entry[0], 5 | 6) { 2 } else { 1 };
        self.bytes.extend_from_slice(&entry);
        self.known.insert(entry, index);
        index
    }

    fn tagged(&mut self, tag: u8, content: &[u8]) -> u16 {
        self.entry([&[tag], content].concat())
    }

    fn units(&mut self, units: &[u16]) -> u16 {
        let mut text = Vec::new();
        for &unit in units {
            let low = 0x80 | (unit & 0x3f) as u8;
            match unit {
                0x01..=0x7f => text.push(unit as u8),
                0 | 0x80..=0x7ff => text.extend([0xc0 | (unit >> 6) as u8, low]),
                _ => {
                    let middle = 0x80 | (unit >> 6 & 0x3f) as u8;
                    text.extend([0xe0 | (unit >> 12) as u8, middle, low]);
                }
            }
        }
        let mut content = length(text.len()).to_be_bytes().to_vec();
        content.extend_from_slice(&text);
        self.tagged(1, &content)
    }

    fn text(&mut self, text: &str) -> u16 {
        self.units(&text.encode_utf16().collect::<Vec<_>>())
    }

    fn class(&mut self, name: &str) -> u16 {
        let name = self.text(name);
        self.tagged(7, &name.to_be_bytes())
    }

    fn optional_class(&mut self, name: Option<&str>) -> u16 {
        name.map_or(0, |name| self.class(name))
    }

    fn push_classes(&mut self, bytes: &mut Vec<u8>, names: &[String]) {
        push(bytes, length(names.len()));
        for name in names {
            push(bytes, self.class(name));
        }
    }

    fn value(&mut self, value: &Value) -> u16 {
        match value {
            Value::Int(value) => self.tagged(3, &value.to_be_bytes()),
            Value::Float(value) => self.tagged(4, &value.to_be_bytes()),
            Value::Long(value) => self.tagged(5, &value.to_be_bytes()),
            Value::Double(value) => self.tagged(6, &value.to_be_bytes()),
            Value::Text(units) => {
                let text = self.units(units);
                self.tagged(8, &text.to_be_bytes())
            }
        }
    }

    fn code(&mut self, code: &Code) -> Vec<u8> {
        let [class, name, descriptor] = &code.target;
        let (name, descriptor) = (self.text(name), self.text(descriptor));
        let (class, member) = (self.class(class), self.pair(12, name, descriptor));
        let method = self.pair(if code.is_of_interface { 11 } else { 10 }, class, member);
        let [high, low] = method.to_be_bytes();
        let instructions = [&code.loads[..], &[code.opcode, high, low], &code.end].concat();
        let length = u32::try_from(instructions.len()).unwrap().to_be_bytes();
        // The sizes before the instructions, and the handlers and attributes after them.
        [&[0, 9, 0, 9], &length[..], &instructions, &[0; 4]].concat()
    }

    fn pair(&mut self, tag: u8, first: u16, second: u16) -> u16 {
        self.tagged(tag, &[first.to_be_bytes(), second.to_be_bytes()].concat())
    }

    /// The attributes that every declaration can have. One that readers do not know
    /// is always there, and the preview mark follows another annotation, which has
    /// an element of each kind.
    fn common(&mut self, signature: Option<&str>, preview: bool, nesting: usize) -> Attributes {
        let mut attributes = vec![("Unknown", vec![1, 2, 3])];
        if let Some(signature) = signature {
            let index = self.text(signature);
            attributes.push(("Signature", index.to_be_bytes().to_vec()));
        }
        let other = self.text("Lother/Mark;").to_be_bytes();
        let mut marks = [&other[..], &[0, 5]].concat();
        marks.extend([0, 0, b'I', 0, 1]);
        marks.extend([0, 0, b'e', 0, 1, 0, 1]);
        marks.extend([0, 0, b'@', other[0], other[1], 0, 0]);
        marks.extend([0, 0, b'[', 0, 2, b's', 0, 1, b'c', 0, 1]);
        marks.extend([0, 0]);
        marks.extend([b'[', 0, 1].repeat(nesting));
        marks.extend([b's', 0, 1]);
        if preview {
            let mark = self.text("Ljdk/internal/javac/PreviewFeature;");
            marks.extend(mark.to_be_bytes());
            marks.extend([0, 0]);
        }
        let count = 1 + u16::from(preview);
        let content = [&count.to_be_bytes()[..], &marks].concat();
        attributes.push(("RuntimeInvisibleAnnotations", content));
        attributes
    }

    fn push_attributes(&mut self, bytes: &mut Vec<u8>, attributes: &Attributes) {
        push(bytes, length(attributes.len()));
        for (name, content) in attributes {
            push(bytes, self.text(name));
            bytes.extend(u32::try_from(content.len()).unwrap().to_be_bytes());
            bytes.extend_from_slice(content);
        }
    }

    fn file(&self, major: u16, body: &[u8]) -> Vec<u8> {
        let mut file = 0xcafe_babe_u32.to_be_bytes().to_vec();
        push(&mut file, 0);
        push(&mut file, major);
        push(&mut file, self.count);
        file.extend_from_slice(&self.bytes);
        file.extend_from_slice(body);
        file
    }
}

/// A module of an image.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ModuleSpec {
    pub(crate) name: &'static str,
    /// The packages whose classes it has.
    pub(crate) packages: &'static [&'static str],
    /// The packages that it exports to every module.
    pub(crate) exports: &'static [&'static str],
    /// The value of a `ModuleResolution` attribute.
    pub(crate) resolution: Option<u16>,
}

/// It also has the classes of every package that no module lists.
const BASE: ModuleSpec = ModuleSpec {
    name: "java.base",
    packages: &[],
    exports: &["java/lang", "java/lang/invoke", "java/io", "java/util"],
    resolution: None,
};

/// The modules of [`standard`] and of the images with [`resources`].
const MODULES: [ModuleSpec; 3] = [
    BASE,
    ModuleSpec {
        name: "java.logging",
        packages: &["java/util/logging", "logging/internal"],
        exports: &["java/util/logging"],
        // Only a warning.
        resolution: Some(2),
    },
    ModuleSpec {
        name: "on.request",
        packages: &["request"],
        exports: &["request"],
        resolution: Some(1 | 8),
    },
];

/// The `module-info.class` of a module, which also exports `named` to one module.
pub(crate) fn module_info(spec: &ModuleSpec) -> Vec<u8> {
    let mut pool = Pool::default();
    let class = pool.class("module-info");
    let mut tagged_text = |tag, text: &str| {
        let name = pool.text(text);
        pool.tagged(tag, &name.to_be_bytes())
    };
    let [this, other] = [spec.name, "other"].map(|name| tagged_text(19, name));
    let mut exports = vec![(tagged_text(20, "named"), Some(other))];
    exports.extend(
        spec.exports
            .iter()
            .map(|name| (tagged_text(20, name), None)),
    );
    // The name, flags, and version of the module, and one required module.
    let mut module = Vec::new();
    for value in [this, 0, 0, 1, other, 0, 0, length(exports.len())] {
        push(&mut module, value);
    }
    for (package, target) in exports {
        push(&mut module, package);
        push(&mut module, 0);
        push(&mut module, u16::from(target.is_some()));
        target.into_iter().for_each(|it| push(&mut module, it));
    }
    // No opened packages, used services, and provided services.
    module.extend([0; 6]);
    let mut attributes = vec![("Module", module)];
    if let Some(flags) = spec.resolution {
        attributes.push(("ModuleResolution", flags.to_be_bytes().to_vec()));
    }
    let mut body = Vec::new();
    for value in [0x8000, class, 0, 0, 0, 0] {
        push(&mut body, value);
    }
    pool.push_attributes(&mut body, &attributes);
    pool.file(69, &body)
}

const FIRST_SEED: u32 = 0x0100_0193;

fn hash(name: &str, seed: u32, table_len: usize) -> usize {
    let hash = name.bytes().fold(seed, |hash, byte| {
        hash.wrapping_mul(FIRST_SEED) ^ u32::from(byte)
    });
    (hash & 0x7fff_ffff) as usize % table_len
}

/// One entry of an image, a class file of a module or the modules of a package.
#[derive(Clone, Debug)]
pub(crate) struct Resource {
    /// The module, parent, base, and extension.
    parts: [String; 4],
    pub(crate) content: Vec<u8>,
    pub(crate) compressed: u64,
    /// The length that the index states.
    pub(crate) stated_len: u64,
}

impl Resource {
    /// The class file of the class with the binary name `class`.
    pub(crate) fn new(module: &str, class: &str, content: Vec<u8>) -> Self {
        let (parent, base) = class.rsplit_once('/').unwrap_or(("", class));
        Self::with_parts([module, parent, base, "class"], content)
    }

    /// The modules of a package, whose name has dots, each with whether it only has
    /// packages below it. The strings of an image start with those of [`MODULES`].
    pub(crate) fn package(name: &str, modules: &[(bool, &str)]) -> Self {
        let mut content = Vec::new();
        for &(is_empty, module) in modules {
            content.extend(u32::from(is_empty).to_le_bytes());
            let offset = Strings::default().known[module];
            content.extend(u32::try_from(offset).unwrap().to_le_bytes());
        }
        Self::with_parts(["packages", "", name, ""], content)
    }

    fn with_parts(parts: [&str; 4], content: Vec<u8>) -> Self {
        Self {
            parts: parts.map(str::to_owned),
            stated_len: content.len() as u64,
            content,
            compressed: 0,
        }
    }

    /// The same entry with other content.
    pub(crate) fn with_content(&self, content: Vec<u8>) -> Self {
        let [module, parent, base, extension] = &self.parts;
        Self::with_parts([module, parent, base, extension], content)
    }

    fn path(&self) -> String {
        let [module, parent, base, extension] = &self.parts;
        let mut path = format!("/{module}/");
        if !parent.is_empty() {
            path += &format!("{parent}/");
        }
        path += base;
        if !extension.is_empty() {
            path += &format!(".{extension}");
        }
        path
    }
}

/// The tables of an image.
#[derive(Clone, Debug)]
pub(crate) struct Tables {
    pub(crate) header: [u32; 7],
    pub(crate) redirects: Vec<i32>,
    pub(crate) offsets: Vec<u32>,
    pub(crate) locations: Vec<u8>,
    pub(crate) strings: Vec<u8>,
    resources: Vec<u8>,
}

impl Tables {
    pub(crate) fn new(resources: &[Resource]) -> Self {
        // The hash keeps the parity of a name, so an even length can make a search for a
        // seed endless.
        let table_len = resources.len() | 1;
        let mut buckets = vec![Vec::new(); table_len];
        for (index, resource) in resources.iter().enumerate() {
            buckets[hash(&resource.path(), FIRST_SEED, table_len)].push(index);
        }
        let mut order: Vec<usize> = (0..table_len).collect();
        order.sort_by_key(|&bucket| std::cmp::Reverse(buckets[bucket].len()));
        let mut slots: Vec<Option<usize>> = vec![None; table_len];
        let mut redirects = vec![0; table_len];
        for bucket in order {
            match buckets[bucket].as_slice() {
                [] => {}
                &[only] => {
                    let free = slots.iter().position(Option::is_none).unwrap();
                    slots[free] = Some(only);
                    redirects[bucket] = -1 - i32::try_from(free).unwrap();
                }
                several => {
                    let place = |seed: i32| {
                        let mut taken = slots.clone();
                        several
                            .iter()
                            .all(|&index| {
                                let path = resources[index].path();
                                taken[hash(&path, seed as u32, table_len)]
                                    .replace(index)
                                    .is_none()
                            })
                            .then_some((seed, taken))
                    };
                    let (seed, taken) = (1..100_000)
                        .find_map(place)
                        .expect("a seed separates the names");
                    slots = taken;
                    redirects[bucket] = seed;
                }
            }
        }

        let mut strings = Strings::default();
        let mut offsets = Vec::new();
        // An unused index entry leads to the empty location at the start.
        let mut locations = vec![0];
        let mut starts = Vec::new();
        let mut contents = Vec::new();
        for resource in resources {
            starts.push(contents.len() as u64);
            contents.extend_from_slice(&resource.content);
        }
        for slot in slots {
            let Some(index) = slot else {
                offsets.push(0);
                continue;
            };
            let resource = &resources[index];
            offsets.push(u32::try_from(locations.len()).unwrap());
            let [module, parent, base, extension] =
                resource.parts.each_ref().map(|part| strings.offset(part));
            let values = [
                module,
                parent,
                base,
                extension,
                starts[index],
                resource.compressed,
                resource.stated_len,
            ];
            for (kind, value) in (1u8..).zip(values).filter(|&(_, value)| value != 0) {
                let bytes = value.to_be_bytes();
                let len = 8 - value.leading_zeros() as usize / 8;
                locations.push(kind << 3 | (len - 1) as u8);
                locations.extend_from_slice(&bytes[8 - len..]);
            }
            locations.push(0);
        }
        let count = u32::try_from(resources.len()).unwrap();
        let table_len = u32::try_from(table_len).unwrap();
        Self {
            header: [
                0xcafe_dada,
                1 << 16,
                0,
                count,
                table_len,
                u32::try_from(locations.len()).unwrap(),
                u32::try_from(strings.bytes.len()).unwrap(),
            ],
            redirects,
            offsets,
            locations,
            strings: strings.bytes,
            resources: contents,
        }
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        let words = self.header.iter().copied();
        let words = words.chain(self.redirects.iter().map(|&it| it as u32));
        for word in words.chain(self.offsets.iter().copied()) {
            bytes.extend(word.to_le_bytes());
        }
        [&bytes[..], &self.locations, &self.strings, &self.resources].concat()
    }

    /// The redirect that a lookup of `class` reads.
    pub(crate) fn redirect(&mut self, class: &str) -> &mut i32 {
        let path = format!("/java.base/{class}.class");
        let len = self.redirects.len();
        &mut self.redirects[hash(&path, FIRST_SEED, len)]
    }
}

struct Strings {
    bytes: Vec<u8>,
    known: BTreeMap<String, u64>,
}

impl Default for Strings {
    fn default() -> Self {
        let mut strings = Self {
            bytes: vec![0],
            known: BTreeMap::from([(String::new(), 0)]),
        };
        for module in MODULES {
            strings.offset(module.name);
        }
        strings
    }
}

impl Strings {
    fn offset(&mut self, text: &str) -> u64 {
        if let Some(&offset) = self.known.get(text) {
            return offset;
        }
        let offset = self.bytes.len() as u64;
        self.bytes.extend_from_slice(text.as_bytes());
        self.bytes.push(0);
        self.known.insert(text.to_owned(), offset);
        offset
    }
}

/// The file of an image, deleted when dropped.
pub(crate) struct ImageFile(pub(crate) PathBuf);

impl ImageFile {
    pub(crate) fn new(image: &[u8]) -> Self {
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "njavac-test-image-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, image).unwrap();
        Self(path)
    }
}

impl Drop for ImageFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A library that has opened `image`, whose file is already deleted.
pub(crate) fn library_of_image(image: &[u8]) -> Library {
    let file = ImageFile::new(image);
    let library = Library::new(&file.0);
    // The first lookup opens the image, and its result is kept.
    let _ = library.find("no/Class");
    library
}

/// The class files, those of the modules, and the packages.
pub(crate) fn resources(classes: &[ClassSpec]) -> Vec<Resource> {
    let mut packages: BTreeMap<String, BTreeMap<&str, bool>> = BTreeMap::new();
    let mut files = Vec::new();
    for class in classes {
        let package = class
            .name
            .rsplit_once('/')
            .map_or("", |(package, _)| package);
        let module = MODULES
            .iter()
            .find(|module| module.packages.contains(&package))
            .unwrap_or(&BASE)
            .name;
        files.push(Resource::new(module, &class.name, class.encode()));
        let package = package.replace('/', ".");
        for (end, _) in package.match_indices('.') {
            let enclosing = packages.entry(package[..end].to_owned()).or_default();
            enclosing.entry(module).or_insert(true);
        }
        packages.entry(package).or_default().insert(module, false);
    }
    files.extend(
        MODULES
            .iter()
            .map(|module| Resource::new(module.name, "module-info", module_info(module))),
    );
    files.extend(packages.iter().map(|(name, modules)| {
        let modules: Vec<_> = modules
            .iter()
            .map(|(&name, &empty)| (empty, name))
            .collect();
        Resource::package(name, &modules)
    }));
    files
}

/// The library with only the class file `bytes` of the class with the binary name
/// `name`.
pub(crate) fn library_of_file(name: &str, bytes: Vec<u8>) -> Library {
    let mut files = resources(&[ClassSpec::new(PUBLIC, name)]);
    files[0] = files[0].with_content(bytes);
    library_of_image(&Tables::new(&files).encode())
}

pub(crate) fn library_of(classes: &[ClassSpec]) -> Library {
    library_of_image(&Tables::new(&resources(classes)).encode())
}

/// A library that fails whenever it is read.
pub(crate) fn failing() -> &'static Library {
    static LIBRARY: LazyLock<Library> = LazyLock::new(|| Library::missing("no JDK"));
    &LIBRARY
}

/// The library with [`standard_classes`].
pub(crate) fn standard() -> &'static Library {
    static LIBRARY: LazyLock<Library> = LazyLock::new(|| library_of(&standard_classes()));
    &LIBRARY
}

/// The diagnostic of a compilation that must not fail for lack of the library.
pub(crate) fn source_error(error: CompileError) -> Diagnostic {
    match error {
        CompileError::Source(error) => error.diagnostic,
        CompileError::Library(error) => panic!("the library failed: {error}"),
    }
}

/// `Object` with the methods of the JDK, without `native`.
pub(crate) fn object_class() -> ClassSpec {
    let constant = PUBLIC | FINAL;
    let interrupted = &["java/lang/InterruptedException"];
    ClassSpec::new(PUBLIC, JAVA_LANG_OBJECT)
        .method(PUBLIC, "<init>", "()V")
        .method(constant, "getClass", "()Ljava/lang/Class;")
        .signed("()Ljava/lang/Class<*>;")
        .method(PUBLIC, "hashCode", "()I")
        .method(PUBLIC, "equals", "(Ljava/lang/Object;)Z")
        .method(PROTECTED, "clone", "()Ljava/lang/Object;")
        .throws(&["java/lang/CloneNotSupportedException"])
        .method(PUBLIC, "toString", "()Ljava/lang/String;")
        .method(constant, "notify", "()V")
        .method(constant, "notifyAll", "()V")
        .method(constant, "wait", "()V")
        .throws(interrupted)
        .method(constant, "wait", "(J)V")
        .throws(interrupted)
        .method(PRIVATE, "wait0", "(J)V")
        .throws(interrupted)
        .method(constant, "wait", "(JI)V")
        .throws(interrupted)
        .method(PROTECTED, "finalize", "()V")
        .throws(&["java/lang/Throwable"])
}

/// Some classes of the JDK, with a part of their members.
pub(crate) fn standard_classes() -> Vec<ClassSpec> {
    let interface = |name: &str| ClassSpec::new(PUBLIC_INTERFACE, name);
    let class = |name: &str| ClassSpec::new(PUBLIC, name);
    let mut print_stream = class("java/io/PrintStream")
        .extends("java/io/FilterOutputStream")
        .implements(&["java/lang/Appendable", "java/io/Closeable"])
        .method(PUBLIC, "println", "()V");
    for ty in ["Z", "C", "I", "J", "F", "D", "[C"] {
        for name in ["print", "println"] {
            print_stream = print_stream.method(PUBLIC, name, &format!("({ty})V"));
        }
    }
    for ty in ["Ljava/lang/String;", "Ljava/lang/Object;"] {
        for name in ["print", "println"] {
            print_stream = print_stream.method(PUBLIC, name, &format!("({ty})V"));
        }
    }
    print_stream = print_stream
        .method(PUBLIC, "write", "(I)V")
        .method(PUBLIC, "flush", "()V")
        .method(
            PUBLIC | VARARGS,
            "printf",
            "(Ljava/lang/String;[Ljava/lang/Object;)Ljava/io/PrintStream;",
        );
    let wrapper = |name: &str| {
        ClassSpec::new(PUBLIC | FINAL, name)
            .extends("java/lang/Number")
            .implements(&["java/lang/Comparable"])
            .signed(&format!(
                "Ljava/lang/Number;Ljava/lang/Comparable<L{name};>;"
            ))
            .method(PUBLIC, "compareTo", &format!("(L{name};)I"))
            .method(PUBLIC, "intValue", "()I")
            .method(PUBLIC, "longValue", "()J")
    };
    vec![
        object_class(),
        interface("java/io/Serializable"),
        interface("java/lang/Cloneable"),
        interface("java/lang/AutoCloseable")
            .method(PUBLIC | ABSTRACT, "close", "()V")
            .throws(&["java/lang/Exception"]),
        interface("java/io/Closeable")
            .implements(&["java/lang/AutoCloseable"])
            .method(PUBLIC | ABSTRACT, "close", "()V")
            .throws(&["java/io/IOException"]),
        interface("java/lang/Appendable"),
        ClassSpec::new(PUBLIC_INTERFACE | ANNOTATION, "java/lang/Deprecated"),
        ClassSpec::new(PUBLIC_INTERFACE | ANNOTATION, "java/lang/Override"),
        interface("java/lang/Iterable"),
        interface("java/lang/Runnable").method(PUBLIC | ABSTRACT, "run", "()V"),
        interface("java/lang/CharSequence")
            .method(PUBLIC | ABSTRACT, "length", "()I")
            .method(PUBLIC, "isEmpty", "()Z"),
        interface("java/lang/Comparable")
            .signed("<T:Ljava/lang/Object;>Ljava/lang/Object;")
            .method(PUBLIC | ABSTRACT, "compareTo", "(Ljava/lang/Object;)I")
            .signed("(TT;)I"),
        class("java/lang/Throwable")
            .implements(&["java/io/Serializable"])
            .method(PUBLIC, "<init>", "()V"),
        class("java/lang/Exception")
            .extends("java/lang/Throwable")
            .method(PUBLIC, "<init>", "()V"),
        class("java/lang/Error")
            .extends("java/lang/Throwable")
            .method(PUBLIC, "<init>", "()V"),
        class("java/lang/AssertionError").extends("java/lang/Error"),
        class("java/lang/InterruptedException").extends("java/lang/Exception"),
        class("java/lang/CloneNotSupportedException").extends("java/lang/Exception"),
        class("java/io/IOException")
            .extends("java/lang/Exception")
            .method(PUBLIC, "<init>", "()V"),
        class("java/lang/RuntimeException")
            .extends("java/lang/Exception")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "<init>", "(Ljava/lang/String;)V")
            .method(PROTECTED, "<init>", "(I)V"),
        class("java/lang/ArithmeticException").extends("java/lang/RuntimeException"),
        ClassSpec::new(PUBLIC | ABSTRACT, "java/io/OutputStream")
            .implements(&["java/io/Closeable"])
            .method(PUBLIC, "write", "([B)V")
            .throws(&["java/io/IOException"]),
        class("java/io/FilterOutputStream").extends("java/io/OutputStream"),
        print_stream,
        ClassSpec::new(PUBLIC | FINAL, "java/lang/System")
            .field(PUBLIC | STATIC | FINAL, "out", "Ljava/io/PrintStream;")
            .field(PUBLIC | STATIC | FINAL, "err", "Ljava/io/PrintStream;")
            .method(PRIVATE, "<init>", "()V")
            .method(PUBLIC | STATIC, "nanoTime", "()J"),
        ClassSpec::new(PUBLIC | FINAL, "java/lang/String")
            .implements(&[
                "java/io/Serializable",
                "java/lang/Comparable",
                "java/lang/CharSequence",
            ])
            .signed("Ljava/lang/Object;Ljava/io/Serializable;Ljava/lang/Comparable<Ljava/lang/String;>;Ljava/lang/CharSequence;")
            .field(PUBLIC | STATIC | FINAL, "CASE_INSENSITIVE_ORDER", "Ljava/lang/Comparable;")
            .signed("Ljava/lang/Comparable<Ljava/lang/String;>;")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "<init>", "(Ljava/lang/String;)V")
            .method(PUBLIC, "<init>", "([C)V")
            .method(PUBLIC, "length", "()I")
            .method(PUBLIC, "isEmpty", "()Z")
            .method(PUBLIC, "charAt", "(I)C")
            .method(PUBLIC, "equals", "(Ljava/lang/Object;)Z")
            .method(PUBLIC, "hashCode", "()I")
            .method(PUBLIC, "toString", "()Ljava/lang/String;")
            .method(PUBLIC, "compareTo", "(Ljava/lang/String;)I")
            .method(PUBLIC | SYNTHETIC, "compareTo", "(Ljava/lang/Object;)I")
            .method(PUBLIC, "contentEquals", "(Ljava/lang/CharSequence;)Z")
            .method(PUBLIC, "chars", "()Lhidden/Stream;")
            .method(
                PUBLIC | STATIC | VARARGS,
                "format",
                "(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;",
            )
            .method(PUBLIC | VARARGS, "formatted", "([Ljava/lang/Object;)Ljava/lang/String;")
            .method(PUBLIC | STATIC, "valueOf", "(I)Ljava/lang/String;")
            .method(PUBLIC | STATIC, "valueOf", "(Ljava/lang/Object;)Ljava/lang/String;"),
        ClassSpec::new(PUBLIC | ABSTRACT, "java/lang/Number")
            .implements(&["java/io/Serializable"])
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC | ABSTRACT, "intValue", "()I")
            .method(PUBLIC, "byteValue", "()B"),
        wrapper("java/lang/Integer")
            .field(PUBLIC | STATIC | FINAL, "MAX_VALUE", "I")
            .constant(Value::Int(i32::MAX))
            .field(PUBLIC | STATIC | FINAL, "TYPE", "Ljava/lang/Class;")
            .signed("Ljava/lang/Class<Ljava/lang/Integer;>;")
            .method(PUBLIC | STATIC, "valueOf", "(I)Ljava/lang/Integer;")
            .method(PUBLIC | STATIC, "parseInt", "(Ljava/lang/String;)I")
            .throws(&["java/lang/ArithmeticException"]),
        wrapper("java/lang/Long")
            .field(PUBLIC | STATIC | FINAL, "TYPE", "Ljava/lang/Class;")
            .signed("Ljava/lang/Class<Ljava/lang/Long;>;")
            .method(PUBLIC | STATIC, "valueOf", "(J)Ljava/lang/Long;"),
        wrapper("java/lang/Byte"),
        wrapper("java/lang/Short"),
        wrapper("java/lang/Character"),
        wrapper("java/lang/Float"),
        wrapper("java/lang/Double"),
        ClassSpec::new(PUBLIC | FINAL, "java/lang/Boolean")
            .implements(&["java/io/Serializable", "java/lang/Comparable"])
            .field(PUBLIC | STATIC | FINAL, "TRUE", "Ljava/lang/Boolean;"),
        ClassSpec::new(PUBLIC | FINAL, "java/lang/Class")
            .implements(&["java/io/Serializable"])
            .signed("<T:Ljava/lang/Object;>Ljava/lang/Object;Ljava/io/Serializable;")
            .method(PUBLIC, "getName", "()Ljava/lang/String;"),
        ClassSpec::new(PUBLIC | FINAL, "java/util/Objects"),
        ClassSpec::new(PUBLIC | FINAL, "java/lang/Void"),
        ClassSpec::new(PUBLIC | FINAL, "java/lang/Math")
            .field(PUBLIC | STATIC | FINAL, "PI", "D")
            .constant(Value::Double(3.5))
            .method(PRIVATE, "<init>", "()V")
            .method(PUBLIC | STATIC, "max", "(II)I")
            .method(PUBLIC | STATIC, "max", "(JJ)J")
            .method(PUBLIC | STATIC, "max", "(DD)D"),
        ClassSpec::new(ABSTRACT, "java/lang/AbstractStringBuilder")
            .implements(&["java/lang/Appendable", "java/lang/CharSequence"])
            .method(PUBLIC, "length", "()I")
            .method(PUBLIC, "setLength", "(I)V"),
        ClassSpec::new(PUBLIC | FINAL, "java/lang/StringBuilder")
            .extends("java/lang/AbstractStringBuilder")
            .implements(&["java/io/Serializable", "java/lang/Comparable", "java/lang/CharSequence"])
            .signed("Ljava/lang/AbstractStringBuilder;Ljava/io/Serializable;Ljava/lang/Comparable<Ljava/lang/StringBuilder;>;Ljava/lang/CharSequence;")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "<init>", "(Ljava/lang/String;)V")
            .method(PUBLIC, "append", "(Ljava/lang/String;)Ljava/lang/StringBuilder;")
            .method(PUBLIC, "append", "(I)Ljava/lang/StringBuilder;")
            .method(PUBLIC, "compareTo", "(Ljava/lang/StringBuilder;)I")
            .method(PUBLIC | SYNTHETIC, "length", "()I")
            .method(PUBLIC, "toString", "()Ljava/lang/String;"),
        class("java/lang/Thread")
            .implements(&["java/lang/Runnable"])
            .inner(PUBLIC | STATIC | FINAL, "java/lang/Thread$State", Some("java/lang/Thread"), Some("State"))
            .field(PUBLIC | STATIC | FINAL, "MIN_PRIORITY", "I")
            .constant(Value::Int(1))
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC | STATIC, "currentThread", "()Ljava/lang/Thread;")
            .method(PUBLIC | STATIC, "sleep", "(J)V")
            .throws(&["java/lang/InterruptedException"])
            .method(PUBLIC, "getState", "()Ljava/lang/Thread$State;")
            .method(PUBLIC, "run", "()V"),
        ClassSpec::new(PUBLIC | FINAL, "java/lang/Thread$State")
            .inner(PUBLIC | STATIC | FINAL, "java/lang/Thread$State", Some("java/lang/Thread"), Some("State")),
        interface("java/lang/StableValue").preview(),
        interface("hidden/Stream"),
        class("java/util/ArrayList")
            .method(PUBLIC, "<init>", "()V")
            .method(PUBLIC, "size", "()I")
            .inner(PRIVATE, "java/util/ArrayList$Itr", Some("java/util/ArrayList"), Some("Itr")),
        class("java/util/Date")
            .implements(&["java/io/Serializable", "java/lang/Cloneable"])
            .method(PUBLIC, "<init>", "(J)V")
            .method(PUBLIC, "getTime", "()J"),
        interface("java/util/Map")
            .inner(PUBLIC | STATIC, "java/util/Map$Entry", Some("java/util/Map"), Some("Entry")),
        interface("java/util/Map$Entry")
            .inner(PUBLIC | STATIC, "java/util/Map$Entry", Some("java/util/Map"), Some("Entry")),
        class("java/util/TreeMap").implements(&["java/util/Map"]),
        ClassSpec::new(0, "java/util/Hidden"),
        class("java/util/logging/Level")
            .field(PUBLIC | STATIC | FINAL, "LIMIT", "I")
            .constant(Value::Int(7))
            .field(PUBLIC | STATIC | FINAL, "INFO", "Ljava/util/logging/Level;")
            .method(PUBLIC, "intValue", "()I"),
        // A class with static members, one that inherits, hides, and adds some, and an
        // interface with members.
        class("java/util/Calendar")
            .field(PUBLIC | STATIC, "zone", "I")
            .field(PUBLIC | STATIC, "count", "I")
            .method(PUBLIC | STATIC, "at", "(I)I")
            .method(PUBLIC | STATIC, "of", "(I)I")
            .inner(PUBLIC | STATIC, "java/util/Calendar$Level", Some("java/util/Calendar"), Some("Level"))
            .inner(STATIC, "java/util/Calendar$Node", Some("java/util/Calendar"), Some("Node")),
        class("java/util/Calendar$Level")
            .inner(PUBLIC | STATIC, "java/util/Calendar$Level", Some("java/util/Calendar"), Some("Level"))
            .method(PUBLIC | STATIC, "x", "()V"),
        class("java/util/GregorianCalendar")
            .extends("java/util/Calendar")
            .field(PUBLIC, "count", "I")
            .method(PUBLIC | STATIC, "of", "(I)I")
            .method(PUBLIC | STATIC, "calc", "(Ljava/lang/Object;)I")
            .signed("<T:Ljava/lang/Object;>(TT;)I"),
        interface("java/util/Rules")
            .field(PUBLIC | STATIC | FINAL, "LIMIT", "I")
            .constant(Value::Int(3))
            .method(PUBLIC | STATIC, "rule", "()I"),
        interface("java/util/SubRules").implements(&["java/util/Rules"]),
        class("logging/internal/Secret"),
        class("request/Vector"),
    ]
}
