//! The classes of the library that one compilation uses.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use super::{ClassFileRecord, Hierarchy, InnerClassRecord, Library, LibraryError, SourceClasses};
use crate::source_type::{Blocks, LibraryClassId, TypeTable};

#[derive(Debug)]
struct UsedClass {
    record: Arc<ClassFileRecord>,
    hierarchy: OnceCell<Hierarchy>,
}

/// The classes that were read, by the identifiers that a [`TypeTable`] issues. The table can also
/// have names of classes that were not read. The classes that intersection types induce are here,
/// too, but no name finds them.
#[derive(Debug)]
pub(crate) struct UsedClasses<'l> {
    library: &'l Library,
    classes: Blocks<UsedClass>,
    /// The classes in the order in which they were read.
    order: RefCell<Vec<LibraryClassId>>,
}

impl<'l> UsedClasses<'l> {
    pub(crate) fn new(library: &'l Library) -> Self {
        Self {
            library,
            classes: Blocks::default(),
            order: RefCell::default(),
        }
    }

    /// The class with the binary name `name`, or `None` if the library has none. Only one that the
    /// library has gets an identifier.
    pub(crate) fn find(
        &self,
        types: &TypeTable,
        name: &str,
    ) -> Result<Option<LibraryClassId>, LibraryError> {
        // A class can have a name in the table before it is read.
        if let Some(id) = types.known_library_class(name)
            && self.classes.get(id.index()).is_some()
        {
            return Ok(Some(id));
        }
        let Some(record) = self.library.find(name)? else {
            return Ok(None);
        };
        let id = types.library_class(&record.name);
        self.add(id, record, OnceCell::new()).map(Some)
    }

    /// Add the class `id`, which no name finds, with its hierarchy.
    pub(crate) fn add_unnamed(
        &self,
        id: LibraryClassId,
        record: Arc<ClassFileRecord>,
        hierarchy: Hierarchy,
    ) -> Result<(), LibraryError> {
        self.add(id, record, OnceCell::from(hierarchy))?;
        Ok(())
    }

    /// The class with the binary name `name` if it is on the class path.
    pub(crate) fn find_on_class_path(
        &self,
        types: &TypeTable,
        name: &str,
    ) -> Result<Option<LibraryClassId>, LibraryError> {
        if !self.library.is_on_class_path(name)? {
            return Ok(None);
        }
        self.find(types, name)
    }

    /// Add a class with the identifier `id`, if it has a place.
    fn add(
        &self,
        id: LibraryClassId,
        record: Arc<ClassFileRecord>,
        hierarchy: OnceCell<Hierarchy>,
    ) -> Result<LibraryClassId, LibraryError> {
        if id == LibraryClassId::WITHOUT_PLACE {
            return Err(self.library.too_many_classes());
        }
        self.classes
            .set(id.index(), UsedClass { record, hierarchy });
        self.order.borrow_mut().push(id);
        Ok(id)
    }

    fn get(&self, id: LibraryClassId) -> &UsedClass {
        let class = self.classes.get(id.index());
        class.expect("the analysis has read the class")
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
        for class in self.classes.iter_mut() {
            class.hierarchy.take();
        }
    }

    /// A class that a class file names, so that its absence is a failure.
    pub(crate) fn require(
        &self,
        types: &TypeTable,
        name: &str,
    ) -> Result<LibraryClassId, LibraryError> {
        self.find(types, name)?
            .ok_or_else(|| self.library.missing_class(name))
    }

    /// Read the class `id`, which a class file names, unless it was read before. Its absence is a
    /// failure.
    pub(crate) fn read(&self, types: &TypeTable, id: LibraryClassId) -> Result<(), LibraryError> {
        if id == LibraryClassId::WITHOUT_PLACE {
            return Err(self.library.too_many_classes());
        }
        if self.classes.get(id.index()).is_none() {
            self.require(types, types.library_class_name(id))?;
        }
        Ok(())
    }

    /// The entries for the used classes that are nested and for those that enclose
    /// them, each once, after its enclosing one, and in an order that depends only on
    /// their names.
    pub(crate) fn nested_classes(&self) -> Vec<&InnerClassRecord> {
        // Each key has the names of the enclosing classes and then that of the class.
        let mut found: BTreeMap<Vec<&str>, &InnerClassRecord> = BTreeMap::new();
        for &id in &*self.order.borrow() {
            let record = self.record(id);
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
    use crate::test_library::{ClassSpec, PUBLIC, STATIC, library_of, standard};

    #[test]
    fn a_full_table_is_a_library_failure() {
        let (classes, types) = (UsedClasses::new(standard()), TypeTable::default());
        for _ in 1..u16::MAX {
            types.add_unnamed_class("A");
        }
        assert_eq!(classes.find(&types, "java/lang/Missing"), Ok(None));
        let last = classes.find(&types, "java/lang/Math").unwrap().unwrap();
        assert_eq!(classes.record(last).name, "java/lang/Math");
        assert_eq!(types.library_class_name(last), "java/lang/Math");
        let error = classes.find(&types, "java/lang/Throwable").unwrap_err();
        assert_eq!(error.reason, "the program uses too many classes");
        assert_eq!(classes.find(&types, "java/lang/Math"), Ok(Some(last)));
    }

    #[test]
    fn the_class_that_was_read_first_describes_a_nested_class() {
        let nested = |flags: u16, name: &str| {
            let binary = format!("p/A$N${name}");
            ClassSpec::new(PUBLIC, &binary)
                .inner(flags, "p/A$N", Some("p/A"), Some("N"))
                .inner(PUBLIC | STATIC, &binary, Some("p/A$N"), Some(name))
        };
        // The class files are of different versions of `p.A.N`.
        let specs = [nested(PUBLIC, "One"), nested(PUBLIC | STATIC, "Two")];
        let library = library_of(&specs);
        for (first, second, flags) in [
            ("p/A$N$One", "p/A$N$Two", PUBLIC),
            ("p/A$N$Two", "p/A$N$One", PUBLIC | STATIC),
        ] {
            let (classes, types) = (UsedClasses::new(&library), TypeTable::default());
            let named = types.library_class(second);
            let read = classes.find(&types, first).unwrap().unwrap();
            assert_eq!(classes.find(&types, second), Ok(Some(named)));
            assert!(named.index() < read.index());
            let entries = classes.nested_classes();
            let entry = entries.iter().find(|it| it.class == "p/A$N").unwrap();
            assert_eq!(entry.flags, flags, "{first}");
        }
    }
}
