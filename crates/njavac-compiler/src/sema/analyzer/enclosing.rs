//! The instances of enclosing classes that code of an inner class has, and those that a
//! constructor of an inner class takes (JLS 25 §8.1.3).

use super::type_variables::MemberKind;
use super::{ActiveTarget, MethodAnalyzer, unknown_symbol};
use crate::ast::{ExprArena, ExprId, ExprKind, Name, QualifiedName};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::InnerClassRecord;
use crate::sema::EnclosingInstance;
use crate::sema::library_member::member_classes;
use crate::sema::subtyping::is_reference_subtype;
use crate::source_type::{ClassId, ClassType, ClassUse, SourceType, UpperType};
use crate::span::Span;

impl MethodAnalyzer<'_, '_, '_> {
    /// Whether the code has an instance of the class `target`, which encloses it. The instance
    /// of the own class can be uninitialized.
    pub(super) fn reaches_instance(&self, target: ClassId) -> bool {
        self.reached_classes().any(|it| it == target)
    }

    /// Whether no static context is between the code and the body of `target`, which is around
    /// it. The code can still lack an instance of `target`, in a constructor call of it.
    pub(super) fn shares_context(&self, target: ClassId) -> bool {
        let classes = self.class.classes;
        let this_class = Some(self.class.this_class()).filter(|_| self.has_this);
        let mut around = std::iter::successors(this_class, |&it| {
            classes.outer(it).filter(|_| classes.continues_context(it))
        });
        around.any(|it| it == target)
    }

    /// Why the code does not reach an instance of `target`, which is around it.
    pub(super) fn why_unreachable(&self, target: ClassId) -> &'static str {
        if self.shares_context(target) {
            "before the constructor call returns"
        } else {
            "from a static context"
        }
    }

    /// The classes of which the code has an instance, the own one first.
    pub(super) fn reached_classes(&self) -> impl Iterator<Item = ClassId> {
        let this_class = Some(self.class.this_class()).filter(|_| self.has_this);
        std::iter::successors(this_class, |&it| self.class.classes.instance_outer(it))
    }

    /// Whether the code has an initialized instance of `target`.
    pub(super) fn has_instance(&self, target: ClassId) -> bool {
        let is_uninitialized = self.early_construction && target == self.class.this_class();
        !is_uninitialized && self.reaches_instance(target)
    }

    /// Record that the code loads the instance of `target`, which it reaches. A constructor
    /// has the first enclosing instance as a parameter. The others are in fields.
    pub(super) fn use_instance(&mut self, target: ClassId) {
        if self.is_omitted {
            return;
        }
        let mut class = self.class.this_class();
        let mut is_parameter = self.has_outer_parameter;
        while class != target {
            if !is_parameter {
                self.expr_facts.reads_outer_field[class.index()] = true;
            }
            is_parameter = false;
            let outer = self.class.classes.instance_outer(class);
            class = outer.expect("the code reaches the instance");
        }
    }

    /// Record the use of an instance field of the enclosing class `class`. The value of a
    /// constant variable needs no instance.
    pub(super) fn use_field_instance(&mut self, class: ClassId, field: ActiveTarget) {
        let constant = match field {
            ActiveTarget::Field { id, .. } => self.class.fields[id.index()].constant_value(),
            ActiveTarget::LibraryField(id, _) => {
                self.expr_facts.library_field(id).constant.as_ref()
            }
            ActiveTarget::Local(_) | ActiveTarget::ArrayElement(_) => {
                unreachable!("the target is a field")
            }
        };
        if constant.is_none() {
            self.use_instance(class);
        }
    }

    /// Validate `name.this` (JLS 25 §15.8.4).
    #[inline(never)]
    pub(super) fn validate_qualified_this(
        &mut self,
        name: &QualifiedName,
    ) -> SemaResult<SourceType> {
        let span = name.span();
        let class = self.scope.resolve_class(name, span)?;
        let refuse = |message: String| Err(Diagnostic::semantic(span, message).into());
        let simple_name = &name.name.text;
        let mut enclosing = self.scope.enclosing_classes();
        let Some(target) = enclosing.find(|&it| ClassType::Source(it) == class) else {
            return refuse(format!("`{simple_name}` does not enclose the code"));
        };
        if !self.has_instance(target) {
            let problem = self.why_unreachable(target);
            return refuse(format!(
                "`{simple_name}.this` cannot be referenced {problem}"
            ));
        }
        self.use_instance(target);
        Ok(self.class.classes.type_in_body(target).into())
    }

    /// Whether `expr` is `C.this` for the innermost class `C`, parenthesized or not.
    pub(super) fn names_own_instance(&self, expr: ExprId, exprs: &ExprArena) -> SemaResult<bool> {
        let ExprKind::This(Some(name)) = &exprs[exprs.unwrap_parens(expr)] else {
            return Ok(false);
        };
        let class = self.scope.resolve_class(name, name.span())?;
        Ok(class == ClassType::Source(self.class.this_class()))
    }

    /// Check that a value of type `ty` can be the enclosing instance of an object of the class
    /// `name`.
    fn require_enclosing_type(&self, ty: UpperType, name: &Name) -> SemaResult<()> {
        if ty.as_intersection().is_some() {
            let message = format!(
                "using `{}` of a value of type `{}` is unsupported",
                name.text,
                ty.ty().source_name(self.class.classes)
            );
            return Err(Diagnostic::unsupported_semantic(name.span, message).into());
        }
        self.require_accessible_type(ty, name)
    }

    /// The type of `qualifier`, and that of the object that `qualifier.new name()` creates
    /// (JLS 25 §15.9.1).
    #[inline(never)]
    pub(super) fn resolve_inner_class(
        &mut self,
        qualifier: ExprId,
        name: &Name,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, ClassUse)> {
        let ty = self.validate_expr_value(qualifier, exprs)?;
        let upper = self.class.classes.upper(ty);
        self.require_enclosing_type(upper, name)?;
        self.require_no_private_member(qualifier, ty, name, MemberKind::Class, exprs)?;
        let member = match upper.as_class() {
            Some(it) => self.scope.created_member(it, name)?,
            None => None,
        };
        let member = member.ok_or_else(|| unknown_symbol(name))?;
        if self
            .class
            .classes
            .enclosing_instance(member.class)?
            .is_none()
        {
            let message = format!("`{}` is static and takes no enclosing instance", name.text);
            return Err(Diagnostic::semantic(name.span, message).into());
        }
        Ok((ty, member))
    }

    /// The enclosing instance for `inner`, called `name`, without a qualifier: that of the
    /// class around a local class, or of the innermost class from `innermost` outwards of
    /// which `inner` is a member (JLS 25 §8.8.7.1, §15.9.2). None if `inner` takes no
    /// enclosing instance.
    pub(super) fn implicit_instance(
        &mut self,
        inner: ClassType,
        innermost: Option<ClassId>,
        name: &Name,
    ) -> SemaResult<Option<EnclosingInstance>> {
        let classes = self.class.classes;
        if let ClassType::Source(inner) = inner
            && classes.local_scope(inner).is_some()
        {
            return match classes.instance_outer(inner) {
                Some(outer) if self.has_instance(outer) => {
                    self.use_instance(outer);
                    Ok(Some(EnclosingInstance::Current(outer)))
                }
                Some(_) => Err(needs_instance(name).into()),
                None if self.shares_static_context(inner) => Ok(None),
                None => {
                    let message = format!(
                        "the local class `{}` cannot be created or extended from another static context",
                        name.text
                    );
                    Err(Diagnostic::semantic(name.span, message).into())
                }
            };
        }
        let Some(outer) = classes.enclosing_instance(inner)? else {
            return Ok(None);
        };
        let outer = outer.internal_name(classes);
        let binary_name = inner.internal_name(classes);
        let simple_name = match inner {
            ClassType::Source(inner) => classes.simple_name(inner),
            _ => {
                let own = classes.record(inner)?.own_inner_class();
                let name = own.and_then(|it| it.name.as_deref());
                name.expect("the source names the class")
            }
        };
        for class in std::iter::successors(innermost, |&it| classes.outer(it)) {
            let access = self.scope.access;
            let members = member_classes(classes, ClassType::Source(class), simple_name, access)?;
            // Class files can disagree about the class of which `inner` is a member.
            let is_member = |it: &&InnerClassRecord| {
                it.class == binary_name && it.outer.as_deref() == Some(outer)
            };
            if members.iter().any(is_member) {
                if !self.has_instance(class) {
                    break;
                }
                self.use_instance(class);
                return Ok(Some(EnclosingInstance::Current(class)));
            }
        }
        Err(needs_instance(name).into())
    }

    /// The enclosing instance that a constructor passes to one of `superclass`, which
    /// `qualifier` gives in `qualifier.super()` (JLS 25 §8.8.7.1), and the type of `qualifier`.
    pub(super) fn superclass_instance(
        &mut self,
        superclass: ClassType,
        qualifier: Option<ExprId>,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(Option<EnclosingInstance>, Option<SourceType>)> {
        let classes = self.class.classes;
        let Some(qualifier) = qualifier else {
            let name = self.class_name_at(superclass, span);
            let innermost = classes.outer(self.class.this_class());
            let enclosing = self.implicit_instance(superclass, innermost, &name)?;
            return Ok((enclosing, None));
        };
        let span = exprs.span(qualifier);
        let ty = self.validate_expr_value(qualifier, exprs)?;
        let name = self.class_name_at(superclass, span);
        let Some(outer) = classes.enclosing_instance(superclass)? else {
            let message = format!("`{}` takes no enclosing instance", name.text);
            return Err(Diagnostic::semantic(span, message).into());
        };
        let upper = classes.upper(ty);
        self.require_enclosing_type(upper, &name)?;
        let outer = UpperType::erased(outer);
        if upper.as_class().is_none() || !is_reference_subtype(classes, upper, outer)? {
            let message = format!(
                "the enclosing instance of `{}` must be a `{}`, not a `{}`",
                name.text,
                outer.ty().source_name(classes),
                ty.source_name(classes)
            );
            return Err(Diagnostic::semantic(span, message).into());
        }
        Ok((Some(EnclosingInstance::Qualifier), Some(ty)))
    }
}

pub(super) fn needs_instance(class: &Name) -> Diagnostic {
    let message = format!(
        "`{}` is an inner class, which needs an enclosing instance",
        class.text
    );
    Diagnostic::semantic(class.span, message)
}
