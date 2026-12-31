//! The methods of the runtime library that code calls although the source does not call them and
//! the analysis does not look for them among the members of a type.

use crate::library::{
    JAVA_LANG_ASSERTION_ERROR, JAVA_LANG_CLASS, JAVA_LANG_THROWABLE, LibraryError,
};
use crate::primitive::PrimitiveType;
use crate::sema::{InvocationMode, Parameters, ResolvedInvocation};
use crate::source_type::ClassType;
use crate::types::{ClassTable, Type};

/// A method or constructor of the runtime library. No class of these is nested in another one, so
/// that a call needs no entry in `InnerClasses`.
#[derive(Clone, Copy)]
pub(crate) enum LibraryMethod {
    /// The static method of `wrapper` that boxes a value (JLS 25 §5.1.7).
    Boxing {
        wrapper: ClassType,
        value: PrimitiveType,
    },
    /// The method of `wrapper` that returns its value (JLS 25 §5.1.8).
    Unboxing {
        wrapper: ClassType,
        value: PrimitiveType,
    },
    /// `String.hashCode()`
    StringHashCode,
    /// `String.equals(Object)`
    StringEquals,
    /// `String.valueOf(Object)`
    StringValueOf,
    /// `Objects.requireNonNull(Object)`
    RequireNonNull,
    /// `Throwable.addSuppressed(Throwable)`
    AddSuppressed,
    /// `Class.desiredAssertionStatus()`
    DesiredAssertionStatus,
    /// The constructor of `AssertionError` for an `assert` statement whose message, if it has one,
    /// has the type `message` (JLS 25 §14.10).
    AssertionError { message: Option<Type> },
}

impl LibraryMethod {
    /// The call of the method. An error means that the library lacks its class, or a supertype of
    /// one whose object is thrown, or cannot read it.
    pub(crate) fn call(self, classes: &ClassTable<'_>) -> Result<ResolvedInvocation, LibraryError> {
        use InvocationMode::{Static, Virtual};
        let string = ClassType::String;
        let (mode, owner, name, parameters, result) = match self {
            Self::Boxing { wrapper, value } => (
                Static,
                wrapper,
                "valueOf",
                vec![value.into()],
                Type::Class(wrapper),
            ),
            Self::Unboxing { wrapper, value } => {
                let name = format!("{}Value", value.source_name());
                let result = value.into();
                return Ok(ResolvedInvocation::new(
                    classes,
                    Virtual,
                    wrapper,
                    name,
                    Vec::new(),
                    result,
                ));
            }
            Self::StringHashCode => (
                Virtual,
                string,
                "hashCode",
                Vec::new(),
                PrimitiveType::Int.into(),
            ),
            Self::StringEquals => {
                let result = PrimitiveType::Boolean.into();
                (Virtual, string, "equals", vec![Type::object()], result)
            }
            Self::StringValueOf => (
                Static,
                string,
                "valueOf",
                vec![Type::object()],
                Type::string(),
            ),
            Self::RequireNonNull => {
                let owner = classes.class_type("java/util/Objects")?;
                let object = Type::object();
                (Static, owner, "requireNonNull", vec![object], object)
            }
            Self::AddSuppressed => {
                let owner = classes.class_type(JAVA_LANG_THROWABLE)?;
                (
                    Virtual,
                    owner,
                    "addSuppressed",
                    vec![Type::Class(owner)],
                    Type::Void,
                )
            }
            Self::DesiredAssertionStatus => {
                let owner = classes.class_type(JAVA_LANG_CLASS)?;
                let result = PrimitiveType::Boolean.into();
                (Virtual, owner, "desiredAssertionStatus", Vec::new(), result)
            }
            Self::AssertionError { message } => {
                let owner = classes.class_type(JAVA_LANG_ASSERTION_ERROR)?;
                // The code throws the object, so its superclasses matter, too.
                classes.supertypes(owner)?;
                let parameters = message.map(message_parameter).into_iter().collect();
                let parameters = Parameters::declared_only(parameters);
                return Ok(ResolvedInvocation::constructor(classes, owner, parameters));
            }
        };
        Ok(ResolvedInvocation::new(
            classes, mode, owner, name, parameters, result,
        ))
    }
}

/// The parameter type of the constructor of `AssertionError` that takes a message of the type
/// `ty`.
fn message_parameter(ty: Type) -> Type {
    match ty {
        Type::Primitive(PrimitiveType::Byte | PrimitiveType::Short) => PrimitiveType::Int.into(),
        Type::Primitive(_) => ty,
        _ => Type::object(),
    }
}
