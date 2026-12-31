//! The members of intersection types and of type variables with several bounds (JLS 25 §4.4, §4.9),
//! and the classes that references to them name.

use super::MethodAnalyzer;
use super::attribution::{Candidates, MethodCandidate};
use crate::ast::{ExprArena, ExprId, Name};
use crate::diagnostic::SemaResult;
use crate::library::{Access, LibraryError};
use crate::sema::library_member::type_or_reason;
use crate::sema::member::{Denied, Found, FoundField, undecided_methods};
use crate::sema::relation::erasure_of_variable;
use crate::source_type::{ClassType, ClassUse, IntersectionId, SourceType, UpperType};
use crate::types::Type;

/// The class or interface of an intersection type that has a member.
struct Part {
    class: ClassType,
    is_accessible: bool,
}

impl Part {
    const OBJECT: Self = Self {
        class: ClassType::Object,
        is_accessible: true,
    };

    /// The class that a reference to a member names after `retain_accessible` kept the member.
    fn named_class(self) -> ClassType {
        assert!(self.is_accessible, "the code can use the member");
        self.class
    }
}

impl<'c> MethodAnalyzer<'_, 'c, '_> {
    /// Leave out the methods that no accessible part of the intersection type has. `access` is that
    /// of the call.
    pub(super) fn retain_accessible_methods(
        &self,
        id: IntersectionId,
        candidates: &mut Candidates<'c>,
        name: &Name,
        access: Access<'c>,
    ) -> SemaResult<()> {
        let Candidates { usable, denied } = candidates;
        self.retain_accessible(usable, denied, |it| {
            self.part_with_method(id, it, name, access)
        })
    }

    /// Leave out the fields that no accessible part of the intersection type has.
    pub(super) fn retain_accessible_fields(
        &self,
        id: IntersectionId,
        found: &mut Found<FoundField<'c>>,
        name: &Name,
        access: Access<'c>,
    ) -> Result<(), LibraryError> {
        let Found { usable, denied, .. } = found;
        self.retain_accessible(usable, denied, |it| {
            self.part_with_field(id, *it, name, access)
        })
    }

    fn retain_accessible<T, E>(
        &self,
        usable: &mut Vec<T>,
        denied: &mut Option<Denied>,
        part_with: impl Fn(&T) -> Result<Part, E>,
    ) -> Result<(), E> {
        for member in std::mem::take(usable) {
            let part = part_with(&member)?;
            if part.is_accessible {
                usable.push(member);
            } else {
                *denied = Some(Denied::Class(part.class.source_name(self.class.classes)));
            }
        }
        Ok(())
    }

    /// The class that a reference to `method`, a member of the intersection type, names. In the
    /// erasure of the type, which is its class, the JVM would not find a method of an interface.
    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    pub(super) fn part_for_method(
        &self,
        id: IntersectionId,
        method: &MethodCandidate<'c>,
        name: &Name,
        access: Access<'c>,
    ) -> SemaResult<ClassType> {
        let part = self.part_with_method(id, method, name, access)?;
        Ok(part.named_class())
    }

    /// The class that a reference to `field`, a member of the intersection type, names.
    pub(super) fn part_for_field(
        &self,
        id: IntersectionId,
        field: FoundField<'c>,
        name: &Name,
        access: Access<'c>,
    ) -> Result<ClassType, LibraryError> {
        let part = self.part_with_field(id, field, name, access)?;
        Ok(part.named_class())
    }

    /// Whether a call of `method` on a value of the type `receiver` names `Object`, although the
    /// type is an interface, which has each `public` method of `Object`, too (JLS 25 §13.1).
    /// Outside `resolve_method_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    pub(super) fn is_named_by_leftmost_object(
        &self,
        receiver: Option<SourceType>,
        method: &MethodCandidate<'c>,
    ) -> Result<bool, LibraryError> {
        let Some(receiver) = receiver else {
            return Ok(false);
        };
        Ok(self.erasure_to_object(receiver)?.is_some() && self.is_method_of_object(method)?)
    }

    /// The erasure of `ty` if that is a type variable whose leftmost bound is `Object`, or an array
    /// of one: `Object` takes the place of the variable, also if another bound gives a value its
    /// type (JLS 25 §4.6).
    pub(super) fn erasure_to_object(&self, ty: SourceType) -> Result<Option<Type>, LibraryError> {
        let classes = self.class.classes;
        if !ty.is_of_type_variable() {
            return Ok(None);
        }
        let Some((capture, position)) = classes.types().captured_variable(ty) else {
            return Ok(None);
        };
        let declared = UpperType::object();
        let leftmost = erasure_of_variable(classes, declared, ty.dims(), &capture, position);
        let erasure = type_or_reason(leftmost)?.ok();
        let is_object = |it: &SourceType| it.component(ty.dims()) == Some(SourceType::object());
        Ok(erasure.filter(is_object).map(|it| it.erasure(classes)))
    }

    /// Decide the cast of `object`, of the type `ty`, for a use that takes each object.
    /// Outside `validate_call`, whose stack frame repeats for nested calls.
    #[inline(never)]
    pub(super) fn take_any_object(
        &mut self,
        object: ExprId,
        ty: SourceType,
        exprs: &ExprArena,
    ) -> Result<(), LibraryError> {
        if self.erasure_to_object(ty)?.is_some() {
            self.take(object, Type::object(), exprs)?;
        } else {
            self.leave_unchecked(object, exprs)?;
        }
        Ok(())
    }

    fn part_with_method(
        &self,
        id: IntersectionId,
        method: &MethodCandidate<'c>,
        name: &Name,
        access: Access<'c>,
    ) -> SemaResult<Part> {
        if method.owner() == ClassType::Object || self.is_method_of_object(method)? {
            return Ok(Part::OBJECT);
        }
        self.part_with(id, |part| {
            let found = self.class.sources.members;
            let found = found.find_methods(part, &name.text, None, access)?;
            if let Some(reason) = found.undecided {
                return Err(undecided_methods(&name.text, reason, name.span));
            }
            Ok(found.usable.into_iter().any(|it| method.is_same_method(it)))
        })
    }

    /// Whether `method` was found in an interface, or in one that an intersection type induces, and
    /// is one that every interface has (JLS 25 §9.2), even if an interface declares it again.
    fn is_method_of_object(&self, method: &MethodCandidate<'c>) -> Result<bool, LibraryError> {
        let types = self.class.classes.supertypes(method.owner())?;
        // After the interfaces come the methods that they declare implicitly.
        let last = &types
            .last()
            .expect("a class is a supertype of itself")
            .record;
        let is_declared = || {
            last.jvm_method(&method.record().name, &method.record().descriptor)
                .is_some()
        };
        Ok(last.is_interface() && is_declared())
    }

    fn part_with_field(
        &self,
        id: IntersectionId,
        field: FoundField<'c>,
        name: &Name,
        access: Access<'c>,
    ) -> Result<Part, LibraryError> {
        self.part_with(id, |part| {
            let found = self
                .class
                .sources
                .members
                .find_fields(part, &name.text, access)?;
            Ok(found
                .usable
                .into_iter()
                .any(|it| it.place() == field.place()))
        })
    }

    /// The first accessible part for which `has_member` holds, or else the first one. A part that
    /// only has a subtype relation to the declaring type is not enough: its own field can hide the
    /// member, and the JVM would find that one (JVMS 25 §5.4.3.2).
    fn part_with<E: From<LibraryError>>(
        &self,
        id: IntersectionId,
        has_member: impl Fn(ClassUse) -> Result<bool, E>,
    ) -> Result<Part, E> {
        let mut inaccessible = None;
        for part in self.class.classes.intersection(id).parts() {
            if !has_member(part)? {
                continue;
            }
            let class = part.class;
            if self.class.is_accessible_type(SourceType::erased(class))? {
                return Ok(Part {
                    class,
                    is_accessible: true,
                });
            }
            inaccessible.get_or_insert(class);
        }
        Ok(Part {
            class: inaccessible.expect("each member of the type is one of a part"),
            is_accessible: false,
        })
    }
}
