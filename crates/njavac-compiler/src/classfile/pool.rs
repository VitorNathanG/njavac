use std::rc::Rc;

use crate::fxhash::FxHashMap;

use super::buffer::ByteBuf;
use super::modified_utf8;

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
    Utf8(Rc<str>),
    Fixed(FixedEntry),
}

pub struct ConstantPool {
    /// Append-only pool entries in exact deterministic serialization order.
    entries: Vec<Entry>,
    /// Lookup-only deduplication index for `CONSTANT_Utf8`; never iterated.
    utf8_index: FxHashMap<Rc<str>, u16>,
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

    fn intern_fixed(&mut self, entry: FixedEntry) -> u16 {
        if let Some(&idx) = self.fixed_index.get(&entry) {
            return idx;
        }
        let idx = self.next_index;
        self.next_index += entry.width();
        self.entries.push(Entry::Fixed(entry));
        self.fixed_index.insert(entry, idx);
        idx
    }

    fn name_and_type(&mut self, name: &str, desc: &str) -> u16 {
        let name = self.utf8(name);
        let desc = self.utf8(desc);
        self.intern_fixed(FixedEntry::NameAndType(name, desc))
    }

    pub fn utf8(&mut self, s: &str) -> u16 {
        if let Some(&idx) = self.utf8_index.get(s) {
            return idx;
        }
        let idx = self.next_index;
        self.next_index += 1;
        let value: Rc<str> = Rc::from(s);
        self.entries.push(Entry::Utf8(value.clone()));
        self.utf8_index.insert(value, idx);
        idx
    }

    pub fn integer(&mut self, v: i32) -> u16 {
        self.intern_fixed(FixedEntry::Integer(v))
    }

    pub fn long(&mut self, v: i64) -> u16 {
        self.intern_fixed(FixedEntry::Long(v))
    }

    pub fn float(&mut self, v: f32) -> u16 {
        // Canonicalize every NaN payload per `Float.floatToIntBits` while
        // keeping `-0.0f` and `+0.0f` distinct.
        let bits = if v.is_nan() { 0x7fc0_0000 } else { v.to_bits() };
        self.intern_fixed(FixedEntry::Float(bits))
    }

    pub fn double(&mut self, v: f64) -> u16 {
        // Canonicalize every NaN payload per `Double.doubleToLongBits` while
        // keeping `-0.0` and `+0.0` distinct.
        let bits = if v.is_nan() {
            0x7ff8_0000_0000_0000
        } else {
            v.to_bits()
        };
        self.intern_fixed(FixedEntry::Double(bits))
    }

    pub fn class(&mut self, internal_name: &str) -> u16 {
        let name = self.utf8(internal_name);
        self.intern_fixed(FixedEntry::Class(name))
    }

    pub fn string(&mut self, s: &str) -> u16 {
        let value = self.utf8(s);
        self.intern_fixed(FixedEntry::StringConst(value))
    }

    pub fn fieldref(&mut self, owner: &str, name: &str, desc: &str) -> u16 {
        let class = self.class(owner);
        let nat = self.name_and_type(name, desc);
        self.intern_fixed(FixedEntry::Fieldref(class, nat))
    }

    pub fn methodref(&mut self, owner: &str, name: &str, desc: &str) -> u16 {
        let class = self.class(owner);
        let nat = self.name_and_type(name, desc);
        self.intern_fixed(FixedEntry::Methodref(class, nat))
    }

    pub(super) fn serialize(&self, buf: &mut ByteBuf) {
        buf.u16(self.count());
        for entry in &self.entries {
            match entry {
                Entry::Utf8(s) => {
                    buf.u8(1);
                    modified_utf8::write(s, buf);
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
                Entry::Fixed(FixedEntry::NameAndType(name, desc)) => {
                    buf.u8(12);
                    buf.u16(*name);
                    buf.u16(*desc);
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
        NameAndType(u16, u16),
    }

    pub(crate) struct DecodedPool {
        pub(crate) count: u16,
        entries: BTreeMap<u16, DecodedEntry>,
    }

    impl DecodedPool {
        pub(crate) fn parse(c: &mut Cursor<'_>) -> Self {
            let count = c.u16();
            let mut entries = BTreeMap::new();
            let mut idx = 1u16;
            while idx < count {
                let tag = c.u8();
                let (entry, width) = match tag {
                    1 => {
                        let len = usize::from(c.u16());
                        (DecodedEntry::Utf8(c.take(len).to_vec()), 1)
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
                    12 => (DecodedEntry::NameAndType(c.u16(), c.u16()), 1),
                    other => panic!("unexpected constant-pool tag {other}"),
                };
                entries.insert(idx, entry);
                idx += width;
            }
            assert_eq!(idx, count);
            Self { count, entries }
        }

        pub(crate) fn get(&self, slot: u16) -> &DecodedEntry {
            self.entries
                .get(&slot)
                .unwrap_or_else(|| panic!("missing pool slot {slot}"))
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

        let i1 = cp.integer(42);
        assert_eq!(i1, 1);
        assert_eq!(cp.integer(42), i1);

        let l1 = cp.long(0x0102_0304_0506_0708);
        assert_eq!(l1, 2);
        assert_eq!(cp.long(0x0102_0304_0506_0708), l1);
        assert_eq!(cp.count(), 4);

        // Insert non-canonical negative and signaling NaNs before canonical NaN
        // so raw-bit storage cannot pass by accident.
        let f_nan = cp.float(f32::from_bits(0xffc0_0001));
        assert_eq!(f_nan, 4);
        assert_eq!(cp.float(f32::from_bits(0x7f80_0001)), f_nan);
        assert_eq!(cp.float(f32::NAN), f_nan);

        let f_pos_zero = cp.float(0.0f32);
        let f_neg_zero = cp.float(-0.0f32);
        assert_ne!(f_pos_zero, f_neg_zero);
        assert_eq!(cp.float(-0.0f32), f_neg_zero);

        let d_nan = cp.double(f64::from_bits(0xfff8_0000_0000_0001));
        assert_eq!(cp.double(f64::from_bits(0x7ff0_0000_0000_0001)), d_nan);
        assert_eq!(cp.double(f64::NAN), d_nan);

        let d_pos_zero = cp.double(0.0f64);
        let d_neg_zero = cp.double(-0.0f64);
        let d_low_bits = cp.double(f64::from_bits(0x3ff0_0000_0000_0001));
        assert_ne!(d_pos_zero, d_neg_zero);
        assert_eq!(d_neg_zero, d_pos_zero + 2);
        assert_eq!(d_low_bits, d_neg_zero + 2);

        let field = cp.fieldref("java/lang/System", "out", "Ljava/io/PrintStream;");
        let method = cp.methodref("java/lang/System", "gc", "()V");
        let sys_class = cp.class("java/lang/System");
        let special = cp.string("\0\u{1f600}");
        let count_before_dups = cp.count();
        assert_eq!(
            cp.fieldref("java/lang/System", "out", "Ljava/io/PrintStream;"),
            field
        );
        assert_eq!(cp.methodref("java/lang/System", "gc", "()V"), method);
        assert_eq!(cp.class("java/lang/System"), sys_class);
        assert_eq!(cp.string("\0\u{1f600}"), special);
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
}
