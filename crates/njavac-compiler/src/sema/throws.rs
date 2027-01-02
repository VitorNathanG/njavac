//! The types of `throws` clauses (JLS 25 §8.4.6): what a method declares and throws, which
//! exceptions are checked, and which a clause permits (§11.1.1, §11.2).

use super::library_member::{MemberView, record_bounds, record_lower_bound, type_or_reason};
use super::relation::{CallTypes, hidden_in};
use super::scope::Scope;
use super::subtyping::{is_class_subtype, is_reference_subtype};
use crate::ast::ClassTypeSyntax;
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::{
    GenericType, JAVA_LANG_THROWABLE, LibraryError, MethodPlace, MethodRecord, Supertype, View, Way,
};
use crate::source_type::{
    CaptureId, Certain, ClassType, ClassUse, Hidden, SourceType, TypeArguments, Unknown, UpperType,
    known_if,
};
use crate::types::{ClassTable, Type};
use std::iter;

/// The types of a `throws` clause of the source.
pub(super) fn resolve_clause(
    throws: &[ClassTypeSyntax],
    scope: Scope<'_>,
) -> SemaResult<Vec<SourceType>> {
    let types = throws.iter().map(|ty| resolve_exception(ty, scope));
    types.map(|it| it.map(SourceType::erased)).collect()
}

/// The class of exceptions that `ty` denotes. No type arguments can appear in `ty` (JLS 25 §4.3,
/// §4.11).
pub(super) fn resolve_exception(ty: &ClassTypeSyntax, scope: Scope<'_>) -> SemaResult<ClassType> {
    if ty.has_arguments() {
        let message = "the type of an exception cannot have type arguments";
        return Err(Diagnostic::semantic(ty.span(), message).into());
    }
    let ClassUse { class, arguments } = scope.resolve_class_type(ty, ty.span())?;
    if !is_throwable(scope.classes, UpperType::erased(class))? {
        let message = format!(
            "`{}` is not a subclass of `Throwable`",
            ty.simple_name().text
        );
        return Err(Diagnostic::semantic(ty.span(), message).into());
    }
    if arguments != TypeArguments::None {
        let message = "an exception with type arguments from the class around it is unsupported";
        return Err(Diagnostic::unsupported_semantic(ty.span(), message).into());
    }
    Ok(class)
}

/// The class of the exception `ty`, which is no type variable.
fn class_of_exception(ty: SourceType) -> ClassType {
    match ty {
        SourceType::Class(class, _) => class,
        _ => unreachable!("the type of an exception is a class"),
    }
}

/// The binary name of the class that a class file has for the exception type `ty`.
pub(crate) fn exception_name<'c>(classes: &'c ClassTable<'_>, ty: SourceType) -> &'c str {
    class_of_exception(ty).internal_name(classes)
}

/// The erasure of the `throws` clause of `method`, which decides what a method that overrides it
/// can declare (JLS 25 §8.4.8.3). The class files need not exist.
pub(super) fn erased_exceptions(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
) -> Vec<SourceType> {
    let names = method.exceptions.iter().map(|it| &*it.class);
    names.map(|it| erased_exception(classes, it)).collect()
}

fn erased_exception(classes: &ClassTable<'_>, name: &str) -> SourceType {
    SourceType::erased(classes.types().class_named(name))
}

/// `erased_exceptions` for a use of the method, so that a missing class is an error.
pub(super) fn read_exceptions(
    classes: &ClassTable<'_>,
    method: &MethodRecord,
) -> Result<Vec<SourceType>, LibraryError> {
    let exceptions = erased_exceptions(classes, method);
    for &exception in &exceptions {
        classes.read(class_of_exception(exception))?;
    }
    Ok(exceptions)
}

/// An exception that a call or a statement can throw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Thrown {
    /// The class of the exception. A type variable counts as the class of its bound.
    pub(super) class: SourceType,
    pub(super) knowledge: Knowledge,
}

/// What is known of an exception with a class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Knowledge {
    /// The code can throw this type: the class or a type variable with this bound.
    Exact(SourceType),
    /// The code can throw it or a subclass, and it is not known which.
    AtMost,
    /// The code can throw it, a subclass, or nothing.
    Perhaps,
}

impl Thrown {
    /// The exception that a `throw` statement throws for a value of the type `ty`, which is a
    /// `Throwable`. The null type has none.
    pub(super) fn of_value(classes: &ClassTable<'_>, ty: SourceType) -> Option<Self> {
        if ty == SourceType::Null {
            return None;
        }
        let exception = Exception::of_type(classes, ty).expect("the value is a `Throwable`");
        Some(exception.thrown())
    }

    pub(super) fn exact(class: SourceType) -> Self {
        Self {
            class,
            knowledge: Knowledge::Exact(class),
        }
    }

    pub(super) fn perhaps(class: SourceType) -> Self {
        Self {
            class,
            knowledge: Knowledge::Perhaps,
        }
    }

    /// The exception of a call in which an argument needs an unchecked conversion, or can need one.
    /// The conversion erases its type (JLS 25 §15.12.2.6).
    pub(super) fn of_unchecked_call(self, needs_conversion: Certain) -> Self {
        match self.knowledge {
            Knowledge::Exact(ty) if ty.is_of_type_variable() => match needs_conversion {
                Ok(true) => Self::exact(self.class),
                Ok(false) => self,
                Err(_) => Self {
                    knowledge: Knowledge::AtMost,
                    ..self
                },
            },
            _ => self,
        }
    }

    /// The exception after a handler for a subclass, which can be the only one that is thrown if
    /// the type is not known.
    pub(super) fn after_subclass(self) -> Self {
        if self.is_exact() {
            self
        } else {
            Self::perhaps(self.class)
        }
    }

    pub(super) fn is_exact(self) -> bool {
        matches!(self.knowledge, Knowledge::Exact(_))
    }

    /// Whether the class `caught` is a subtype of the type that is thrown.
    pub(super) fn is_above(
        self,
        classes: &ClassTable<'_>,
        caught: SourceType,
    ) -> Result<Certain, LibraryError> {
        if let Knowledge::Exact(ty) = self.knowledge
            && let Some((capture, _)) = classes.types().captured_variable(ty)
        {
            let types = CallTypes::new(classes, None, vec![capture], iter::empty());
            return Ok(types.relation(caught, ty)?.is_subtype());
        }
        let is_subclass = is_subclass(classes, caught, self.class)?;
        Ok(known_if(!is_subclass || self.is_exact(), is_subclass))
    }
}

/// An exception in the `throws` clause of a method, as a member of the type that has it.
#[derive(Clone, Copy)]
struct Exception {
    /// The type, or nothing if the type or the class files leave it open.
    ty: Option<SourceType>,
    /// The class of the type or of its bound. An open type is this class or a subclass.
    class: SourceType,
}

impl Exception {
    fn of_class(class: SourceType) -> Self {
        Self {
            ty: Some(class),
            class,
        }
    }

    /// The exception of the type `ty`, whose bounds are recorded if it is a type variable. An
    /// unknown type and an array give none.
    fn of_type(classes: &ClassTable<'_>, ty: SourceType) -> Option<Self> {
        if ty.is_of_type_variable() {
            // A lower bound whose class file is missing stays without a record, so it is not
            // known.
            record_lower_bound(classes, ty).ok();
            let Type::Class(class) = classes.upper(ty).ty().erasure(classes) else {
                return None;
            };
            return Some(Self {
                ty: Some(ty),
                class: SourceType::erased(class),
            });
        }
        match classes
            .types()
            .erasure(ty, &[])
            .map(|it| it.erasure(classes))
        {
            Some(Type::Class(class)) => Some(Self::of_class(SourceType::erased(class))),
            _ => None,
        }
    }

    fn thrown(self) -> Thrown {
        Thrown {
            class: self.class,
            knowledge: match self.ty {
                Some(ty) => Knowledge::Exact(ty),
                None => Knowledge::AtMost,
            },
        }
    }
}

/// The exceptions that a call can throw which selects the first one of `methods` in the type
/// `receiver`. The others are the other inherited methods with the signature. Each has the way to
/// its class. A type of one clause counts if each other clause has a supertype of it (JLS 25
/// §15.12.2.5).
pub(super) fn exceptions_of_call(
    classes: &ClassTable<'_>,
    receiver: ClassUse,
    methods: &[(MethodPlace<'_>, Way)],
) -> Result<Vec<Thrown>, LibraryError> {
    // The type variables of all clauses belong to one capture. No other type names them.
    let id = classes.new_capture(receiver);
    let mut types = Vec::with_capacity(methods.len());
    for &method in methods {
        let clause = exceptions_of(classes, receiver, id, method)?;
        if clause.is_empty() {
            return Ok(Vec::new());
        }
        types.push(clause);
    }
    if let [clause] = &types[..] {
        return Ok(clause.iter().map(|it| it.thrown()).collect());
    }
    let view = MemberView {
        receiver: Some((receiver, id)),
        ..MemberView::DECLARED
    };
    let capture = view.capture().into_iter().collect();
    let call = CallTypes::new(classes, None, capture, iter::empty());
    let hidden = hidden_in(classes, [receiver.into()]);
    let mut thrown = Vec::new();
    for (position, clause) in types.iter().enumerate() {
        for &exception in clause {
            let mut found = vec![exception.thrown()];
            for (other, clause) in types.iter().enumerate() {
                if other != position {
                    found = below_clause(&call, hidden, exception.ty, &found, clause)?;
                }
            }
            thrown.append(&mut found);
        }
    }
    Ok(thrown)
}

/// What a call can throw of `thrown` if a method with the exceptions `clause` is inherited, too.
/// `thrown` has one exception of the type `ty`, or several that an open type can be.
fn below_clause(
    call: &CallTypes<'_, '_>,
    hidden: Hidden,
    ty: Option<SourceType>,
    thrown: &[Thrown],
    clause: &[Exception],
) -> Result<Vec<Thrown>, LibraryError> {
    let mut found = Vec::new();
    for &exception in thrown {
        let mut possible = Vec::new();
        let mut is_permitted = false;
        for &other in clause {
            match is_below(call, hidden, ty, exception.class, other)? {
                Ok(true) => is_permitted = true,
                Err(_) => possible.push(Thrown::perhaps(exception.class)),
                // An open type can be the class of the other one or a subclass of that.
                Ok(false)
                    if ty.is_none()
                        && is_subclass(call.classes(), other.class, exception.class)? =>
                {
                    possible.push(Thrown::perhaps(other.class));
                }
                Ok(false) => {}
            }
        }
        if is_permitted {
            possible = vec![exception];
        }
        for exception in possible {
            if !found.contains(&exception) {
                found.push(exception);
            }
        }
    }
    Ok(found)
}

/// Whether the type `ty`, or an open type with the bound `class`, is a subtype of that of `other`.
/// The type arguments of the receiver have `hidden`.
fn is_below(
    call: &CallTypes<'_, '_>,
    hidden: Hidden,
    ty: Option<SourceType>,
    class: SourceType,
    other: Exception,
) -> Result<Certain, LibraryError> {
    if let (Some(ty), Some(other)) = (ty, other.ty) {
        return Ok(call.relation(ty, other)?.is_subtype());
    }
    if !is_subclass(call.classes(), class, other.class)? {
        return Ok(match hidden {
            Hidden::Nothing => Ok(false),
            Hidden::LowerBound => Err(Unknown::LowerBound),
        });
    }
    // An open type or a type variable can be a subtype of its bound that is not above this one.
    let is_class = other.ty.is_some_and(|it| !it.is_of_type_variable());
    Ok(known_if(is_class, true))
}

/// The exceptions that the method at `place`, which a class of the type `receiver` inherits, can
/// throw there (JLS 25 §8.2).
pub(super) fn exceptions_of_member(
    classes: &ClassTable<'_>,
    receiver: ClassUse,
    place: MethodPlace<'_>,
) -> Result<Vec<Thrown>, LibraryError> {
    exceptions_of_call(classes, receiver, &[(place, Way::default())])
}

/// The exceptions in the `throws` clause of the method at `place` as a member of the type
/// `receiver` with the capture `id` (JLS 25 §8.2).
fn exceptions_of(
    classes: &ClassTable<'_>,
    receiver: ClassUse,
    id: CaptureId,
    (place, way): (MethodPlace<'_>, Way),
) -> Result<Vec<Exception>, LibraryError> {
    let method = place.method();
    let mut exceptions = Vec::with_capacity(method.exceptions.len());
    let erased = read_exceptions(classes, method)?;
    for (exception, erased) in method.exceptions.iter().zip(erased) {
        exceptions.push(match exception.type_parameter() {
            None => Exception::of_class(erased),
            Some(parameter) => {
                let found =
                    given_exception(classes, (receiver, id), (place, way), &parameter, erased)?;
                found.unwrap_or(Exception {
                    ty: None,
                    class: erased,
                })
            }
        });
    }
    Ok(exceptions)
}

/// The exception that the type `receiver` gives for `parameter`, which the method at `place`
/// throws and whose erasure is `erased`, if it is known. The type need not be an exception if the
/// class files come from different versions of the source.
fn given_exception(
    classes: &ClassTable<'_>,
    (receiver, id): (ClassUse, CaptureId),
    (place, way): (MethodPlace<'_>, Way),
    parameter: &GenericType,
    erased: SourceType,
) -> Result<Option<Exception>, LibraryError> {
    // The class files of the supertypes of a raw type can be missing.
    let is_own = classes.record(receiver.class)?.is_same(place.declaring());
    if is_own && classes.own_view(receiver)? == View::Raw {
        return Ok(Some(Exception::of_class(erased)));
    }
    let position = Supertype::position_of(classes.supertypes(receiver.class)?, place.declaring());
    let (view, seen) = classes.seen(receiver, position)?;
    match view {
        View::Raw => return Ok(Some(Exception::of_class(erased))),
        View::Undecided(_) => return Ok(None),
        View::NotRaw => {}
    }
    let view = MemberView {
        view,
        substitution: seen.on_way(way),
        receiver: Some((receiver, id)),
    };
    let ty = view.substitute(classes, parameter)?;
    if ty.is_of_type_variable()
        && type_or_reason(record_bounds(classes, classes.upper(erased), ty))?.is_err()
    {
        return Ok(None);
    }
    let Some(exception) = Exception::of_type(classes, ty) else {
        return Ok(None);
    };
    let is_exception = is_known_subclass(classes, exception.class, erased)?;
    Ok(is_exception.then_some(exception))
}

/// The clause of the constructor of an anonymous class whose code throws `thrown`: the checked
/// exceptions without those that others include.
pub(super) fn constructor_clause(
    classes: &ClassTable<'_>,
    thrown: impl IntoIterator<Item = SourceType>,
) -> SemaResult<Vec<SourceType>> {
    let mut clause: Vec<SourceType> = Vec::new();
    'thrown: for exception in thrown {
        if !is_checked(classes, exception)? {
            continue;
        }
        let mut others = Vec::with_capacity(clause.len() + 1);
        for other in clause.iter().copied() {
            if is_subclass(classes, exception, other)? {
                continue 'thrown;
            }
            if !is_subclass(classes, other, exception)? {
                others.push(other);
            }
        }
        others.push(exception);
        clause = others;
    }
    Ok(clause)
}

/// Whether the class of `ty` is that of `other` or a subclass.
pub(super) fn is_subclass(
    classes: &ClassTable<'_>,
    ty: SourceType,
    other: SourceType,
) -> Result<bool, LibraryError> {
    is_class_subtype(classes, class_of_exception(ty), class_of_exception(other))
}

/// `is_subclass` for a class of a type argument. Class files of different versions can name
/// another class or one that is missing.
fn is_known_subclass(
    classes: &ClassTable<'_>,
    ty: SourceType,
    superclass: SourceType,
) -> Result<bool, LibraryError> {
    let is_read = classes.read(class_of_exception(ty));
    let is_subclass = is_read.and_then(|()| is_subclass(classes, ty, superclass));
    Ok(is_subclass.unwrap_or(false))
}

/// Whether a method with `exceptions` has a checked one that another method, which declares the
/// exceptions `permitted`, does not permit (JLS 25 §8.4.8.3).
pub(super) fn has_unpermitted_exception(
    classes: &ClassTable<'_>,
    exceptions: impl IntoIterator<Item = SourceType>,
    permitted: &[SourceType],
) -> Result<bool, LibraryError> {
    for exception in exceptions {
        classes.read(class_of_exception(exception))?;
        if is_checked(classes, exception)? && !is_permitted(classes, exception, permitted)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the class of one of `permitted` is that of `exception` or a superclass. The class files
/// of `permitted` need not exist.
pub(super) fn is_permitted(
    classes: &ClassTable<'_>,
    exception: SourceType,
    permitted: &[SourceType],
) -> Result<bool, LibraryError> {
    let supertypes = classes.supertypes(class_of_exception(exception))?;
    let mut permitted = permitted.iter().map(|&it| exception_name(classes, it));
    Ok(permitted.any(|name| supertypes.iter().any(|it| it.record.name == name)))
}

/// Whether a value of type `ty` can be thrown (JLS 25 §14.18).
pub(super) fn is_throwable(classes: &ClassTable<'_>, ty: UpperType) -> Result<bool, LibraryError> {
    let throwable = classes.class_type(JAVA_LANG_THROWABLE)?;
    Ok(ty.ty().is_reference_or_null()
        && is_reference_subtype(classes, ty, UpperType::erased(throwable))?)
}

/// Whether the class of `exception` is a checked exception class (JLS 25 §11.1.1).
pub(super) fn is_checked(
    classes: &ClassTable<'_>,
    exception: SourceType,
) -> Result<bool, LibraryError> {
    let mut supertypes = classes.supertypes(class_of_exception(exception))?.iter();
    Ok(!supertypes.any(|it| {
        matches!(
            it.record.name.as_str(),
            "java/lang/RuntimeException" | "java/lang/Error"
        )
    }))
}
