//! The names of the fields that the compiler adds to a class. The JVM also finds these when it
//! searches for a field, so none may come before one that a class declares.

use super::FieldInfo;
use crate::library::{LibraryError, SERIALIZABLE, Supertype};
use crate::primitive::PrimitiveType;
use crate::source_type::{ClassId, ClassType};
use crate::types::{ClassTable, CodeContext, SurroundingClass, Type};

/// The name of the field that is true if the assertions of `class` are disabled.
pub(super) fn assertion_field(
    classes: &ClassTable<'_>,
    class: ClassId,
) -> Result<String, LibraryError> {
    // After a class, the JVM searches only its supertypes. After an interface, it also searches
    // the superclass of each class below, which need not be known here. No field of the Java
    // language can have this name, but the JVM permits it (JVMS 25 §4.2.2).
    let name = if classes.is_interface(class) {
        "$assertions-disabled"
    } else {
        "$assertionsDisabled"
    };
    let types = classes.supertypes(ClassType::Source(class))?;
    let ty = PrimitiveType::Boolean.into();
    let mut names = numbered(name);
    let field = names.find(|it| !declares_field(classes, types, it, ty));
    Ok(field.expect("there are more numbers than fields"))
}

/// `name`, and then `name$1`, `name$2` and so on.
fn numbered(name: &str) -> impl Iterator<Item = String> {
    let names = (1..).map(move |number: usize| format!("{name}${number}"));
    std::iter::once(name.to_owned()).chain(names)
}

/// The name of the field for the captured variable `variable` of the type `ty`, where the class
/// already has the fields `captured` for others.
pub(super) fn captured_field<'f>(
    classes: &ClassTable<'_>,
    own_fields: impl Iterator<Item = &'f FieldInfo> + Clone,
    supertypes: &[Supertype],
    captured: &[super::CapturedVariable],
    variable: &str,
    ty: Type,
) -> String {
    let name = format!("val${variable}");
    let mut names = numbered(&name);
    let field = names.find(|name| {
        !captured.iter().any(|it| it.field == *name)
            && !has_field(classes, own_fields.clone(), supertypes, name, ty)
    });
    field.expect("there are more numbers than fields")
}

/// The name of the field with the enclosing instance of `class`, if `class` is an inner class
/// and has the field. The number is that of the classes around the enclosing instance without a
/// static context between.
pub(super) fn outer_field<'f>(
    classes: &ClassTable<'_>,
    class: ClassId,
    own_fields: impl Iterator<Item = &'f FieldInfo> + Clone,
    is_read: bool,
) -> Result<Option<String>, LibraryError> {
    let Some(outer) = classes.instance_outer(class) else {
        return Ok(None);
    };
    let supertypes = if classes.has_supertypes(class) {
        classes.supertypes(ClassType::Source(class))?
    } else {
        &[]
    };
    // The serialized form of an object contains the field.
    if !is_read && !supertypes.iter().any(|it| it.record.name == SERIALIZABLE) {
        return Ok(None);
    }
    let around = classes.around(SurroundingClass::new(outer, CodeContext::Instance));
    let around = around.take_while(|it| it.context != CodeContext::Static);
    let mut name = format!("this${}", around.count() - 1);
    let ty = Type::Class(ClassType::Source(outer));
    while has_field(classes, own_fields.clone(), supertypes, &name, ty) {
        name.push('$');
    }
    Ok(Some(name))
}

/// Whether a class with the fields `own_fields` declares a field `name`, or inherits one with
/// the type `ty`. The class file names an inherited field as a member of the class that selects
/// it.
fn has_field<'f>(
    classes: &ClassTable<'_>,
    mut own_fields: impl Iterator<Item = &'f FieldInfo>,
    supertypes: &[Supertype],
    name: &str,
    ty: Type,
) -> bool {
    own_fields.any(|it| it.name == name) || declares_field(classes, supertypes, name, ty)
}

/// Whether one of `types` declares a field `name` with the type `ty`.
fn declares_field(classes: &ClassTable<'_>, types: &[Supertype], name: &str, ty: Type) -> bool {
    let mut descriptor = String::new();
    ty.write_descriptor(classes, &mut descriptor);
    let mut fields = types.iter().flat_map(|it| it.record.fields());
    fields.any(|it| it.name == name && it.descriptor == descriptor)
}
