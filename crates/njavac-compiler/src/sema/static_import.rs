//! The static members that a source unit imports (JLS 25 §7.5.3, §7.5.4).

use super::member::{FoundField, Members};
use super::scope::Scope;
use crate::ast::Name;
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::Access;
use crate::source_type::{ClassType, ClassUse};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct StaticImport {
    pub(super) class: ClassType,
    /// Nothing for an import on demand.
    pub(super) member: Option<String>,
}

impl StaticImport {
    /// Whether this import is one by name for `name`, or one on demand.
    pub(super) fn is_for(&self, name: &str, is_by_name: bool) -> bool {
        match &self.member {
            Some(member) => is_by_name && member == name,
            None => !is_by_name,
        }
    }
}

/// A static field that is imported as a member of `owner`.
#[derive(Clone, Copy)]
pub(super) struct ImportedField<'a> {
    pub(super) owner: ClassType,
    pub(super) field: FoundField<'a>,
}

impl<'a> Members<'a> {
    /// The field that an import of the unit of `scope` gives the simple name `name`. One
    /// by name shadows those on demand (JLS 25 §6.4.1).
    pub(super) fn imported_field(
        self,
        scope: Scope<'_>,
        name: &Name,
    ) -> SemaResult<Option<ImportedField<'a>>> {
        let access = Access::outside(scope.unit.package());
        for is_by_name in [true, false] {
            let mut found: Option<ImportedField<'a>> = None;
            for import in scope.unit.static_imports(&name.text, is_by_name) {
                let owner = import.class;
                let fields = self
                    .find_fields(ClassUse::erased(owner), &name.text, access)?
                    .usable;
                for field in fields.into_iter().filter(|it| it.is_static()) {
                    if found.is_some_and(|found| found.field.place() != field.place()) {
                        return Err(Diagnostic::semantic(
                            name.span,
                            format!("reference to `{}` is ambiguous", name.text),
                        )
                        .into());
                    }
                    found = found.or(Some(ImportedField { owner, field }));
                }
            }
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }
}
