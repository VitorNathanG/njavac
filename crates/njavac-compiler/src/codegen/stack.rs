use std::borrow::Cow;

use crate::ast::{PrimitiveType, Type};

/// The four JVM operand-stack computational types produced by primitive values.
/// References stay in `Type` and never enter numeric opcode selection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum StackTy {
    Int,
    Long,
    Float,
    Double,
}

impl PrimitiveType {
    /// The JVM computational type this value occupies. The sub-int types
    /// (`boolean`/`char`/`byte`/`short`) are all `Int` on the operand stack.
    pub(super) fn stack(self) -> StackTy {
        match self {
            PrimitiveType::Long => StackTy::Long,
            PrimitiveType::Float => StackTy::Float,
            PrimitiveType::Double => StackTy::Double,
            _ => StackTy::Int,
        }
    }
}

/// One JVM computational value carried by the symbolic operand stack. This is
/// deliberately narrower than serialized verifier types: `Top` is not a value,
/// and uninitialized `this` is retained only for the straight-line constructor.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum StackValue {
    Primitive(StackTy),
    Reference(Cow<'static, str>),
    UninitializedThis,
}

impl StackValue {
    pub(super) fn from_type(ty: &Type) -> Option<Self> {
        match ty {
            Type::Void => None,
            Type::Primitive(primitive) => Some(StackValue::Primitive(primitive.stack())),
            Type::Class(name) => Some(StackValue::Reference(name.clone())),
            Type::Array(_) => Some(StackValue::Reference(Cow::Owned(
                ty.verifier_name().expect("array lost its verifier name"),
            ))),
        }
    }

    pub(super) fn width(&self) -> u16 {
        match self {
            StackValue::Primitive(StackTy::Long | StackTy::Double) => 2,
            StackValue::Primitive(StackTy::Int | StackTy::Float)
            | StackValue::Reference(_)
            | StackValue::UninitializedThis => 1,
        }
    }
}
