//! Uses of a value whose type is a captured type variable or an array of one (JLS 25 §4.4, §5.1.10)
//! that this compiler refuses because the type variable differs from its bound there.

use super::MethodAnalyzer;
use super::attribution::RepeatableUse;
use crate::ast::{ExprArena, ExprId, Name, Visibility};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::{ACC_PRIVATE, LibraryError};
use crate::sema::relation::can_reach_other_class;
use crate::sema::subtyping::boxed_value;
use crate::source_type::{ClassType, Seen, SourceType};
use crate::span::Span;

/// The kind of member that an expression selects.
#[derive(Clone, Copy)]
pub(super) enum MemberKind {
    Field,
    Method,
    Class,
}

/// The words in a diagnostic for `ty`, a type variable or an array of one.
pub(super) fn kind_of_variable(ty: SourceType) -> &'static str {
    if ty.is_array() {
        "an array of a type variable"
    } else {
        "a type variable"
    }
}

/// Refuse `use_` of the value at `span` if its type `ty` is a type variable or an array of one.
pub(super) fn require_no_type_variable(ty: SourceType, span: Span, use_: &str) -> SemaResult<()> {
    if !ty.is_of_type_variable() {
        return Ok(());
    }
    let kind = kind_of_variable(ty);
    let message = format!("{use_} a value whose type is {kind} is unsupported");
    Err(Diagnostic::unsupported_semantic(span, message).into())
}

impl MethodAnalyzer<'_, '_, '_> {
    /// Refuse an addition of an operand whose type is a type variable with the bound `String`.
    pub(super) fn require_no_string_variable(
        &self,
        operands: [(ExprId, SourceType); 2],
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        for (expr, ty) in operands {
            if self.class.classes.upper(ty).is_string() {
                require_no_type_variable(ty, exprs.span(expr), "an addition of")?;
            }
        }
        Ok(())
    }

    /// Refuse a conditional expression without a target of which one operand has a type variable
    /// with a wrapper class as its bound, and the other one a primitive type or a wrapper class.
    /// It is a reference conditional (JLS 25 §15.25), but the reference compiler takes it as a
    /// boolean or numeric one.
    pub(super) fn require_no_wrapper_variable(
        &self,
        operands: [(ExprId, SourceType); 2],
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        let has_value = |ty: SourceType| {
            ty.as_primitive().is_some() || boxed_value(self.class.classes, ty).is_some()
        };
        if operands.iter().all(|&(_, ty)| has_value(ty)) {
            for (expr, ty) in operands {
                require_no_type_variable(ty, exprs.span(expr), "a conditional expression with")?;
            }
        }
        Ok(())
    }

    /// Refuse the selection of `name` from a value of the type `ty` if a lower bound can give it
    /// the members of another class, also one that a later expression brings.
    /// Outside `validate_expr`, whose stack frame repeats for nested expressions.
    #[inline(never)]
    pub(super) fn require_known_class(&mut self, ty: SourceType, name: &Name) -> SemaResult<()> {
        if !ty.has_members_of_bounds() {
            return Ok(());
        }
        self.settle_and_record(RepeatableUse::Member(ty, name.clone()))
    }

    /// Refuse the selection of `name` from a value of the type `ty`, if this is a type variable or
    /// an intersection type and one of the lower bounds that are `seen` can lead from it to another
    /// class. The value then has the members of that class, too (JLS 25 §4.9, §4.10.2).
    pub(super) fn refuse_other_class(
        &self,
        ty: SourceType,
        name: &Name,
        seen: Seen,
    ) -> SemaResult<()> {
        if !can_reach_other_class(self.class.classes, ty, seen) {
            return Ok(());
        }
        let message = format!(
            "the member `{}` of a value to which a lower bound of a type variable can give the \
             members of another class is unsupported",
            name.text
        );
        Err(Diagnostic::unsupported_semantic(name.span, message).into())
    }

    /// Whether `Object` has a `public` method `name` without parameters. A call without arguments
    /// selects it, or a method that overrides it, for each value (JLS 25 §15.12.2.2).
    pub(super) fn is_object_method_without_parameters(
        &self,
        name: &Name,
    ) -> Result<bool, LibraryError> {
        let object = self.class.classes.record(ClassType::Object)?;
        let mut methods = object.methods().iter();
        Ok(methods
            .any(|it| *it.name == *name.text && it.is_public() && it.descriptor.starts_with("()")))
    }

    /// Refuse the selection of `name` from a value of the type `ty`, if this is a type variable
    /// whose bound declares a private member with the name. The type variable does not have it
    /// (JLS 25 §4.4, §4.9).
    pub(super) fn require_no_private_member(
        &self,
        ty: SourceType,
        name: &Name,
        kind: MemberKind,
    ) -> SemaResult<()> {
        if !ty.is_type_variable() {
            return Ok(());
        }
        let class = self.class.classes.upper(ty).as_class();
        let Some(class) = class.and_then(|it| it.class.as_source()) else {
            return Ok(());
        };
        let members = self.class.sources.members.of(class);
        let is_private = match kind {
            MemberKind::Field => self
                .class
                .fields
                .at(members.fields.clone())
                .any(|it| *it.name == *name.text && it.visibility == Visibility::Private),
            MemberKind::Method => members
                .headers
                .methods()
                .iter()
                .any(|it| *it.name == *name.text && it.visibility == Visibility::Private),
            MemberKind::Class => {
                let class = ClassType::Source(class);
                let member = self
                    .class
                    .classes
                    .declared_member_class(class, &name.text)?;
                member.is_some_and(|it| it.entry.flags & ACC_PRIVATE != 0)
            }
        };
        if !is_private {
            return Ok(());
        }
        let message = format!(
            "the private member `{}` of the bound of a type variable is unsupported",
            name.text
        );
        Err(Diagnostic::unsupported_semantic(name.span, message).into())
    }
}
