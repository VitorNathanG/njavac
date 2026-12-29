//! The fields and methods that classes have, declared or inherited (JLS 25 §8.2).

use super::capture::{Environment, VisibleVariable};
use super::library_member::{MemberView, NoType};
use super::scope::Scope;
use super::{ClassMembers, FieldId, FieldInfo, MethodHeader};
use crate::ast::Name;
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::library::{
    ACC_PRIVATE, ACC_PROTECTED, ACC_STATIC, Access, ClassFileRecord, FieldRecord, LibraryError,
    MethodPlace, MethodRecord, Origin, Supertype, View, is_inherited,
};
use crate::source_type::{CaptureId, ClassId, ClassType, ClassUse, Unknown};
use crate::span::Span;
use crate::types::ClassTable;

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
        /// The class that declares the field.
        declaring: &'a ClassFileRecord,
        field: &'a FieldRecord,
        view: MemberView<'a>,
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
    Source {
        header: &'a MethodHeader,
        place: MethodPlace<'a>,
    },
    Library {
        method: &'a MethodRecord,
        place: MethodPlace<'a>,
        view: MemberView<'a>,
    },
}

impl<'a> FoundMethod<'a> {
    pub(super) fn place(self) -> MethodPlace<'a> {
        match self {
            FoundMethod::Source { place, .. } | FoundMethod::Library { place, .. } => place,
        }
    }

    pub(super) fn is_static(self) -> bool {
        self.flags() & ACC_STATIC != 0
    }

    fn flags(self) -> u16 {
        match self {
            FoundMethod::Source { header, .. } => header.flags(),
            FoundMethod::Library { method, .. } => method.flags,
        }
    }

    pub(super) fn parameter_count(self) -> usize {
        match self {
            FoundMethod::Source { header, .. } => header.params.len(),
            FoundMethod::Library { method, .. } => method.signature.parameters.len(),
        }
    }

    pub(super) fn accepts(self, argument_count: usize) -> bool {
        match self {
            FoundMethod::Source { header, .. } => header.is_potentially_applicable(argument_count),
            FoundMethod::Library { method, .. } => method.is_potentially_applicable(argument_count),
        }
    }
}

/// The members with one name that a class has and that some code can use.
pub(super) struct Found<T> {
    pub(super) usable: Vec<T>,
    /// If there is none, a member that the code cannot use.
    pub(super) denied: Option<Denied>,
    /// If the class has members with the name, but it cannot be decided which ones, the reason.
    pub(super) undecided: Option<Unknown>,
}

impl<T> Found<T> {
    pub(super) fn nothing() -> Self {
        Self {
            usable: Vec::new(),
            denied: None,
            undecided: None,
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
            self.denied.get_or_insert_with(|| Denied::Member {
                access: access_name(flags),
                class: class.source_name(),
            });
        }
    }
}

/// The refusal of the methods `name` of a class of which it cannot be decided which ones it has.
pub(super) fn undecided_methods(name: &str, reason: Unknown, span: Span) -> SemaError {
    let cause = NoType::Unknown(reason).cause();
    let message = format!("a type whose methods `{name}` depend on {cause} is unsupported");
    Diagnostic::unsupported_semantic(span, message).into()
}

/// Why code cannot use a member.
pub(super) enum Denied {
    /// The access of the member, and the class that declares it.
    Member { access: &'static str, class: String },
    /// No class that has the member is accessible. This is one of them.
    Class(String),
}

impl Denied {
    /// The message for the use of `member`.
    pub(super) fn message(&self, member: impl std::fmt::Display) -> String {
        match self {
            Denied::Member { access, class } => {
                format!("{member} has {access} access in `{class}`")
            }
            Denied::Class(class) => {
                format!("{member} is a member of `{class}`, which is not accessible")
            }
        }
    }
}

impl<'a> Found<FoundField<'a>> {
    /// The field `name`, if there is one.
    pub(super) fn only(self, name: &Name) -> SemaResult<Option<FoundField<'a>>> {
        let message = match (&self.usable[..], self.denied) {
            (&[field], _) => return Ok(Some(field)),
            ([], None) => return Ok(None),
            ([], Some(denied)) => denied.message(format_args!("field `{}`", name.text)),
            _ => format!("reference to `{}` is ambiguous", name.text),
        };
        Err(Diagnostic::semantic(name.span, message).into())
    }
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

    /// The source class that `record` describes, or nothing for one of the library and for one that
    /// an intersection type induces.
    pub(super) fn source_class(self, record: &ClassFileRecord) -> Option<ClassId> {
        let is_source = record.origin == Origin::Source;
        is_source.then(|| self.classes.find(&record.name)).flatten()
    }

    /// How a type of `class` sees the members of the one at `position` of its hierarchy.
    fn member_view(
        self,
        class: ClassUse,
        capture: CaptureId,
        position: usize,
    ) -> Result<MemberView<'a>, LibraryError> {
        let classes = self.classes;
        // The supertypes can be missing, and only the type parameters of the class itself need
        // them.
        let own_view = (position == 0).then(|| classes.own_view(class));
        let own_view = own_view.transpose()?;
        if let Some(view) = own_view
            && (view != View::NotRaw || !classes.is_generic(class.class)?)
        {
            return Ok(MemberView {
                view,
                receiver: Some((class, capture)),
                ..MemberView::DECLARED
            });
        }
        let (view, seen) = classes.seen(class, position)?;
        Ok(MemberView {
            view: own_view.unwrap_or(view),
            substitution: seen.substitution.as_ref().map_err(|it| *it),
            receiver: Some((class, capture)),
        })
    }

    /// `field` of `declaring`, the class at `position` of the hierarchy of `class`.
    fn library_field(
        self,
        class: ClassUse,
        capture: CaptureId,
        position: usize,
        declaring: &'a ClassFileRecord,
        field: &'a FieldRecord,
    ) -> Result<FoundField<'a>, LibraryError> {
        let view = if field.ty.generic.is_some() && !field.is_static() {
            self.member_view(class, capture, position)?
        } else {
            MemberView::DECLARED
        };
        Ok(FoundField::Library {
            declaring,
            field,
            view,
        })
    }

    /// The method at `place`, which the class at `position` of the hierarchy of `class` declares.
    fn library_method(
        self,
        class: ClassUse,
        capture: CaptureId,
        position: usize,
        place: MethodPlace<'a>,
    ) -> Result<FoundMethod<'a>, LibraryError> {
        let method = place.method();
        // Unmatched parameters stay unknown in a raw type too.
        let has_view = !method.signature.is_erased()
            && !method.is_static()
            && method.signature.unmatched.is_none();
        let view = if has_view {
            self.member_view(class, capture, position)?
        } else {
            MemberView::DECLARED
        };
        Ok(FoundMethod::Library {
            method,
            place,
            view,
        })
    }

    /// The method or constructor at `place`, which a search in `class` finds in the type at
    /// `position` of its hierarchy. `declaring` is the class of the place if the source declares it.
    pub(super) fn found_method(
        self,
        declaring: Option<ClassId>,
        class: ClassUse,
        capture: CaptureId,
        position: usize,
        place: MethodPlace<'a>,
    ) -> Result<FoundMethod<'a>, LibraryError> {
        match declaring {
            Some(class) => Ok(FoundMethod::Source {
                header: self.of(class).headers.at(place.position()),
                place,
            }),
            None => self.library_method(class, capture, position, place),
        }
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
        let capture = self.classes.new_capture(searched);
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
        let record = self.classes.record(class)?;
        if let Some(field) = own_field {
            let flags = self.fields[field.index()].flags();
            found.add(record, flags, FoundField::Source(field), access);
            return Ok(found);
        } else if record.fields.iter().any(|it| it.name == name) {
            for field in record.fields.iter().filter(|it| it.name == name) {
                let member = self.library_field(searched, capture, 0, record, field)?;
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
                None => self.library_field(searched, capture, owner, class, record)?,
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
        self.find_fields(class, &name.text, access)?.only(name)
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
            let found = self.find_field(self.classes.type_in_body(class), name, scope.access)?;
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
        let capture = self.classes.new_capture(searched);
        let accepts =
            |method: FoundMethod<'_>| argument_count.is_none_or(|count| method.accepts(count));
        let mut found = Found::nothing();
        let hierarchy = self.classes.hierarchy(class)?;
        let members = match hierarchy.methods(self.classes.types(), name) {
            Ok(members) => members,
            Err(reason) => {
                found.undecided = Some(reason);
                return Ok(found);
            }
        };
        found.usable.reserve_exact(members.len());
        for member in members.iter() {
            let class = &hierarchy.types[member.owner].record;
            let record = &class.methods[member.position];
            let flags = record.flags;
            let place = MethodPlace::new(class, member.position);
            let method = self.found_method(
                self.source_class(class),
                searched,
                capture,
                member.owner,
                place,
            )?;
            if accepts(method) {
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
        let class = ClassUse::erased(class);
        let fields = self.find_fields(class, name, access)?;
        let methods = self.find_methods(class, name, None, access)?;
        Ok(methods.undecided.is_some()
            || fields.usable.into_iter().any(|it| self.is_static(it))
            || methods.usable.into_iter().any(FoundMethod::is_static))
    }

    /// The class that declares `field`.
    pub(super) fn declaring_class(self, field: FoundField<'a>) -> &'a ClassFileRecord {
        match field {
            FoundField::Source(id) => self.classes.source_record(self.fields[id.index()].owner),
            FoundField::Library { declaring, .. } => declaring,
        }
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
