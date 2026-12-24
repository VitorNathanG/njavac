//! The instances of enclosing classes that code of an inner class has, and those that a
//! constructor of an inner class takes (JLS 25 §8.1.3).

use super::{ActiveTarget, MethodAnalyzer, unknown_symbol};
use crate::ast::{ClassId, ClassType, ExprArena, ExprId, ExprKind, Name, QualifiedName, Type};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::{ACC_STATIC, InnerClassRecord};
use crate::sema::EnclosingInstance;
use crate::sema::library_member::member_classes;
use crate::sema::subtyping::is_reference_subtype;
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
            ActiveTarget::LibraryField(id) => self.expr_facts.library_field(id).constant.as_ref(),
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
    pub(super) fn validate_qualified_this(&mut self, name: &QualifiedName) -> SemaResult<Type> {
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
        Ok(Type::Class(class))
    }

    /// Whether `expr` is `C.this` for the innermost class `C`, parenthesized or not.
    pub(super) fn names_own_instance(&self, expr: ExprId, exprs: &ExprArena) -> SemaResult<bool> {
        let ExprKind::This(Some(name)) = &exprs[exprs.unwrap_parens(expr)] else {
            return Ok(false);
        };
        let class = self.scope.resolve_class(name, name.span())?;
        Ok(class == ClassType::Source(self.class.this_class()))
    }

    /// The inner class that `name` denotes in `qualifier.new name()` (JLS 25 §15.9.1).
    #[inline(never)]
    pub(super) fn resolve_inner_class(
        &mut self,
        qualifier: ExprId,
        name: &Name,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<ClassType> {
        let ty = self.validate_expr_value(qualifier, span, exprs)?;
        self.require_accessible_type(ty, name)?;
        let member = match ty {
            Type::Class(class) => self.scope.member_class(class, name)?,
            _ => None,
        };
        let member = member.ok_or_else(|| unknown_symbol(name))?;
        let classes = self.class.classes;
        let is_inner = match member {
            ClassType::Source(class) => classes.instance_outer(class).is_some(),
            _ => {
                let record = classes.record(member)?;
                let entry = record.and_then(|it| it.own_inner_class());
                entry.is_some_and(|it| it.flags & ACC_STATIC == 0)
            }
        };
        if !is_inner {
            let message = format!("`{}` is static and takes no enclosing instance", name.text);
            return Err(Diagnostic::semantic(name.span, message).into());
        }
        if !matches!(member, ClassType::Source(_)) {
            return Err(library_inner_class(name).into());
        }
        Ok(member)
    }

    /// The enclosing instance for `inner`, called `name`, without a qualifier: that of the
    /// class around a local class, or of the innermost class from `innermost` outwards of
    /// which `inner` is a member (JLS 25 §8.8.7.1, §15.9.2). None if `inner` takes no
    /// enclosing instance.
    pub(super) fn implicit_instance(
        &mut self,
        inner: ClassId,
        innermost: Option<ClassId>,
        name: &Name,
    ) -> SemaResult<Option<EnclosingInstance>> {
        let classes = self.class.classes;
        let outer = classes.instance_outer(inner);
        if classes.local_scope(inner).is_some() {
            return match outer {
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
        if outer.is_none() {
            return Ok(None);
        }
        let (simple_name, binary_name) = (classes.simple_name(inner), classes.internal_name(inner));
        for class in std::iter::successors(innermost, |&it| classes.outer(it)) {
            let access = self.scope.access;
            let members = member_classes(classes, ClassType::Source(class), simple_name, access)?;
            if members.iter().any(|it| it.class == binary_name) {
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
    /// `qualifier` gives in `qualifier.super()` (JLS 25 §8.8.7.1).
    pub(super) fn superclass_instance(
        &mut self,
        superclass: ClassType,
        qualifier: Option<ExprId>,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<Option<EnclosingInstance>> {
        let classes = self.class.classes;
        let inner = match superclass {
            ClassType::Source(class) => Some(class),
            _ => None,
        };
        let Some(qualifier) = qualifier else {
            let Some(class) = inner else {
                return Ok(None);
            };
            let name = self.class_name_at(superclass, span);
            return self.implicit_instance(class, classes.outer(self.class.this_class()), &name);
        };
        let ty = self.validate_expr_value(qualifier, span, exprs)?;
        let name = self.class_name_at(superclass, span);
        let Some(outer) = inner.and_then(|it| classes.instance_outer(it)) else {
            let message = format!("`{}` takes no enclosing instance", name.text);
            return Err(Diagnostic::semantic(span, message).into());
        };
        self.require_accessible_type(ty, &name)?;
        let outer = Type::Class(ClassType::Source(outer));
        if !matches!(ty, Type::Class(_)) || !is_reference_subtype(classes, ty, outer)? {
            let message = format!(
                "the enclosing instance of `{}` must be a `{}`, not a `{}`",
                name.text,
                outer.source_name(classes),
                ty.source_name(classes)
            );
            return Err(Diagnostic::semantic(span, message).into());
        }
        Ok(Some(EnclosingInstance::Qualifier))
    }

    /// Whether the code has an instance that can enclose one of the library class `inner`.
    pub(super) fn has_library_instance(&self, inner: &InnerClassRecord) -> SemaResult<bool> {
        let Some(outer) = &inner.outer else {
            return Ok(false);
        };
        let classes = self.class.classes;
        for class in self.reached_classes().filter(|&it| self.has_instance(it)) {
            if classes.has_supertypes(class) {
                let types = classes.supertypes(ClassType::Source(class))?;
                if types.iter().any(|it| it.record.name == *outer) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

pub(super) fn needs_instance(class: &Name) -> Diagnostic {
    let message = format!(
        "`{}` is an inner class, which needs an enclosing instance",
        class.text
    );
    Diagnostic::semantic(class.span, message)
}

pub(super) fn library_inner_class(class: &Name) -> Diagnostic {
    let message = format!("creating the inner class `{}` is unsupported", class.text);
    Diagnostic::unsupported_semantic(class.span, message)
}
