//! The classes of the library that one compilation uses.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use super::{ClassFileRecord, Hierarchy, InnerClassRecord, Library, LibraryError, SourceClasses};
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
    hierarchy: OnceCell<Hierarchy>,
}

const FIRST_BLOCK_BITS: u32 = 3;
/// Blocks of 8, 16, 32, and so on hold every index of 16 bits.
const BLOCK_COUNT: usize = (u16::BITS - FIRST_BLOCK_BITS + 1) as usize;

/// The classes in the order of their first use. An entry never moves, so that names
/// can be borrowed while more classes are added. The types that intersection types induce are also
/// here, but no name finds them.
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
    pub(crate) fn find(&self, name: &str) -> Result<Option<LibraryClassId>, LibraryError> {
        if let Some(&id) = self.by_name.borrow().get(name) {
            return Ok(Some(id));
        }
        let record = self.library.find(name)?;
        record
            .map(|record| {
                let name = record.name.clone();
                let id = self.add(record, OnceCell::new())?;
                self.by_name.borrow_mut().insert(name, id);
                Ok(id)
            })
            .transpose()
    }

    /// Add a class that no name finds, with its hierarchy.
    pub(crate) fn add_unnamed(
        &self,
        record: Arc<ClassFileRecord>,
        hierarchy: Hierarchy,
    ) -> Result<LibraryClassId, LibraryError> {
        self.add(record, OnceCell::from(hierarchy))
    }

    /// The class with the binary name `name` if it is on the class path.
    pub(crate) fn find_on_class_path(
        &self,
        name: &str,
    ) -> Result<Option<LibraryClassId>, LibraryError> {
        if !self.library.is_on_class_path(name)? {
            return Ok(None);
        }
        self.find(name)
    }

    fn add(
        &self,
        record: Arc<ClassFileRecord>,
        hierarchy: OnceCell<Hierarchy>,
    ) -> Result<LibraryClassId, LibraryError> {
        let index = self.len.get();
        let Some(next) = index.checked_add(1) else {
            return Err(self
                .library
                .error("the program uses too many classes".to_owned()));
        };
        self.len.set(next);
        let id = LibraryClassId(index.to_ne_bytes());
        let (block, position) = locate(id.index());
        let entries = self.blocks[block].get_or_init(|| {
            (0..1usize << (block as u32 + FIRST_BLOCK_BITS))
                .map(|_| OnceCell::new())
                .collect()
        });
        entries[position]
            .set(UsedClass { record, hierarchy })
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

    /// The class with its supertypes, and what was looked up in them.
    pub(crate) fn hierarchy(
        &self,
        id: LibraryClassId,
        source: SourceClasses<'_>,
    ) -> Result<&Hierarchy, LibraryError> {
        let class = self.get(id);
        if let Some(known) = class.hierarchy.get() {
            return Ok(known);
        }
        let found = self.library.supertypes(&class.record, source)?;
        Ok(class.hierarchy.get_or_init(|| Hierarchy::new(found)))
    }

    /// Forget the hierarchies that were found, which hold records of source classes.
    pub(crate) fn clear_hierarchies(&mut self) {
        let blocks = self.blocks.iter_mut().filter_map(OnceCell::get_mut);
        for class in blocks.flatten().filter_map(OnceCell::get_mut) {
            class.hierarchy.take();
        }
    }

    /// A class that a class file names, so that its absence is a failure.
    pub(crate) fn require(&self, name: &str) -> Result<LibraryClassId, LibraryError> {
        self.find(name)?
            .ok_or_else(|| self.library.missing_class(name))
    }

    /// The entries for the used classes that are nested and for those that enclose
    /// them, each once, after its enclosing one, and in an order that depends only on
    /// their names.
    pub(crate) fn nested_classes(&self) -> Vec<&InnerClassRecord> {
        // Each key has the names of the enclosing classes and then that of the class.
        let mut found: BTreeMap<Vec<&str>, &InnerClassRecord> = BTreeMap::new();
        for index in 0..self.len.get() {
            let record = self.record(LibraryClassId(index.to_ne_bytes()));
            let mut chain: Vec<&InnerClassRecord> = Vec::new();
            let mut next = record.own_inner_class();
            while let Some(entry) =
                next.filter(|it| chain.iter().all(|known| known.class != it.class))
            {
                chain.push(entry);
                let outer = entry.outer.as_ref();
                next = outer.and_then(|outer| {
                    let mut entries = record.inner_classes.iter();
                    entries.find(|it| it.class == *outer)
                });
            }
            chain.reverse();
            let names: Vec<&str> = chain.iter().map(|it| it.class.as_str()).collect();
            for (position, entry) in chain.into_iter().enumerate() {
                found.entry(names[..=position].to_vec()).or_insert(entry);
            }
        }
        // Damaged class files can place one class in two others.
        let mut known = HashSet::new();
        let entries = found.into_values();
        entries.filter(|it| known.insert(&it.class)).collect()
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
