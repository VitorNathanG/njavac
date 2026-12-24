use std::rc::Rc;

use crate::fxhash::FxHashMap;

use super::buffer::ByteBuf;
use super::error::ClassfileError;
use super::modified_utf8;

/// JVMS 25 §5.4.3.5 `CONSTANT_MethodHandle` reference kind.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum ReferenceKind {
    InvokeStatic = 6,
}

/// A non-UTF8 constant-pool entry whose child references are already resolved
/// 1-based pool indices.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum FixedEntry {
    /// A `CONSTANT_Integer`: a 4-byte `int` value.
    Integer(i32),
    /// A `CONSTANT_Long`: an 8-byte `long`; occupies two pool indices.
    Long(i64),
    /// A `CONSTANT_Float`, stored as its 32-bit pattern after NaN
    /// canonicalization (`0x7fc00000`, per `Float.floatToIntBits`), keeping
    /// `-0.0f` distinct from `+0.0f`.
    Float(u32),
    /// A `CONSTANT_Double`, stored as its 64-bit pattern after NaN
    /// canonicalization (`0x7ff8000000000000`, per `Double.doubleToLongBits`),
    /// keeping `-0.0` distinct from `+0.0`; occupies two pool indices.
    Double(u64),
    /// `CONSTANT_Class`: index of internal-name `CONSTANT_Utf8`.
    Class(u16),
    /// `CONSTANT_String`: index of string-value `CONSTANT_Utf8`.
    StringConst(u16),
    /// `CONSTANT_NameAndType`: indices of name and descriptor `CONSTANT_Utf8`.
    NameAndType(u16, u16),
    /// `CONSTANT_Fieldref`: indices of owner `CONSTANT_Class` and `CONSTANT_NameAndType`.
    Fieldref(u16, u16),
    /// `CONSTANT_Methodref`: indices of owner `CONSTANT_Class` and `CONSTANT_NameAndType`.
    Methodref(u16, u16),
    /// `CONSTANT_InterfaceMethodref`: indices of owner `CONSTANT_Class` and
    /// `CONSTANT_NameAndType`.
    InterfaceMethodref(u16, u16),
    /// `CONSTANT_MethodHandle`: reference kind and target `CONSTANT_Methodref`.
    MethodHandle(ReferenceKind, u16),
    /// `CONSTANT_InvokeDynamic`: `BootstrapMethods` attribute index and `CONSTANT_NameAndType`.
    InvokeDynamic(u16, u16),
}

impl FixedEntry {
    /// Number of constant-pool indices this entry consumes. `Long` and `Double`
    /// take two slots (the second is an unusable phantom per JVMS 4.4.5).
    fn width(self) -> u16 {
        match self {
            Self::Long(_) | Self::Double(_) => 2,
            _ => 1,
        }
    }
}

enum Entry {
    Utf8(Rc<[u8]>),
    Fixed(FixedEntry),
}

pub struct ConstantPool {
    /// Append-only pool entries in exact deterministic serialization order.
    entries: Vec<Entry>,
    /// Lookup-only deduplication index for `CONSTANT_Utf8` keyed by encoded
    /// Modified UTF-8 bytes; never iterated.
    utf8_index: FxHashMap<Rc<[u8]>, u16>,
    /// Lookup-only deduplication index for fixed-size entries; never iterated.
    fixed_index: FxHashMap<FixedEntry, u16>,
    /// Index the next interned entry will receive (also `constant_pool_count`).
    next_index: u16,
}

impl Default for ConstantPool {
    fn default() -> Self {
        Self::new()
    }
}

impl ConstantPool {
    pub fn new() -> Self {
        const CAP: usize = 48;
        ConstantPool {
            entries: Vec::with_capacity(CAP),
            utf8_index: FxHashMap::with_capacity_and_hasher(CAP, Default::default()),
            fixed_index: FxHashMap::with_capacity_and_hasher(CAP, Default::default()),
            next_index: 1,
        }
    }

    /// The `constant_pool_count` field: one past the last assigned index,
    /// including every phantom `Long`/`Double` slot.
    pub fn count(&self) -> u16 {
        self.next_index
    }

    fn reserve_slots(&mut self, width: u16) -> Result<u16, ClassfileError> {
        let idx = self.next_index;
        self.next_index = self
            .next_index
            .checked_add(width)
            .ok_or(ClassfileError::ConstantPoolOverflow)?;
        Ok(idx)
    }

    fn intern_fixed(&mut self, entry: FixedEntry) -> Result<u16, ClassfileError> {
        if let Some(&idx) = self.fixed_index.get(&entry) {
            return Ok(idx);
        }
        let idx = self.reserve_slots(entry.width())?;
        self.entries.push(Entry::Fixed(entry));
        self.fixed_index.insert(entry, idx);
        Ok(idx)
    }

    pub(super) fn name_and_type(&mut self, name: &str, desc: &str) -> Result<u16, ClassfileError> {
        let name = self.utf8(name)?;
        let desc = self.utf8(desc)?;
        self.intern_fixed(FixedEntry::NameAndType(name, desc))
    }

    fn intern_utf8_bytes(&mut self, bytes: &[u8]) -> Result<u16, ClassfileError> {
        if let Some(&idx) = self.utf8_index.get(bytes) {
            return Ok(idx);
        }
        let idx = self.reserve_slots(1)?;
        let value: Rc<[u8]> = Rc::from(bytes);
        self.entries.push(Entry::Utf8(value.clone()));
        self.utf8_index.insert(value, idx);
        Ok(idx)
    }

    pub fn utf8(&mut self, s: &str) -> Result<u16, ClassfileError> {
        if s.len() <= usize::from(u16::MAX) && s.bytes().all(|b| b != 0 && b < 0x80) {
            return self.intern_utf8_bytes(s.as_bytes());
        }
        let encoded = modified_utf8::encode_str(s)?;
        self.intern_utf8_bytes(&encoded)
    }

    pub fn utf8_utf16(&mut self, units: &[u16]) -> Result<u16, ClassfileError> {
        let encoded = modified_utf8::encode_utf16(units)?;
        self.intern_utf8_bytes(&encoded)
    }

    pub fn integer(&mut self, v: i32) -> Result<u16, ClassfileError> {
        self.intern_fixed(FixedEntry::Integer(v))
    }

    pub fn long(&mut self, v: i64) -> Result<u16, ClassfileError> {
        self.intern_fixed(FixedEntry::Long(v))
    }

    pub fn float(&mut self, v: f32) -> Result<u16, ClassfileError> {
        // Canonicalize every NaN payload per `Float.floatToIntBits` while
        // keeping `-0.0f` and `+0.0f` distinct.
        let bits = if v.is_nan() { 0x7fc0_0000 } else { v.to_bits() };
        self.intern_fixed(FixedEntry::Float(bits))
    }

    pub fn double(&mut self, v: f64) -> Result<u16, ClassfileError> {
        // Canonicalize every NaN payload per `Double.doubleToLongBits` while
        // keeping `-0.0` and `+0.0` distinct.
        let bits = if v.is_nan() {
            0x7ff8_0000_0000_0000
        } else {
            v.to_bits()
        };
        self.intern_fixed(FixedEntry::Double(bits))
    }

    pub fn class(&mut self, internal_name: &str) -> Result<u16, ClassfileError> {
        let name = self.utf8(internal_name)?;
        self.intern_fixed(FixedEntry::Class(name))
    }

    /// The names of all `CONSTANT_Class` entries, in Modified UTF-8.
    pub(super) fn class_names(&self) -> Vec<&[u8]> {
        // An entry follows those that it names.
        let mut texts: Vec<&[u8]> = vec![&[]; usize::from(self.next_index)];
        let mut names = Vec::new();
        let mut index = 1;
        for entry in &self.entries {
            match entry {
                Entry::Utf8(text) => {
                    texts[index] = text;
                    index += 1;
                }
                Entry::Fixed(fixed) => {
                    if let FixedEntry::Class(name) = fixed {
                        names.push(texts[usize::from(*name)]);
                    }
                    index += usize::from(fixed.width());
                }
            }
        }
        names
    }

    pub fn string_utf16(&mut self, units: &[u16]) -> Result<u16, ClassfileError> {
        let value = self.utf8_utf16(units)?;
        self.intern_fixed(FixedEntry::StringConst(value))
    }

    pub fn fieldref(&mut self, owner: &str, name: &str, desc: &str) -> Result<u16, ClassfileError> {
        let class = self.class(owner)?;
        let nat = self.name_and_type(name, desc)?;
        self.intern_fixed(FixedEntry::Fieldref(class, nat))
    }

    pub fn methodref(
        &mut self,
        owner: &str,
        name: &str,
        desc: &str,
    ) -> Result<u16, ClassfileError> {
        let class = self.class(owner)?;
        let nat = self.name_and_type(name, desc)?;
        self.intern_fixed(FixedEntry::Methodref(class, nat))
    }

    /// A method of the interface `owner`.
    pub fn interface_methodref(
        &mut self,
        owner: &str,
        name: &str,
        desc: &str,
    ) -> Result<u16, ClassfileError> {
        let class = self.class(owner)?;
        let nat = self.name_and_type(name, desc)?;
        self.intern_fixed(FixedEntry::InterfaceMethodref(class, nat))
    }

    pub fn method_handle(
        &mut self,
        kind: ReferenceKind,
        owner: &str,
        name: &str,
        desc: &str,
    ) -> Result<u16, ClassfileError> {
        let target = self.methodref(owner, name, desc)?;
        self.intern_fixed(FixedEntry::MethodHandle(kind, target))
    }

    pub fn invoke_dynamic(
        &mut self,
        bootstrap_method_attr_index: u16,
        name: &str,
        desc: &str,
    ) -> Result<u16, ClassfileError> {
        let nat = self.name_and_type(name, desc)?;
        self.intern_fixed(FixedEntry::InvokeDynamic(bootstrap_method_attr_index, nat))
    }

    pub(super) fn max_invoke_dynamic_bsm_index(&self) -> Option<u16> {
        self.entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Fixed(FixedEntry::InvokeDynamic(bsm_idx, _)) => Some(*bsm_idx),
                _ => None,
            })
            .max()
    }

    pub(super) fn serialize(&self, buf: &mut ByteBuf) {
        buf.u16(self.count());
        for entry in &self.entries {
            match entry {
                Entry::Utf8(bytes) => {
                    buf.u8(1);
                    modified_utf8::write_bytes(bytes, buf);
                }
                Entry::Fixed(FixedEntry::Integer(v)) => {
                    buf.u8(3);
                    buf.u32(*v as u32);
                }
                Entry::Fixed(FixedEntry::Float(bits)) => {
                    buf.u8(4);
                    buf.u32(*bits);
                }
                Entry::Fixed(FixedEntry::Long(v)) => {
                    buf.u8(5);
                    buf.u32((*v as u64 >> 32) as u32);
                    buf.u32(*v as u64 as u32);
                }
                Entry::Fixed(FixedEntry::Double(bits)) => {
                    buf.u8(6);
                    buf.u32((*bits >> 32) as u32);
                    buf.u32(*bits as u32);
                }
                Entry::Fixed(FixedEntry::Class(name)) => {
                    buf.u8(7);
                    buf.u16(*name);
                }
                Entry::Fixed(FixedEntry::StringConst(value)) => {
                    buf.u8(8);
                    buf.u16(*value);
                }
                Entry::Fixed(FixedEntry::Fieldref(class, nat)) => {
                    buf.u8(9);
                    buf.u16(*class);
                    buf.u16(*nat);
                }
                Entry::Fixed(FixedEntry::Methodref(class, nat)) => {
                    buf.u8(10);
                    buf.u16(*class);
                    buf.u16(*nat);
                }
                Entry::Fixed(FixedEntry::InterfaceMethodref(class, nat)) => {
                    buf.u8(11);
                    buf.u16(*class);
                    buf.u16(*nat);
                }
                Entry::Fixed(FixedEntry::NameAndType(name, desc)) => {
                    buf.u8(12);
                    buf.u16(*name);
                    buf.u16(*desc);
                }
                Entry::Fixed(FixedEntry::MethodHandle(kind, reference)) => {
                    buf.u8(15);
                    buf.u8(*kind as u8);
                    buf.u16(*reference);
                }
                Entry::Fixed(FixedEntry::InvokeDynamic(bsm_attr_index, nat)) => {
                    buf.u8(18);
                    buf.u16(*bsm_attr_index);
                    buf.u16(*nat);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) use tests::{DecodedEntry, DecodedPool};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::classfile::buffer::Cursor;

    #[derive(Debug, PartialEq, Eq)]
    pub(crate) enum DecodedEntry {
        Utf8(Vec<u8>),
        Integer(u32),
        Float(u32),
        Long(u64),
        Double(u64),
        Class(u16),
        StringConst(u16),
        Fieldref(u16, u16),
        Methodref(u16, u16),
        InterfaceMethodref(u16, u16),
        NameAndType(u16, u16),
        MethodHandle(u8, u16),
        InvokeDynamic(u16, u16),
    }

    pub(crate) struct DecodedPool {
        pub(crate) count: u16,
        entries: BTreeMap<u16, DecodedEntry>,
    }

    impl DecodedPool {
        pub(crate) fn parse(c: &mut Cursor<'_>) -> Self {
            let count = c.u16();
            let mut entries = BTreeMap::new();
            let mut idx = 1u32;
            while idx < u32::from(count) {
                let tag = c.u8();
                let (entry, width) = match tag {
                    1 => {
                        let len = usize::from(c.u16());
                        (DecodedEntry::Utf8(c.take(len).to_vec()), 1u32)
                    }
                    3 => (DecodedEntry::Integer(c.u32()), 1),
                    4 => (DecodedEntry::Float(c.u32()), 1),
                    5 => {
                        let hi = u64::from(c.u32());
                        let lo = u64::from(c.u32());
                        (DecodedEntry::Long((hi << 32) | lo), 2)
                    }
                    6 => {
                        let hi = u64::from(c.u32());
                        let lo = u64::from(c.u32());
                        (DecodedEntry::Double((hi << 32) | lo), 2)
                    }
                    7 => (DecodedEntry::Class(c.u16()), 1),
                    8 => (DecodedEntry::StringConst(c.u16()), 1),
                    9 => (DecodedEntry::Fieldref(c.u16(), c.u16()), 1),
                    10 => (DecodedEntry::Methodref(c.u16(), c.u16()), 1),
                    11 => (DecodedEntry::InterfaceMethodref(c.u16(), c.u16()), 1),
                    12 => (DecodedEntry::NameAndType(c.u16(), c.u16()), 1),
                    15 => (DecodedEntry::MethodHandle(c.u8(), c.u16()), 1),
                    18 => (DecodedEntry::InvokeDynamic(c.u16(), c.u16()), 1),
                    other => panic!("unexpected constant-pool tag {other}"),
                };
                entries.insert(u16::try_from(idx).expect("pool slot fits u16"), entry);
                idx += width;
            }
            assert_eq!(idx, u32::from(count));
            Self { count, entries }
        }

        pub(crate) fn contains_utf8(&self, bytes: &[u8]) -> bool {
            self.entries.values().any(|entry| match entry {
                DecodedEntry::Utf8(raw) => raw.as_slice() == bytes,
                _ => false,
            })
        }

        pub(crate) fn contains_integer(&self, value: i32) -> bool {
            let bits = value as u32;
            self.entries
                .values()
                .any(|entry| matches!(entry, DecodedEntry::Integer(v) if *v == bits))
        }

        pub(crate) fn get(&self, slot: u16) -> &DecodedEntry {
            self.entries
                .get(&slot)
                .unwrap_or_else(|| panic!("missing pool slot {slot}"))
        }

        /// Name and descriptor of the `CONSTANT_NameAndType` at `slot`.
        pub(crate) fn name_and_type(&self, slot: u16) -> (&str, &str) {
            let DecodedEntry::NameAndType(name, descriptor) = self.get(slot) else {
                panic!("pool slot {slot} is not NameAndType");
            };
            (self.utf8(*name), self.utf8(*descriptor))
        }

        /// Owner, name, and descriptor of the `CONSTANT_Fieldref` at `slot`.
        pub(crate) fn fieldref(&self, slot: u16) -> (&str, &str, &str) {
            let DecodedEntry::Fieldref(owner, name_and_type) = *self.get(slot) else {
                panic!("pool slot {slot} is not Fieldref");
            };
            self.member(owner, name_and_type)
        }

        /// Owner, name, and descriptor of the `CONSTANT_Methodref` at `slot`.
        pub(crate) fn methodref(&self, slot: u16) -> (&str, &str, &str) {
            let DecodedEntry::Methodref(owner, name_and_type) = *self.get(slot) else {
                panic!("pool slot {slot} is not Methodref");
            };
            self.member(owner, name_and_type)
        }

        /// Owner, name, and descriptor of the `CONSTANT_InterfaceMethodref` at `slot`.
        pub(crate) fn interface_methodref(&self, slot: u16) -> (&str, &str, &str) {
            let DecodedEntry::InterfaceMethodref(owner, name_and_type) = *self.get(slot) else {
                panic!("pool slot {slot} is not InterfaceMethodref");
            };
            self.member(owner, name_and_type)
        }

        fn member(&self, owner: u16, name_and_type: u16) -> (&str, &str, &str) {
            let DecodedEntry::NameAndType(name, descriptor) = *self.get(name_and_type) else {
                panic!("pool slot {name_and_type} is not NameAndType");
            };
            (
                self.class_name(owner),
                self.utf8(name),
                self.utf8(descriptor),
            )
        }

        pub(crate) fn utf8(&self, slot: u16) -> &str {
            let DecodedEntry::Utf8(bytes) = self.get(slot) else {
                panic!("pool slot {slot} is not Utf8");
            };
            std::str::from_utf8(bytes).expect("expected ASCII/UTF-8 text in pool slot")
        }

        pub(crate) fn class_name(&self, slot: u16) -> &str {
            let DecodedEntry::Class(name_slot) = *self.get(slot) else {
                panic!("pool slot {slot} is not Class");
            };
            self.utf8(name_slot)
        }

        pub(crate) fn class_slots(&self, name: &str) -> Vec<u16> {
            self.entries
                .iter()
                .filter_map(|(&slot, entry)| match *entry {
                    DecodedEntry::Class(name_slot) if self.utf8(name_slot) == name => Some(slot),
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn interning_deduplicates_canonicalizes_nans_and_advances_wide_slots() {
        let mut cp = ConstantPool::new();
        assert_eq!(cp.count(), 1);

        let i1 = cp.integer(42).unwrap();
        assert_eq!(i1, 1);
        assert_eq!(cp.integer(42).unwrap(), i1);

        let l1 = cp.long(0x0102_0304_0506_0708).unwrap();
        assert_eq!(l1, 2);
        assert_eq!(cp.long(0x0102_0304_0506_0708).unwrap(), l1);
        assert_eq!(cp.count(), 4);

        // Insert non-canonical negative and signaling NaNs before canonical NaN
        // so raw-bit storage cannot pass by accident.
        let f_nan = cp.float(f32::from_bits(0xffc0_0001)).unwrap();
        assert_eq!(f_nan, 4);
        assert_eq!(cp.float(f32::from_bits(0x7f80_0001)).unwrap(), f_nan);
        assert_eq!(cp.float(f32::NAN).unwrap(), f_nan);

        let f_pos_zero = cp.float(0.0f32).unwrap();
        let f_neg_zero = cp.float(-0.0f32).unwrap();
        assert_ne!(f_pos_zero, f_neg_zero);
        assert_eq!(cp.float(-0.0f32).unwrap(), f_neg_zero);

        let d_nan = cp.double(f64::from_bits(0xfff8_0000_0000_0001)).unwrap();
        assert_eq!(
            cp.double(f64::from_bits(0x7ff0_0000_0000_0001)).unwrap(),
            d_nan
        );
        assert_eq!(cp.double(f64::NAN).unwrap(), d_nan);

        let d_pos_zero = cp.double(0.0f64).unwrap();
        let d_neg_zero = cp.double(-0.0f64).unwrap();
        let d_low_bits = cp.double(f64::from_bits(0x3ff0_0000_0000_0001)).unwrap();
        assert_ne!(d_pos_zero, d_neg_zero);
        assert_eq!(d_neg_zero, d_pos_zero + 2);
        assert_eq!(d_low_bits, d_neg_zero + 2);

        let field = cp
            .fieldref("java/lang/System", "out", "Ljava/io/PrintStream;")
            .unwrap();
        let method = cp.methodref("java/lang/System", "gc", "()V").unwrap();
        let sys_class = cp.class("java/lang/System").unwrap();
        let special_units: Vec<u16> = "\0\u{1f600}".encode_utf16().collect();
        let special = cp.string_utf16(&special_units).unwrap();
        let count_before_dups = cp.count();
        assert_eq!(
            cp.fieldref("java/lang/System", "out", "Ljava/io/PrintStream;")
                .unwrap(),
            field
        );
        assert_eq!(
            cp.methodref("java/lang/System", "gc", "()V").unwrap(),
            method
        );
        assert_eq!(cp.class("java/lang/System").unwrap(), sys_class);
        assert_eq!(cp.string_utf16(&special_units).unwrap(), special);
        assert_eq!(cp.count(), count_before_dups);

        let mut buf = ByteBuf::with_capacity(256);
        cp.serialize(&mut buf);
        let mut cursor = Cursor::new(buf.as_slice());
        let pool = DecodedPool::parse(&mut cursor);
        assert_eq!(cursor.pos, buf.len());
        assert_eq!(pool.count, cp.count());

        assert_eq!(*pool.get(i1), DecodedEntry::Integer(42));
        assert_eq!(*pool.get(l1), DecodedEntry::Long(0x0102_0304_0506_0708));
        assert_eq!(*pool.get(f_nan), DecodedEntry::Float(0x7fc0_0000));
        assert_eq!(*pool.get(f_pos_zero), DecodedEntry::Float(0x0000_0000));
        assert_eq!(*pool.get(f_neg_zero), DecodedEntry::Float(0x8000_0000));
        assert_eq!(
            *pool.get(d_nan),
            DecodedEntry::Double(0x7ff8_0000_0000_0000)
        );
        assert_eq!(
            *pool.get(d_pos_zero),
            DecodedEntry::Double(0x0000_0000_0000_0000)
        );
        assert_eq!(
            *pool.get(d_neg_zero),
            DecodedEntry::Double(0x8000_0000_0000_0000)
        );
        assert_eq!(
            *pool.get(d_low_bits),
            DecodedEntry::Double(0x3ff0_0000_0000_0001)
        );

        let DecodedEntry::Fieldref(f_owner, f_nat) = *pool.get(field) else {
            panic!("expected Fieldref");
        };
        let DecodedEntry::Methodref(m_owner, m_nat) = *pool.get(method) else {
            panic!("expected Methodref");
        };
        assert_eq!(f_owner, sys_class);
        assert_eq!(m_owner, sys_class);
        assert!(sys_class < field);
        assert!(f_nat < field);
        assert!(m_nat < method);

        let DecodedEntry::Class(sys_utf8) = *pool.get(sys_class) else {
            panic!("expected Class");
        };
        assert!(sys_utf8 < sys_class);
        assert_eq!(pool.utf8(sys_utf8), "java/lang/System");

        let DecodedEntry::NameAndType(f_name, f_desc) = *pool.get(f_nat) else {
            panic!("expected Fieldref NameAndType");
        };
        assert!(f_name < f_nat && f_desc < f_nat);
        assert_eq!(pool.utf8(f_name), "out");
        assert_eq!(pool.utf8(f_desc), "Ljava/io/PrintStream;");

        let DecodedEntry::NameAndType(m_name, m_desc) = *pool.get(m_nat) else {
            panic!("expected Methodref NameAndType");
        };
        assert!(m_name < m_nat && m_desc < m_nat);
        assert_eq!(pool.utf8(m_name), "gc");
        assert_eq!(pool.utf8(m_desc), "()V");

        let DecodedEntry::StringConst(special_utf8) = *pool.get(special) else {
            panic!("expected StringConst");
        };
        assert!(special_utf8 < special);
        assert_eq!(
            *pool.get(special_utf8),
            DecodedEntry::Utf8(vec![0xc0, 0x80, 0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80])
        );
    }

    #[test]
    fn modified_utf8_range_endpoints_and_length_limits() {
        let endpoints: &[(char, &[u8])] = &[
            ('\0', &[0xc0, 0x80]),
            ('\u{0001}', &[0x01]),
            ('\u{007f}', &[0x7f]),
            ('\u{0080}', &[0xc2, 0x80]),
            ('\u{07ff}', &[0xdf, 0xbf]),
            ('\u{0800}', &[0xe0, 0xa0, 0x80]),
            ('\u{ffff}', &[0xef, 0xbf, 0xbf]),
            ('\u{10000}', &[0xed, 0xa0, 0x80, 0xed, 0xb0, 0x80]),
        ];
        let mut cp = ConstantPool::new();
        let mut slots = Vec::new();
        for &(ch, expected) in endpoints {
            let s = ch.to_string();
            assert_eq!(modified_utf8::encode_str(&s).as_deref(), Ok(expected));
            slots.push((cp.utf8(&s).unwrap(), expected));
        }

        let ascii_max = "a".repeat(65_535);
        let nul_max = format!("{}{}", "\0".repeat(32_767), "a");
        let bmp_max = "\u{0800}".repeat(21_845);
        let supp_max = format!("{}{}", "\u{1f600}".repeat(10_922), "aaa");
        let ascii_slot = cp.utf8(&ascii_max).unwrap();
        let nul_slot = cp.utf8(&nul_max).unwrap();
        let bmp_slot = cp.utf8(&bmp_max).unwrap();
        let supp_slot = cp.utf8(&supp_max).unwrap();

        let count_before_errors = cp.count();
        for (oversized, expected_len) in [
            ("a".repeat(65_536), 65_536usize),
            ("\0".repeat(32_768), 65_536),
            ("\u{0800}".repeat(21_846), 65_538),
            ("\u{1f600}".repeat(10_923), 65_538),
        ] {
            assert_eq!(
                cp.utf8(&oversized),
                Err(ClassfileError::ModifiedUtf8TooLong { len: expected_len })
            );
            let oversized_units: Vec<u16> = oversized.encode_utf16().collect();
            assert_eq!(
                cp.string_utf16(&oversized_units),
                Err(ClassfileError::ModifiedUtf8TooLong { len: expected_len })
            );
            assert_eq!(cp.count(), count_before_errors);
        }

        let mut buf = ByteBuf::with_capacity(280_000);
        cp.serialize(&mut buf);
        let mut cursor = Cursor::new(buf.as_slice());
        let decoded = DecodedPool::parse(&mut cursor);
        assert_eq!(cursor.pos, buf.len());
        assert_eq!(decoded.count, cp.count());
        for (slot, expected) in slots {
            assert_eq!(*decoded.get(slot), DecodedEntry::Utf8(expected.to_vec()));
        }
        for slot in [ascii_slot, nul_slot, bmp_slot, supp_slot] {
            let DecodedEntry::Utf8(raw) = decoded.get(slot) else {
                panic!("expected Utf8 at slot {slot}");
            };
            assert_eq!(raw.len(), 65_535);
        }
    }

    #[test]
    fn constant_pool_enforces_exact_one_slot_and_two_slot_ceilings() {
        // Fill pool to 65_535 with composite entries plus 1-slot integers.
        let mut cp = ConstantPool::new();
        let cls = cp.class("Sample").unwrap();
        let hello_units: Vec<u16> = "hello".encode_utf16().collect();
        let str_idx = cp.string_utf16(&hello_units).unwrap();
        let field = cp
            .fieldref("java/lang/System", "out", "Ljava/io/PrintStream;")
            .unwrap();
        let method = cp
            .methodref("java/io/PrintStream", "println", "(I)V")
            .unwrap();
        let mut val = 0i32;
        while cp.count() < u16::MAX {
            cp.integer(val).unwrap();
            val += 1;
        }
        assert_eq!(cp.count(), 65_535);

        // Full-pool duplicate lookups (primitive and composite) must succeed.
        assert_eq!(cp.class("Sample"), Ok(cls));
        assert_eq!(cp.string_utf16(&hello_units), Ok(str_idx));
        assert!(cp.utf8_utf16(&hello_units).is_ok());
        assert_eq!(
            cp.fieldref("java/lang/System", "out", "Ljava/io/PrintStream;"),
            Ok(field)
        );
        assert_eq!(
            cp.methodref("java/io/PrintStream", "println", "(I)V"),
            Ok(method)
        );
        assert!(cp.integer(0).is_ok());

        // Any new entry fails cleanly without mutating count(); UTF-8 length check runs first.
        assert_eq!(
            cp.utf8(&"a".repeat(65_536)),
            Err(ClassfileError::ModifiedUtf8TooLong { len: 65_536 })
        );
        let over_ascii = vec![u16::from(b'a'); 65_536];
        assert_eq!(
            cp.utf8_utf16(&over_ascii),
            Err(ClassfileError::ModifiedUtf8TooLong { len: 65_536 })
        );
        assert_eq!(
            cp.utf8_utf16(&[u16::from(b'x')]),
            Err(ClassfileError::ConstantPoolOverflow)
        );
        assert_eq!(cp.integer(val), Err(ClassfileError::ConstantPoolOverflow));
        assert_eq!(cp.utf8("new"), Err(ClassfileError::ConstantPoolOverflow));
        assert_eq!(cp.float(1.5), Err(ClassfileError::ConstantPoolOverflow));
        assert_eq!(cp.long(1), Err(ClassfileError::ConstantPoolOverflow));
        assert_eq!(cp.double(1.0), Err(ClassfileError::ConstantPoolOverflow));
        assert_eq!(cp.count(), 65_535);

        // Round-trip full 1-slot pool.
        let mut buf = ByteBuf::with_capacity(330_000);
        cp.serialize(&mut buf);
        let mut cursor = Cursor::new(buf.as_slice());
        let decoded = DecodedPool::parse(&mut cursor);
        assert_eq!(cursor.pos, buf.len());
        assert_eq!(decoded.count, 65_535);
        assert_eq!(
            *decoded.get(65_534),
            DecodedEntry::Integer((val - 1) as u32)
        );

        // 2-slot Long and Double ceilings at 65_533 (succeeds -> count 65_535) and
        // 65_534 (rejects without mutating so a follow-up 1-slot integer succeeds).
        for use_double in [false, true] {
            let mut cp_exact = ConstantPool::new();
            for i in 0..65_532i32 {
                cp_exact.integer(i).unwrap();
            }
            assert_eq!(cp_exact.count(), 65_533);
            let wide_slot = if use_double {
                cp_exact.double(3.25).unwrap()
            } else {
                cp_exact.long(0x1122_3344_5566_7788).unwrap()
            };
            assert_eq!(wide_slot, 65_533);
            assert_eq!(cp_exact.count(), 65_535);
            assert_eq!(
                cp_exact.integer(999_999),
                Err(ClassfileError::ConstantPoolOverflow)
            );
            let mut wbuf = ByteBuf::with_capacity(330_000);
            cp_exact.serialize(&mut wbuf);
            let mut wcur = Cursor::new(wbuf.as_slice());
            let wdec = DecodedPool::parse(&mut wcur);
            assert_eq!(wcur.pos, wbuf.len());
            assert_eq!(wdec.count, 65_535);
            if use_double {
                assert_eq!(*wdec.get(65_533), DecodedEntry::Double(3.25f64.to_bits()));
            } else {
                assert_eq!(*wdec.get(65_533), DecodedEntry::Long(0x1122_3344_5566_7788));
            }

            let mut cp_one_left = ConstantPool::new();
            for i in 0..65_533i32 {
                cp_one_left.integer(i).unwrap();
            }
            assert_eq!(cp_one_left.count(), 65_534);
            let res = if use_double {
                cp_one_left.double(1.25)
            } else {
                cp_one_left.long(42)
            };
            assert_eq!(res, Err(ClassfileError::ConstantPoolOverflow));
            assert_eq!(cp_one_left.count(), 65_534);
            assert_eq!(cp_one_left.integer(777_777), Ok(65_534));
            assert_eq!(cp_one_left.count(), 65_535);
        }
    }

    #[test]
    fn utf16_surrogates_and_cross_api_dedup() {
        let mut cp = ConstantPool::new();
        let hi_slot = cp.utf8_utf16(&[0xD800]).unwrap();
        let lo_slot = cp.utf8_utf16(&[0xDC00]).unwrap();
        // Cross-API deduplication in both orders across ASCII fast path and NUL/supplementary slow path.
        for sample in ["hello", "", "A\0\u{1f600}"] {
            let str_slot = cp.utf8(sample).unwrap();
            let utf16_units: Vec<u16> = sample.encode_utf16().collect();
            assert_eq!(cp.utf8_utf16(&utf16_units), Ok(str_slot));
        }
        for sample in ["world", "B\0\u{1f680}"] {
            let utf16_units: Vec<u16> = sample.encode_utf16().collect();
            let utf16_slot = cp.utf8_utf16(&utf16_units).unwrap();
            assert_eq!(cp.utf8(sample), Ok(utf16_slot));
        }

        let exact_surrogates = vec![0xD800u16; 21_845];
        let exact_slot = cp.utf8_utf16(&exact_surrogates).unwrap();
        let over_surrogates = vec![0xD800u16; 21_846];
        assert_eq!(
            cp.utf8_utf16(&over_surrogates),
            Err(ClassfileError::ModifiedUtf8TooLong { len: 65_538 })
        );

        let mut buf = ByteBuf::with_capacity(70_000);
        cp.serialize(&mut buf);
        let mut cursor = Cursor::new(buf.as_slice());
        let decoded = DecodedPool::parse(&mut cursor);
        assert_eq!(cursor.pos, buf.len());
        assert_eq!(
            *decoded.get(hi_slot),
            DecodedEntry::Utf8(vec![0xED, 0xA0, 0x80])
        );
        assert_eq!(
            *decoded.get(lo_slot),
            DecodedEntry::Utf8(vec![0xED, 0xB0, 0x80])
        );
        let DecodedEntry::Utf8(raw) = decoded.get(exact_slot) else {
            panic!("expected Utf8 at exact_slot");
        };
        assert_eq!(raw.len(), 65_535);
    }

    #[test]
    fn method_handle_and_invoke_dynamic_wire_bytes_dedup_and_max_bsm_index() {
        let mut cp = ConstantPool::new();
        assert_eq!(cp.max_invoke_dynamic_bsm_index(), None);

        let handle = cp
            .method_handle(
                ReferenceKind::InvokeStatic,
                "java/lang/invoke/StringConcatFactory",
                "makeConcatWithConstants",
                "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/invoke/CallSite;",
            )
            .unwrap();
        let target_mref = cp
            .methodref(
                "java/lang/invoke/StringConcatFactory",
                "makeConcatWithConstants",
                "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/invoke/CallSite;",
            )
            .unwrap();
        assert!(target_mref < handle);

        let indy0 = cp
            .invoke_dynamic(0, "makeConcatWithConstants", "(I)Ljava/lang/String;")
            .unwrap();
        let indy2 = cp
            .invoke_dynamic(2, "makeConcatWithConstants", "(I)Ljava/lang/String;")
            .unwrap();
        let indy1 = cp
            .invoke_dynamic(1, "makeConcatWithConstants", "(J)Ljava/lang/String;")
            .unwrap();
        assert_ne!(indy0, indy2);
        assert_ne!(indy2, indy1);
        assert_eq!(cp.max_invoke_dynamic_bsm_index(), Some(2));

        // Deduplication preserves existing indices and count.
        let count_before_dups = cp.count();
        assert_eq!(
            cp.method_handle(
                ReferenceKind::InvokeStatic,
                "java/lang/invoke/StringConcatFactory",
                "makeConcatWithConstants",
                "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/invoke/CallSite;",
            )
            .unwrap(),
            handle
        );
        assert_eq!(
            cp.invoke_dynamic(0, "makeConcatWithConstants", "(I)Ljava/lang/String;")
                .unwrap(),
            indy0
        );
        assert_eq!(cp.count(), count_before_dups);

        let mut buf = ByteBuf::with_capacity(512);
        cp.serialize(&mut buf);
        let raw = buf.as_slice();
        // Verify exact raw wire bytes for tag 15 (REF_invokeStatic=6) and tag 18.
        let handle_tail = [15u8, 6, (target_mref >> 8) as u8, target_mref as u8];
        assert!(raw.windows(handle_tail.len()).any(|w| w == handle_tail));

        let mut cursor = Cursor::new(raw);
        let pool = DecodedPool::parse(&mut cursor);
        assert_eq!(cursor.pos, raw.len());
        assert_eq!(
            *pool.get(handle),
            DecodedEntry::MethodHandle(6, target_mref)
        );
        let DecodedEntry::InvokeDynamic(bsm0, nat0) = *pool.get(indy0) else {
            panic!("expected InvokeDynamic at slot {indy0}");
        };
        let indy0_tail = [18u8, 0, 0, (nat0 >> 8) as u8, nat0 as u8];
        assert!(raw.windows(indy0_tail.len()).any(|w| w == indy0_tail));
        let DecodedEntry::InvokeDynamic(bsm2, nat2) = *pool.get(indy2) else {
            panic!("expected InvokeDynamic at slot {indy2}");
        };
        assert_eq!(bsm0, 0);
        assert_eq!(bsm2, 2);
        assert_eq!(nat0, nat2);
        let DecodedEntry::NameAndType(name_slot, desc_slot) = *pool.get(nat0) else {
            panic!("expected NameAndType at slot {nat0}");
        };
        assert_eq!(pool.utf8(name_slot), "makeConcatWithConstants");
        assert_eq!(pool.utf8(desc_slot), "(I)Ljava/lang/String;");

        // Full-pool overflow rejects new MethodHandle / InvokeDynamic while allowing duplicates.
        let mut n = 0i32;
        while cp.count() < u16::MAX {
            cp.integer(n).unwrap();
            n += 1;
        }
        assert_eq!(
            cp.invoke_dynamic(0, "makeConcatWithConstants", "(I)Ljava/lang/String;"),
            Ok(indy0)
        );
        assert_eq!(
            cp.invoke_dynamic(1, "makeConcatWithConstants", "(I)Ljava/lang/String;"),
            Err(ClassfileError::ConstantPoolOverflow)
        );
        assert_eq!(
            cp.method_handle(ReferenceKind::InvokeStatic, "A", "b", "()V"),
            Err(ClassfileError::ConstantPoolOverflow)
        );
        assert_eq!(cp.count(), u16::MAX);
    }
}
