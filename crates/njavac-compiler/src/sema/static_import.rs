//! The static members that a source unit imports (JLS 25 §7.5.3, §7.5.4).

use super::library_member::{usable_fields, usable_methods};
use super::scope::Scope;
use super::{ClassMembers, FieldId, FieldInfo};
use crate::ast::{Class, ClassId, ClassMember, ClassType, Name, Visibility};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::{FieldRecord, JAVA_LANG_STRING, LibraryClassId, LibraryError};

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

pub(super) enum ImportedField<'a> {
    /// A field of a source class, which is imported as a member of `owner`.
    Source { id: FieldId, owner: ClassId },
    /// A field that the class file of `owner` or of one of its supertypes declares.
    Library {
        owner: ClassType,
        record: &'a FieldRecord,
    },
}

impl ImportedField<'_> {
    /// Each class file has one record.
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (ImportedField::Source { id, .. }, ImportedField::Source { id: other, .. }) => {
                id == other
            }
            (
                ImportedField::Library { record, .. },
                ImportedField::Library { record: other, .. },
            ) => std::ptr::eq(*record, *other),
            _ => false,
        }
    }
}

impl<'a> Scope<'a> {
    /// The class file of a class whose members are selected. `Object`, which has no
    /// accessible static member, gives none.
    pub(super) fn library_class(
        self,
        class: ClassType,
    ) -> Result<Option<LibraryClassId>, LibraryError> {
        match class {
            ClassType::Library(id) => Ok(Some(id)),
            ClassType::String => self.classes.library().require(JAVA_LANG_STRING).map(Some),
            _ => Ok(None),
        }
    }

    /// Whether the unit can import a member of the source class `owner`. A `private`
    /// one is accessible in its class only, which has it in scope without an import.
    pub(super) fn can_import(self, owner: ClassId, visibility: Visibility) -> bool {
        match visibility {
            Visibility::Public => true,
            Visibility::Protected | Visibility::PackagePrivate => {
                self.classes.package(owner) == self.unit.package()
            }
            Visibility::Private => false,
        }
    }

    /// Whether `class` has a static field or method `name` that the unit can import.
    pub(super) fn has_static_member(
        self,
        class: ClassType,
        name: &str,
        program_classes: &[Class],
    ) -> Result<bool, LibraryError> {
        if let ClassType::Source(id) = class {
            let mut members = program_classes[id.index()].members.iter();
            return Ok(members.any(|member| match member {
                ClassMember::Field(field) => {
                    field.modifiers.is_static()
                        && self.can_import(id, field.modifiers.visibility())
                        && field.declarators.iter().any(|it| it.name.text == name)
                }
                ClassMember::Method(method) => {
                    method.modifiers.is_static()
                        && self.can_import(id, method.modifiers.visibility())
                        && method.name.text == name
                }
                _ => false,
            }));
        }
        let Some(id) = self.library_class(class)? else {
            return Ok(false);
        };
        let from = self.unit.package();
        let fields = usable_fields(self.classes, id, name, from)?;
        let types = self.classes.supertypes(id)?;
        Ok(fields.into_iter().any(FieldRecord::is_static)
            || usable_methods(types, name, from).any(|it| it.method.is_static()))
    }

    /// The field that an import gives the simple name `name`. One by name shadows those
    /// on demand (JLS 25 §6.4.1).
    pub(super) fn imported_field(
        self,
        all_members: &[ClassMembers<'_>],
        fields: &[FieldInfo],
        name: &Name,
    ) -> SemaResult<Option<ImportedField<'a>>> {
        for is_by_name in [true, false] {
            let mut found: Option<ImportedField<'a>> = None;
            for import in self.unit.static_imports(&name.text, is_by_name) {
                for field in self.static_fields(import.class, &name.text, all_members, fields)? {
                    if found.as_ref().is_some_and(|found| !found.is_same(&field)) {
                        return Err(Diagnostic::semantic(
                            name.span,
                            format!("reference to `{}` is ambiguous", name.text),
                        )
                        .into());
                    }
                    found = found.or(Some(field));
                }
            }
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    fn static_fields(
        self,
        owner: ClassType,
        name: &str,
        all_members: &[ClassMembers<'_>],
        fields: &[FieldInfo],
    ) -> Result<Vec<ImportedField<'a>>, LibraryError> {
        if let ClassType::Source(id) = owner {
            let field = all_members[id.index()].field_by_name.get(name).copied();
            let field = field.filter(|field| {
                let info = &fields[field.index()];
                info.is_static && self.can_import(id, info.visibility)
            });
            let field = field.map(|field| ImportedField::Source {
                id: field,
                owner: id,
            });
            return Ok(field.into_iter().collect());
        }
        let Some(class) = self.library_class(owner)? else {
            return Ok(Vec::new());
        };
        let fields = usable_fields(self.classes, class, name, self.unit.package())?;
        Ok(fields
            .into_iter()
            .filter(|record| record.is_static())
            .map(|record| ImportedField::Library { owner, record })
            .collect())
    }
}
