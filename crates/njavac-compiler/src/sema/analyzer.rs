mod accessors;
mod anonymous_class;
mod assertions;
mod attribution;
mod enclosing;
mod enhanced_for;
mod evident_arguments;
mod exceptions;
mod intersections;
mod jumps;
mod local_class;
mod resources;
mod type_variables;

use attribution::ResultUse;
use exceptions::{Clauses, Handler};
use jumps::{Arrivals, Jumps};
use type_variables::require_no_type_variable;

use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::ast::{
    ArrayInitId, Class, ClassMember, ConstructorCallee, ConstructorDecl, ExprArena, ExprId,
    ExprKind, ForInit, LocalDecl, LocalDeclId, MethodBody, MethodDecl, Name, Param, Stmt, StmtKind,
    SwitchForm, SwitchGroup, SwitchLabel, VarInit,
};
use crate::diagnostic::{Diagnostic, SemaError, SemaResult};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::java_string::JavaString;
use crate::library::Access;
use crate::primitive::PrimitiveType;
use crate::source_type::{Capture, ClassId, ClassType, SourceType, UpperType};
use crate::span::Span;
use crate::types::{CodeContext, SurroundingClass, Type};

use super::accessor::FieldUse;
use super::capture::{AnonymousCreation, Environment, OuterVariable, VariableId};
use super::constant_fields::InitialValue;
use super::constants::{CompileConstant, PrimitiveConstant};
use super::conversion::{Context, Holder, conversion};
use super::library_member::{Parameter, field_type};
use super::member::{FoundField, NamedField, NamedVariable};
use super::scope;
use super::subtyping::{boxed_value, uses_library};
use super::throws::Thrown;
use super::{
    ASSERTIONS_DISABLED, Arguments, CallReceiver, ClassContext, ClosedResource, ConstructorCall,
    ConstructorId, ConstructorInfo, DeclaredField, EnclosingInstance, ExprFacts, FieldAccess,
    FieldFacts, FieldId, FieldInfo, Finality, Jump, LocalId, LocalInfo, MemberOrder, MethodHeader,
    MethodInfo, ResolvedCall, ResolvedInvocation, ResolvedVar, SwitchDispatch, SwitchPlan,
    UseConversion, java_string_hash, resolve_declared_type,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ActiveTarget {
    Local(LocalId),
    Field {
        field: DeclaredField,
        /// The type here, which can name type variables of `capture`.
        ty: SourceType,
        /// The type of the value before the dot, if the field is a member of one.
        object: Option<SourceType>,
        /// The capture of the type of the object.
        capture: Option<Capture>,
        /// Whether anything but `this` qualifies the field.
        is_qualified: bool,
    },
    /// An array element of this type: never `final` and always initialized.
    ArrayElement(SourceType),
}

enum AnalyzerMode {
    /// A method, or a constructor, whose return type is `void`.
    Method { return_type: SourceType },
    /// A field initializer or an initializer block.
    Initializer { current_order: MemberOrder },
}

/// A statement that can be the target of jumps.
enum ControlTarget<'m> {
    Labeled {
        name: &'m str,
    },
    Loop {
        /// The label attached directly to this loop, never one before another label.
        label: Option<&'m str>,
    },
    Switch,
}

/// Analyze the initializer `init` of `field` before the other initializers of its class, which
/// `class` describes. Return the value of the field if it is a constant variable.
pub(super) fn analyze_constant_field(
    class: &ClassContext<'_>,
    field: &FieldInfo,
    init: ExprId,
    exprs: &ExprArena,
    facts: &mut ExprFacts,
) -> SemaResult<Option<CompileConstant>> {
    let mut analyzer = MethodAnalyzer::new_initializer(class, field.is_static, facts);
    analyzer.validate_field_init(field, VarInit::Expr(init), exprs)?;
    Ok(facts.variable_constant(init, field.source_type))
}

pub(super) fn analyze_clinit(
    decl: &Class,
    class: &ClassContext<'_>,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
) -> SemaResult<MethodInfo> {
    let mut analyzer = MethodAnalyzer::new_initializer(class, true, expr_facts);
    analyzer.validate_initializers(decl, exprs)?;
    Ok(analyzer.finish())
}

/// Analyze the instance field initializers and initializer blocks in textual
/// order. `this` is initialized before them.
pub(super) fn analyze_instance_init(
    decl: &Class,
    class: &ClassContext<'_>,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
) -> SemaResult<MethodInfo> {
    let mut analyzer = MethodAnalyzer::new_initializer(class, false, expr_facts);
    analyzer.validate_initializers(decl, exprs)?;
    Ok(analyzer.finish())
}

/// The code that calls a constructor.
#[derive(Clone, Copy)]
enum ConstructorCaller<'a> {
    /// An object creation expression without a body.
    Creation,
    /// `this(...)` or `super(...)`.
    Constructor,
    /// The constructor of this anonymous class. The arguments are those of the expression with
    /// its body (JLS 25 §15.9.5.1), and the access is that of the body.
    AnonymousClass(ClassId, Access<'a>),
}

impl ConstructorCaller<'_> {
    fn receiver(self) -> CallReceiver {
        match self {
            ConstructorCaller::Creation => CallReceiver::NewObject,
            ConstructorCaller::Constructor | ConstructorCaller::AnonymousClass(..) => {
                CallReceiver::This
            }
        }
    }
}

/// The checked exceptions that a body may throw (JLS 25 §11.2.3).
#[derive(Clone, Copy)]
enum Permitted<'c> {
    /// Subclasses of the types of this clause.
    Clause(&'c [SourceType]),
    /// What the clause of each of these constructors permits.
    Constructors(&'c [MethodHeader]),
    /// All of them, which are added here: in the initializers of an anonymous class.
    All(&'c RefCell<Vec<Thrown>>),
}

/// The analysis of one constructor, before it is joined with its header.
pub(super) struct AnalyzedConstructor {
    body: MethodInfo,
    call: ConstructorCall,
    /// The constructor that `this(...)` calls, and the position of the call.
    alternate: Option<(ConstructorId, Span)>,
}

impl AnalyzedConstructor {
    pub(super) fn body(&self) -> &MethodInfo {
        &self.body
    }

    pub(super) fn call_mut(&mut self) -> &mut ResolvedCall {
        let (ConstructorCall::Super(call) | ConstructorCall::This(call)) = &mut self.call;
        call
    }

    pub(super) fn into_info(self, header: MethodHeader) -> ConstructorInfo {
        ConstructorInfo {
            header,
            body: self.body,
            call: self.call,
        }
    }
}

/// Analyze a declared constructor, or the implicit one. `name_span` is that of its name or
/// of the class.
pub(super) fn analyze_constructor(
    decl: Option<&ConstructorDecl>,
    name_span: Span,
    header: &MethodHeader,
    class: &ClassContext<'_>,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
) -> SemaResult<AnalyzedConstructor> {
    let (params, stmts) = decl.map_or((&[][..], &[][..]), |decl| {
        (decl.params.as_slice(), decl.body.as_slice())
    });
    let mut analyzer = MethodAnalyzer::new_constructor(class, &header.exceptions, expr_facts);
    analyzer.declare_params(params, &header.source_params)?;

    let call = decl.and_then(|decl| decl.call);
    let (prologue, stmts) = stmts.split_at(call.unwrap_or(0));
    let (explicit_call, stmts) = match stmts.split_first() {
        Some((
            Stmt {
                span,
                kind:
                    StmtKind::ConstructorCall {
                        callee,
                        qualifier,
                        args,
                        ..
                    },
                ..
            },
            rest,
        )) => (Some((*callee, *qualifier, args, *span)), rest),
        _ => (None, stmts),
    };

    let is_call_reachable = analyzer.validate_stmts(prologue, exprs)?;
    let (call, alternate) = match explicit_call {
        Some((_, _, _, span)) if !is_call_reachable => {
            return Err(unreachable_statement(span).into());
        }
        Some((ConstructorCallee::This, _, args, span)) => {
            let around = analyzer.start_captures();
            let (target, call) = analyzer.validate_alternate_call(args, span, exprs)?;
            class.classes.types().replace_next_capture(around);
            (ConstructorCall::This(call), Some((target, span)))
        }
        _ => {
            let (qualifier, args, span) = match explicit_call {
                Some((_, qualifier, args, span)) => (qualifier, args.as_slice(), span),
                None => (None, &[][..], name_span),
            };
            let around = analyzer.start_captures();
            let call = analyzer.validate_super_call(qualifier, args, span, exprs)?;
            class.classes.types().replace_next_capture(around);
            analyzer.finish_early_construction();
            (ConstructorCall::Super(call), None)
        }
    };
    let is_call = |stmt: &Stmt| matches!(stmt.kind, StmtKind::ConstructorCall { .. });
    let other_call = stmts.iter().position(is_call);
    let is_reachable =
        analyzer.validate_stmts(&stmts[..other_call.unwrap_or(stmts.len())], exprs)?;
    if let Some(other_call) = other_call {
        let span = stmts[other_call].span;
        let error = if is_reachable {
            Diagnostic::semantic(span, "constructor body has more than one constructor call")
        } else {
            unreachable_statement(span)
        };
        return Err(error.into());
    }
    Ok(AnalyzedConstructor {
        body: analyzer.finish(),
        call,
        alternate,
    })
}

/// Analyze the constructor of an anonymous class, which passes its parameters to the superclass
/// constructor (JLS 25 §15.9.5.1).
pub(super) fn analyze_anonymous_constructor(
    creation: &AnonymousCreation<'_>,
    class: &ClassContext<'_>,
    expr_facts: &mut ExprFacts,
) -> SemaResult<AnalyzedConstructor> {
    let mut analyzer = MethodAnalyzer::new_constructor(class, &[], expr_facts);
    let call = analyzer.anonymous_super_call(creation)?;
    analyzer.finish_early_construction();
    Ok(AnalyzedConstructor {
        body: analyzer.finish(),
        call: ConstructorCall::Super(call),
        alternate: None,
    })
}

/// Reject a constructor that reaches itself through `this(...)` calls (JLS 25
/// §8.8.7.1).
pub(super) fn check_constructor_cycles(constructors: &[AnalyzedConstructor]) -> SemaResult<()> {
    let mut first_reached_from = vec![None; constructors.len()];
    for start in 0..constructors.len() {
        let mut current = start;
        while let Some((target, span)) = constructors[current].alternate {
            match first_reached_from[current] {
                None => first_reached_from[current] = Some(start),
                Some(origin) if origin == start => {
                    return Err(
                        Diagnostic::semantic(span, "recursive constructor invocation").into(),
                    );
                }
                Some(_) => break,
            }
            current = target.0;
        }
    }
    Ok(())
}

fn object_takes_no_arguments(span: Span) -> Diagnostic {
    let message = "the constructor of `java.lang.Object` takes no arguments";
    Diagnostic::semantic(span, message)
}

pub(super) fn unknown_symbol(name: &Name) -> Diagnostic {
    Diagnostic::semantic(name.span, format!("cannot find symbol `{}`", name.text))
}

fn early_field_reference(name: &Name) -> Diagnostic {
    Diagnostic::semantic(
        name.span,
        format!(
            "field `{}` cannot be referenced before the constructor call returns",
            name.text
        ),
    )
}

fn unreachable_statement(span: Span) -> Diagnostic {
    Diagnostic::semantic(span, "unreachable statement")
}

pub(super) fn analyze_method(
    method: &MethodDecl,
    header: &MethodHeader,
    class: &ClassContext<'_>,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
) -> SemaResult<MethodInfo> {
    assert_eq!(
        expr_facts.len(),
        exprs.len(),
        "expression fact table length does not match expression arena"
    );
    let mut analyzer = MethodAnalyzer::new_method(
        class,
        header.source_return_type,
        Permitted::Clause(&header.exceptions),
        CodeContext::of_member(header.is_static),
        expr_facts,
    );
    analyzer.declare_params(&method.params, &header.source_params)?;
    let completes = match &method.body {
        MethodBody::Block { stmts, .. } => analyzer.validate_stmts(stmts, exprs)?,
        MethodBody::Native | MethodBody::Abstract => return Ok(analyzer.finish()),
    };
    if !header.return_type.is_void() && completes {
        return Err(Diagnostic::semantic(method.span, "missing return statement").into());
    }
    Ok(analyzer.finish())
}

/// The variable that a simple name denotes.
enum Variable<'c> {
    /// A local of the analyzed body.
    Local(LocalId),
    Outside(NamedVariable<'c>),
}

/// The blank `final` fields of its class that code can assign.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AssignableFields {
    /// Those of a method.
    None,
    Static,
    Instance,
}

struct MethodAnalyzer<'a, 'c, 'm> {
    class: &'c ClassContext<'c>,
    /// The current position in the code.
    scope: scope::Scope<'c>,
    mode: AnalyzerMode,
    permitted: Permitted<'c>,
    /// The number of the first capture in a statement. The body of a class that is inside an
    /// expression has other numbers than the captures before it in that expression.
    first_capture: u32,
    /// Whether the code is in a constructor and not in an initializer, so that it has the
    /// enclosing instance of an inner class as a parameter.
    has_outer_parameter: bool,
    /// Whether a constant condition excludes the code, so that the class file does not have it.
    is_omitted: bool,
    locals: Vec<LocalInfo>,
    /// The locals that code of a local class can use, in the order of their declarations.
    outer_variables: Vec<(VariableId, LocalId)>,
    switch_plans: FxHashMap<ExprId, SwitchPlan>,
    /// The locals of each scope by their names.
    scopes: Vec<FxHashMap<String, LocalId>>,
    assignable_fields: AssignableFields,
    control_stack: Vec<ControlTarget<'m>>,
    /// Those of the code before this point. The block of a `try` statement with a `finally` clause
    /// has its own.
    jumps: Jumps,
    /// The jumps of the `break` and `continue` statements so far.
    recorded_jumps: FxHashMap<Span, Jump>,
    /// The `try` statements whose `finally` block cannot complete normally.
    abrupt_finally: FxHashSet<Span>,
    /// Those of the `try` blocks around the current position, from the outermost on.
    try_clauses: Vec<Clauses>,
    /// The `catch` clauses around the current position.
    handlers: Vec<Handler<'m>>,
    caught_classes: FxHashMap<LocalDeclId, Vec<ClassType>>,
    closed_resources: FxHashMap<LocalDeclId, ClosedResource>,
    element_conversions: FxHashMap<LocalDeclId, UseConversion>,
    /// By the condition.
    assertion_errors: FxHashMap<ExprId, ResolvedInvocation>,
    live_assertion: Option<Span>,
    expr_facts: &'a mut ExprFacts,
}

impl<'a, 'c, 'm> MethodAnalyzer<'a, 'c, 'm> {
    fn new_method(
        class: &'c ClassContext<'c>,
        return_type: SourceType,
        permitted: Permitted<'c>,
        context: CodeContext,
        expr_facts: &'a mut ExprFacts,
    ) -> Self {
        Self {
            class,
            scope: class.scope.in_member(context),
            mode: AnalyzerMode::Method { return_type },
            permitted,
            first_capture: class.classes.types().next_capture(),
            has_outer_parameter: false,
            is_omitted: false,
            locals: Vec::new(),
            outer_variables: Vec::new(),
            switch_plans: FxHashMap::default(),
            scopes: vec![FxHashMap::default()],
            assignable_fields: AssignableFields::None,
            control_stack: Vec::new(),
            jumps: Jumps::default(),
            recorded_jumps: FxHashMap::default(),
            abrupt_finally: FxHashSet::default(),
            try_clauses: Vec::new(),
            handlers: Vec::new(),
            caught_classes: FxHashMap::default(),
            closed_resources: FxHashMap::default(),
            element_conversions: FxHashMap::default(),
            assertion_errors: FxHashMap::default(),
            live_assertion: None,
            expr_facts,
        }
    }

    fn finish(self) -> MethodInfo {
        debug_assert!(self.control_stack.is_empty());
        MethodInfo {
            locals: self.locals,
            switch_plans: self.switch_plans,
            caught_classes: self.caught_classes,
            closed_resources: self.closed_resources,
            element_conversions: self.element_conversions,
            outer_variables: self.outer_variables,
            assertion_errors: self.assertion_errors,
            live_assertion: self.live_assertion,
            jumps: self.recorded_jumps,
            abrupt_finally: self.abrupt_finally,
        }
    }

    fn declare_params(&mut self, params: &[Param], types: &[Parameter]) -> SemaResult<()> {
        for (param, ty) in params.iter().zip(types) {
            let finality = if param.is_final {
                Finality::NonBlankFinal
            } else {
                Finality::Mutable
            };
            self.declare(&param.name, ty.ty, finality)?;
        }
        Ok(())
    }

    /// The type of `this`.
    fn this_type(&self) -> SourceType {
        self.class
            .classes
            .type_in_body(self.class.this_class())
            .into()
    }

    /// An analyzer for a constructor with this `throws` clause, before the constructor call.
    fn new_constructor(
        class: &'c ClassContext<'c>,
        clause: &'c [SourceType],
        expr_facts: &'a mut ExprFacts,
    ) -> Self {
        let permitted = Permitted::Clause(clause);
        let context = CodeContext::EarlyConstruction;
        let mut analyzer =
            Self::new_method(class, SourceType::Void, permitted, context, expr_facts);
        analyzer.assignable_fields = AssignableFields::Instance;
        analyzer.has_outer_parameter = true;
        analyzer
    }

    /// An analyzer for the static or the instance initializers.
    fn new_initializer(
        class: &'c ClassContext<'c>,
        is_static: bool,
        expr_facts: &'a mut ExprFacts,
    ) -> Self {
        let permitted = match class.anonymous_creation() {
            Some(creation) => Permitted::All(&creation.thrown),
            None if is_static => Permitted::Clause(&[]),
            None => Permitted::Constructors(class.members.headers.constructors()),
        };
        let context = CodeContext::of_member(is_static);
        let mut analyzer =
            Self::new_method(class, SourceType::Void, permitted, context, expr_facts);
        analyzer.assignable_fields = if is_static {
            AssignableFields::Static
        } else {
            AssignableFields::Instance
        };
        analyzer
    }

    /// Validate the field initializers and initializer blocks of one kind in
    /// textual order.
    fn validate_initializers(&mut self, class: &'m Class, exprs: &ExprArena) -> SemaResult<()> {
        assert_eq!(
            self.expr_facts.len(),
            exprs.len(),
            "expression fact table length does not match expression arena"
        );

        let is_static = self.is_static();
        let mut fields = self.class.own_fields();
        let mut block_orders = self.class.members.initializer_block_orders.iter();
        for member in &class.members {
            match member {
                ClassMember::Field(field_decl) => {
                    for (decl, field) in field_decl.declarators.iter().zip(&mut fields) {
                        if field.is_static != is_static {
                            continue;
                        }
                        let Some(init) = decl.init else {
                            continue;
                        };
                        match field.initial_value() {
                            InitialValue::Later => {
                                self.validate_field_init(field, init, exprs)?;
                            }
                            InitialValue::Analyzed(_) => {}
                            InitialValue::Wrong(error) => {
                                return Err(SemaError::Constant(error.clone()));
                            }
                        }
                    }
                }
                ClassMember::StaticInit(block) | ClassMember::InstanceInit(block) => {
                    let &current_order = block_orders.next().expect("initializer block order");
                    if matches!(member, ClassMember::StaticInit(_)) != is_static {
                        continue;
                    }
                    self.mode = AnalyzerMode::Initializer { current_order };
                    if !self.validate_block(&block.body, exprs)? {
                        return Err(Diagnostic::semantic(
                            block.span,
                            "initializer must be able to complete normally",
                        )
                        .into());
                    }
                }
                ClassMember::Constructor(_) | ClassMember::Method(_) => {}
            }
        }
        Ok(())
    }

    fn validate_field_init(
        &mut self,
        field: &FieldInfo,
        init: VarInit,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        self.mode = AnalyzerMode::Initializer {
            current_order: field.member_order,
        };
        let around = self.start_captures();
        self.validate_var_init(init, field.source_type, Holder::None, exprs)?;
        self.class.classes.types().replace_next_capture(around);
        Ok(())
    }

    /// Whether the code can assign the blank `final` field `id`.
    fn can_assign(&self, id: FieldId) -> bool {
        let kind = if self.class.fields[id].is_static {
            AssignableFields::Static
        } else {
            AssignableFields::Instance
        };
        self.class.declares(id) && self.assignable_fields == kind
    }

    /// The name of `class`, as if it occurred at `span`.
    fn class_name_at(&self, class: ClassType, span: Span) -> Name {
        Name {
            text: class.source_name(self.class.classes),
            span,
        }
    }

    /// Validate `this(args)`. Return the identifier of the called constructor and the call.
    fn validate_alternate_call(
        &mut self,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<(ConstructorId, ResolvedCall)> {
        let class = self.class.this_class();
        let name = self.class_name_at(ClassType::Source(class), span);
        let outer = self.class.classes.instance_outer(class);
        let enclosing = outer.map(|outer| {
            self.use_instance(outer);
            EnclosingInstance::Current(outer)
        });
        let caller = ConstructorCaller::Constructor;
        let ty = self.class.classes.type_in_body(class);
        let (selected, call) = self.select_constructor(ty, &name, args, caller, None, exprs)?;
        let position = selected.place().position();
        let id = self.class.members.headers.constructor_id(position);
        self.finish_early_construction();
        Ok((id, call.with_enclosing(enclosing)))
    }

    /// Validate `qualifier.super(args)`, or the implicit call without arguments.
    fn validate_super_call(
        &mut self,
        qualifier: Option<ExprId>,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<ResolvedCall> {
        let this_class = self.class.this_class();
        let class = self.class.classes.superclass(this_class);
        let ty = self.class.classes.declared_supertype(this_class, class);
        let caller = ConstructorCaller::Constructor;
        let (enclosing, qualifier) = self.superclass_instance(class, qualifier, span, exprs)?;
        match class {
            ClassType::Object if args.is_empty() => {
                let constructor = ResolvedInvocation::object_constructor(self.class.classes);
                Ok(ResolvedCall::new(
                    caller.receiver(),
                    constructor,
                    Arguments::fixed(0),
                ))
            }
            ClassType::Object => Err(object_takes_no_arguments(span).into()),
            _ => {
                let name = self.class_name_at(class, span);
                let (_, call) =
                    self.select_constructor(ty, &name, args, caller, qualifier, exprs)?;
                Ok(call.with_enclosing(enclosing))
            }
        }
    }

    /// Whether the code runs before the constructor call returns, when `this` is uninitialized.
    fn is_early(&self) -> bool {
        self.scope.innermost().context == CodeContext::EarlyConstruction
    }

    /// Whether the code is in a static member.
    fn is_static(&self) -> bool {
        self.scope.innermost().context == CodeContext::Static
    }

    /// From here on, `this` is initialized.
    fn finish_early_construction(&mut self) {
        self.scope.innermost_mut().context = CodeContext::Instance;
    }

    fn enter_scope(&mut self) {
        self.scopes.push(FxHashMap::default());
    }

    fn exit_scope(&mut self) {
        self.scopes.pop().expect("scope stack underflow");
        assert!(!self.scopes.is_empty(), "cannot exit the root scope");
    }

    fn declare(&mut self, name: &Name, ty: SourceType, finality: Finality) -> SemaResult<LocalId> {
        if self
            .scopes
            .iter()
            .any(|scope| scope.contains_key(&name.text))
        {
            return Err(Diagnostic::semantic(
                name.span,
                format!("duplicate local `{}`", name.text),
            )
            .into());
        }
        let id = LocalId(self.locals.len());
        self.locals.push(LocalInfo {
            name: name.text.clone(),
            declaration: name.span,
            ty: ty.erasure(self.class.classes),
            source_type: ty,
            finality,
            constant: None,
        });
        self.scopes
            .last_mut()
            .expect("root scope is missing")
            .insert(name.text.clone(), id);
        Ok(id)
    }

    fn lookup_local(&self, text: &str) -> Option<LocalId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(text).copied())
    }

    /// The variable that `name` denotes in the code (JLS 25 §6.4.1).
    fn named_variable(&self, name: &Name) -> SemaResult<Option<Variable<'c>>> {
        if let Some(local) = self.lookup_local(&name.text) {
            return Ok(Some(Variable::Local(local)));
        }
        let members = self.class.sources.members;
        let variable = members.named_variable(self.scope, self.class.environment, name)?;
        Ok(variable.map(Variable::Outside))
    }

    /// Report the error in the initializer of `field`, if that was analyzed. Without its value, the
    /// use of the field can lead to other errors.
    fn require_right_initializer(&self, field: FoundField<'_>) -> SemaResult<()> {
        if let Some(id) = self.class.sources.members.source_field(field)
            && let InitialValue::Wrong(error) = self.class.fields[id].initial_value()
        {
            return Err(SemaError::Constant(error.clone()));
        }
        Ok(())
    }

    /// Record that `name` in `expr` selects `field` as a member of `owner`. `is_qualified` tells
    /// whether anything but `this` qualifies the name.
    fn record_field(
        &mut self,
        expr: ExprId,
        field: FoundField<'c>,
        owner: ClassType,
        access: FieldAccess,
        name: &Name,
        is_qualified: bool,
    ) -> SemaResult<ActiveTarget> {
        let classes = self.class.classes;
        let (id, ty) = match self.class.sources.members.source_field(field) {
            Some(id) => (DeclaredField::Source(id), self.class.fields[id].source_type),
            None => {
                let record = field.record();
                let ty = field_type(classes, record, field.view(), name.span)?;
                let facts = &mut self.expr_facts;
                let id = facts.library_field_id(classes, owner, record, ty)?;
                (DeclaredField::Library(id), ty)
            }
        };
        // The class file names the field as a member of `owner`, which can have or inherit a
        // synthetic field with this name and type.
        if name.text == ASSERTIONS_DISABLED
            && ty.is_boolean()
            && !field.place().declaring().is_same(classes.record(owner)?)
        {
            let message = format!("an inherited field `{ASSERTIONS_DISABLED}` is unsupported");
            return Err(Diagnostic::unsupported_semantic(name.span, message).into());
        }
        let variable = ResolvedVar::Field {
            field: id,
            owner,
            access,
        };
        self.expr_facts.record_variable(expr, variable);
        Ok(ActiveTarget::Field {
            field: id,
            ty,
            object: None,
            capture: field.view().capture(),
            is_qualified,
        })
    }

    /// Resolve the name `expr` as the field `named`. Only the target of a simple assignment can be
    /// a field that is not initialized yet.
    fn resolve_named_field(
        &mut self,
        expr: ExprId,
        name: &Name,
        named: NamedField<'c>,
        usage: FieldUse,
    ) -> SemaResult<ActiveTarget> {
        let NamedField {
            field,
            owner,
            around,
        } = named;
        self.require_right_initializer(field)?;
        let Some(around) = around else {
            return self.record_field(expr, field, owner, FieldAccess::Direct, name, true);
        };
        let is_simple_assign = usage == FieldUse::Assign;
        self.check_unqualified_field_context(&around, field, name, is_simple_assign)?;
        let class = around.class;
        let is_enclosing = class != self.class.this_class() && !field.is_static();
        let (access, permission) = if is_enclosing {
            let through = self.class.access_through(UpperType::erased(owner))?;
            (FieldAccess::Enclosing(class), through)
        } else {
            (FieldAccess::Direct, self.scope.access)
        };
        let host = self.field_host(owner, field, name, access, permission)?;
        if !is_simple_assign && let Some(id) = self.class.own_field(field) {
            self.check_unqualified_field_order(id, name.span)?;
        }
        let target = self.record_field(expr, field, owner, access, name, false)?;
        if is_enclosing {
            self.use_field_instance(class, &target);
        }
        if let Some(host) = host {
            self.use_field_accessors(host, expr, usage)?;
        }
        Ok(target)
    }

    /// Check a field of the class `around` selected by simple name: an instance field needs an
    /// instance of the class. Before the constructor call returns, one of the own class can only be
    /// the target of a simple assignment, if the class declares it itself.
    fn check_unqualified_field_context(
        &self,
        around: &SurroundingClass,
        field: FoundField<'_>,
        name: &Name,
        is_simple_assign: bool,
    ) -> SemaResult<()> {
        if field.is_static() {
            return Ok(());
        }
        if around.class == self.class.this_class() && self.is_early() {
            return match is_simple_assign {
                true => self.check_early_assignment(self.class.own_field(field), name),
                false => Err(early_field_reference(name).into()),
            };
        }
        if let Some(problem) = around.context.problem() {
            let message = format!(
                "non-static field `{}` cannot be referenced {problem}",
                name.text
            );
            return Err(Diagnostic::semantic(name.span, message).into());
        }
        Ok(())
    }

    /// Check a simple assignment to an instance field, selected by simple name or through `this`,
    /// before the constructor call returns: it cannot assign one that is inherited or has an
    /// initializer. `own` is the field if the class declares it itself.
    fn check_early_assignment(&self, own: Option<FieldId>, name: &Name) -> SemaResult<()> {
        let Some(id) = own else {
            return Err(early_field_reference(name).into());
        };
        if self.class.fields[id].init.is_some() {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "initialized field `{}` cannot be assigned before the constructor call returns",
                    name.text
                ),
            )
            .into());
        }
        Ok(())
    }

    fn check_unqualified_field_order(&self, id: FieldId, span: Span) -> SemaResult<()> {
        let field = &self.class.fields[id];
        let is_static = self.is_static();
        if let AnalyzerMode::Initializer { current_order } = self.mode
            && field.is_static == is_static
            && field.member_order >= current_order
        {
            let kind = if is_static { "static" } else { "instance" };
            return Err(Diagnostic::semantic(
                span,
                format!("illegal forward reference to {kind} field `{}`", field.name),
            )
            .into());
        }
        Ok(())
    }

    /// Whether a `switch` can be valid in a way that the compiler does not decide: its selector has
    /// a type of the library or an intersection type, or a label can name an enum constant of a
    /// subclass of the selector's type (JLS 25 §14.11.1).
    fn is_unsupported_selector(
        &self,
        ty: UpperType,
        groups: &[SwitchGroup],
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        if uses_library(ty) || ty.as_intersection().is_some() {
            return Ok(true);
        }
        if ty.as_class().is_none_or(|it| it.class != ClassType::Object) {
            return Ok(false);
        }
        for label in groups.iter().flat_map(|group| &group.labels) {
            let SwitchLabel::Case(expr) = label else {
                continue;
            };
            let can_be_enum_constant = match &exprs[exprs.unwrap_parens(*expr)] {
                ExprKind::Select { .. } => true,
                ExprKind::Name(name) => match self.named_variable(name)? {
                    Some(Variable::Outside(NamedVariable::Field(NamedField { field, .. }))) => {
                        let members = self.class.sources.members;
                        members.source_field(field).is_none() && field.record().constant.is_none()
                    }
                    _ => false,
                },
                _ => false,
            };
            if can_be_enum_constant {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn read_name(&mut self, expr: ExprId, name: &Name) -> SemaResult<SourceType> {
        let variable = self.named_variable(name)?;
        match variable.ok_or_else(|| unknown_symbol(name))? {
            Variable::Local(local) => {
                self.expr_facts
                    .record_variable(expr, ResolvedVar::Local(local));
                Ok(self.local_type(local))
            }
            Variable::Outside(NamedVariable::Field(field)) => {
                let target = self.resolve_named_field(expr, name, field, FieldUse::Read)?;
                self.record_field_value(expr, &target, name.span)?;
                Ok(self.target_type(&target))
            }
            Variable::Outside(NamedVariable::Outer(around, variable)) => {
                self.read_outer_variable(expr, name, &around, variable)
            }
        }
    }

    fn target_type(&self, target: &ActiveTarget) -> SourceType {
        match *target {
            ActiveTarget::Local(local) => self.local_type(local),
            ActiveTarget::Field { ty, .. } | ActiveTarget::ArrayElement(ty) => ty,
        }
    }

    fn field_facts(&self, field: DeclaredField) -> FieldFacts<'_> {
        field.facts(self.class.fields, &self.expr_facts.library_fields)
    }

    /// The value of a field that is a constant variable.
    fn field_constant(&self, field: DeclaredField) -> Option<&CompileConstant> {
        field.constant(self.class.fields, &self.expr_facts.library_fields)
    }

    fn local_type(&self, id: LocalId) -> SourceType {
        self.locals[id.0].source_type
    }

    fn require_target_writable(&self, target: &ActiveTarget, span: Span) -> SemaResult<()> {
        match *target {
            ActiveTarget::Local(local) => {
                if self.locals[local.0].finality == Finality::NonBlankFinal {
                    return Err(Diagnostic::semantic(
                        span,
                        format!(
                            "cannot assign a value to final variable `{}`",
                            self.locals[local.0].name
                        ),
                    )
                    .into());
                }
                Ok(())
            }
            ActiveTarget::Field {
                field,
                is_qualified,
                ..
            } => {
                let is_writable = match field {
                    DeclaredField::Source(id)
                        if self.class.fields[id].finality == Finality::BlankFinal =>
                    {
                        !is_qualified && self.can_assign(id)
                    }
                    _ => !self.field_facts(field).is_final,
                };
                if !is_writable {
                    let name = self.field_facts(field).name;
                    let message = format!("cannot assign a value to final variable `{name}`");
                    return Err(Diagnostic::semantic(span, message).into());
                }
                Ok(())
            }
            ActiveTarget::ArrayElement(_) => Ok(()),
        }
    }

    fn validate_local_decl(&mut self, decl: &LocalDecl, exprs: &ExprArena) -> SemaResult<()> {
        for item in &decl.declarators {
            let target = resolve_declared_type(&decl.ty, item.extra_dims, self.scope)?;
            let finality = match (decl.is_final, item.init.is_some()) {
                (true, true) => Finality::NonBlankFinal,
                (true, false) => Finality::BlankFinal,
                (false, _) => Finality::Mutable,
            };
            let local = self.declare(&item.name, target, finality)?;
            self.expr_facts.record_local(item.id, local);
            if let Some(init) = item.init {
                self.validate_var_init(init, target, Holder::None, exprs)?;
                let constant = match init {
                    VarInit::Expr(expr) if decl.is_final => {
                        self.expr_facts.variable_constant(expr, target)
                    }
                    VarInit::Expr(_) | VarInit::ArrayInit(_) => None,
                };
                self.locals[local.0].constant = constant;
            }
        }
        Ok(())
    }

    /// Validate an initializer against the type of the variable or array element
    /// it initializes.
    fn validate_var_init(
        &mut self,
        init: VarInit,
        target: SourceType,
        holder: Holder,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        match init {
            VarInit::Expr(expr) => {
                self.validate_assigned(expr, target, holder, None, exprs)?;
                Ok(())
            }
            VarInit::ArrayInit(id) => self.validate_array_init(id, target, exprs),
        }
    }

    fn validate_array_init(
        &mut self,
        id: ArrayInitId,
        target: SourceType,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        let init = &self.class.array_inits[id];
        let (Some(array), Type::Array(array_type)) =
            (target.as_array(), target.erasure(self.class.classes))
        else {
            return Err(Diagnostic::semantic(
                init.span,
                "illegal initializer for a non-array type",
            )
            .into());
        };
        let component = array.component_type();
        for &element in &init.elements {
            self.validate_var_init(element, component, Holder::ArrayOf(component), exprs)?;
        }
        self.expr_facts.record_array_init(id, array_type);
        Ok(())
    }

    fn validate_stmt_expr(&mut self, expr: ExprId, exprs: &ExprArena) -> SemaResult<()> {
        match &exprs[expr] {
            ExprKind::Call { target, args } => {
                let _ = self.validate_call(expr, *target, args, exprs, ResultUse::Discarded)?;
                Ok(())
            }
            ExprKind::NewObject(_)
            | ExprKind::Assign { .. }
            | ExprKind::CompoundAssign { .. }
            | ExprKind::Update { .. } => {
                let _ = self.validate_expr_value(expr, exprs)?;
                Ok(())
            }
            _ => Err(Diagnostic::semantic(exprs.span(expr), "not a statement expression").into()),
        }
    }

    /// Record the jump of the statement at `span`.
    fn record_jump(&mut self, span: Span, jump: Jump) {
        self.jumps.add(jump);
        self.recorded_jumps.insert(span, jump);
    }

    /// End the innermost statement that is the target of jumps. Return which of them reach it.
    fn end_target(&mut self) -> Arrivals {
        self.control_stack.pop().expect("control_stack underflow");
        self.jumps.arrive_at(self.control_stack.len())
    }

    fn const_bool_value(&self, expr: ExprId) -> Option<bool> {
        match self.expr_facts.expr_primitive_constant(expr) {
            Some(PrimitiveConstant::Boolean(b)) => Some(b),
            _ => None,
        }
    }

    /// Validate a reachable statement. Return whether it can complete normally.
    fn validate_stmt(&mut self, stmt: &'m Stmt, exprs: &ExprArena) -> SemaResult<bool> {
        let around = self.start_captures();
        let result = self.validate_stmt_with_label(stmt, exprs, None);
        self.class.classes.types().replace_next_capture(around);
        result
    }

    /// Start the numbers of the captures again for a statement, or for an expression outside of
    /// one. Only the types that it throws get into another one, where they are compared with
    /// classes alone. The types with a number stay few this way. Return the number with which the
    /// code around goes on.
    fn start_captures(&self) -> u32 {
        self.class
            .classes
            .types()
            .replace_next_capture(self.first_capture)
    }

    /// Validate the statements of a scope. Return whether the last one can complete normally.
    fn validate_block(&mut self, stmts: &'m [Stmt], exprs: &ExprArena) -> SemaResult<bool> {
        self.enter_scope();
        let completes = self.validate_group(stmts, exprs)?;
        self.exit_scope();
        Ok(completes)
    }

    /// Validate the statements of a block, or of a group of a `switch` block. Return whether the
    /// last one can complete normally. The scope of a local class ends with them (JLS 25 §6.3),
    /// that of a local variable with the block.
    fn validate_group(&mut self, stmts: &'m [Stmt], exprs: &ExprArena) -> SemaResult<bool> {
        let local_class = self.scope.innermost().local_class;
        let completes = self.validate_stmts(stmts, exprs)?;
        self.scope.innermost_mut().local_class = local_class;
        Ok(completes)
    }

    /// Validate statements that follow each other, of which the first one is reachable. Return
    /// whether the last one can complete normally.
    fn validate_stmts(&mut self, stmts: &'m [Stmt], exprs: &ExprArena) -> SemaResult<bool> {
        let mut completes = true;
        for stmt in stmts {
            if !completes {
                return Err(unreachable_statement(stmt.span).into());
            }
            completes = self.validate_stmt(stmt, exprs)?;
        }
        Ok(completes)
    }

    /// Validate the body of a loop, which is not reachable if the condition is always false.
    fn validate_loop_body(
        &mut self,
        body: &'m Stmt,
        condition: Option<bool>,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        if condition == Some(false) {
            return Err(unreachable_statement(body.span).into());
        }
        self.validate_stmt(body, exprs)?;
        Ok(())
    }

    fn validate_stmt_with_label(
        &mut self,
        stmt: &'m Stmt,
        exprs: &ExprArena,
        immediate_label: Option<&'m str>,
    ) -> SemaResult<bool> {
        match &stmt.kind {
            StmtKind::Empty => Ok(true),
            StmtKind::Block(stmts) => self.validate_block(stmts, exprs),
            StmtKind::LocalDecl(decl) => {
                self.validate_local_decl(decl, exprs)?;
                Ok(true)
            }
            StmtKind::LocalClass(position) => {
                self.validate_local_class(*position, stmt.span, exprs)?;
                Ok(true)
            }
            StmtKind::Expr(expr) => {
                self.validate_stmt_expr(*expr, exprs)?;
                Ok(true)
            }
            StmtKind::ConstructorCall { .. } => Err(Diagnostic::semantic(
                stmt.span,
                "a constructor call must be a statement of a constructor body",
            )
            .into()),
            StmtKind::Return { expr } => {
                match &self.mode {
                    AnalyzerMode::Initializer { .. } => {
                        return Err(Diagnostic::semantic(stmt.span, "return outside method").into());
                    }
                    AnalyzerMode::Method { .. } if self.is_early() => {
                        return Err(Diagnostic::semantic(
                            stmt.span,
                            "return before the constructor call",
                        )
                        .into());
                    }
                    AnalyzerMode::Method { return_type } => {
                        let return_type = *return_type;
                        match (return_type.is_void(), expr) {
                            (true, None) => {}
                            (true, Some(value)) => {
                                return Err(Diagnostic::semantic(
                                    exprs.span(*value),
                                    "cannot return a value from a void method",
                                )
                                .into());
                            }
                            (false, None) => {
                                return Err(Diagnostic::semantic(
                                    stmt.span,
                                    "missing return value",
                                )
                                .into());
                            }
                            (false, Some(expr_id)) => {
                                self.validate_assigned(
                                    *expr_id,
                                    return_type,
                                    Holder::None,
                                    None,
                                    exprs,
                                )?;
                            }
                        }
                    }
                }
                Ok(false)
            }
            StmtKind::Try { block, catches } => self.validate_try(block, catches, exprs),
            StmtKind::TryFinally { block, finally } => {
                self.validate_finally(block, finally, stmt.span, exprs)
            }
            StmtKind::TryResource(statement) => self.validate_try_resource(statement, exprs),
            StmtKind::Synchronized(statement) => self.validate_synchronized(statement, exprs),
            StmtKind::Assert { condition, message } => {
                self.validate_assert(*condition, *message, stmt.span, exprs)?;
                Ok(true)
            }
            StmtKind::Throw { expr } => {
                self.validate_throw(*expr, stmt.span, exprs)?;
                Ok(false)
            }
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.validate_condition(*cond, exprs, "if condition")?;

                let taken = self.expr_facts.boolean_flow(*cond).code_free();
                let is_omitted = self.is_omitted;

                self.is_omitted = is_omitted || taken == Some(false);
                let then_completes = self.validate_stmt(then_branch, exprs)?;

                self.is_omitted = is_omitted || taken == Some(true);
                let else_completes = if let Some(else_branch) = else_branch {
                    self.validate_stmt(else_branch, exprs)?
                } else {
                    true
                };
                self.is_omitted = is_omitted;
                Ok(then_completes || else_completes)
            }
            StmtKind::Labeled { label, body } => {
                if self.control_stack.iter().any(|target| {
                    matches!(target, ControlTarget::Labeled { name } if *name == label.text)
                }) {
                    return Err(Diagnostic::semantic(
                        label.span,
                        format!("duplicate label `{}`", label.text),
                    ).into());
                }
                self.control_stack.push(ControlTarget::Labeled {
                    name: label.text.as_str(),
                });
                let child_label = body.kind.is_loop().then_some(label.text.as_str());
                let body_completes = self.validate_stmt_with_label(body, exprs, child_label)?;
                let arrivals = self.end_target();
                Ok(body_completes || arrivals.has_break)
            }
            StmtKind::Break { label } => {
                let target = match label {
                    None => self
                        .control_stack
                        .iter()
                        .enumerate()
                        .rev()
                        .find_map(|(idx, target)| {
                            matches!(target, ControlTarget::Loop { .. } | ControlTarget::Switch)
                                .then_some(idx)
                        })
                        .ok_or_else(|| {
                            Diagnostic::semantic(stmt.span, "break outside switch or loop")
                        })?,
                    Some(name) => self
                        .control_stack
                        .iter()
                        .enumerate()
                        .rev()
                        .find_map(|(idx, target)| match target {
                            ControlTarget::Labeled { name: label } if *label == name.text => {
                                Some(idx)
                            }
                            _ => None,
                        })
                        .ok_or_else(|| {
                            Diagnostic::semantic(
                                name.span,
                                format!("undefined label `{}`", name.text),
                            )
                        })?,
                };
                self.record_jump(
                    stmt.span,
                    Jump {
                        target,
                        is_continue: false,
                    },
                );
                Ok(false)
            }
            StmtKind::Continue { label } => {
                let target = match label {
                    None => self
                        .control_stack
                        .iter()
                        .enumerate()
                        .rev()
                        .find_map(|(idx, target)| {
                            matches!(target, ControlTarget::Loop { .. }).then_some(idx)
                        })
                        .ok_or_else(|| {
                            Diagnostic::semantic(stmt.span, "continue outside of loop")
                        })?,
                    Some(name) => {
                        if let Some(found) =
                            self.control_stack.iter().enumerate().rev().find_map(
                                |(idx, target)| match target {
                                    ControlTarget::Loop { label } if *label == Some(&name.text) => {
                                        Some(idx)
                                    }
                                    _ => None,
                                },
                            )
                        {
                            found
                        } else if self.control_stack.iter().any(|target| {
                            matches!(target, ControlTarget::Labeled { name: label } if *label == name.text)
                        }) {
                            return Err(Diagnostic::semantic(
                                name.span,
                                format!("not a loop label: `{}`", name.text),
                            ).into());
                        } else {
                            return Err(Diagnostic::semantic(
                                name.span,
                                format!("undefined label `{}`", name.text),
                            ).into());
                        }
                    }
                };
                self.record_jump(
                    stmt.span,
                    Jump {
                        target,
                        is_continue: true,
                    },
                );
                Ok(false)
            }
            StmtKind::While { cond, body, .. } => {
                self.control_stack.push(ControlTarget::Loop {
                    label: immediate_label,
                });
                self.validate_condition(*cond, exprs, "while condition")?;
                let const_bool = self.const_bool_value(*cond);
                self.validate_loop_body(body, const_bool, exprs)?;
                let arrivals = self.end_target();
                Ok(const_bool != Some(true) || arrivals.has_break)
            }
            StmtKind::For(for_stmt) => {
                self.enter_scope();
                match &for_stmt.init {
                    ForInit::None => {}
                    ForInit::LocalDecl(decl) => self.validate_local_decl(decl, exprs)?,
                    ForInit::Exprs(init_exprs) => {
                        for item in init_exprs {
                            self.validate_stmt_expr(item.expr, exprs)?;
                        }
                    }
                }
                self.control_stack.push(ControlTarget::Loop {
                    label: immediate_label,
                });
                let const_bool = match &for_stmt.cond {
                    Some(cond) => {
                        self.validate_condition(cond.expr, exprs, "for condition")?;
                        self.const_bool_value(cond.expr)
                    }
                    None => Some(true),
                };
                self.validate_loop_body(&for_stmt.body, const_bool, exprs)?;
                for item in &for_stmt.update {
                    self.validate_stmt_expr(item.expr, exprs)?;
                }
                let arrivals = self.end_target();
                self.exit_scope();
                Ok(const_bool != Some(true) || arrivals.has_break)
            }
            StmtKind::EnhancedFor(statement) => {
                self.validate_enhanced_for(statement, immediate_label, exprs)?;
                Ok(true)
            }
            StmtKind::Do { body, cond, .. } => {
                self.control_stack.push(ControlTarget::Loop {
                    label: immediate_label,
                });
                let body_completes = self.validate_stmt(body, exprs)?;
                self.validate_condition(*cond, exprs, "do-while condition")?;
                let const_bool = self.const_bool_value(*cond);
                let arrivals = self.end_target();
                Ok(
                    ((body_completes || arrivals.has_continue) && const_bool != Some(true))
                        || arrivals.has_break,
                )
            }
            StmtKind::Switch {
                selector,
                form,
                groups,
            } => {
                #[derive(Clone, Copy)]
                enum SwitchSelector {
                    Integral(PrimitiveType),
                    String,
                }

                let declared_ty = self.validate_expr_value(*selector, exprs)?;
                // That over an array is an error.
                if !declared_ty.is_array() {
                    require_no_type_variable(declared_ty, exprs.span(*selector), "a switch over")?;
                }
                let selector_ty = match boxed_value(self.class.classes, declared_ty) {
                    Some((
                        _,
                        PrimitiveType::Byte
                        | PrimitiveType::Short
                        | PrimitiveType::Char
                        | PrimitiveType::Int,
                    )) => self.unboxed(*selector, declared_ty),
                    _ => declared_ty,
                };
                let upper = self.class.classes.upper(selector_ty);
                let selector_kind = if upper.is_string() {
                    SwitchSelector::String
                } else if self.is_unsupported_selector(upper, groups, exprs)? {
                    return Err(Diagnostic::unsupported_semantic(
                        exprs.span(*selector),
                        "a switch over this type is unsupported",
                    )
                    .into());
                } else if selector_ty.is_reference() {
                    let mut default_count = 0usize;
                    for group in groups {
                        for label in &group.labels {
                            match label {
                                SwitchLabel::Case(expr) => {
                                    return Err(Diagnostic::semantic(
                                        exprs.span(*expr),
                                        "incompatible switch case label for reference selector",
                                    )
                                    .into());
                                }
                                SwitchLabel::Default(span) => {
                                    default_count += 1;
                                    if default_count > 1 {
                                        return Err(Diagnostic::semantic(
                                            *span,
                                            "duplicate default label",
                                        )
                                        .into());
                                    }
                                }
                            }
                        }
                    }
                    if default_count == 0 {
                        return Err(Diagnostic::semantic(
                            stmt.span,
                            "the switch statement does not cover all possible input values",
                        )
                        .into());
                    }
                    return Err(Diagnostic::unsupported_semantic(
                        exprs.span(*selector),
                        "reference-type switch is unsupported",
                    )
                    .into());
                } else if let Some(selector_prim) = selector_ty.as_primitive().filter(|p| {
                    matches!(
                        p,
                        PrimitiveType::Byte
                            | PrimitiveType::Short
                            | PrimitiveType::Char
                            | PrimitiveType::Int
                    )
                }) {
                    SwitchSelector::Integral(selector_prim)
                } else {
                    return Err(Diagnostic::semantic(
                        exprs.span(*selector),
                        "switch selector must have type byte, short, char, int, or String",
                    )
                    .into());
                };

                self.enter_scope();
                self.control_stack.push(ControlTarget::Switch);

                let mut seen_int_cases: BTreeMap<i32, usize> = BTreeMap::new();
                let mut seen_string_cases: FxHashSet<JavaString> = FxHashSet::default();
                let mut seen_string_buckets: BTreeMap<i32, Vec<(JavaString, usize)>> =
                    BTreeMap::new();
                let mut default_group: Option<usize> = None;
                // Whether the block can complete normally: for groups after the last one, and for
                // rules after any of them.
                let mut completes = *form == SwitchForm::Groups;
                for (group_idx, group) in groups.iter().enumerate() {
                    for label in &group.labels {
                        match label {
                            SwitchLabel::Case(expr) => {
                                let span = exprs.span(*expr);
                                let case_ty = self.validate_expr_value(*expr, exprs)?;
                                match selector_kind {
                                    SwitchSelector::Integral(selector_prim) => {
                                        if !matches!(
                                            case_ty.as_primitive(),
                                            Some(
                                                PrimitiveType::Byte
                                                    | PrimitiveType::Short
                                                    | PrimitiveType::Char
                                                    | PrimitiveType::Int
                                            )
                                        ) {
                                            return Err(Diagnostic::semantic(
                                                span,
                                                "switch case label must be an integral constant expression",
                                            ).into());
                                        }
                                        let Some(val) = self
                                            .expr_facts
                                            .expr_primitive_constant(*expr)
                                            .and_then(PrimitiveConstant::as_int_value)
                                        else {
                                            return Err(Diagnostic::semantic(
                                                span,
                                                "switch case label must be a constant expression",
                                            )
                                            .into());
                                        };
                                        // The constant converts as in an assignment (JLS 25
                                        // §14.11.1).
                                        let constant = Some(PrimitiveConstant::Int(val));
                                        let context = Context::Assignment(constant, Holder::None);
                                        let classes = self.class.classes;
                                        let found =
                                            conversion(classes, case_ty, declared_ty, context)?;
                                        if found.is_permitted() != Ok(true) {
                                            // Each constant fits an `int`, but boxing gives no
                                            // `Integer` for one of another type.
                                            let message = if selector_prim == PrimitiveType::Int {
                                                "switch case constant for an `Integer` must have type int"
                                            } else {
                                                "switch case constant is out of range for selector type"
                                            };
                                            return Err(Diagnostic::semantic(span, message).into());
                                        }
                                        if seen_int_cases.insert(val, group_idx).is_some() {
                                            return Err(Diagnostic::semantic(
                                                span,
                                                format!("duplicate case label `{val}`"),
                                            )
                                            .into());
                                        }
                                    }
                                    SwitchSelector::String => {
                                        if case_ty != SourceType::string() {
                                            return Err(Diagnostic::semantic(
                                                span,
                                                "switch case label must be a String constant expression",
                                            ).into());
                                        }
                                        let Some(CompileConstant::String(val)) =
                                            self.expr_facts.expr_constant(*expr)
                                        else {
                                            return Err(Diagnostic::semantic(
                                                span,
                                                "switch case label must be a constant expression",
                                            )
                                            .into());
                                        };
                                        let val = val.clone();
                                        if !seen_string_cases.insert(val.clone()) {
                                            return Err(Diagnostic::semantic(
                                                span,
                                                "duplicate case label",
                                            )
                                            .into());
                                        }
                                        let hash = java_string_hash(&val);
                                        seen_string_buckets
                                            .entry(hash)
                                            .or_default()
                                            .push((val, group_idx));
                                    }
                                }
                            }
                            SwitchLabel::Default(span) => {
                                if default_group.is_some() {
                                    return Err(Diagnostic::semantic(
                                        *span,
                                        "duplicate default label",
                                    )
                                    .into());
                                }
                                default_group = Some(group_idx);
                            }
                        }
                    }

                    let group_completes = self.validate_group(&group.stmts, exprs)?;
                    completes = match form {
                        SwitchForm::Groups => group_completes,
                        SwitchForm::Rules => completes || group_completes,
                    };
                }
                let arrivals = self.end_target();
                self.exit_scope();

                let dispatch = match selector_kind {
                    SwitchSelector::Integral(_) => SwitchDispatch::Integral {
                        cases: seen_int_cases.into_iter().collect(),
                    },
                    SwitchSelector::String if seen_string_buckets.is_empty() => {
                        SwitchDispatch::StringEmpty
                    }
                    SwitchSelector::String => SwitchDispatch::String {
                        buckets: seen_string_buckets.into_iter().collect(),
                    },
                };
                let plan = SwitchPlan {
                    dispatch,
                    default_group,
                };
                let previous = self.switch_plans.insert(*selector, plan);
                assert!(
                    previous.is_none(),
                    "duplicate switch plan at {:?}",
                    stmt.span
                );

                Ok(default_group.is_none() || completes || arrivals.has_break)
            }
        }
    }
}
