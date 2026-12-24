//! The superclasses of the anonymous classes in `e.new In() { }` (JLS 25 §15.9.1).
//!
//! The type of `e` decides which class `In` is, so only the analysis of the code around the
//! expression finds it. The supertypes and members of all classes are known before that analysis
//! begins. So the program is analyzed again when it has found some of these superclasses, and the
//! classes for which none is known take no part until then.

use crate::ast::Class;

/// What is known at the beginning of a pass. Classes are given by their position in the program.
pub(super) struct QualifiedSuperclasses {
    superclasses: Vec<Option<usize>>,
    /// Whether the superclass of the class, or of one around it, is not known.
    left_out: Vec<bool>,
}

/// What a pass finds.
#[derive(Default)]
pub(super) struct FoundSuperclasses {
    /// The number of expressions with a class whose superclass was not known.
    unknown: usize,
    /// Classes with their superclasses.
    found: Vec<(usize, usize)>,
}

impl QualifiedSuperclasses {
    pub(super) fn unknown(classes: &[Class]) -> Self {
        let superclasses = vec![None; classes.len()];
        Self::new(classes, superclasses)
    }

    fn new(classes: &[Class], superclasses: Vec<Option<usize>>) -> Self {
        let mut left_out = Vec::with_capacity(classes.len());
        for (class, superclass) in classes.iter().zip(&superclasses) {
            let is_unknown = class.has_qualifier && superclass.is_none();
            // The class around it is before it.
            left_out.push(is_unknown || class.outer.is_some_and(|outer| left_out[outer]));
        }
        Self {
            superclasses,
            left_out,
        }
    }

    /// What is known after a pass over `classes` that was not complete.
    pub(super) fn with(self, classes: &[Class], pass: FoundSuperclasses) -> Self {
        assert!(!pass.found.is_empty(), "each pass finds a superclass");
        let mut superclasses = self.superclasses;
        for (class, superclass) in pass.found {
            superclasses[class] = Some(superclass);
        }
        Self::new(classes, superclasses)
    }

    /// The superclass of the class at `position`, if a qualifier decides it.
    pub(super) fn superclass(&self, position: usize) -> Option<usize> {
        self.superclasses[position]
    }

    /// Whether the class at `position` takes no part in the pass.
    pub(super) fn leaves_out(&self, position: usize) -> bool {
        self.left_out[position]
    }
}

impl FoundSuperclasses {
    pub(super) fn is_complete(&self) -> bool {
        self.unknown == 0
    }

    pub(super) fn unknown_count(&self) -> usize {
        self.unknown
    }

    /// Record that the class at `position` extends the one at `superclass`. `unknown_before` is
    /// the number of unknown classes before the qualifier. If the qualifier contains one, its
    /// type is not certain, and only the next pass can find the superclass.
    pub(super) fn add(&mut self, position: usize, superclass: usize, unknown_before: usize) {
        if self.unknown == unknown_before {
            self.found.push((position, superclass));
        }
        self.unknown += 1;
    }
}
