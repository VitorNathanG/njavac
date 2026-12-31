//! Anonymous classes and their constructors (JLS 25 §15.9.5).

use super::{AnonymousCreation, ConstructorCaller, MethodAnalyzer, object_takes_no_arguments};
use crate::ast::{ExprArena, ExprId, Name, NewObjectExpr, Visibility};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::sema::completion::{Bodies, Group};
use crate::sema::throws::{constructor_clause, read_exceptions};
use crate::sema::{
    Arguments, CallReceiver, EnclosingInstance, Parameters, ResolvedCall, ResolvedInvocation,
    constructor_header,
};
use crate::source_type::{ClassId, ClassType, SourceType};
use crate::types::{CodeContext, Type};

/// The constructor that the one of an anonymous class calls.
struct SuperclassConstructor {
    params: Vec<SourceType>,
    /// The parameters in its declaration, which the descriptor has.
    erased_params: Vec<Type>,
    is_variable_arity: bool,
    /// The arguments of the creation for these parameters.
    arguments: Arguments,
    exceptions: Vec<SourceType>,
}

impl MethodAnalyzer<'_, '_, '_> {
    /// Validate `new T(args) { ... }` or `e.new T(args) { ... }`, where the anonymous class is at
    /// `position` of the program (JLS 25 §15.9.5).
    #[inline(never)]
    pub(super) fn validate_anonymous_class(
        &mut self,
        expr: ExprId,
        new_object: &NewObjectExpr,
        position: usize,
        exprs: &ExprArena,
    ) -> SemaResult<SourceType> {
        let classes = self.class.classes;
        let class = classes.at(position);
        let name = new_object.class.simple_name();
        let place = classes.local_scope(class);
        let place = place.expect("an anonymous class has a place");
        // Only the classes in the constructor call itself are recorded as early.
        if self.is_early() && place.context != CodeContext::EarlyConstruction {
            let message = "an anonymous class before the constructor call is unsupported";
            return Err(Diagnostic::unsupported_semantic(name.span, message).into());
        }
        let args = &new_object.args;
        let lists;
        let mut sources = self.class.sources;
        let mut qualifier_type = None;
        let mut outer_type = None;
        if let Some(qualifier) = new_object.qualifier {
            let (ty, superclass) = self.resolve_inner_class(qualifier, name, exprs)?;
            let superclass = superclass.class;
            qualifier_type = Some(ty);
            let group = Group { class, superclass };
            // The checks of the class do not see the captures of the expression around it.
            let types = self.class.classes.types();
            let around = types.start_statement(types.next_capture());
            let completed = self.class.complete_group(group, self.expr_facts);
            types.end_statement(around);
            lists = completed?;
            sources.bodies = Bodies {
                start: position,
                lists: &lists,
            };
            let outer = classes.enclosing_instance(superclass)?;
            let outer = outer.expect("the superclass is an inner class");
            outer_type = Some(Type::Class(outer));
        }
        let caller = ConstructorCaller::AnonymousClass(class, sources.scope(class).access);
        let selected =
            self.select_anonymous_superclass(class, name, args, caller, qualifier_type, exprs)?;
        let SuperclassConstructor {
            params,
            erased_params,
            is_variable_arity,
            arguments,
            exceptions,
        } = selected;

        let creation = AnonymousCreation {
            name,
            params,
            super_params: erased_params,
            has_qualifier: qualifier_type.is_some(),
        };
        let environment = self.environment(class, Some(&creation));
        let events = &mut self.expr_facts.exceptions;
        events.begin_anonymous_class(class, name.span);
        self.class
            .analyze_local_class(&environment, sources.bodies, exprs, self.expr_facts)?;
        self.expr_facts.exceptions.end_anonymous_class();

        let header = constructor_header(
            classes,
            Visibility::PackagePrivate,
            classes.instance_outer(class),
            outer_type,
            creation.params,
            is_variable_arity,
            constructor_clause(classes, exceptions)?,
        );
        let this_class = self.class.this_class();
        let enclosing =
            self.implicit_instance(ClassType::Source(class), self.scope.around(), name)?;
        let invocation = ResolvedInvocation::constructor(
            classes,
            ClassType::Source(class),
            header.parameters.clone(),
        );
        let call = ResolvedCall::new(CallReceiver::NewObject, invocation, arguments);
        let call = call.with_enclosing(enclosing);
        self.expr_facts.set_anonymous_constructor(class, header);
        let user = (this_class, self.is_static());
        let captures = &mut self.expr_facts.captures;
        captures.add_creation(classes, user, class, name.span);
        let ty = classes.type_in_body(class).into();
        self.record_call(expr, ty, call, exprs);
        Ok(ty)
    }

    /// Select the superclass constructor that the constructor of the anonymous class `class`
    /// calls. The expression that gives the enclosing instance has the type `qualifier`.
    fn select_anonymous_superclass(
        &mut self,
        class: ClassId,
        name: &Name,
        args: &[ExprId],
        caller: ConstructorCaller<'_>,
        qualifier: Option<SourceType>,
        exprs: &ExprArena,
    ) -> SemaResult<SuperclassConstructor> {
        let classes = self.class.classes;
        let superclass = classes.superclass(class);
        let superclass_type = classes.declared_supertype(class, superclass);
        if superclass == ClassType::Object {
            return match args {
                [] => Ok(SuperclassConstructor {
                    params: Vec::new(),
                    erased_params: Vec::new(),
                    is_variable_arity: false,
                    arguments: Arguments::fixed(0),
                    exceptions: Vec::new(),
                }),
                _ if classes.parents(class).interfaces.is_empty() => {
                    Err(object_takes_no_arguments(name.span).into())
                }
                _ => {
                    let message = "an anonymous class of an interface takes no arguments";
                    Err(Diagnostic::semantic(name.span, message).into())
                }
            };
        }
        let (selected, call) =
            self.select_constructor(superclass_type, name, args, caller, qualifier, exprs)?;
        let record = selected.record();
        let is_variable_arity = record.is_variable_arity();
        let exceptions = read_exceptions(classes, record)?;
        Ok(SuperclassConstructor {
            params: selected
                .known_parameters()
                .iter()
                .map(|it| it.target)
                .collect(),
            erased_params: call.invocation().parameter_types().to_vec(),
            is_variable_arity,
            arguments: call.arguments,
            exceptions,
        })
    }

    /// The call of the superclass constructor in that of an anonymous class.
    pub(super) fn anonymous_super_call(
        &mut self,
        creation: &AnonymousCreation<'_>,
    ) -> SemaResult<ResolvedCall> {
        let classes = self.class.classes;
        let class = self.class.this_class();
        let superclass = classes.superclass(class);
        let enclosing = classes.enclosing_instance(superclass)?.map(Type::Class);
        let parameters = Parameters::of_constructor(enclosing, None, creation.super_params.clone());
        let invocation = ResolvedInvocation::constructor(classes, superclass, parameters);
        let arguments = Arguments::fixed(creation.params.len());
        let call = ResolvedCall::new(CallReceiver::This, invocation, arguments);
        let enclosing = match creation.has_qualifier {
            true => Some(EnclosingInstance::Qualifier),
            false => {
                let around = self.scope.around().skip(1);
                self.implicit_instance(superclass, around, creation.name)?
            }
        };
        Ok(call.with_enclosing(enclosing))
    }
}
