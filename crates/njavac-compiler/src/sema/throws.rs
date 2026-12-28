//! The types of `throws` clauses (JLS 25 §8.4.6): what a method declares and throws, which
//! exceptions are checked, and which a clause permits (§11.1.1, §11.2).

use super::library_member::{MemberView, bound_type, declaring_position, type_or_reason};
use super::relation::bounds_of_value;
use super::scope::Scope;
use super::subtyping::{is_class_subtype, is_interface, is_reference_subtype};
use crate::ast::QualifiedName;
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::{GenericType, JAVA_LANG_THROWABLE, LibraryError, MethodRecord, View};
use crate::source_type::{ClassType, ClassUse, SourceType, UpperType};
use crate::types::ClassTable;

/// The types of a `throws` clause of the source.
pub(super) fn resolve_clause(
    throws: &[QualifiedName],
    scope: Scope<'_>,
) -> SemaResult<Vec<SourceType>> {
    let types = throws.iter().map(|name| resolve_exception(name, scope));
    types.map(|it| it.map(SourceType::erased)).collect()
}

/// The class of exceptions that `name` denotes.
pub(super) fn resolve_exception(name: &QualifiedName, scope: Scope<'_>) -> SemaResult<ClassType> {
    let class = scope.resolve_class(name, name.span())?;
    if !is_throwable(scope.classes, UpperType::erased(class))? {
        let message = format!("`{}` is not a subclass of `Throwable`", name.name.text);
        return Err(Diagnostic::semantic(name.span(), message).into());
    }
    Ok(class)
}

/// The class of the exception type `ty`. Each one is a class without type arguments: a thrown type
/// variable stands here as the class of its bound.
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

/// `erased_exceptions` for a class file that names them, so that a missing class is an error.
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

/// The types of the exceptions that `method` throws as a member of the type `receiver`
/// (JLS 25 §8.2). One that the type or the class files leave open counts as the erasure of its
/// declaration, as in a raw type.
pub(super) fn thrown_exceptions(
    classes: &ClassTable<'_>,
    receiver: ClassUse,
    method: &MethodRecord,
) -> Result<Vec<SourceType>, LibraryError> {
    let mut thrown = Vec::with_capacity(method.exceptions.len());
    for exception in &method.exceptions {
        let class = match exception.type_parameter() {
            Some(parameter) => thrown_class(classes, receiver, method, &parameter)?,
            None => None,
        };
        let erased = erased_exception(classes, &exception.class);
        thrown.push(match class.map(SourceType::erased) {
            Some(ty) if is_known_subclass(classes, ty, erased)? => ty,
            _ => erased,
        });
    }
    Ok(thrown)
}

/// The class that `parameter`, which the declaration of `method` throws, has in a method of the
/// type `receiver`, if it is known. It need not be an exception if the class files come from
/// different versions of the source.
fn thrown_class(
    classes: &ClassTable<'_>,
    receiver: ClassUse,
    method: &MethodRecord,
    parameter: &GenericType,
) -> Result<Option<ClassType>, LibraryError> {
    let position = declaring_position(classes.supertypes(receiver.class)?, method);
    let (view, seen) = classes.seen(receiver, position)?;
    if view != View::NotRaw {
        return Ok(None);
    }
    let view = MemberView {
        view,
        substitution: seen.substitution.as_ref().map_err(|it| *it),
        receiver: Some((receiver, classes.new_capture(receiver))),
    };
    let ty = view.substitute(classes, parameter)?;
    if !ty.is_array()
        && let Some((capture, position)) = classes.types().captured_variable(ty)
    {
        let bounds = type_or_reason(bounds_of_value(classes, &capture, position))?;
        for bound in bounds.into_iter().flatten() {
            if let Ok(ClassUse { class, .. }) = type_or_reason(bound_type(classes, bound))?
                && !is_interface(classes, class)
            {
                return Ok(Some(class));
            }
        }
        return Ok(None);
    }
    let class = classes
        .types()
        .erasure(ty, &[])
        .and_then(|it| UpperType::of(it)?.as_class());
    Ok(class.map(|it| it.class))
}

/// The exceptions in one of `clauses` that each other one permits, which a call of one of several
/// inherited methods can throw (JLS 25 §15.12.2.5).
pub(super) fn permitted_by_all(
    classes: &ClassTable<'_>,
    clauses: &[Vec<SourceType>],
) -> Result<Vec<SourceType>, LibraryError> {
    let mut thrown = Vec::new();
    for (position, clause) in clauses.iter().enumerate() {
        'exceptions: for &exception in clause {
            classes.read(class_of_exception(exception))?;
            for (other, clause) in clauses.iter().enumerate() {
                if other != position && !is_permitted(classes, exception, clause)? {
                    continue 'exceptions;
                }
            }
            thrown.push(exception);
        }
    }
    Ok(thrown)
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
    classes.read(class_of_exception(superclass))?;
    let is_read = classes.read(class_of_exception(ty));
    let is_subclass = is_read.and_then(|()| is_subclass(classes, ty, superclass));
    Ok(is_subclass.unwrap_or(false))
}

/// Whether a method with `exceptions` has a checked one that another method, which declares the
/// exceptions `permitted`, does not permit (JLS 25 §8.4.8.3).
pub(super) fn has_unpermitted_exception(
    classes: &ClassTable<'_>,
    exceptions: &[SourceType],
    permitted: &[SourceType],
) -> Result<bool, LibraryError> {
    for &exception in exceptions {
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
