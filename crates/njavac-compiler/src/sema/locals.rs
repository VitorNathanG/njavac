//! The parameters and local variables of a program.

use std::ops::{Index, IndexMut};

use super::constants::CompileConstant;
use super::exceptions::HandlerId;
use super::{Finality, MethodInfo};
use crate::source_type::{ClassId, SourceType};
use crate::types::Type;

/// Identity of a parameter or local variable of the program. The variables of one body, and those
/// that one class captures, have the order of their declarations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct LocalId(u32);

/// Semantic information recorded for one parameter or local declaration.
pub(crate) struct LocalInfo {
    pub(super) name: String,
    /// The erasure of the declared type.
    pub(crate) ty: Type,
    pub(super) source_type: SourceType,
    pub(super) finality: Finality,
    pub(super) constant: Option<CompileConstant>,
    /// The class in whose member it is declared.
    pub(super) class: ClassId,
    /// The clause of an exception parameter.
    pub(super) handler: Option<HandlerId>,
    /// The number of the locals before it in its body.
    pub(super) position: usize,
}

/// The parameters and local variables of all bodies.
#[derive(Default)]
pub(crate) struct Locals(Vec<LocalInfo>);

impl Locals {
    pub(super) fn add(&mut self, local: LocalInfo) -> LocalId {
        let index = u32::try_from(self.0.len());
        self.0.push(local);
        LocalId(index.expect("a program has fewer locals"))
    }

    /// The number of the locals before `local` in `body`. None if another body, around that of a
    /// local or anonymous class, declares it.
    pub(crate) fn position(&self, local: LocalId, body: &MethodInfo) -> Option<usize> {
        let position = self[local].position;
        (body.locals.get(position) == Some(&local)).then_some(position)
    }
}

impl Index<LocalId> for Locals {
    type Output = LocalInfo;

    fn index(&self, local: LocalId) -> &LocalInfo {
        &self.0[local.0 as usize]
    }
}

impl IndexMut<LocalId> for Locals {
    fn index_mut(&mut self, local: LocalId) -> &mut LocalInfo {
        &mut self.0[local.0 as usize]
    }
}
