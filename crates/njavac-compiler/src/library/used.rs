//! The classes of the library that one compilation uses.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;

use super::hierarchy::{Supertype, supertypes};
use super::{ClassFileRecord, InnerClassRecord, JAVA_LANG_OBJECT, Kind, Library, LibraryError};
use crate::fxhash::FxHashMap;

/// A class of the library, valid in the [`UsedClasses`] that issued it. Stored as
/// bytes so that it does not raise the alignment of the types that hold it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LibraryClassId([u8; 2]);

impl LibraryClassId {
    fn index(self) -> usize {
        usize::from(u16::from_ne_bytes(self.0))
    }
}

#[derive(Debug)]
struct UsedClass {
    record: Arc<ClassFileRecord>,
    superclass: Option<LibraryClassId>,
    supertypes: OnceCell<Vec<Supertype>>,
}

const FIRST_BLOCK_BITS: u32 = 3;
/// Blocks of 8, 16, 32, and so on hold every index of 16 bits.
const BLOCK_COUNT: usize = (u16::BITS - FIRST_BLOCK_BITS + 1) as usize;

/// The classes in the order of their first use. An entry never moves, so that names
/// can be borrowed while more classes are added.
#[derive(Debug)]
pub(crate) struct UsedClasses<'l> {
    library: &'l Library,
    blocks: [OnceCell<Box<[OnceCell<UsedClass>]>>; BLOCK_COUNT],
    len: Cell<u16>,
    by_name: RefCell<FxHashMap<String, LibraryClassId>>,
}

/// The block of an index, and the position in it.
fn locate(index: usize) -> (usize, usize) {
    let shifted = index + (1 << FIRST_BLOCK_BITS);
    let bits = shifted.ilog2();
    ((bits - FIRST_BLOCK_BITS) as usize, shifted - (1 << bits))
}

impl<'l> UsedClasses<'l> {
    pub(crate) fn new(library: &'l Library) -> Self {
        Self {
            library,
            blocks: Default::default(),
            len: Cell::new(0),
            by_name: RefCell::default(),
        }
    }

    /// The class with the binary name `name`, or `None` if the library has none.
    /// Its superclasses up to `Object`, which is not read, are added before it.
    pub(crate) fn find(&self, name: &str) -> Result<Option<LibraryClassId>, LibraryError> {
        if let Some(&id) = self.by_name.borrow().get(name) {
            return Ok(Some(id));
        }
        let Some(record) = self.library.find(name)? else {
            return Ok(None);
        };
        let mut pending = vec![record];
        let mut superclass = None;
        while let Some(name) = pending.last().and_then(|it| it.superclass.as_deref()) {
            if name == JAVA_LANG_OBJECT {
                break;
            }
            let record = self.library.require_kind(name, Kind::Class)?;
            superclass = self.by_name.borrow().get(name).copied();
            if superclass.is_some() {
                break;
            }
            if pending.iter().any(|it| it.name == name) {
                return Err(self
                    .library
                    .error(format!("{name}: the class extends itself")));
            }
            pending.push(record);
        }
        while let Some(record) = pending.pop() {
            superclass = Some(self.add(record, superclass)?);
        }
        Ok(superclass)
    }

    fn add(
        &self,
        record: Arc<ClassFileRecord>,
        superclass: Option<LibraryClassId>,
    ) -> Result<LibraryClassId, LibraryError> {
        let index = self.len.get();
        let Some(next) = index.checked_add(1) else {
            return Err(self
                .library
                .error("the program uses too many classes".to_owned()));
        };
        self.len.set(next);
        let id = LibraryClassId(index.to_ne_bytes());
        self.by_name.borrow_mut().insert(record.name.clone(), id);
        let (block, position) = locate(id.index());
        let entries = self.blocks[block].get_or_init(|| {
            (0..1usize << (block as u32 + FIRST_BLOCK_BITS))
                .map(|_| OnceCell::new())
                .collect()
        });
        entries[position]
            .set(UsedClass {
                record,
                superclass,
                supertypes: OnceCell::new(),
            })
            .expect("each index is used once");
        Ok(id)
    }

    fn get(&self, id: LibraryClassId) -> &UsedClass {
        let (block, position) = locate(id.index());
        self.blocks[block]
            .get()
            .and_then(|entries| entries[position].get())
            .expect("the identifier is from this table")
    }

    pub(crate) fn record(&self, id: LibraryClassId) -> &ClassFileRecord {
        &self.get(id).record
    }

    /// The superclass, or `None` if it is `Object`.
    pub(crate) fn superclass(&self, id: LibraryClassId) -> Option<LibraryClassId> {
        self.get(id).superclass
    }

    /// The class itself and then each of its supertypes once, without `Object`.
    pub(crate) fn supertypes(&self, id: LibraryClassId) -> Result<&[Supertype], LibraryError> {
        let class = self.get(id);
        if let Some(known) = class.supertypes.get() {
            return Ok(known);
        }
        let found = supertypes(self.library, &class.record)?;
        Ok(class.supertypes.get_or_init(|| found))
    }

    /// A class that a class file names, so that its absence is a failure.
    pub(crate) fn require(&self, name: &str) -> Result<LibraryClassId, LibraryError> {
        self.find(name)?
            .ok_or_else(|| self.library.missing_class(name))
    }

    /// The entries for the used classes that are nested and for those that enclose
    /// them, each once and after its enclosing one.
    pub(crate) fn nested_classes(&self) -> Vec<&InnerClassRecord> {
        let mut found: Vec<&InnerClassRecord> = Vec::new();
        for index in 0..self.len.get() {
            let record = self.record(LibraryClassId(index.to_ne_bytes()));
            let mut chain = Vec::new();
            let mut next = record.own_inner_class();
            while let Some(entry) = next {
                let is_known = |it: &&InnerClassRecord| it.class == entry.class;
                if found.iter().any(is_known) || chain.iter().any(is_known) {
                    break;
                }
                chain.push(entry);
                let outer = entry.outer.as_ref();
                next = outer.and_then(|outer| {
                    let mut entries = record.inner_classes.iter();
                    entries.find(|it| it.class == *outer)
                });
            }
            found.extend(chain.into_iter().rev());
        }
        found
    }

    pub(crate) fn library(&self) -> &'l Library {
        self.library
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_library::standard;

    #[test]
    fn a_full_table_is_a_library_failure() {
        let classes = UsedClasses::new(standard());
        classes.len.set(u16::MAX - 1);
        let last = classes.find("java/lang/Math").unwrap().unwrap();
        assert_eq!(classes.record(last).name, "java/lang/Math");
        let error = classes.find("java/lang/Throwable").unwrap_err();
        assert_eq!(error.reason, "the program uses too many classes");
        assert_eq!(classes.find("java/lang/Math"), Ok(Some(last)));
    }
}
