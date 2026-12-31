//! The methods that box and unbox a value.

use crate::primitive::PrimitiveType;
use crate::sema::{InvocationMode, ResolvedInvocation};
use crate::source_type::ClassType;
use crate::types::{ClassTable, Type};

/// The static method of `wrapper` that boxes a value (JLS 25 §5.1.7).
pub(crate) fn boxing_call(
    classes: &ClassTable<'_>,
    wrapper: ClassType,
    value: PrimitiveType,
) -> ResolvedInvocation {
    let result = Type::Class(wrapper);
    ResolvedInvocation::new(
        classes,
        InvocationMode::Static,
        wrapper,
        "valueOf",
        vec![value.into()],
        result,
    )
}

/// The method of `wrapper` that returns its value (JLS 25 §5.1.8).
pub(crate) fn unboxing_call(
    classes: &ClassTable<'_>,
    wrapper: ClassType,
    value: PrimitiveType,
) -> ResolvedInvocation {
    let name = format!("{}Value", value.source_name());
    ResolvedInvocation::new(
        classes,
        InvocationMode::Virtual,
        wrapper,
        name,
        Vec::new(),
        value.into(),
    )
}
