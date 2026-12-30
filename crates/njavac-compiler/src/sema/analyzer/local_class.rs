//! Local classes, and the variables around local and anonymous classes (JLS 25 §14.3,
//! §8.1.3).

use super::{
    AnonymousCreation, Assignments, Environment, MethodAnalyzer, OuterVariable, VisibleVariable,
};
use crate::ast::{ExprArena, ExprId, Name};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::sema::ResolvedVar;
use crate::source_type::{ClassId, SourceType};
use crate::span::Span;
use crate::types::LocalContext;

impl<'c> MethodAnalyzer<'_, 'c, '_> {
    /// Analyze the local class at `position` of the program, which is in scope from here on.
    #[inline(never)]
    pub(super) fn validate_local_class(
        &mut self,
        position: usize,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        if self.early_construction {
            let message = "a local class before the constructor call is unsupported";
            return Err(Diagnostic::unsupported_semantic(span, message).into());
        }
        let class = self.class.classes.at(position);
        self.scope.local_class = Some(class);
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
        &mut self,
        class: ClassId,
        creation: Option<&'e AnonymousCreation<'e>>,
    ) -> Environment<'e>
    where
        'c: 'e,
    {
        self.add_outer_variables();
        let ids = &self.outer_variables;
        let mut environment = Environment {
            class,
            variables: Default::default(),
            parent: self.class.environment,
            creation,
        };
        for scope in &self.scopes {
            for (name, local) in &scope.symbols {
                let known = ids.binary_search_by_key(&local.id, |it| it.1);
                let variable = VisibleVariable {
                    id: ids[known.expect("a local in scope is known")].0,
                    is_assigned: self.flow.da.contains(local.active),
                };
                environment.variables.insert(name.clone(), variable);
            }
        }
        environment
    }

    /// Give each local in scope an identity that code of local classes can use.
    fn add_outer_variables(&mut self) {
        let last = self.outer_variables.last().map(|it| it.1);
        let locals = self.scopes.iter().flat_map(|it| it.symbols.values());
        let locals = locals.map(|it| it.id);
        let mut added: Vec<_> = locals.filter(|&it| Some(it) > last).collect();
        added.sort_unstable();
        for id in added {
            let local = &self.locals[id.0];
            let handler = self.handlers.iter().find(|it| it.is_for(id));
            let variable = OuterVariable {
                name: local.name.clone(),
                ty: local.source_type,
                constant: local.constant.clone(),
                class: self.class.this_class(),
                rethrown: handler.map(|it| it.rethrown().to_vec()),
            };
            let variable = self.expr_facts.captures.add_variable(variable);
            self.outer_variables.push((variable, id));
        }
    }

    /// Read `variable`, which is around the local or anonymous class `class`, as the name `expr`.
    pub(super) fn read_outer_variable(
        &mut self,
        expr: ExprId,
        name: &Name,
        class: ClassId,
        variable: VisibleVariable,
    ) -> SemaResult<SourceType> {
        let refuse = |problem: &str| {
            let message = format!("local `{}` {problem}", name.text);
            Err(Diagnostic::semantic(name.span, message).into())
        };
        // The members of an interface are in a static context (JLS 25 §8.1.3).
        if !self.shares_context(class) || self.class.classes.is_interface(class) {
            return refuse("cannot be referenced from a static context");
        }
        if !variable.is_assigned {
            return refuse("might not have been initialized before the class");
        }
        let id = variable.id;
        let user = self.class.this_class();
        self.expr_facts.captures.add_use(id, user, name.span);
        self.expr_facts
            .record_variable(expr, ResolvedVar::Outer(id));
        Ok(self.expr_facts.captures.variable(id).ty)
    }

    /// Check that the locals which code of local classes uses are effectively final, once each
    /// assignment is known.
    pub(super) fn require_final_outer_variables(&self) -> SemaResult<()> {
        if self.outer_variables.is_empty() {
            return Ok(());
        }
        let captures = &self.expr_facts.captures;
        for (id, span) in captures.uses_after(self.first_outer_use) {
            let known = self.outer_variables.binary_search_by_key(&id, |it| it.0);
            let Ok(position) = known else {
                continue;
            };
            let local = self.outer_variables[position].1;
            if self.assignments[local.0] == Assignments::Repeated {
                let message = format!(
                    "the local `{}`, which a class in its scope uses, is neither `final` nor effectively final",
                    self.locals[local.0].name
                );
                return Err(Diagnostic::semantic(span, message).into());
            }
        }
        Ok(())
    }

    /// Whether code here can call a constructor of `class`, a local class of a static context:
    /// if no other static context is between (JLS 25 §8.8.7.1, §15.9.2).
    pub(super) fn shares_static_context(&self, class: ClassId) -> bool {
        let classes = self.class.classes;
        let declaring = classes.outer(class);
        let mut current = self.class.this_class();
        let mut is_static = !self.has_this;
        while Some(current) != declaring {
            if is_static {
                return false;
            }
            let scope = classes.local_scope(current);
            is_static = scope.is_some_and(|it| it.context == LocalContext::Static);
            let outer = classes.outer(current);
            current = outer.expect("the class of the code encloses it");
        }
        true
    }
}
