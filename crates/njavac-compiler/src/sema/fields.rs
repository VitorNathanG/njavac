//! The declared fields of all source classes.

use std::cell::OnceCell;
use std::ops::{Index, Range};

use super::{FieldId, FieldInfo};
use crate::ast::{Class, ClassMember};
use crate::source_type::ClassId;

/// The fields of the program by their identifiers. Those of a class are together, and the classes
/// follow each other as in the program. The place of a field exists before its type is known.
#[derive(Default)]
pub(crate) struct Fields {
    places: Vec<OnceCell<FieldInfo>>,
    /// The position of the first field of each class.
    starts: Vec<usize>,
}

impl Fields {
    pub(super) fn of_classes(classes: &[Class]) -> Self {
        let mut starts = Vec::with_capacity(classes.len());
        let mut count = 0;
        for class in classes {
            starts.push(count);
            for member in &class.members {
                if let ClassMember::Field(field) = member {
                    count += field.declarators.len();
                }
            }
        }
        let mut places = Vec::new();
        places.resize_with(count, OnceCell::new);
        Self { places, starts }
    }

    /// The position of the first field of `class`.
    pub(super) fn start(&self, class: ClassId) -> usize {
        self.starts[class.index()]
    }

    pub(super) fn set(&self, field: FieldInfo) {
        let place = &self.places[field.id.index()];
        assert!(place.set(field).is_ok(), "each field is declared once");
    }

    /// The fields at `positions`.
    pub(super) fn at(
        &self,
        positions: Range<usize>,
    ) -> impl ExactSizeIterator<Item = &FieldInfo> + Clone {
        self.places[positions].iter().map(known)
    }
}

impl Index<FieldId> for Fields {
    type Output = FieldInfo;

    fn index(&self, id: FieldId) -> &FieldInfo {
        known(&self.places[id.index()])
    }
}

fn known(place: &OnceCell<FieldInfo>) -> &FieldInfo {
    place.get().expect("the fields of the class are known")
}
