//! The code and the fields that the compiler adds to a class.
//!
//! The types here say what generated code does, without instructions or local slots. They are no
//! general form of a program: only this stage builds them, the next one emits them directly, and
//! code of the source stays in the syntax tree.

use super::LibraryMethod;
use crate::ast::Class;
use crate::library::{ACC_FINAL, ACC_PUBLIC, ACC_STATIC, ACC_SYNTHETIC};
use crate::primitive::PrimitiveType;
use crate::sema::{
    Accessor, AccessorOperation, Analysis, Bridge, CapturedVariable, ClassAnalysis, InvocationMode,
    ParameterIndex, ParameterRole, Parameters, ResolvedInvocation, SelectedField,
};
use crate::source_type::{ClassId, ClassType};
use crate::types::Type;

/// What a generated statement does. An object is evaluated before the value or the arguments.
pub(crate) enum Operation<'a> {
    /// Throw a `NullPointerException` if the value is null.
    CheckNotNull(Value<'a>),
    /// Store the value in a field of `object`, which is None exactly for a static field.
    Assign {
        object: Option<Value<'a>>,
        field: Field<'a>,
        value: Value<'a>,
    },
    /// Return the value. In a `void` method it is a call, which has none.
    Return(Value<'a>),
}

pub(crate) enum Value<'a> {
    This,
    /// The value of a parameter of the method.
    Parameter(ParameterIndex),
    /// The `Class` object of a class of the source.
    ClassLiteral(ClassId),
    /// The other `boolean`, computed without a jump.
    Not(Box<Value<'a>>),
    /// A checked cast, which the code has even if the value always has the type.
    Cast {
        value: Box<Value<'a>>,
        target: Type,
    },
    /// The value of a field of `object`, which is None exactly for a static field.
    Read {
        object: Option<Box<Value<'a>>>,
        field: Field<'a>,
    },
    /// The call of a method of `object`, which is None exactly for a static method.
    Call {
        object: Option<Box<Value<'a>>>,
        method: Method<'a>,
        args: Vec<Value<'a>>,
    },
}

pub(crate) enum Field<'a> {
    /// A field that the compiler adds to the emitted class.
    Generated(GeneratedField<'a>),
    /// A field of the source or of a class file. How the source reaches its object does not
    /// matter here.
    Resolved(SelectedField),
}

pub(crate) enum Method<'a> {
    Library(LibraryMethod),
    /// A method of the source or of a class file.
    Resolved(&'a ResolvedInvocation),
}

#[derive(Clone, Copy)]
pub(crate) struct GeneratedField<'a> {
    pub(crate) flags: u16,
    pub(crate) name: &'a str,
    pub(crate) ty: Type,
}

/// The fields that the compiler adds to `class`, in the order of the class file.
pub(super) fn generated_fields<'a>(
    class: &Class,
    info: &'a ClassAnalysis,
    analysis: &Analysis<'_>,
) -> Vec<GeneratedField<'a>> {
    let mut fields = Vec::new();
    let assertions = info.assertion_field.as_deref();
    fields.extend(assertions.map(|name| assertion_field(class, name)));
    let outer = analysis.classes().instance_outer(info.id);
    fields.extend(outer.and_then(|it| outer_field(info, Type::Class(ClassType::Source(it)))));
    fields.extend(captured_fields(info));
    fields
}

/// The field that tells whether assertions are disabled.
fn assertion_field<'a>(class: &Class, name: &'a str) -> GeneratedField<'a> {
    // An interface has only public fields (JVMS 25 §4.5).
    let visibility = if class.is_interface() { ACC_PUBLIC } else { 0 };
    GeneratedField {
        flags: visibility | ACC_STATIC | ACC_FINAL | ACC_SYNTHETIC,
        name,
        ty: PrimitiveType::Boolean.into(),
    }
}

/// The field for the enclosing instance, which has the type `outer`, if the class has it.
fn outer_field(info: &ClassAnalysis, outer: Type) -> Option<GeneratedField<'_>> {
    Some(GeneratedField {
        flags: ACC_FINAL | ACC_SYNTHETIC,
        name: info.outer_field.as_deref()?,
        ty: outer,
    })
}

/// The fields for the captured variables, in the order of the constructor parameters.
fn captured_fields(info: &ClassAnalysis) -> impl Iterator<Item = GeneratedField<'_>> {
    info.captured.iter().map(captured_field)
}

pub(super) fn captured_field(variable: &CapturedVariable) -> GeneratedField<'_> {
    GeneratedField {
        flags: ACC_FINAL | ACC_SYNTHETIC,
        name: &variable.field,
        ty: variable.ty,
    }
}

/// Check that the enclosing instance, which the parameter `outer` has, is not null, and store it
/// in the field for it, if the class has one.
pub(super) fn keep_outer_instance<'a>(
    info: &'a ClassAnalysis,
    parameters: &Parameters,
    outer: ParameterIndex,
) -> impl Iterator<Item = Operation<'a>> {
    let check = Operation::CheckNotNull(Value::Parameter(outer));
    let field = outer_field(info, parameters.ty(outer));
    std::iter::once(check).chain(field.map(|field| store_parameter(field, outer)))
}

/// Store the captured variables in the fields for them.
pub(super) fn keep_captured_variables<'a>(
    info: &'a ClassAnalysis,
    parameters: &'a Parameters,
) -> impl Iterator<Item = Operation<'a>> {
    let fields = captured_fields(info).zip(parameters.with_role(ParameterRole::Captured));
    fields.map(|(field, parameter)| store_parameter(field, parameter))
}

fn store_parameter(field: GeneratedField<'_>, parameter: ParameterIndex) -> Operation<'_> {
    Operation::Assign {
        object: Some(Value::This),
        field: Field::Generated(field),
        value: Value::Parameter(parameter),
    }
}

/// Set the field that tells whether assertions are disabled to
/// `!C.class.desiredAssertionStatus()` for the top-level class `C` that encloses `class`
/// (JLS 25 §14.10).
pub(super) fn determine_assertion_status<'a>(
    class: &Class,
    outermost: ClassId,
    field: &'a str,
) -> Operation<'a> {
    let is_enabled = Value::Call {
        object: Some(Box::new(Value::ClassLiteral(outermost))),
        method: Method::Library(LibraryMethod::DesiredAssertionStatus),
        args: Vec::new(),
    };
    Operation::Assign {
        object: None,
        field: Field::Generated(assertion_field(class, field)),
        value: Value::Not(Box::new(is_enabled)),
    }
}

/// Call the target of `bridge` with the parameters, and return its result.
pub(super) fn forward(bridge: &Bridge) -> Operation<'_> {
    let Bridge { method, target, .. } = bridge;
    let parameters = method.method_parameters();
    let args = parameters.with_role(ParameterRole::Declared);
    let args = args.zip(target.parameter_types());
    let args = args.map(|(index, expected)| {
        let parameter = Value::Parameter(index);
        if parameters.ty(index) == *expected {
            parameter
        } else {
            cast(parameter, *expected)
        }
    });
    let result = Value::Call {
        object: Some(Box::new(Value::This)),
        method: Method::Resolved(target),
        args: args.collect(),
    };
    Operation::Return(if bridge.casts_result {
        cast(result, method.return_type())
    } else {
        result
    })
}

/// Perform the operation of `accessor` with the parameters. Its result is returned if it has
/// one.
pub(super) fn access(accessor: &Accessor) -> Operation<'_> {
    let is_static = accessor.method.mode() == InvocationMode::Static;
    let object = (!is_static).then(|| match accessor.cast {
        Some(class) => cast(Value::This, Type::Class(class)),
        None => Value::This,
    });
    match &accessor.operation {
        AccessorOperation::Read(field) => Operation::Return(Value::Read {
            object: object.map(Box::new),
            field: Field::Resolved(*field),
        }),
        AccessorOperation::Write(field) => Operation::Assign {
            object,
            field: Field::Resolved(*field),
            value: accessor_arguments(accessor)
                .next()
                .expect("the accessor takes the value"),
        },
        AccessorOperation::Call(method) => Operation::Return(Value::Call {
            object: object.map(Box::new),
            method: Method::Resolved(method),
            args: accessor_arguments(accessor).collect(),
        }),
    }
}

fn accessor_arguments(accessor: &Accessor) -> impl Iterator<Item = Value<'_>> {
    let parameters = accessor.method.method_parameters();
    let parameters = parameters.with_role(ParameterRole::Declared);
    parameters.map(Value::Parameter)
}

fn cast(value: Value<'_>, target: Type) -> Value<'_> {
    Value::Cast {
        value: Box::new(value),
        target,
    }
}
