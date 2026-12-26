//! The code and the fields that the compiler adds to a class.
//!
//! The types here say what generated code does, without instructions or local slots. They are no
//! general form of a program: only this stage builds them, the next one emits them directly, and
//! code of the source stays in the syntax tree.

use crate::ast::Class;
use crate::library::{ACC_FINAL, ACC_PUBLIC, ACC_STATIC, ACC_SYNTHETIC};
use crate::primitive::PrimitiveType;
use crate::sema::{
    ASSERTIONS_DISABLED, Accessor, AccessorOperation, Analysis, Bridge, CallReceiver,
    ClassAnalysis, ResolvedInvocation, ResolvedVar,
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
    Parameter(Parameter),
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
    Call {
        target: Target<'a>,
        method: &'a ResolvedInvocation,
        args: Vec<Value<'a>>,
    },
}

/// A parameter of the method, whose type the body has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Parameter {
    /// The enclosing instance.
    Outer,
    Declared(usize),
    Captured(usize),
}

/// The object of a call, and whether its class chooses the method.
pub(crate) enum Target<'a> {
    /// The method is static.
    Static,
    /// The class of the object chooses the method.
    Virtual(Box<Value<'a>>),
    /// The call runs the named method, as `super.m()` does.
    Direct(Box<Value<'a>>),
}

pub(crate) enum Field<'a> {
    /// A field that the compiler adds to the emitted class.
    Generated(GeneratedField<'a>),
    /// A field of the source or of a class file. How the source reaches its object does not
    /// matter here.
    Resolved(ResolvedVar),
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
    if info.assertion_status.is_some() {
        fields.push(assertion_field(class));
    }
    let outer = analysis.classes().instance_outer(info.id);
    fields.extend(outer.and_then(|outer| outer_field(info, outer)));
    fields.extend(captured_fields(info));
    fields
}

/// The field that tells whether assertions are disabled.
fn assertion_field(class: &Class) -> GeneratedField<'static> {
    // An interface has only public fields (JVMS 25 §4.5).
    let visibility = if class.is_interface() { ACC_PUBLIC } else { 0 };
    GeneratedField {
        flags: visibility | ACC_STATIC | ACC_FINAL | ACC_SYNTHETIC,
        name: ASSERTIONS_DISABLED,
        ty: PrimitiveType::Boolean.into(),
    }
}

/// The field for the enclosing instance, which has the class `outer`, if the class has it.
fn outer_field(info: &ClassAnalysis, outer: ClassId) -> Option<GeneratedField<'_>> {
    Some(GeneratedField {
        flags: ACC_FINAL | ACC_SYNTHETIC,
        name: info.outer_field.as_deref()?,
        ty: Type::Class(ClassType::Source(outer)),
    })
}

/// The fields for the captured variables, in the order of the constructor parameters.
fn captured_fields(info: &ClassAnalysis) -> impl Iterator<Item = GeneratedField<'_>> {
    info.captured.iter().map(|variable| GeneratedField {
        flags: ACC_FINAL | ACC_SYNTHETIC,
        name: &variable.field,
        ty: variable.ty,
    })
}

/// Check that the enclosing instance, which has the class `outer`, is not null, and store it in
/// the field for it, if the class has one.
pub(super) fn keep_outer_instance<'a>(
    info: &'a ClassAnalysis,
    outer: ClassId,
) -> impl Iterator<Item = Operation<'a>> {
    let check = Operation::CheckNotNull(Value::Parameter(Parameter::Outer));
    let store = outer_field(info, outer).map(|field| store_parameter(field, Parameter::Outer));
    std::iter::once(check).chain(store)
}

/// Store the captured variables in the fields for them.
pub(super) fn keep_captured_variables<'a>(
    info: &'a ClassAnalysis,
) -> impl Iterator<Item = Operation<'a>> {
    let fields = captured_fields(info).enumerate();
    fields.map(|(position, field)| store_parameter(field, Parameter::Captured(position)))
}

fn store_parameter(field: GeneratedField<'_>, parameter: Parameter) -> Operation<'_> {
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
    desired_status: &'a ResolvedInvocation,
) -> Operation<'a> {
    let is_enabled = Value::Call {
        target: Target::Virtual(Box::new(Value::ClassLiteral(outermost))),
        method: desired_status,
        args: Vec::new(),
    };
    Operation::Assign {
        object: None,
        field: Field::Generated(assertion_field(class)),
        value: Value::Not(Box::new(is_enabled)),
    }
}

/// Call the target of `bridge` with the parameters, and return its result.
pub(super) fn forward(bridge: &Bridge) -> Operation<'_> {
    let Bridge { method, target, .. } = bridge;
    let types = method.parameter_types().iter();
    let args = types.zip(target.parameter_types()).enumerate();
    let args = args.map(|(index, (ty, expected))| {
        let parameter = Value::Parameter(Parameter::Declared(index));
        if ty == expected {
            parameter
        } else {
            cast(parameter, *expected)
        }
    });
    let this = Box::new(Value::This);
    let result = Value::Call {
        target: match bridge.receiver {
            CallReceiver::Super => Target::Direct(this),
            _ => Target::Virtual(this),
        },
        method: target,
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
    let object = (!accessor.is_static).then(|| match accessor.cast {
        Some(class) => cast(Value::This, Type::Class(class)),
        None => Value::This,
    });
    match &accessor.operation {
        AccessorOperation::Read(variable) => Operation::Return(Value::Read {
            object: object.map(Box::new),
            field: Field::Resolved(*variable),
        }),
        AccessorOperation::Write(variable) => Operation::Assign {
            object,
            field: Field::Resolved(*variable),
            value: Value::Parameter(Parameter::Declared(0)),
        },
        AccessorOperation::Call { method, is_super } => {
            let parameters = 0..method.parameter_types().len();
            let args = parameters.map(|index| Value::Parameter(Parameter::Declared(index)));
            Operation::Return(Value::Call {
                target: match object.map(Box::new) {
                    None => Target::Static,
                    Some(object) if *is_super => Target::Direct(object),
                    Some(object) => Target::Virtual(object),
                },
                method,
                args: args.collect(),
            })
        }
    }
}

fn cast(value: Value<'_>, target: Type) -> Value<'_> {
    Value::Cast {
        value: Box::new(value),
        target,
    }
}
