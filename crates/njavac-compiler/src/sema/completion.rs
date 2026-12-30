//! The members and scopes of the source classes.
//!
//! The superclass of the class in `e.new In() { }` is a member of the type of `e` (JLS 25
//! §15.9.1), which only the analysis of the code around the expression gives. This class and those
//! in its body are a group, except the groups further inside. The classes in no group are completed
//! together before any body is analyzed, and each group where its expression is analyzed.

use std::cell::OnceCell;
use std::ops::Range;

use super::member::Members;
use super::overriding::{self, Bridge};
use super::scope::{Scope, UnitScope};
use super::{ClassMembers, collect_class_headers, record_members};
use crate::ast::Class;
use crate::diagnostic::{CompileError, SemaError};
use crate::library::{Body, LibraryError};
use crate::source_type::{ClassId, ClassType};
use crate::types::ClassTable;

/// The classes that are completed together: those at `positions` of the program that are in `group`,
/// or in none.
pub(super) struct Completion {
    pub(super) positions: Range<usize>,
    pub(super) group: Option<Group>,
}

/// The group of an anonymous class, with the superclass that the qualifier gives this class.
#[derive(Clone, Copy)]
pub(super) struct Group {
    pub(super) class: ClassId,
    pub(super) superclass: ClassType,
}

impl Completion {
    /// The classes in no group. The program has `count` classes.
    pub(super) fn early(count: usize) -> Self {
        Self {
            positions: 0..count,
            group: None,
        }
    }

    pub(super) fn of_group(classes: &ClassTable<'_>, group: Group) -> Self {
        let start = group.class.index();
        Self {
            positions: start..start + 1 + classes.classes_inside(group.class).count(),
            group: Some(group),
        }
    }

    pub(super) fn contains(&self, classes: &ClassTable<'_>, class: ClassId) -> bool {
        classes.group(class) == self.group.map(|it| it.class)
    }

    pub(super) fn classes(&self, classes: &ClassTable<'_>) -> impl Iterator<Item = ClassId> {
        let positions = self.positions.clone();
        let all = positions.map(|position| classes.at(position));
        all.filter(|&it| self.contains(classes, it))
    }

    /// For each position, the body of the class and those that contain it, or nothing if the class
    /// is not one of these.
    pub(super) fn bodies<'a>(
        &self,
        classes: &'a ClassTable<'_>,
    ) -> Result<Vec<Vec<Body<'a>>>, LibraryError> {
        let bodies = self.positions.clone().map(|position| {
            let class = classes.at(position);
            if self.contains(classes, class) {
                classes.bodies(class)
            } else {
                Ok(Vec::new())
            }
        });
        bodies.collect()
    }
}

/// The bodies around the code in the classes that were completed together with the analyzed one.
#[derive(Clone, Copy)]
pub(super) struct Bodies<'a> {
    /// The position in the program of the first class of `lists`.
    pub(super) start: usize,
    pub(super) lists: &'a [Vec<Body<'a>>],
}

impl<'a> Bodies<'a> {
    fn of(self, class: ClassId) -> &'a [Body<'a>] {
        let list = &self.lists[class.index() - self.start];
        assert!(!list.is_empty(), "the class is completed with others");
        list
    }
}

/// The source classes, with what is known of them where code is analyzed.
#[derive(Clone, Copy)]
pub(super) struct Sources<'a> {
    pub(super) declarations: &'a [Class],
    pub(super) units: &'a [UnitScope],
    pub(super) members: Members<'a>,
    pub(super) bodies: Bodies<'a>,
}

impl<'a> Sources<'a> {
    /// The scope of the body of `class`.
    pub(super) fn scope(self, class: ClassId) -> Scope<'a> {
        let unit = &self.units[self.declarations[class.index()].unit];
        Scope::body(self.members.classes, unit, class, self.bodies.of(class))
    }

    /// Find the members of the classes of `completion`, whose supertypes are known.
    pub(super) fn collect_members(self, completion: &Completion) -> Result<(), CompileError> {
        let Members {
            classes,
            declared,
            fields,
        } = self.members;
        for class in completion.classes(classes) {
            let declaration = &self.declarations[class.index()];
            let members = collect_class_headers(declaration, self.scope(class), fields);
            let members = members.map_err(|error| error.in_unit(declaration.unit))?;
            record_members(classes, &members, fields);
            let is_new = declared[class.index()].set(members).is_ok();
            assert!(is_new, "each class is completed once");
        }
        Ok(())
    }

    /// Check the methods of the classes of `completion` against those of their supertypes, and find
    /// their bridges.
    pub(super) fn check_overriding(
        self,
        completion: &Completion,
        bridges: &mut [Option<Vec<Bridge>>],
    ) -> Result<(), CompileError> {
        let classes = self.members.classes;
        for own in completion.classes(classes) {
            // The check of a class needs the bridges of its supertypes, which come after it.
            for ty in classes.supertypes(ClassType::Source(own))?.iter().rev() {
                if let Some(id) = ty.record.source_class()
                    && bridges[id.index()].is_none()
                {
                    let declaration = &self.declarations[id.index()];
                    let checked = overriding::check_methods(declaration, id, self.members);
                    let checked = checked.map_err(|error| error.in_unit(declaration.unit))?;
                    bridges[id.index()] = Some(checked);
                }
            }
        }
        Ok(())
    }
}

/// Places for the members of `count` classes.
pub(super) fn member_places(count: usize) -> Vec<OnceCell<ClassMembers>> {
    std::iter::repeat_with(OnceCell::new).take(count).collect()
}

/// The error of a group, all of which is in the unit of its expression.
pub(super) fn error_in_group(error: CompileError) -> SemaError {
    match error {
        CompileError::Source(error) => error.diagnostic.into(),
        CompileError::Library(error) => error.into(),
    }
}
