//! The fields and methods that classes have, declared or inherited (JLS 25 §8.2).

use super::capture::{Environment, VisibleVariable};
use super::library_member::redeclares_object_method;
use super::scope::Scope;
use super::{ClassMembers, ClassUse, FieldId, FieldInfo, MethodHeader, TypeArguments};
use crate::ast::{ClassId, ClassTable, ClassType, Name};
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::library::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_STATIC, Access, ClassFileRecord, FieldRecord, LibraryError,
    MethodRecord, Origin, Supertype, View, is_inherited,
};
use crate::span::Span;

/// The classes of a program and the members that the source declares.
#[derive(Clone, Copy)]
pub(super) struct Members<'a> {
    pub(super) classes: &'a ClassTable<'a>,
    pub(super) declared: &'a [ClassMembers<'a>],
    /// The fields of all source classes.
    pub(super) fields: &'a [FieldInfo],
}

/// The declaration of a field.
#[derive(Clone, Copy)]
pub(super) enum FoundField<'a> {
    Source(FieldId),
    Library {
        field: &'a FieldRecord,
        /// Whether it has an erased type, as a member of a raw type (JLS 25 §4.8).
        is_erased: bool,
    },
}

impl FoundField<'_> {
    /// Each class file has one record.
    pub(super) fn is_same(self, other: Self) -> bool {
        match (self, other) {
            (FoundField::Source(id), FoundField::Source(other)) => id == other,
            (FoundField::Library { field, .. }, FoundField::Library { field: other, .. }) => {
                std::ptr::eq(field, other)
            }
            _ => false,
        }
    }
}

/// What a simple name denotes that is a variable of a class or of code around one.
#[derive(Clone, Copy)]
pub(super) enum NamedVariable<'a> {
    /// A field as a member of the class.
    Field(ClassId, FoundField<'a>),
    /// A local variable that is in scope at the declaration of the local class.
    Outer(ClassId, VisibleVariable),
}

/// The declaration of a method or constructor.
#[derive(Clone, Copy)]
pub(super) enum FoundMethod<'a> {
    Source(&'a MethodHeader),
    Library {
        method: &'a MethodRecord,
        /// Whether it has erased types and no type parameters, as a member of a raw type
        /// (JLS 25 §4.8).
        is_erased: bool,
    },
}

impl FoundMethod<'_> {
    pub(super) fn is_static(self) -> bool {
        self.flags() & ACC_STATIC != 0
    }

    fn flags(self) -> u16 {
        match self {
            FoundMethod::Source(header) => header.flags(),
            FoundMethod::Library { method, .. } => method.flags,
        }
    }

    pub(super) fn parameter_count(self) -> usize {
        match self {
            FoundMethod::Source(header) => header.params.len(),
            FoundMethod::Library { method, .. } => method.signature.parameters.len(),
        }
    }

    pub(super) fn accepts(self, argument_count: usize) -> bool {
        match self {
            FoundMethod::Source(header) => header.is_potentially_applicable(argument_count),
            FoundMethod::Library { method, .. } => method.is_potentially_applicable(argument_count),
        }
    }
}

/// The members with one name that a class has and that some code can use.
pub(super) struct Found<T> {
    pub(super) usable: Vec<T>,
    /// If there is none, a member that the code cannot use.
    pub(super) denied: Option<Denied>,
    /// Whether the class has members with the name, but it cannot be decided which ones.
    pub(super) is_undecided: bool,
}

impl<T> Found<T> {
    pub(super) fn nothing() -> Self {
        Self {
            usable: Vec::new(),
            denied: None,
            is_undecided: false,
        }
    }

    /// Add a member that `class` declares.
    pub(super) fn add(
        &mut self,
        class: &ClassFileRecord,
        flags: u16,
        member: T,
        access: Access<'_>,
    ) {
        if access.permits(class, flags) {
            self.usable.push(member);
            self.denied = None;
        } else if self.usable.is_empty() {
            self.denied.get_or_insert_with(|| Denied {
                access: access_name(flags),
                class: class.source_name(),
            });
        }
    }
}

/// The refusal of the methods `name` of a class of which it cannot be decided which ones it has.
pub(super) fn undecided_methods(name: &str, span: Span) -> SemaError {
    let message = format!(
        "class files that leave open which methods `{name}` a class inherits are unsupported"
    );
    Diagnostic::unsupported_semantic(span, message).into()
}

/// The access of a member that keeps code from using it, and the class that declares it.
pub(super) struct Denied {
    pub(super) access: &'static str,
    pub(super) class: String,
}

fn access_name(flags: u16) -> &'static str {
    if flags & ACC_PRIVATE != 0 {
        "private"
    } else if flags & ACC_PROTECTED != 0 {
        "protected"
    } else {
        "package"
    }
}

/// The positions of the types that declare the fields `name` of the class at the start of
/// `types`, and those of the fields in them. A field of a class hides those of its
/// supertypes, also if it is not usable (JLS 25 §8.3).
fn recorded_fields(types: &[Supertype], name: &str) -> impl Iterator<Item = (usize, usize)> {
    let owners = Supertype::declaring(types, |it| it.fields.iter().any(|it| it.name == name));
    owners.into_iter().flat_map(move |owner| {
        let fields = types[owner].record.fields.iter().enumerate();
        let fields = fields.filter(move |(_, it)| it.name == name);
        fields.map(move |(position, _)| (owner, position))
    })
}

/// Whether a class with member classes has a field `name` that code with `access` can use.
pub(super) fn has_recorded_field(
    classes: &ClassTable<'_>,
    class: ClassType,
    name: &str,
    access: Access<'_>,
) -> Result<bool, LibraryError> {
    let types = match class {
        ClassType::Source(class)
            if !classes.has_supertypes(class) && !classes.has_member_classes(class) =>
        {
            return Ok(false);
        }
        _ => classes.supertypes(class)?,
    };
    Ok(recorded_fields(types, name).any(|(owner, position)| {
        let class = &types[owner].record;
        let flags = class.fields[position].flags;
        is_inherited(types, owner, flags) && access.permits(class, flags)
    }))
}

impl<'a> Members<'a> {
    pub(super) fn of(self, class: ClassId) -> &'a ClassMembers<'a> {
        &self.declared[class.index()]
    }

    /// The source class that `record` describes, or nothing for one of the library.
    pub(super) fn source_class(self, record: &ClassFileRecord) -> Option<ClassId> {
        let is_source = record.origin == Origin::Source;
        is_source.then(|| {
            self.classes
                .find(&record.name)
                .expect("the class is declared")
        })
    }

    /// Whether a type of `class` sees the one at `position` of its hierarchy raw.
    fn sees_raw(self, class: ClassUse, position: usize) -> Result<bool, LibraryError> {
        // A class without type parameters is not raw itself, also if a supertype is missing.
        let record = self.classes.record(class.class)?;
        if position == 0 && record.is_some_and(|it| !it.is_generic()) {
            return Ok(false);
        }
        let has_arguments = class.arguments == TypeArguments::Unknown;
        let hierarchy = self.classes.hierarchy(class.class)?;
        Ok(hierarchy.is_some_and(|it| it.view(has_arguments, position) == View::Raw))
    }

    /// `field`, which the class at `position` of the hierarchy of `class` declares.
    fn library_field(
        self,
        class: ClassUse,
        position: usize,
        field: &'a FieldRecord,
    ) -> Result<FoundField<'a>, LibraryError> {
        let is_erased =
            field.ty.generic.is_some() && !field.is_static() && self.sees_raw(class, position)?;
        Ok(FoundField::Library { field, is_erased })
    }

    /// `method`, which the class at `position` of the hierarchy of `class` declares. One with
    /// parameters that its signature leaves out has erased types only if they are known: as the
    /// constructor of an inner class.
    pub(super) fn library_method(
        self,
        class: ClassUse,
        position: usize,
        method: &'a MethodRecord,
    ) -> Result<FoundMethod<'a>, LibraryError> {
        let is_erased = !method.signature.is_erased()
            && !method.is_static()
            && (!method.signature.omits_parameters || method.takes_enclosing)
            && self.sees_raw(class, position)?;
        Ok(FoundMethod::Library { method, is_erased })
    }

    /// The fields `name` of `class` that code with `access` can use. The supertypes are
    /// needed only if the class does not declare one itself.
    pub(super) fn find_fields(
        self,
        searched: ClassUse,
        name: &str,
        access: Access<'_>,
    ) -> Result<Found<FoundField<'a>>, LibraryError> {
        let class = searched.class;
        let mut found = Found::nothing();
        let own_field = match class {
            ClassType::Source(id) => {
                let own_field = self.of(id).field_by_name.get(name).copied();
                if own_field.is_none() && !self.classes.has_supertypes(id) {
                    return Ok(found);
                }
                own_field
            }
            _ => None,
        };
        let Some(record) = self.classes.record(class)? else {
            return Ok(found);
        };
        if let Some(field) = own_field {
            let flags = self.fields[field.index()].flags();
            found.add(record, flags, FoundField::Source(field), access);
            return Ok(found);
        } else if record.fields.iter().any(|it| it.name == name) {
            for field in record.fields.iter().filter(|it| it.name == name) {
                let member = self.library_field(searched, 0, field)?;
                found.add(record, field.flags, member, access);
            }
            return Ok(found);
        }
        let types = self.classes.supertypes(class)?;
        for (owner, position) in recorded_fields(types, name) {
            let class = &types[owner].record;
            let record = &class.fields[position];
            let field = match self.source_class(class) {
                Some(class) => FoundField::Source(self.of(class).field_at(position)),
                None => self.library_field(searched, owner, record)?,
            };
            if is_inherited(types, owner, record.flags) {
                found.add(class, record.flags, field, access);
            }
        }
        Ok(found)
    }

    /// The field `name` of `class` that code with `access` can use.
    pub(super) fn find_field(
        self,
        class: ClassUse,
        name: &Name,
        access: Access<'_>,
    ) -> SemaResult<Option<FoundField<'a>>> {
        let found = self.find_fields(class, &name.text, access)?;
        let message = match (&found.usable[..], found.denied) {
            (&[field], _) => return Ok(Some(field)),
            ([], None) => return Ok(None),
            ([], Some(Denied { access, class })) => {
                format!("field `{}` has {access} access in `{class}`", name.text)
            }
            _ => format!("reference to `{}` is ambiguous", name.text),
        };
        Err(Diagnostic::semantic(name.span, message).into())
    }

    /// The variable that the simple name `name` denotes in the innermost possible class around
    /// `scope`, or in the code around a local one, where `environment` is that of the innermost
    /// local class. `name` is not that of a variable of the code at `scope` itself (JLS 25
    /// §6.4.1).
    pub(super) fn variable_in_scope(
        self,
        scope: Scope<'_>,
        mut environment: Option<&Environment<'_>>,
        name: &Name,
    ) -> SemaResult<Option<NamedVariable<'a>>> {
        for class in scope.enclosing_classes() {
            let found = self.find_field(
                ClassUse::named(ClassType::Source(class)),
                name,
                scope.access,
            )?;
            if let Some(field) = found {
                return Ok(Some(NamedVariable::Field(class, field)));
            }
            if let Some(around) = environment.filter(|it| it.class == class) {
                if let Some(&variable) = around.variables.get(&name.text) {
                    return Ok(Some(NamedVariable::Outer(class, variable)));
                }
                environment = around.parent;
            }
        }
        Ok(None)
    }

    /// The methods `name` of `class` for `argument_count` arguments, or for any number,
    /// that code with `access` can use (JLS 25 §15.12.2.1).
    pub(super) fn find_methods(
        self,
        searched: ClassUse,
        name: &str,
        argument_count: Option<usize>,
        access: Access<'_>,
    ) -> Result<Found<FoundMethod<'a>>, LibraryError> {
        let class = searched.class;
        let accepts =
            |method: FoundMethod<'_>| argument_count.is_none_or(|count| method.accepts(count));
        let mut found = Found::nothing();
        if let ClassType::Source(id) = class
            && !self.classes.has_supertypes(id)
            && let Some(record) = self.classes.record(class)?
        {
            let members = self.of(id);
            for method in members.methods_by_name.get(name).into_iter().flatten() {
                let method = FoundMethod::Source(&members.method_headers[method.index()]);
                if accepts(method) {
                    found.add(record, method.flags(), method, access);
                }
            }
            return Ok(found);
        }
        let Some(hierarchy) = self.classes.hierarchy(class)? else {
            return Ok(found);
        };
        let Some(members) = hierarchy.methods(name) else {
            found.is_undecided = true;
            return Ok(found);
        };
        found.usable.reserve_exact(members.len());
        for member in members.iter() {
            let class = &hierarchy.types[member.owner].record;
            let record = &class.methods[member.position];
            let flags = record.flags;
            let method = match self.source_class(class) {
                Some(class) => FoundMethod::Source(&self.of(class).method_headers[member.position]),
                None => self.library_method(searched, member.owner, record)?,
            };
            if accepts(method)
                && !(class.is_interface() && redeclares_object_method(self.classes, record)?)
            {
                found.add(class, flags, method, access);
            }
        }
        Ok(found)
    }

    /// Whether `class` has a static field or method `name` that code with `access` can use.
    pub(super) fn has_static_member(
        self,
        class: ClassType,
        name: &str,
        access: Access<'_>,
    ) -> Result<bool, LibraryError> {
        let class = ClassUse::named(class);
        let fields = self.find_fields(class, name, access)?;
        let methods = self.find_methods(class, name, None, access)?;
        Ok(methods.is_undecided
            || fields.usable.into_iter().any(|it| self.is_static(it))
            || methods.usable.into_iter().any(FoundMethod::is_static))
    }

    pub(super) fn field_flags(self, field: FoundField<'_>) -> u16 {
        match field {
            FoundField::Source(id) => self.fields[id.index()].flags(),
            FoundField::Library { field, .. } => field.flags,
        }
    }

    /// Whether the field is a constant variable (JLS 25 §4.12.4).
    pub(super) fn is_constant(self, field: FoundField<'_>) -> bool {
        match field {
            FoundField::Source(id) => self.fields[id.index()].constant_value().is_some(),
            FoundField::Library { field, .. } => field.constant.is_some(),
        }
    }

    pub(super) fn is_static(self, field: FoundField<'_>) -> bool {
        match field {
            FoundField::Source(id) => self.fields[id.index()].is_static,
            FoundField::Library { field, .. } => field.is_static(),
        }
    }
}
