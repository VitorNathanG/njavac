//! Local classes, and the variables around local and anonymous classes (JLS 25 §14.3,
//! §8.1.3).

use super::{AnonymousCreation, Environment, MethodAnalyzer};
use crate::ast::{ExprArena, ExprId, Name};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::sema::{LocalId, ResolvedVar};
use crate::source_type::{ClassId, SourceType};
use crate::span::Span;
use crate::types::{CodeContext, SurroundingClass};

impl<'c> MethodAnalyzer<'_, 'c, '_> {
    /// Analyze the local class at `position` of the program, which is in scope from here on.
    #[inline(never)]
    pub(super) fn validate_local_class(
        &mut self,
        position: usize,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        if self.is_early() {
            let message = "a local class before the constructor call is unsupported";
            return Err(Diagnostic::unsupported_semantic(span, message).into());
        }
        let class = self.class.classes.at(position);
        self.scope.innermost_mut().local_class = Some(class);
        let environment = self.environment(class, None);
        self.class.analyze_local_class(
            &environment,
            self.class.sources.bodies,
            exprs,
            self.expr_facts,
        )
    }

    /// The variables that the code of `class`, which is declared here, can name.
    pub(super) fn environment<'e>(
        &self,
        class: ClassId,
        creation: Option<&'e AnonymousCreation<'e>>,
    ) -> Environment<'e>
    where
        'c: 'e,
    {
        let locals = self.scopes.iter().flatten();
        Environment {
            class,
            variables: locals.map(|(name, &local)| (name.clone(), local)).collect(),
            parent: self.class.environment,
            creation,
        }
    }

    /// Read the variable `id`, which is around the local or anonymous class `around`, as the name
    /// `expr`.
    pub(super) fn read_outer_variable(
        &mut self,
        expr: ExprId,
        name: &Name,
        around: &SurroundingClass,
        id: LocalId,
    ) -> SemaResult<SourceType> {
        let refuse = |problem: &str| {
            let message = format!("local `{}` {problem}", name.text);
            Err(Diagnostic::semantic(name.span, message).into())
        };
        // The code cannot use the variable if it is in a static member, a static class or an
        // interface inside the scope of the variable (JLS 25 §6.5.6.1). `around` itself can be the
        // interface.
        let is_static = self.class.classes.is_static(around.class);
        if is_static || around.context == CodeContext::Static {
            return refuse("cannot be referenced from a static context");
        }
        let user = self.class.this_class();
        self.expr_facts.captures.add_use(id, user);
        self.expr_facts
            .record_variable(expr, ResolvedVar::Local(id));
        Ok(self.local_type(id))
    }

    /// Whether code here can call a constructor of `class`, a local class of a static context:
    /// if no other static context is between (JLS 25 §8.8.7.1, §15.9.2).
    pub(super) fn shares_static_context(&self, class: ClassId) -> bool {
        let declaring = self.class.classes.outer(class);
        let mut inside = self
            .scope
            .around()
            .take_while(|it| Some(it.class) != declaring);
        inside.all(|it| !it.is_in_static_member)
    }
}
