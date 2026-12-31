//! The fields and methods that classes have, declared or inherited (JLS 25 §8.2).

use super::LocalId;
use super::capture::Environment;
use super::library_member::{MemberView, NoType, Parameter, parameter_types, result_type};
use super::overriding::invocation;
use super::scope::Scope;
use super::{ClassMembers, FieldId, Fields, InvocationMode, MethodHeader, ResolvedInvocation};
use crate::ast::Name;
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::library::{
    ACC_PRIVATE, ACC_PROTECTED, Access, ClassFileRecord, FieldPlace, FieldRecord, LibraryError,
    MethodPlace, MethodRecord, Origin, SeenSupertype, Supertype, View, Way, is_inherited,
};
use crate::source_type::{Capture, CaptureId, ClassId, ClassType, ClassUse, SourceType, Unknown};
use crate::span::Span;
use crate::types::{ClassTable, SurroundingClass};
use std::borrow::Cow;
use std::cell::OnceCell;

/// The classes of a program and the members that the source declares.
#[derive(Clone, Copy)]
pub(super) struct Members<'a> {
    pub(super) classes: &'a ClassTable<'a>,
    pub(super) declared: &'a [OnceCell<ClassMembers>],
    /// The fields of all source classes.
    pub(super) fields: &'a Fields,
}

/// A field that a search found.
#[derive(Clone, Copy)]
pub(super) struct FoundField<'a> {
    place: FieldPlace<'a>,
    /// How the searched type sees the type of the field, if that depends on it. Most fields need no
    /// view, and writing one for each use of a field takes measurable time.
    view: Option<MemberView<'a>>,
}

impl<'a> FoundField<'a> {
    pub(super) fn place(self) -> FieldPlace<'a> {
        self.place
    }

    pub(super) fn record(self) -> &'a FieldRecord {
        self.place.field()
    }

    pub(super) fn view(self) -> MemberView<'a> {
        self.view.unwrap_or(MemberView::DECLARED)
    }

    pub(super) fn is_static(self) -> bool {
        self.record().is_static()
    }
}

/// The variable that a simple name denotes, if it is no local variable of the code itself.
#[derive(Clone, Copy)]
pub(super) enum NamedVariable<'a> {
    Field(NamedField<'a>),
    /// A local variable that is in scope at the declaration of the local class.
    Outer(SurroundingClass, LocalId),
}

/// A field that a simple name denotes.
#[derive(Clone, Copy)]
pub(super) struct NamedField<'a> {
    pub(super) field: FoundField<'a>,
    /// The class of which the field is a member for the name.
    pub(super) owner: ClassType,
    /// The class around the code that has the field, or nothing for an imported field.
    pub(super) around: Option<SurroundingClass>,
}

/// A method or constructor that a search found.
#[derive(Clone, Copy)]
pub(super) struct FoundMethod<'a> {
    place: MethodPlace<'a>,
    /// The way to the declaring interface that gives the types, if there are several.
    way: Way,
    types: TypeSource<'a>,
}

/// Where the types of a method as a member come from.
#[derive(Clone, Copy)]
enum TypeSource<'a> {
    /// The declaration in the source. The names in its record cannot replace it, because a name is
    /// read as one of a class file, which means no local class. The types do not depend on the
    /// receiver, because no class of the source has type parameters.
    Header(&'a MethodHeader),
    /// The record of a class file, as the type in which the method was found sees it.
    Record(MemberView<'a>),
}

impl<'a> FoundMethod<'a> {
    pub(super) fn place(self) -> MethodPlace<'a> {
        self.place
    }

    /// Whether the types or the `throws` clause can differ between the ways to the declaring class.
    fn depends_on_way(self) -> bool {
        let TypeSource::Record(view) = self.types else {
            return false;
        };
        let mut exceptions = self.record().exceptions.iter();
        view.receiver.is_some() || exceptions.any(|it| it.type_parameter().is_some())
    }

    /// The method with the types on `way` to the declaring type, which the class of the search sees
    /// as `seen`.
    fn on_way(mut self, seen: &'a SeenSupertype, way: Way) -> Self {
        self.way = way;
        if let TypeSource::Record(view) = &mut self.types
            && view.receiver.is_some()
        {
            view.substitution = seen.on_way(way);
        }
        self
    }

    /// Whether the parameters and the result certainly have the same types as those of `other`, the
    /// same declaration as a member of another type. Neither type sees the declaring one as raw,
    /// and the method has no type parameters.
    pub(super) fn has_types_of(
        self,
        classes: &ClassTable<'_>,
        other: Self,
    ) -> Result<bool, LibraryError> {
        let (TypeSource::Record(own), TypeSource::Record(other)) = (self.types, other.types) else {
            // The types of a source class are not compared.
            return Ok(false);
        };
        let signature = &self.record().signature;
        for ty in signature.parameters.iter().chain(&signature.result) {
            let Some(ty) = &ty.generic else { continue };
            let types = (own.substitute(classes, ty)?, other.substitute(classes, ty)?);
            if classes.types().equals(types.0, types.1) != Ok(true) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn way(self) -> Way {
        self.way
    }

    pub(super) fn record(self) -> &'a MethodRecord {
        self.place.method()
    }

    /// The capture of the receiver whose type variables the types can name.
    pub(super) fn capture(self) -> Option<Capture> {
        match self.types {
            TypeSource::Header(_) => None,
            TypeSource::Record(view) => view.capture(),
        }
    }

    /// The parameters as those of a member, without the ones that a constructor takes implicitly.
    pub(super) fn parameters(
        self,
        classes: &ClassTable<'_>,
    ) -> Result<Result<Cow<'a, [Parameter]>, NoType>, LibraryError> {
        Ok(match self.types {
            TypeSource::Header(header) => Ok(Cow::Borrowed(&header.source_params)),
            TypeSource::Record(view) => {
                parameter_types(classes, self.record(), view)?.map(Cow::Owned)
            }
        })
    }

    /// The call of the method, which is no constructor, as one of `owner` with the types of its
    /// declaration. The header has the types of the record without a lookup of their names.
    pub(super) fn invocation(
        self,
        classes: &ClassTable<'_>,
        mode: InvocationMode,
        owner: ClassType,
    ) -> Result<ResolvedInvocation, LibraryError> {
        let TypeSource::Header(header) = self.types else {
            return invocation(classes, mode, owner, self.record());
        };
        let (name, params) = (header.name.clone(), header.parameters.declared().to_vec());
        Ok(ResolvedInvocation::new(
            classes,
            mode,
            owner,
            name,
            params,
            header.return_type,
        ))
    }

    /// The type of the result as that of a member.
    pub(super) fn result(
        self,
        classes: &ClassTable<'_>,
    ) -> Result<Result<SourceType, NoType>, LibraryError> {
        match self.types {
            TypeSource::Header(header) => Ok(Ok(header.source_return_type)),
            TypeSource::Record(view) => result_type(classes, self.record(), view),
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
    let owners = Supertype::declaring(types, |it| it.fields().iter().any(|it| it.name == name));
    owners.into_iter().flat_map(move |owner| {
        let fields = types[owner].record.fields().iter().enumerate();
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
        let flags = class.fields()[position].flags;
        is_inherited(types, owner, flags) && access.permits(class, flags)
    }))
}

impl<'a> Members<'a> {
    pub(super) fn of(self, class: ClassId) -> &'a ClassMembers {
        let members = self.declared[class.index()].get();
        members.expect("the members of the class are known")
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

    /// The field at `place`, which a search in `class` finds in the type at `position` of its
    /// hierarchy.
    // Each use of a field needs this.
    #[inline]
    fn found_field(
        self,
        class: ClassUse,
        capture: CaptureId,
        position: usize,
        place: FieldPlace<'a>,
    ) -> Result<FoundField<'a>, LibraryError> {
        let field = place.field();
        let view = if field.ty.generic.is_some() && !field.is_static() {
            Some(self.member_view(class, capture, position)?)
        } else {
            None
        };
        Ok(FoundField { place, view })
    }

    /// The field `name` that `class` declares.
    #[inline]
    pub(super) fn declared_field(self, class: ClassId, name: &str) -> Option<FoundField<'a>> {
        let position = self.of(class).position_of_field(self.fields, name)?;
        Some(FoundField {
            place: FieldPlace::new(self.classes.source_record(class), position),
            view: None,
        })
    }

    /// The identity of `field` if a class of the source declares it.
    #[inline]
    pub(super) fn source_field(self, field: FoundField<'_>) -> Option<FieldId> {
        let class = field.place.declaring().source_class()?;
        Some(self.of(class).field_at(field.place.position()))
    }

    /// The method or constructor at `place`, which a search in `class` finds in the type at
    /// `position` of its hierarchy.
    // Each candidate of a call needs this.
    #[inline]
    pub(super) fn found_method(
        self,
        class: ClassUse,
        capture: CaptureId,
        position: usize,
        place: MethodPlace<'a>,
    ) -> Result<FoundMethod<'a>, LibraryError> {
        let types = match place.declaring().source_class() {
            Some(class) => TypeSource::Header(self.of(class).headers.at(place.position())),
            None => TypeSource::Record(self.method_view(class, capture, position, place)?),
        };
        Ok(FoundMethod {
            place,
            way: Way::default(),
            types,
        })
    }

    /// How `class` sees the method of a class file at `place`, which the type at `position` of its
    /// hierarchy declares.
    fn method_view(
        self,
        class: ClassUse,
        capture: CaptureId,
        position: usize,
        place: MethodPlace<'_>,
    ) -> Result<MemberView<'a>, LibraryError> {
        let method = place.method();
        // Unmatched parameters stay unknown in a raw type too.
        let has_view = !method.signature.is_erased()
            && !method.is_static()
            && method.signature.unmatched.is_none();
        if has_view {
            self.member_view(class, capture, position)
        } else {
            Ok(MemberView::DECLARED)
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
        if let ClassType::Source(id) = class {
            if let Some(field) = self.declared_field(id, name) {
                found.add(field.place.declaring(), field.record().flags, field, access);
                return Ok(found);
            }
            if !self.classes.has_supertypes(id) {
                return Ok(found);
            }
        }
        let record = self.classes.record(class)?;
        if record.fields().iter().any(|it| it.name == name) {
            let own_fields = record.fields().iter().enumerate();
            for (position, field) in own_fields.filter(|(_, it)| it.name == name) {
                let place = FieldPlace::new(record, position);
                let member = self.found_field(searched, capture, 0, place)?;
                found.add(record, field.flags, member, access);
            }
            return Ok(found);
        }
        let types = self.classes.supertypes(class)?;
        for (owner, position) in recorded_fields(types, name) {
            let class = &types[owner].record;
            let place = FieldPlace::new(class, position);
            let field = self.found_field(searched, capture, owner, place)?;
            let flags = field.record().flags;
            if is_inherited(types, owner, flags) {
                found.add(class, flags, field, access);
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

    /// The variable that the simple name `name` denotes at `scope`, if it is no local variable of
    /// the code there (JLS 25 §6.4.1): a field of the innermost possible class around the code, a
    /// variable around a local class, or an imported field. `environment` is that of the
    /// innermost local class.
    pub(super) fn named_variable(
        self,
        scope: Scope<'_>,
        mut environment: Option<&Environment<'_>>,
        name: &Name,
    ) -> SemaResult<Option<NamedVariable<'a>>> {
        for around in scope.around() {
            let class = around.class;
            // Most names denote a field that the class declares. It hides the inherited ones.
            let field = match self.declared_field(class, &name.text) {
                Some(field) => Some(field),
                None => self.find_field(self.classes.type_in_body(class), name, scope.access)?,
            };
            if let Some(field) = field {
                return Ok(Some(NamedVariable::Field(NamedField {
                    field,
                    owner: ClassType::Source(class),
                    around: Some(around),
                })));
            }
            if let Some(outside) = environment.filter(|it| it.class == class) {
                if let Some(&variable) = outside.variables.get(&*name.text) {
                    return Ok(Some(NamedVariable::Outer(around, variable)));
                }
                environment = outside.parent;
            }
        }
        let imported = self.imported_field(scope, name)?;
        Ok(imported.map(NamedVariable::Field))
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
        let accepts = |method: &MethodRecord| {
            argument_count.is_none_or(|count| method.is_potentially_applicable(count))
        };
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
        let is_induced = hierarchy.types[0].record.origin == Origin::Induced;
        for member in members.iter() {
            let class = &hierarchy.types[member.owner].record;
            let record = &class.methods()[member.position];
            let place = MethodPlace::new(class, member.position);
            let method = self.found_method(searched, capture, member.owner, place)?;
            if accepts(record) {
                if is_induced && method.depends_on_way() {
                    // An intersection type has the method once for each type that it has for the
                    // declaring interface (JLS 25 §4.9, §9.4.1).
                    let (_, seen) = self.classes.seen(searched, member.owner)?;
                    for way in seen.ways() {
                        found.add(class, record.flags, method.on_way(seen, way), access);
                    }
                } else {
                    found.add(class, record.flags, method, access);
                }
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
            || fields.usable.into_iter().any(FoundField::is_static)
            || methods.usable.iter().any(|it| it.record().is_static()))
    }

    /// Whether the field is a constant variable (JLS 25 §4.12.4).
    pub(super) fn is_constant(self, field: FoundField<'_>) -> bool {
        match self.source_field(field) {
            Some(id) => self.fields[id].constant_value().is_some(),
            None => field.record().constant.is_some(),
        }
    }
}
