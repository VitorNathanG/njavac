use std::cmp::Ordering;

use crate::ast::{ArrayElement, ArrayType, ClassTable, ClassType, PrimitiveType, Type};
use crate::library::{CLONEABLE, SERIALIZABLE};

use super::instruction::InstructionAnchor;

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
        Self(ty.erased())
    }

    pub(super) fn dims(self) -> u8 {
        self.0.dims()
    }

    pub(super) fn internal_name(self, classes: &ClassTable<'_>) -> String {
        self.0.internal_name(classes)
    }

    pub(super) fn component(self) -> StackValue {
        StackValue::from_type(self.0.component_type()).expect("array component is never void")
    }

    /// The element type of a one-dimensional primitive array.
    pub(super) fn primitive_component(self) -> Option<PrimitiveType> {
        self.0.component_type().as_primitive()
    }

    /// JVMS 25 §4.10.1.2 covariance.
    fn is_assignable_to(self, expected: Self, classes: &ClassTable<'_>) -> bool {
        if self == expected {
            return true;
        }
        let ArrayElement::Class(expected_class) = expected.0.element() else {
            return false;
        };
        match (self.dims().cmp(&expected.dims()), self.0.element()) {
            (Ordering::Equal, ArrayElement::Class(class)) => {
                is_class_assignable(class, expected_class, classes)
            }
            (Ordering::Greater, _) => is_array_supertype(expected_class, classes),
            (Ordering::Less | Ordering::Equal, _) => false,
        }
    }
}

/// Whether the verifier widens `class` to `expected` (JVMS 25 §4.10.1.2). It lets any
/// class or interface widen to any interface.
fn is_class_assignable(class: ClassType, expected: ClassType, classes: &ClassTable<'_>) -> bool {
    if class == expected || expected == ClassType::Object {
        return true;
    }
    let ClassType::Library(expected) = expected else {
        return false;
    };
    let library = classes.library();
    if library.record(expected).is_interface() {
        return true;
    }
    let mut superclass = match class {
        ClassType::Library(class) => library.superclass(class),
        _ => None,
    };
    while let Some(class) = superclass {
        if class == expected {
            return true;
        }
        superclass = library.superclass(class);
    }
    false
}

/// Whether the verifier widens every array to `class`.
fn is_array_supertype(class: ClassType, classes: &ClassTable<'_>) -> bool {
    match class {
        ClassType::Object => true,
        ClassType::Library(class) => matches!(
            classes.library().record(class).name.as_str(),
            CLONEABLE | SERIALIZABLE
        ),
        _ => false,
    }
}

/// One JVM computational value carried by the symbolic operand stack. This is
/// deliberately narrower than serialized verifier types: `Top` is not a value.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum StackValue {
    Primitive(StackTy),
    /// A class type after erasure.
    Class(ClassType),
    Array(StackArrayType),
    Null,
    /// `this` in a constructor before the constructor it calls returns.
    UninitializedThis,
    /// An object of `class` created by the `new` instruction at `site`, before its
    /// constructor call.
    Uninitialized {
        site: InstructionAnchor,
        class: ClassType,
    },
}

impl StackValue {
    pub(super) fn from_type(ty: Type) -> Option<Self> {
        match ty {
            Type::Void => None,
            Type::Null => Some(StackValue::Null),
            Type::Primitive(primitive) => Some(StackValue::Primitive(primitive.stack())),
            Type::Class(class) => Some(StackValue::Class(class.erased())),
            Type::Array(array) => Some(StackValue::Array(StackArrayType::new(array))),
        }
    }

    pub(super) fn width(&self) -> u16 {
        match self {
            StackValue::Primitive(StackTy::Long | StackTy::Double) => 2,
            StackValue::Primitive(StackTy::Int | StackTy::Float)
            | StackValue::Class(_)
            | StackValue::Array(_)
            | StackValue::Null
            | StackValue::UninitializedThis
            | StackValue::Uninitialized { .. } => 1,
        }
    }

    /// Whether this is an initialized class or array reference with a known type.
    pub(super) fn is_typed_reference(&self) -> bool {
        matches!(self, StackValue::Class(_) | StackValue::Array(_))
    }

    /// Whether this is neither an uninitialized `this` nor an object whose
    /// constructor has not run.
    pub(super) fn is_initialized(&self) -> bool {
        !matches!(
            self,
            StackValue::UninitializedThis | StackValue::Uninitialized { .. }
        )
    }

    /// Whether a field, parameter, or result can declare this value's type.
    pub(super) fn is_declarable(&self) -> bool {
        self.is_initialized() && *self != StackValue::Null
    }

    /// JVMS operand-stack assignability: exact equality, `Null` to any reference, and
    /// reference widening. An uninitialized value matches only itself.
    pub(super) fn is_assignable_to(&self, expected: &StackValue, classes: &ClassTable<'_>) -> bool {
        match (*self, *expected) {
            (StackValue::Null, _) => expected.is_typed_reference() || *expected == StackValue::Null,
            (StackValue::Class(class), StackValue::Class(expected)) => {
                is_class_assignable(class, expected, classes)
            }
            (StackValue::Array(_), StackValue::Class(expected)) => {
                is_array_supertype(expected, classes)
            }
            (StackValue::Array(actual), StackValue::Array(expected)) => {
                actual.is_assignable_to(expected, classes)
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
        let mut classes = ClassTable::default();
        let source = ClassType::Source(classes.declare("", "C", false).unwrap());
        for class in [
            source,
            ClassType::Object,
            ClassType::String,
            ClassType::Serializable,
            ClassType::CloneableSerializable,
        ] {
            for dims in [1, 2, 255] {
                let ty = ArrayType::new(class.into(), NonZeroU8::new(dims).unwrap());
                assert_eq!(
                    StackArrayType::new(ty).internal_name(&classes),
                    ty.internal_name(&classes),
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
        assert_ne!(array(source, 1), array(ClassType::Object, 1));
    }

    #[test]
    fn assignability_follows_array_covariance() {
        let object = StackValue::from_type(Type::object()).unwrap();
        let string = StackValue::from_type(Type::string()).unwrap();
        let int = StackValue::Primitive(StackTy::Int);
        let ints = array(PrimitiveType::Int, 1);
        let objects = array(ClassType::Object, 1);
        let strings = array(ClassType::String, 1);
        let mut classes = ClassTable::default();
        let source_class = ClassType::Source(classes.declare("", "C", false).unwrap());
        let source = StackValue::Class(source_class);
        let sources = array(source_class, 1);
        let created = |site| StackValue::Uninitialized {
            site: InstructionAnchor(site),
            class: source_class,
        };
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
            (&source, &object, true),
            (&source, &string, false),
            (&object, &source, false),
            (&StackValue::Null, &source, true),
            (&ints, &source, false),
            (&sources, &source, false),
            (&sources, &object, true),
            (&sources, &objects, true),
            (&sources, &strings, false),
            (&objects, &sources, false),
            (&created(1), &created(1), true),
            (&created(1), &created(2), false),
            (&created(1), &source, false),
            (&created(1), &object, false),
            (&StackValue::Null, &created(1), false),
        ] {
            assert_eq!(
                from.is_assignable_to(to, &classes),
                expected,
                "{from:?} to {to:?}"
            );
        }
    }
}
