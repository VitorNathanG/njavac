use std::borrow::Cow;

use crate::ast::{JAVA_LANG_OBJECT, PrimitiveType, Type};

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
    Null,
    UninitializedThis,
}

impl StackValue {
    pub(super) fn from_type(ty: &Type) -> Option<Self> {
        match ty {
            Type::Void => None,
            Type::Null => Some(StackValue::Null),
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
            | StackValue::Null
            | StackValue::UninitializedThis => 1,
        }
    }

    /// JVMS operand-stack assignability over the closed type universe:
    /// exact equality, `Null` to any reference, and any reference to
    /// `java/lang/Object`. `UninitializedThis` matches only itself.
    pub(super) fn is_assignable_to(&self, expected: &StackValue) -> bool {
        self == expected
            || matches!(
                (self, expected),
                (StackValue::Null, StackValue::Reference(_))
            )
            || matches!(
                (self, expected),
                (StackValue::Reference(_), StackValue::Reference(target))
                    if target.as_ref() == JAVA_LANG_OBJECT
            )
    }
}
