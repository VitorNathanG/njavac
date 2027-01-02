//! The instances of enclosing classes that code of an inner class has, and those that a
//! constructor of an inner class takes (JLS 25 §8.1.3).

use super::type_variables::MemberKind;
use super::{ActiveTarget, MethodAnalyzer, unknown_symbol};
use crate::ast::{ClassTypeSyntax, ExprArena, ExprId, ExprKind, Name, QualifiedName};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::library::InnerClassRecord;
use crate::sema::EnclosingInstance;
use crate::sema::library_member::member_classes;
use crate::sema::subtyping::is_reference_subtype;
use crate::source_type::{ClassId, ClassType, ClassUse, SourceType, TypeArguments, UpperType};
use crate::span::Span;
use crate::types::{CodeContext, SurroundingClass};

impl MethodAnalyzer<'_, '_, '_> {
    /// Why the code cannot use an instance of `target`, which is around it, or `None` if it can.
    pub(super) fn why_unreachable(&self, target: ClassId) -> Option<&'static str> {
        let found = self.scope.around().find(|it| it.class == target);
        let around = found.expect("the class is around the code");
        around.context.problem()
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
    pub(super) fn use_field_instance(&mut self, class: ClassId, field: &ActiveTarget) {
        let constant = match *field {
            ActiveTarget::Field { field, .. } => self.field_constant(field),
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
        let mut around = self.scope.around();
        let Some(target) = around.find(|it| ClassType::Source(it.class) == class) else {
            return refuse(format!("`{simple_name}` does not enclose the code"));
        };
        if let Some(problem) = target.context.problem() {
            return refuse(format!(
                "`{simple_name}.this` cannot be referenced {problem}"
            ));
        }
        self.use_instance(target.class);
        Ok(self.class.classes.type_in_body(target.class).into())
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

    /// The type of `qualifier`, and that of the object that `qualifier.new created()` creates (JLS
    /// 25 §15.9.1).
    #[inline(never)]
    pub(super) fn resolve_inner_class(
        &mut self,
        qualifier: ExprId,
        created: &ClassTypeSyntax,
        exprs: &ExprArena,
    ) -> SemaResult<(SourceType, ClassUse)> {
        let name = created.simple_name();
        let ty = self.validate_expr_value(qualifier, exprs)?;
        let upper = self.class.classes.upper(ty);
        self.require_enclosing_type(upper, name)?;
        self.require_no_private_member(ty, name, MemberKind::Class)?;
        self.refuse_other_class(ty, name)?;
        let classes = self.class.classes;
        let owner = upper.as_class().ok_or_else(|| unknown_symbol(name))?;
        let member = self.scope.created_member(owner.class, name)?;
        let (class, member) = member.ok_or_else(|| unknown_symbol(name))?;
        if classes.enclosing_instance(class)?.is_none() {
            let message = format!("`{}` is static and takes no enclosing instance", name.text);
            return Err(Diagnostic::semantic(name.span, message).into());
        }
        let member = if created.arguments.is_empty() {
            // A type variable is no parameterized type, but its bound can be one (JLS 25 §4.3,
            // §4.4).
            if !ty.is_type_variable() && classes.is_generic(class)? {
                require_raw_member(owner, name)?;
            }
            self.scope.member_use(owner, member, class)?
        } else {
            self.scope
                .member_with_arguments(owner, member, class, created)?
        };
        Ok((ty, member))
    }

    /// The enclosing instance for `inner`, called `name`, without a qualifier: that of the
    /// class around a local class, or of the first class of `around` of which `inner` is a
    /// member (JLS 25 §8.8.7.1, §15.9.2). None if `inner` takes no enclosing instance.
    pub(super) fn implicit_instance(
        &mut self,
        inner: ClassType,
        around: impl Iterator<Item = SurroundingClass>,
        name: &Name,
    ) -> SemaResult<Option<EnclosingInstance>> {
        let classes = self.class.classes;
        if let ClassType::Source(inner) = inner
            && classes.local_scope(inner).is_some()
        {
            return match classes.instance_outer(inner) {
                Some(outer) if self.why_unreachable(outer).is_none() => {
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
        for SurroundingClass { class, context, .. } in around {
            let access = self.scope.access;
            let members = member_classes(classes, ClassType::Source(class), simple_name, access)?;
            // Class files can disagree about the class of which `inner` is a member.
            let is_member = |it: &&InnerClassRecord| {
                it.class == binary_name && it.outer.as_deref() == Some(outer)
            };
            if members.iter().any(is_member) {
                if context != CodeContext::Instance {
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
            let around = self.scope.around().skip(1);
            let enclosing = self.implicit_instance(superclass, around, &name)?;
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

/// Check that the generic member class `name` of the type `owner` can be used without type
/// arguments, as one of a parameterized type cannot (JLS 25 §4.8).
fn require_raw_member(owner: ClassUse, name: &Name) -> SemaResult<()> {
    let name_text = &name.text;
    match owner.arguments {
        TypeArguments::None => Ok(()),
        TypeArguments::Given(_) | TypeArguments::Known(_) => {
            let message =
                format!("`{name_text}` needs type arguments as a member of a parameterized type");
            Err(Diagnostic::semantic(name.span, message).into())
        }
        TypeArguments::Perhaps(_) => {
            let message = format!(
                "`{name_text}` without type arguments in a value that can have a raw type is \
                 unsupported"
            );
            Err(Diagnostic::unsupported_semantic(name.span, message).into())
        }
    }
}

pub(super) fn needs_instance(class: &Name) -> Diagnostic {
    let message = format!(
        "`{}` is an inner class, which needs an enclosing instance",
        class.text
    );
    Diagnostic::semantic(class.span, message)
}
