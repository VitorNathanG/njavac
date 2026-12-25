//! Anonymous classes and their constructors (JLS 25 §15.9.5).

use std::cell::RefCell;

use super::{AnonymousCreation, ConstructorCaller, MethodAnalyzer, object_takes_no_arguments};
use crate::ast::{
    ClassId, ClassType, ExprArena, ExprId, LocalContext, Name, NewObjectExpr, Type, Visibility,
};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::sema::library_member::{is_checked, parameter_types};
use crate::sema::overriding::erased_exceptions;
use crate::sema::subtyping::is_class_subtype;
use crate::sema::{
    Arguments, CONSTRUCTOR_NAME, CallReceiver, DirectAttribution, EnclosingInstance, ResolvedCall,
    ResolvedInvocation, SourceType, constructor_header,
};

/// The constructor that the one of an anonymous class calls.
struct SuperclassConstructor {
    params: Vec<SourceType>,
    /// The parameters in its declaration, which the descriptor has.
    erased_params: Vec<Type>,
    is_variable_arity: bool,
    /// The arguments of the creation for these parameters.
    arguments: Arguments,
    exceptions: Vec<ClassType>,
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
        let name = &new_object.class.name;
        let place = classes.local_scope(class);
        let place = place.expect("an anonymous class has a place");
        if self.early_construction && place.context != LocalContext::ConstructorCall {
            let message = "an anonymous class before the constructor call is unsupported";
            return Err(Diagnostic::unsupported_semantic(name.span, message).into());
        }
        let args = &new_object.args;
        let mut qualifier_type = None;
        if let Some(qualifier) = new_object.qualifier {
            let unknown_before = self.expr_facts.superclasses.unknown_count();
            let superclass = self.resolve_inner_class(qualifier, name, exprs)?;
            if !classes.has_supertypes(class) {
                let found = &mut self.expr_facts.superclasses;
                found.add(position, superclass.internal_name(classes), unknown_before);
                for &arg in args {
                    self.validate_argument(arg, exprs)?;
                }
                let ty = SourceType::class(superclass);
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                return Ok(ty);
            }
            assert_eq!(classes.superclass(class), superclass);
            let outer = classes.enclosing_instance(superclass)?;
            let outer = outer.expect("the superclass is an inner class");
            qualifier_type = Some(SourceType::class(outer));
        }
        let selected = self.select_anonymous_superclass(class, name, args, exprs)?;
        let SuperclassConstructor {
            params,
            erased_params,
            is_variable_arity,
            mut arguments,
            exceptions: mut thrown,
        } = selected;

        let creation = AnonymousCreation {
            name,
            params,
            super_params: erased_params,
            has_qualifier: qualifier_type.is_some(),
            thrown: RefCell::default(),
        };
        let environment = self.environment(class, Some(&creation));
        self.class
            .analyze_local_class(&environment, exprs, self.expr_facts)?;
        for exception in creation.thrown.into_inner() {
            self.check_exception(exception, name.span, &"an initializer of the class body")?;
            thrown.push(exception);
        }

        let mut params = creation.params;
        if let Some(ty) = qualifier_type {
            params.insert(0, ty);
            arguments.count += 1;
        }
        let header = constructor_header(
            classes,
            Visibility::PackagePrivate,
            classes.instance_outer(class),
            params,
            is_variable_arity,
            self.throws_clause(thrown)?,
        );
        let this_class = self.class.this_class();
        let enclosing = self.implicit_instance(ClassType::Source(class), Some(this_class), name)?;
        let class_type = ClassType::Source(class);
        let receiver = CallReceiver::NewObject;
        let call = ResolvedCall::declared(classes, class_type, receiver, &header, arguments);
        let call = call.with_enclosing(enclosing);
        self.expr_facts.set_anonymous_constructor(class, header);
        let user = (this_class, !self.has_this);
        let captures = &mut self.expr_facts.captures;
        captures.add_creation(classes, user, class, name.span);
        let ty = SourceType::class(class_type);
        self.record_call(expr, ty, call, exprs);
        Ok(ty)
    }

    /// Select the superclass constructor that the constructor of the anonymous class `class`
    /// calls.
    fn select_anonymous_superclass(
        &mut self,
        class: ClassId,
        name: &Name,
        args: &[ExprId],
        exprs: &ExprArena,
    ) -> SemaResult<SuperclassConstructor> {
        let classes = self.class.classes;
        let superclass = classes.superclass(class);
        let caller = ConstructorCaller::AnonymousClass(class);
        let (call, params, is_variable_arity, exceptions) = match superclass {
            ClassType::Object => {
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
            ClassType::Source(source) => {
                let (id, call) = self.select_constructor(source, name, args, caller, exprs)?;
                let headers = &self.class.all.of(source).constructor_headers;
                let selected = &headers[id.0];
                let params = selected.source_params.clone();
                (
                    call,
                    params,
                    selected.is_variable_arity,
                    selected
                        .exceptions
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>(),
                )
            }
            _ => {
                let call =
                    self.select_library_constructor(superclass, name, args, caller, exprs)?;
                let record = classes.record(superclass)?;
                let mut methods = record.into_iter().flat_map(|it| &it.methods);
                let selected = methods.find(|it| {
                    it.name == CONSTRUCTOR_NAME && it.descriptor == call.invocation().descriptor()
                });
                let selected = selected.expect("the class has the selected constructor");
                let params = parameter_types(classes, selected, false)?;
                let params = params.expect("a selected constructor has known parameters");
                (
                    call,
                    params,
                    selected.is_variable_arity(),
                    erased_exceptions(selected),
                )
            }
        };
        let exceptions = exceptions.into_iter().map(|it| classes.class_type(it));
        let exceptions = exceptions.collect::<Result<_, _>>()?;
        Ok(SuperclassConstructor {
            params,
            erased_params: call.invocation().parameter_types().to_vec(),
            is_variable_arity,
            arguments: call.arguments,
            exceptions,
        })
    }

    /// The checked exceptions among `thrown` without those that others include.
    fn throws_clause(&self, thrown: Vec<ClassType>) -> SemaResult<Vec<String>> {
        let classes = self.class.classes;
        let mut clause: Vec<ClassType> = Vec::new();
        'thrown: for exception in thrown {
            if !is_checked(classes, exception)? {
                continue;
            }
            let mut others = Vec::with_capacity(clause.len() + 1);
            for other in clause.iter().copied() {
                if is_class_subtype(classes, exception, other)? {
                    continue 'thrown;
                }
                if !is_class_subtype(classes, other, exception)? {
                    others.push(other);
                }
            }
            others.push(exception);
            clause = others;
        }
        let names = clause.iter().map(|it| it.internal_name(classes).to_owned());
        Ok(names.collect())
    }

    /// The call of the superclass constructor in that of an anonymous class.
    pub(super) fn anonymous_super_call(
        &mut self,
        creation: &AnonymousCreation<'_>,
    ) -> SemaResult<ResolvedCall> {
        let classes = self.class.classes;
        let class = self.class.this_class();
        let superclass = classes.superclass(class);
        let invocation = ResolvedInvocation::with_outer(
            classes,
            superclass,
            CONSTRUCTOR_NAME,
            classes.enclosing_instance(superclass)?,
            creation.super_params.clone(),
            Type::Void,
        );
        let arguments = Arguments::fixed(creation.params.len());
        let call = ResolvedCall::new(CallReceiver::This, invocation, arguments);
        let enclosing = match creation.has_qualifier {
            true => Some(EnclosingInstance::Parameter),
            false => self.implicit_instance(superclass, classes.outer(class), creation.name)?,
        };
        Ok(call.with_enclosing(enclosing))
    }
}
