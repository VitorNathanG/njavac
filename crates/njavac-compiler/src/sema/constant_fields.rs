//! The constant variables among the fields (JLS 25 §4.12.4).

use super::analyzer::{analyze_constant_field, unknown_symbol};
use super::constants::CompileConstant;
use super::member::NamedVariable;
use super::{
    ClassContext, ExprFacts, FieldAccess, FieldId, FieldInfo, Finality, select_chain_root,
};
use crate::ast::{ExprArena, ExprId, ExprKind, VarInit};
use crate::diagnostic::{CompileError, SemaError, SemaResult};
use crate::fxhash::FxHashSet;
use crate::source_type::{ClassUse, UpperType};

/// What is known about the initializer of a field before the bodies of its class are analyzed.
#[derive(Debug)]
pub(super) enum InitialValue {
    /// The field is not constant. An initializer is analyzed with the bodies of the class.
    Later,
    /// It is analyzed. The value is that of the field, if the field is a constant variable.
    Analyzed(Option<CompileConstant>),
    /// It, or that of a field that it uses, has this error. The error is reported where code uses
    /// the field first, or with those of its class.
    Wrong(Box<CompileError>),
}

/// What a name in an initializer is.
enum Operand {
    Constant,
    /// Constant if this field is.
    Field(FieldId),
    NotConstant,
}

/// Find the constant variables among the fields of the class of `context`, which is no member
/// class, and of its member classes. An initializer is analyzed after those of the fields that it
/// uses, and only if all of these are constant. So a long chain of constants needs no recursion,
/// and the analysis asks for no value that is not known yet. A field that depends on itself is not
/// constant.
pub(super) fn find_constant_fields(
    context: &ClassContext<'_>,
    exprs: &ExprArena,
    facts: &mut ExprFacts,
) {
    let mut entered = FxHashSet::default();
    for class in context.classes.with_member_classes(context.this_class()) {
        for position in context.sources.members.of(class).fields.clone() {
            evaluate(context, FieldId::new(position), exprs, facts, &mut entered);
        }
    }
}

/// Set the initial value of `field`, and of the fields that it depends on. A field that is reached
/// again while it is in `entered` and has no value depends on itself.
fn evaluate(
    context: &ClassContext<'_>,
    field: FieldId,
    exprs: &ExprArena,
    facts: &mut ExprFacts,
    entered: &mut FxHashSet<FieldId>,
) {
    let mut waiting = Vec::new();
    let mut next = Some(field);
    loop {
        if let Some(field) = next.take()
            && context.fields[field].initial_value.get().is_none()
        {
            let info = &context.fields[field];
            let owner = context.of_class(info.owner, context.environment);
            if !entered.insert(field) {
                set(info, InitialValue::Later);
            } else {
                match used_fields(&owner, info, exprs, facts) {
                    Ok(Some((init, operands))) => waiting.push((field, init, operands)),
                    Ok(None) => set(info, InitialValue::Later),
                    Err(error) => set(info, wrong(&owner, error)),
                }
            }
        }
        let Some((field, init, operands)) = waiting.last_mut() else {
            return;
        };
        let info = &context.fields[*field];
        // The value is known after the analysis, or as soon as one operand decides it.
        if info.initial_value.get().is_some() {
            waiting.pop();
            continue;
        }
        let Some(&operand) = operands.last() else {
            let owner = context.of_class(info.owner, context.environment);
            let value = analyze_constant_field(&owner, info, *init, exprs, facts);
            let value = value.map_or_else(|it| wrong(&owner, it), InitialValue::Analyzed);
            set(info, value);
            continue;
        };
        match context.fields[operand].initial_value.get() {
            None => next = Some(operand),
            Some(InitialValue::Later | InitialValue::Analyzed(None)) => {
                set(info, InitialValue::Later);
            }
            Some(InitialValue::Analyzed(Some(_))) => {
                operands.pop();
            }
            Some(InitialValue::Wrong(error)) => set(info, InitialValue::Wrong(error.clone())),
        }
    }
}

/// The value for an `error` in the code of the class of `context`.
fn wrong(context: &ClassContext<'_>, error: SemaError) -> InitialValue {
    InitialValue::Wrong(Box::new(error.in_unit(context.source_class().unit)))
}

fn set(field: &FieldInfo, value: InitialValue) {
    let is_new = field.initial_value.set(value).is_ok();
    assert!(is_new, "each field has one initial value");
}

/// The initializer of `field` and the fields in it, the last one first, if it can be a constant
/// expression (JLS 25 §15.29). Whether it is one depends on these fields. `context` is that of the
/// class of `field`.
fn used_fields(
    context: &ClassContext<'_>,
    field: &FieldInfo,
    exprs: &ExprArena,
    facts: &ExprFacts,
) -> SemaResult<Option<(ExprId, Vec<FieldId>)>> {
    let Some(VarInit::Expr(init)) = field.init else {
        return Ok(None);
    };
    if field.finality != Finality::NonBlankFinal || !field.source_type.is_primitive_or_string() {
        return Ok(None);
    }
    let mut fields = Vec::new();
    let mut rest = vec![init];
    while let Some(expr) = rest.pop() {
        match &exprs[expr] {
            ExprKind::IntLit(_)
            | ExprKind::LongLit(_)
            | ExprKind::FloatLit(_)
            | ExprKind::DoubleLit(_)
            | ExprKind::BoolLit(_)
            | ExprKind::CharLit(_)
            | ExprKind::StringLit(_) => {}
            ExprKind::Name(_) | ExprKind::Select { .. } => {
                match operand(context, expr, exprs, facts)? {
                    Operand::Constant => {}
                    Operand::Field(id) => fields.push(id),
                    Operand::NotConstant => return Ok(None),
                }
            }
            ExprKind::Paren(inner)
            | ExprKind::Unary { expr: inner, .. }
            | ExprKind::Cast { expr: inner, .. }
            | ExprKind::ReferenceCast { expr: inner, .. } => rest.push(*inner),
            ExprKind::Binary { left, right, .. }
            | ExprKind::Compare { left, right, .. }
            | ExprKind::Logical { left, right, .. } => rest.extend([*right, *left]),
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => rest.extend([*else_expr, *then_expr, *cond]),
            ExprKind::NullLit
            | ExprKind::ClassLiteral(_)
            | ExprKind::This(_)
            | ExprKind::Super(_)
            | ExprKind::InstanceOf { .. }
            | ExprKind::NewObject(_)
            | ExprKind::Index { .. }
            | ExprKind::NewArray(_)
            | ExprKind::Assign { .. }
            | ExprKind::CompoundAssign { .. }
            | ExprKind::Update { .. }
            | ExprKind::Call { .. } => return Ok(None),
        }
    }
    fields.reverse();
    Ok(Some((init, fields)))
}

/// What the name `expr` in an initializer of the class of `context` denotes. Only a simple name
/// and the name of a class with that of a field can be constant.
fn operand(
    context: &ClassContext<'_>,
    expr: ExprId,
    exprs: &ExprArena,
    facts: &ExprFacts,
) -> SemaResult<Operand> {
    let members = context.sources.members;
    let Some(root) = select_chain_root(exprs, expr) else {
        return Ok(Operand::NotConstant);
    };
    let variable = members.named_variable(context.scope, context.environment, root)?;
    let field = match (&exprs[expr], variable) {
        (ExprKind::Select { qualifier, name }, None) => {
            let (found, part) = context.scope.resolve_qualifier(exprs, *qualifier)?;
            if part != *qualifier {
                return Ok(Operand::NotConstant);
            }
            let permission =
                context.field_permission(UpperType::erased(found.class), FieldAccess::Direct)?;
            let field = members.find_field(ClassUse::erased(found.class), name, permission)?;
            field.ok_or_else(|| unknown_symbol(name))?
        }
        (ExprKind::Select { .. }, Some(_)) => return Ok(Operand::NotConstant),
        (_, Some(NamedVariable::Field(named))) => named.field,
        (_, Some(NamedVariable::Outer(_, variable))) => {
            return Ok(match facts.locals[variable].constant {
                Some(_) => Operand::Constant,
                None => Operand::NotConstant,
            });
        }
        (_, None) => return Err(unknown_symbol(root).into()),
    };
    Ok(match members.source_field(field) {
        Some(id) => Operand::Field(id),
        None if field.record().constant.is_some() => Operand::Constant,
        None => Operand::NotConstant,
    })
}
