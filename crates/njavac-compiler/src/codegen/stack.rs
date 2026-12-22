use std::borrow::Cow;

use crate::ast::{ArrayElement, ArrayType, ClassType, JAVA_LANG_OBJECT, PrimitiveType, Type};

/// The four JVM operand-stack computational types produced by primitive values.
/// References stay in `Type` and never enter numeric opcode selection.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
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

/// An array type as the verifier sees it: class elements are erased to the name
/// their descriptor uses, so equal verifier types compare equal here.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct StackArrayType(ArrayType);

impl StackArrayType {
    pub(super) fn new(ty: ArrayType) -> Self {
        let element = match ty.element() {
            ArrayElement::Class(ClassType::Serializable | ClassType::CloneableSerializable) => {
                ArrayElement::Class(ClassType::Object)
            }
            element @ (ArrayElement::Primitive(_)
            | ArrayElement::Class(ClassType::Object | ClassType::String)) => element,
        };
        Self(ArrayType::new(element, ty.dims_nonzero()))
    }

    pub(super) fn dims(self) -> u8 {
        self.0.dims()
    }

    pub(super) fn verifier_name(self) -> String {
        self.0.verifier_name()
    }

    pub(super) fn component(self) -> StackValue {
        StackValue::from_type(self.0.component_type()).expect("array component is never void")
    }

    /// The element type of a one-dimensional primitive array.
    pub(super) fn primitive_component(self) -> Option<PrimitiveType> {
        self.0.component_type().as_primitive()
    }

    /// JVMS 25 §4.10.1.2 covariance. Every array is an `Object`, and only
    /// `Object` and `String` remain as class elements.
    fn is_assignable_to(self, expected: Self) -> bool {
        self == expected
            || (expected.0.element() == ArrayElement::Class(ClassType::Object)
                && (self.dims() > expected.dims()
                    || (self.dims() == expected.dims()
                        && matches!(self.0.element(), ArrayElement::Class(_)))))
    }
}

/// One JVM computational value carried by the symbolic operand stack. This is
/// deliberately narrower than serialized verifier types: `Top` is not a value,
/// and uninitialized `this` is retained only for the straight-line constructor.
/// `Reference` holds class names only.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum StackValue {
    Primitive(StackTy),
    Reference(Cow<'static, str>),
    Array(StackArrayType),
    Null,
    UninitializedThis,
}

impl StackValue {
    pub(super) fn from_type(ty: Type) -> Option<Self> {
        match ty {
            Type::Void => None,
            Type::Null => Some(StackValue::Null),
            Type::Primitive(primitive) => Some(StackValue::Primitive(primitive.stack())),
            Type::Class(class) => Some(StackValue::Reference(Cow::Borrowed(class.verifier_name()))),
            Type::Array(array) => Some(StackValue::Array(StackArrayType::new(array))),
        }
    }

    pub(super) fn width(&self) -> u16 {
        match self {
            StackValue::Primitive(StackTy::Long | StackTy::Double) => 2,
            StackValue::Primitive(StackTy::Int | StackTy::Float)
            | StackValue::Reference(_)
            | StackValue::Array(_)
            | StackValue::Null
            | StackValue::UninitializedThis => 1,
        }
    }

    /// Whether this is an initialized class or array reference with a known type.
    pub(super) fn is_typed_reference(&self) -> bool {
        matches!(self, StackValue::Reference(_) | StackValue::Array(_))
    }

    /// JVMS operand-stack assignability over the closed type universe: exact
    /// equality, `Null` to any reference, any reference to `java/lang/Object`,
    /// and array covariance. `UninitializedThis` matches only itself.
    pub(super) fn is_assignable_to(&self, expected: &StackValue) -> bool {
        match (self, expected) {
            (StackValue::Null, _) => expected.is_typed_reference() || *expected == StackValue::Null,
            (StackValue::Reference(_) | StackValue::Array(_), StackValue::Reference(target))
                if target.as_ref() == JAVA_LANG_OBJECT =>
            {
                true
            }
            (StackValue::Array(actual), StackValue::Array(expected)) => {
                actual.is_assignable_to(*expected)
            }
            _ => self == expected,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU8;

    use super::*;

    fn array(element: impl Into<ArrayElement>, dims: u8) -> StackValue {
        StackValue::from_type(Type::array(element, NonZeroU8::new(dims).unwrap())).unwrap()
    }

    #[test]
    fn array_values_keep_the_verifier_name_of_their_type() {
        for class in [
            ClassType::Object,
            ClassType::String,
            ClassType::Serializable,
            ClassType::CloneableSerializable,
        ] {
            for dims in [1, 2, 255] {
                let ty = ArrayType::new(class.into(), NonZeroU8::new(dims).unwrap());
                assert_eq!(
                    StackArrayType::new(ty).verifier_name(),
                    ty.verifier_name(),
                    "{ty:?}"
                );
            }
        }
        assert_eq!(
            array(ClassType::Serializable, 2),
            array(ClassType::Object, 2)
        );
        assert_eq!(
            array(ClassType::CloneableSerializable, 1),
            array(ClassType::Object, 1)
        );
        assert_ne!(array(ClassType::String, 1), array(ClassType::Object, 1));
    }

    #[test]
    fn assignability_follows_array_covariance() {
        let object = StackValue::from_type(Type::object()).unwrap();
        let string = StackValue::from_type(Type::string()).unwrap();
        let int = StackValue::Primitive(StackTy::Int);
        let ints = array(PrimitiveType::Int, 1);
        let objects = array(ClassType::Object, 1);
        let strings = array(ClassType::String, 1);
        for (from, to, expected) in [
            (&ints, &object, true),
            (&ints, &string, false),
            (&ints, &objects, false),
            (&ints, &array(PrimitiveType::Long, 1), false),
            (
                &array(PrimitiveType::Boolean, 1),
                &array(PrimitiveType::Byte, 1),
                false,
            ),
            (&array(PrimitiveType::Int, 2), &objects, true),
            (
                &array(PrimitiveType::Int, 2),
                &array(ClassType::Object, 2),
                false,
            ),
            (&strings, &objects, true),
            (&objects, &strings, false),
            (&array(ClassType::String, 2), &strings, false),
            (&objects, &array(ClassType::Object, 2), false),
            (&object, &objects, false),
            (&string, &strings, false),
            (&StackValue::Null, &ints, true),
            (&StackValue::Null, &string, true),
            (&StackValue::Null, &StackValue::Null, true),
            (&ints, &StackValue::Null, false),
            (&StackValue::Null, &int, false),
            (&StackValue::Null, &StackValue::UninitializedThis, false),
            (&StackValue::UninitializedThis, &object, false),
        ] {
            assert_eq!(from.is_assignable_to(to), expected, "{from:?} to {to:?}");
        }
    }
}
