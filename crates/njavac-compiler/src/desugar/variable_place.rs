//! Where the code of a body finds the local variables that it uses.

use super::{GeneratedField, generated};
use crate::sema::{
    ClassAnalysis, LocalId, Locals, MethodInfo, ParameterIndex, ParameterRole, Parameters,
};

pub(crate) enum VariablePlace<'a> {
    /// The body declares the variable, after this number of others.
    Local(usize),
    /// The constructor takes the value.
    Parameter(ParameterIndex),
    /// The object keeps the value.
    Field(GeneratedField<'a>),
}

/// The place of the value of `variable` for code of `body` in `class`, which can use `parameters`.
/// If the body does not declare the variable, the class captures it.
pub(crate) fn variable_place<'a>(
    variable: LocalId,
    locals: &Locals,
    body: &MethodInfo,
    class: &'a ClassAnalysis,
    parameters: &Parameters,
) -> VariablePlace<'a> {
    if let Some(position) = locals.position(variable, body) {
        return VariablePlace::Local(position);
    }
    let position = class.captured.iter().position(|it| it.id == variable);
    let position = position.expect("the class captures the variable");
    match parameters.with_role(ParameterRole::Captured).nth(position) {
        Some(parameter) => VariablePlace::Parameter(parameter),
        None => VariablePlace::Field(generated::captured_field(&class.captured[position])),
    }
}
