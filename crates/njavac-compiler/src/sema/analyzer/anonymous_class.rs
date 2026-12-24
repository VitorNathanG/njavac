//! Anonymous classes and their constructors (JLS 25 §15.9.5).

use std::cell::RefCell;

use super::{AnonymousCreation, ConstructorCaller, MethodAnalyzer, object_takes_no_arguments};
use crate::ast::{
    ClassId, ClassType, ExprArena, ExprId, LocalContext, Name, NewObjectExpr, Type, Visibility,
};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::sema::library_member::is_checked;
use crate::sema::subtyping::is_class_subtype;
use crate::sema::{
    CONSTRUCTOR_NAME, CallReceiver, DirectAttribution, EnclosingInstance, ResolvedCall,
    ResolvedInvocation, constructor_header,
};
use crate::span::Span;

impl MethodAnalyzer<'_, '_, '_> {
    /// Validate `new T(args) { ... }` or `e.new T(args) { ... }`, where the anonymous class is at
    /// `position` of the program (JLS 25 §15.9.5).
    #[inline(never)]
    pub(super) fn validate_anonymous_class(
        &mut self,
        expr: ExprId,
        new_object: &NewObjectExpr,
        position: usize,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<Type> {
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
            let superclass = self.resolve_inner_class(qualifier, name, span, exprs)?;
            if !classes.has_supertypes(class) {
                let found = &mut self.expr_facts.superclasses;
                found.add(position, superclass.index(), unknown_before);
                for &arg in args {
                    self.validate_expr_value(arg, span, exprs)?;
                }
                let ty = Type::Class(ClassType::Source(superclass));
                self.record_expr_facts(expr, exprs, ty, DirectAttribution::Leaf);
                return Ok(ty);
            }
            assert_eq!(classes.superclass(class), ClassType::Source(superclass));
            let outer = classes.instance_outer(superclass);
            let outer = outer.expect("the superclass is an inner class");
            qualifier_type = Some(Type::Class(ClassType::Source(outer)));
        }
        let (params, mut thrown) =
            self.select_anonymous_superclass(class, name, args, span, exprs)?;

        let creation = AnonymousCreation {
            name,
            params,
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

        let mut types: Vec<Type> = args
            .iter()
            .map(|&it| self.expr_facts.expr_type(it))
            .collect();
        let mut params = creation.params;
        if let Some(ty) = qualifier_type {
            params.insert(0, ty);
            types.insert(0, ty);
        }
        let header = constructor_header(
            classes,
            Visibility::PackagePrivate,
            classes.instance_outer(class),
            params,
            self.throws_clause(thrown)?,
        );
        let this_class = self.class.this_class();
        let enclosing = self.implicit_instance(class, Some(this_class), name)?;
        let class_type = ClassType::Source(class);
        let receiver = CallReceiver::NewObject;
        let call = ResolvedCall::declared(classes, class_type, receiver, &header, &types);
        let call = call.with_enclosing(enclosing);
        self.expr_facts.set_anonymous_constructor(class, header);
        let user = (this_class, !self.has_this);
        let captures = &mut self.expr_facts.captures;
        captures.add_creation(classes, user, class, span);
        let ty = Type::Class(class_type);
        self.record_call(expr, ty, call, exprs);
        Ok(ty)
    }

    /// Select the superclass constructor that the constructor of the anonymous class `class`
    /// calls. Return its parameters and its exceptions.
    fn select_anonymous_superclass(
        &mut self,
        class: ClassId,
        name: &Name,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(Vec<Type>, Vec<ClassType>)> {
        let classes = self.class.classes;
        let superclass = classes.superclass(class);
        let caller = ConstructorCaller::AnonymousClass(class);
        let (call, exceptions) = match superclass {
            ClassType::Object => {
                return match args {
                    [] => Ok((Vec::new(), Vec::new())),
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
                let (id, call) =
                    self.select_constructor(source, name, args, caller, span, exprs)?;
                let headers = &self.class.all.of(source).constructor_headers;
                (call, &headers[id.0].exceptions)
            }
            _ => {
                let call =
                    self.select_library_constructor(superclass, name, args, caller, span, exprs)?;
                let record = classes.record(superclass)?;
                let mut methods = record.into_iter().flat_map(|it| &it.methods);
                let selected = methods.find(|it| {
                    it.name == CONSTRUCTOR_NAME && it.descriptor == call.invocation().descriptor()
                });
                let selected = selected.expect("the class has the selected constructor");
                (call, &selected.exceptions)
            }
        };
        let exceptions = exceptions.iter().map(|it| classes.class_type(it));
        let exceptions = exceptions.collect::<Result<_, _>>()?;
        Ok((call.invocation().parameter_types().to_vec(), exceptions))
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
        let source = match superclass {
            ClassType::Source(source) => Some(source),
            _ => None,
        };
        let params = creation.params.clone();
        let invocation = ResolvedInvocation::with_outer(
            classes,
            superclass,
            CONSTRUCTOR_NAME,
            source.and_then(|it| classes.instance_outer(it)),
            params,
            Type::Void,
        );
        let call = ResolvedCall::new(CallReceiver::This, invocation, &creation.params);
        let enclosing = match source {
            Some(_) if creation.has_qualifier => Some(EnclosingInstance::Parameter),
            Some(source) => self.implicit_instance(source, classes.outer(class), creation.name)?,
            None => None,
        };
        Ok(call.with_enclosing(enclosing))
    }
}
