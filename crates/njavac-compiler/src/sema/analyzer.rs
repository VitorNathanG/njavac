mod accessors;
mod anonymous_class;
mod assertions;
mod attribution;
mod enclosing;
mod enhanced_for;
mod evident_arguments;
mod exceptions;
mod intersections;
mod local_class;
mod resources;
mod type_variables;

use attribution::{PolyContext, ResultUse};
use exceptions::{Handler, TryBlock, innermost_finally};
use type_variables::require_no_type_variable;

use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::ast::{
    ArrayInitId, Class, ClassMember, ConstructorCallee, ConstructorDecl, ExprArena, ExprId,
    ExprKind, ForInit, LocalDecl, LocalDeclId, MethodBody, MethodDecl, Name, Param, Stmt, StmtKind,
    SwitchForm, SwitchGroup, SwitchLabel, VarInit,
};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::java_string::JavaString;
use crate::primitive::PrimitiveType;
use crate::source_type::{Capture, ClassId, ClassType, SourceType, UpperType};
use crate::span::Span;
use crate::types::Type;

use super::accessor::FieldUse;
use super::capture::{AnonymousCreation, Environment, OuterVariable, VariableId, VisibleVariable};
use super::constants::{CompileConstant, PrimitiveConstant};
use super::conversion::{Context, Holder, conversion};
use super::library_member::library_field;
use super::member::{FoundField, NamedVariable};
use super::scope;
use super::static_import::ImportedField;
use super::subtyping::{boxed_value, uses_library};
use super::throws::Thrown;
use super::{
    ASSERTIONS_DISABLED, Arguments, CallReceiver, ClassContext, ClosedResource, ConstructorCall,
    ConstructorId, ConstructorInfo, EnclosingInstance, ExprFacts, FieldAccess, FieldId, Finality,
    LibraryFieldId, LocalId, LocalInfo, MemberOrder, MethodHeader, MethodInfo, ResolvedCall,
    ResolvedInvocation, ResolvedVar, SwitchDispatch, SwitchPlan, UseConversion, java_string_hash,
    resolve_declared_type,
};

/// Dense active-scope index for DA/DU tracking. Indices `0..blank_final_count`
/// hold the blank `final` fields that the analyzed body can assign; indices
/// `blank_final_count..` hold active locals.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct ActiveIndex(usize);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ActiveVar {
    BlankField(FieldId),
    Local(LocalId),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct ResolvedLocal {
    id: LocalId,
    active: ActiveIndex,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ActiveTarget {
    Local(ResolvedLocal),
    Field {
        id: FieldId,
        /// Whether anything but `this` qualifies the field, or another class declares it.
        qualified: bool,
    },
    /// A field of a library class. It is always initialized.
    LibraryField {
        id: LibraryFieldId,
        /// The type here, which can name type variables of `capture`.
        ty: SourceType,
        /// The type of the value before the dot, if the field is a member of one.
        object: Option<SourceType>,
        /// The capture of the type of the object.
        capture: Option<Capture>,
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

/// Deterministic set of `ActiveIndex`es backed by canonical `u64` words with no
/// trailing zero words (`words.last() != Some(&0)`).
#[derive(Default, Clone, PartialEq, Eq, Debug)]
struct LocalBitSet {
    words: Vec<u64>,
}

impl LocalBitSet {
    fn full(len: usize) -> Self {
        let full_words = len / 64;
        let rem = len % 64;
        let mut words = vec![u64::MAX; full_words];
        if rem != 0 {
            words.push((1u64 << rem) - 1);
        }
        Self { words }
    }

    fn insert(&mut self, index: ActiveIndex) {
        let word = index.0 / 64;
        let mask = 1u64 << (index.0 % 64);
        if word >= self.words.len() {
            self.words.resize(word + 1, 0);
        }
        self.words[word] |= mask;
    }

    fn remove(&mut self, index: ActiveIndex) {
        if let Some(bits) = self.words.get_mut(index.0 / 64) {
            *bits &= !(1u64 << (index.0 % 64));
            self.trim_trailing_zeros();
        }
    }

    fn insert_all(&mut self, other: &Self) {
        if self.words.len() < other.words.len() {
            self.words.resize(other.words.len(), 0);
        }
        for (a, &b) in self.words.iter_mut().zip(&other.words) {
            *a |= b;
        }
    }

    fn remove_all(&mut self, other: &Self) {
        for (a, &b) in self.words.iter_mut().zip(&other.words) {
            *a &= !b;
        }
        self.trim_trailing_zeros();
    }

    fn truncate_above(&mut self, len: usize) {
        let word_idx = len / 64;
        if let Some(boundary) = self.words.get_mut(word_idx) {
            *boundary &= (1u64 << (len % 64)) - 1;
            self.words.truncate(word_idx + 1);
            self.trim_trailing_zeros();
        }
    }

    fn contains(&self, index: ActiveIndex) -> bool {
        let word = index.0 / 64;
        let mask = 1u64 << (index.0 % 64);
        self.words.get(word).is_some_and(|bits| (*bits & mask) != 0)
    }

    fn intersect_with(&mut self, other: &Self) {
        let len = self.words.len().min(other.words.len());
        self.words.truncate(len);
        for (a, &b) in self.words.iter_mut().zip(&other.words) {
            *a &= b;
        }
        self.trim_trailing_zeros();
    }

    fn trim_trailing_zeros(&mut self) {
        while self.words.last() == Some(&0) {
            self.words.pop();
        }
    }
}

/// JLS 16 definite-assignment and definite-unassignment state paired with its
/// loop-back-edge DU dependency depth (`dep_from`), which is `usize::MAX` when DU is
/// independent of enclosing loop back-edges, or the 1-based depth `k` of the outermost
/// active loop whose back-edge DU closes over this state.
#[derive(Clone, Debug)]
struct DaDuState {
    da: LocalBitSet,
    du: LocalBitSet,
    dep_from: usize,
}

impl DaDuState {
    fn entry() -> Self {
        Self {
            da: LocalBitSet::default(),
            du: LocalBitSet::default(),
            dep_from: usize::MAX,
        }
    }

    fn truncate_above(&mut self, active_base: usize) {
        self.da.truncate_above(active_base);
        self.du.truncate_above(active_base);
    }

    /// The state after a `finally` block that runs from this state. `after` is the state after
    /// the block if it runs from the start of the statement.
    fn followed_by(mut self, after: &Self) -> Self {
        self.da.insert_all(&after.da);
        self.du.intersect_with(&after.du);
        self.dep_from = self.dep_from.min(after.dep_from);
        self
    }
}

struct BoolFlowState {
    when_true: DaDuState,
    when_false: DaDuState,
}

fn intersect(mut a: DaDuState, b: &DaDuState) -> DaDuState {
    a.da.intersect_with(&b.da);
    a.du.intersect_with(&b.du);
    a.dep_from = a.dep_from.min(b.dep_from);
    a
}

fn merge_opt(acc: &mut Option<DaDuState>, incoming: DaDuState) {
    match acc.take() {
        None => *acc = Some(incoming),
        Some(prev) => *acc = Some(intersect(prev, &incoming)),
    }
}

fn merge_with_opt(base: DaDuState, opt: Option<DaDuState>) -> DaDuState {
    match opt {
        None => base,
        Some(other) => intersect(base, &other),
    }
}

/// A `break` or `continue` to an entry of the control stack.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Jump {
    target: usize,
    is_continue: bool,
}

/// Add a jump that leaves a statement with `state`.
fn merge_jump(jumps: &mut Vec<(Jump, DaDuState)>, jump: Jump, state: DaDuState) {
    if let Some((_, existing)) = jumps.iter_mut().find(|(it, _)| *it == jump) {
        *existing = intersect(state, existing);
    } else {
        jumps.push((jump, state));
    }
}

struct LoopState<'m> {
    /// Label attached directly to this loop (`L: while (...)`), never a chained outer label.
    immediate_label: Option<&'m str>,
    /// Active vars at the loop header (before `while`/`do`, or after the declarations in
    /// the header of a `for`).
    continue_active_base: usize,
    /// Single `dep_from` value shared by every non-vacuous state inside this loop.
    entry_dep: usize,
    continue_state: Option<DaDuState>,
    /// The first assignment of each variable around the loop (`< continue_active_base`) that is
    /// blank `final`, or can still be effectively final. It must be unassigned again whenever
    /// the loop repeats.
    first_assigns: BTreeMap<ActiveIndex, Span>,
    /// The jumps out of the loop to a target around it.
    outer_jumps: Vec<(Jump, DaDuState)>,
}

impl LoopState<'_> {
    fn record_first_assign(&mut self, active: ActiveIndex, span: Span) {
        if active.0 >= self.continue_active_base {
            return;
        }
        self.first_assigns.entry(active).or_insert(span);
    }
}

struct LoopClose {
    cond_when_false: DaDuState,
    du_back_edge: LocalBitSet,
    has_for_scope: bool,
}

enum ControlTargetKind<'m> {
    Labeled { name: &'m str },
    Loop(Box<LoopState<'m>>),
    Switch,
}

struct ControlTarget<'m> {
    kind: ControlTargetKind<'m>,
    /// Active vars before this statement (a `for` takes this before it enters its scope).
    break_active_base: usize,
    break_state: Option<DaDuState>,
}

pub(super) fn analyze_clinit(
    decl: &Class,
    class: &ClassContext<'_>,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
) -> SemaResult<MethodInfo> {
    let mut analyzer = MethodAnalyzer::new_initializer(class, true, expr_facts);
    analyzer.validate_initializers(decl, exprs)?;
    analyzer.require_blank_fields_assigned(None)?;
    analyzer.finish()
}

/// The analyzed instance initializers of a class.
pub(super) struct InstanceInit {
    body: MethodInfo,
    /// The blank `final` instance fields that are definitely assigned afterwards.
    assigned: LocalBitSet,
    /// The blank `final` instance fields that are definitely unassigned afterwards.
    unassigned: LocalBitSet,
}

impl InstanceInit {
    pub(super) fn body(&self) -> &MethodInfo {
        &self.body
    }

    pub(super) fn into_body(self) -> MethodInfo {
        self.body
    }
}

/// Analyze the instance field initializers and initializer blocks in textual
/// order. `this` is initialized before them.
pub(super) fn analyze_instance_init(
    decl: &Class,
    class: &ClassContext<'_>,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
) -> SemaResult<InstanceInit> {
    let mut analyzer = MethodAnalyzer::new_initializer(class, false, expr_facts);
    analyzer.validate_initializers(decl, exprs)?;
    Ok(InstanceInit {
        assigned: analyzer.flow.da.clone(),
        unassigned: analyzer.flow.du.clone(),
        body: analyzer.finish()?,
    })
}

/// The code that calls a constructor.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ConstructorCaller {
    /// An object creation expression without a body.
    Creation,
    /// `this(...)` or `super(...)`.
    Constructor,
    /// The constructor of this anonymous class. The arguments are those of the expression with
    /// its body (JLS 25 §15.9.5.1).
    AnonymousClass(ClassId),
}

impl ConstructorCaller {
    fn receiver(self) -> CallReceiver {
        match self {
            ConstructorCaller::Creation => CallReceiver::NewObject,
            ConstructorCaller::Constructor | ConstructorCaller::AnonymousClass(_) => {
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
    instance_init: &InstanceInit,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
) -> SemaResult<AnalyzedConstructor> {
    let (params, stmts) = decl.map_or((&[][..], &[][..]), |decl| {
        (decl.params.as_slice(), decl.body.as_slice())
    });
    let mut analyzer = MethodAnalyzer::new_constructor(class, &header.exceptions, expr_facts);
    analyzer.declare_params(params, &header.source_params)?;

    let call_index = stmts
        .iter()
        .position(|stmt| matches!(stmt.kind, StmtKind::ConstructorCall { .. }));
    let (prologue, stmts) = stmts.split_at(call_index.unwrap_or(0));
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

    let mut jls_reachable = true;
    for stmt in prologue {
        jls_reachable = analyzer.validate_stmt(stmt, exprs, jls_reachable)?;
    }
    let mut assigns_in_arguments = false;
    let (call, alternate) = match explicit_call {
        Some((_, _, _, span)) if !jls_reachable => return Err(unreachable_statement(span).into()),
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
            let unassigned = analyzer.flow.du.clone();
            let around = analyzer.start_captures();
            let call = analyzer.validate_super_call(qualifier, args, span, exprs)?;
            class.classes.types().replace_next_capture(around);
            assigns_in_arguments = analyzer.assigns_blank_field(&unassigned);
            analyzer.finish_super_call(instance_init);
            (ConstructorCall::Super(call), None)
        }
    };
    for stmt in stmts {
        if jls_reachable && matches!(stmt.kind, StmtKind::ConstructorCall { .. }) {
            return Err(Diagnostic::semantic(
                stmt.span,
                "constructor body has more than one constructor call",
            )
            .into());
        }
        jls_reachable = analyzer.validate_stmt(stmt, exprs, jls_reachable)?;
    }
    analyzer.require_blank_fields_assigned(decl.map(|decl| decl.name_span))?;
    let body = analyzer.finish()?;
    // Reported last, so that an invalid program is not refused as unsupported.
    if let Some((_, _, _, span)) = explicit_call {
        let unsupported = if !prologue.is_empty() {
            Some("constructor call after another statement is unsupported")
        } else if assigns_in_arguments {
            Some("assigning a final field in the arguments of a constructor call is unsupported")
        } else {
            None
        };
        if let Some(unsupported) = unsupported {
            return Err(Diagnostic::unsupported_semantic(span, unsupported).into());
        }
    }
    Ok(AnalyzedConstructor {
        body,
        call,
        alternate,
    })
}

/// Analyze the constructor of an anonymous class, which passes its parameters to the superclass
/// constructor (JLS 25 §15.9.5.1).
pub(super) fn analyze_anonymous_constructor(
    creation: &AnonymousCreation<'_>,
    class: &ClassContext<'_>,
    instance_init: &InstanceInit,
    expr_facts: &mut ExprFacts,
) -> SemaResult<AnalyzedConstructor> {
    let mut analyzer = MethodAnalyzer::new_constructor(class, &[], expr_facts);
    let call = analyzer.anonymous_super_call(creation)?;
    analyzer.finish_super_call(instance_init);
    analyzer.require_blank_fields_assigned(None)?;
    Ok(AnalyzedConstructor {
        body: analyzer.finish()?,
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

fn unknown_symbol(name: &Name) -> Diagnostic {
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
        !header.is_static,
        expr_facts,
    );
    analyzer.declare_params(&method.params, &header.source_params)?;
    let mut jls_reachable = true;
    match &method.body {
        MethodBody::Block { stmts, .. } => {
            for stmt in stmts {
                jls_reachable = analyzer.validate_stmt(stmt, exprs, jls_reachable)?;
            }
        }
        MethodBody::Native | MethodBody::Abstract => return analyzer.finish(),
    }
    if !header.return_type.is_void() && jls_reachable {
        return Err(Diagnostic::semantic(method.span, "missing return statement").into());
    }
    analyzer.finish()
}

struct Scope {
    symbols: FxHashMap<String, ResolvedLocal>,
    active_base: usize,
    /// The innermost local class in scope before the scope.
    local_class: Option<ClassId>,
}

/// How the code assigns a local. One that is not `final` is effectively final unless it has
/// `Repeated` assignments (JLS 25 §4.12.4).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Assignments {
    /// Only its initializer does, or it is a parameter.
    Initializer,
    /// It has no initializer, and is definitely unassigned before each assignment.
    WhereUnassigned,
    Repeated,
}

/// What a simple name denotes that is no local of the analyzed body.
enum OuterTarget {
    Field(ActiveTarget),
    /// A local variable around this local class.
    Variable(ClassId, VisibleVariable),
}

struct MethodAnalyzer<'a, 'c, 'm> {
    class: &'c ClassContext<'c>,
    /// Where names of classes occur, with the local classes in scope there.
    scope: scope::Scope<'c>,
    mode: AnalyzerMode,
    permitted: Permitted<'c>,
    /// Whether the body runs on an object.
    has_this: bool,
    /// Whether the analyzed code runs before the constructor call returns, when
    /// `this` is uninitialized.
    early_construction: bool,
    /// The number of the first capture in a statement. The body of a class that is inside an
    /// expression has other numbers than the captures before it in that expression.
    first_capture: u32,
    /// Whether the code is in a constructor and not in an initializer, so that it has the
    /// enclosing instance of an inner class as a parameter.
    has_outer_parameter: bool,
    /// Whether a constant condition excludes the code, so that the class file does not have it.
    is_omitted: bool,
    /// The operand of the last cast that was reached, without parentheses, and the type of
    /// the cast. It stays set, because an expression is the operand of one cast at most.
    cast_operand: Option<(ExprId, SourceType)>,
    /// The next expression that has a context for a reference conditional expression.
    poly_expr: Option<(ExprId, PolyContext)>,
    locals: Vec<LocalInfo>,
    /// The assignments of each local up to the current position.
    assignments: Vec<Assignments>,
    /// The uses of locals as resources that must be effectively final.
    effectively_final_uses: Vec<(LocalId, Span)>,
    /// The locals that code of a local class can use, in the order of their declarations.
    outer_variables: Vec<(VariableId, LocalId)>,
    /// The number of uses of outer variables that were recorded before the body.
    first_outer_use: usize,
    switch_plans: FxHashMap<ExprId, SwitchPlan>,
    scopes: Vec<Scope>,
    active_vars: Vec<ActiveVar>,
    blank_final_count: usize,
    /// The active index of each field of the analyzed class that is tracked.
    blank_final_active: Vec<Option<ActiveIndex>>,
    control_stack: Vec<ControlTarget<'m>>,
    active_loops: Vec<usize>,
    /// The `try` blocks around the current position, from the outermost on.
    try_blocks: Vec<TryBlock>,
    /// The `catch` clauses around the current position.
    handlers: Vec<Handler<'m>>,
    caught_classes: FxHashMap<LocalDeclId, Vec<ClassType>>,
    closed_resources: FxHashMap<LocalDeclId, ClosedResource>,
    element_conversions: FxHashMap<LocalDeclId, UseConversion>,
    /// By the condition.
    assertion_errors: FxHashMap<ExprId, ResolvedInvocation>,
    live_assertion: Option<Span>,
    flow: DaDuState,
    expr_facts: &'a mut ExprFacts,
}

impl<'a, 'c, 'm> MethodAnalyzer<'a, 'c, 'm> {
    fn new_method(
        class: &'c ClassContext<'c>,
        return_type: SourceType,
        permitted: Permitted<'c>,
        has_this: bool,
        expr_facts: &'a mut ExprFacts,
    ) -> Self {
        Self {
            class,
            scope: class.scope,
            mode: AnalyzerMode::Method { return_type },
            permitted,
            has_this,
            early_construction: false,
            first_capture: class.classes.types().next_capture(),
            has_outer_parameter: false,
            is_omitted: false,
            cast_operand: None,
            poly_expr: None,
            locals: Vec::new(),
            assignments: Vec::new(),
            effectively_final_uses: Vec::new(),
            outer_variables: Vec::new(),
            first_outer_use: expr_facts.captures.use_count(),
            switch_plans: FxHashMap::default(),
            scopes: vec![Scope {
                symbols: FxHashMap::default(),
                active_base: 0,
                local_class: None,
            }],
            active_vars: Vec::new(),
            blank_final_count: 0,
            blank_final_active: vec![None; class.members.fields.len()],
            control_stack: Vec::new(),
            active_loops: Vec::new(),
            try_blocks: Vec::new(),
            handlers: Vec::new(),
            caught_classes: FxHashMap::default(),
            closed_resources: FxHashMap::default(),
            element_conversions: FxHashMap::default(),
            assertion_errors: FxHashMap::default(),
            live_assertion: None,
            flow: DaDuState::entry(),
            expr_facts,
        }
    }

    fn finish(self) -> SemaResult<MethodInfo> {
        debug_assert!(self.control_stack.is_empty());
        debug_assert!(self.active_loops.is_empty());
        self.require_effectively_final()?;
        self.require_final_outer_variables()?;
        Ok(MethodInfo {
            locals: self.locals,
            switch_plans: self.switch_plans,
            caught_classes: self.caught_classes,
            closed_resources: self.closed_resources,
            element_conversions: self.element_conversions,
            outer_variables: self.outer_variables,
            assertion_errors: self.assertion_errors,
            live_assertion: self.live_assertion,
        })
    }

    /// Declare the parameters, which are assigned on entry.
    fn declare_params(&mut self, params: &[Param], types: &[SourceType]) -> SemaResult<()> {
        for (param, &ty) in params.iter().zip(types) {
            let finality = if param.is_final {
                Finality::NonBlankFinal
            } else {
                Finality::Mutable
            };
            let local = self.declare(&param.name, ty, finality)?;
            self.initialize_local(local);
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
        let mut analyzer = Self::new_method(class, SourceType::Void, permitted, true, expr_facts);
        analyzer.track_blank_finals(false);
        analyzer.early_construction = true;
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
            None => Permitted::Constructors(&class.members.constructor_headers),
        };
        let mut analyzer =
            Self::new_method(class, SourceType::Void, permitted, !is_static, expr_facts);
        analyzer.track_blank_finals(is_static);
        analyzer
    }

    /// Track the assignment of every static or every instance blank `final`
    /// field, before any local is declared. All of them start unassigned.
    fn track_blank_finals(&mut self, is_static: bool) {
        debug_assert!(self.active_vars.is_empty());
        for field in self.class.own_fields() {
            if field.finality == Finality::BlankFinal && field.is_static == is_static {
                let active = ActiveIndex(self.active_vars.len());
                self.active_vars.push(ActiveVar::BlankField(field.id));
                let position = field.id.index() - self.class.members.fields.start;
                self.blank_final_active[position] = Some(active);
                self.flow.du.insert(active);
            }
        }
        self.blank_final_count = self.active_vars.len();
        self.scopes[0].active_base = self.blank_final_count;
    }

    /// Validate the field initializers and initializer blocks of one kind in
    /// textual order.
    fn validate_initializers(&mut self, class: &'m Class, exprs: &ExprArena) -> SemaResult<()> {
        assert_eq!(
            self.expr_facts.len(),
            exprs.len(),
            "expression fact table length does not match expression arena"
        );

        let is_static = !self.has_this;
        let mut fields = self.class.own_fields().iter();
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
                        self.mode = AnalyzerMode::Initializer {
                            current_order: field.member_order,
                        };
                        let around = self.start_captures();
                        self.validate_var_init(init, field.source_type, Holder::None, exprs)?;
                        self.class.classes.types().replace_next_capture(around);
                    }
                }
                ClassMember::StaticInit(block) | ClassMember::InstanceInit(block) => {
                    let &current_order = block_orders.next().expect("initializer block order");
                    if matches!(member, ClassMember::StaticInit(_)) != is_static {
                        continue;
                    }
                    self.mode = AnalyzerMode::Initializer { current_order };
                    self.enter_scope();
                    let mut jls_reachable = true;
                    for stmt in &block.body {
                        jls_reachable = self.validate_stmt(stmt, exprs, jls_reachable)?;
                    }
                    self.exit_scope();
                    if !jls_reachable {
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

    /// Require that every tracked blank `final` field is assigned where a body
    /// ends. Without a `span`, report the field.
    fn require_blank_fields_assigned(&self, span: Option<Span>) -> SemaResult<()> {
        for field in self.class.own_fields() {
            self.require_field_assigned(field.id, span.unwrap_or(field.declaration))?;
        }
        Ok(())
    }

    fn tracked_blank_final(&self, id: FieldId) -> Option<ActiveIndex> {
        let position = id.index().checked_sub(self.class.members.fields.start)?;
        self.blank_final_active.get(position).copied().flatten()
    }

    /// Require that a field is definitely assigned if it is a tracked blank
    /// `final` field.
    fn require_field_assigned(&self, id: FieldId, span: Span) -> SemaResult<()> {
        if let Some(active) = self.tracked_blank_final(id)
            && !self.flow.da.contains(active)
        {
            return Err(Diagnostic::semantic(
                span,
                format!(
                    "variable `{}` might not have been initialized",
                    self.class.fields[id.index()].name
                ),
            )
            .into());
        }
        Ok(())
    }

    /// Require that a field is definitely unassigned if it is a tracked blank
    /// `final` field.
    fn require_field_unassigned(&self, id: FieldId, span: Span) -> SemaResult<()> {
        if let Some(active) = self.tracked_blank_final(id)
            && !self.flow.du.contains(active)
        {
            return Err(Diagnostic::semantic(
                span,
                format!(
                    "variable `{}` might already have been assigned",
                    self.class.fields[id.index()].name
                ),
            )
            .into());
        }
        Ok(())
    }

    /// The name of `class`, as if it occurred at `span`.
    fn class_name_at(&self, class: ClassType, span: Span) -> Name {
        Name {
            text: class.source_name(self.class.classes),
            span,
        }
    }

    /// Validate `this(args)`, which assigns every blank `final` instance field.
    /// Return the identifier of the called constructor and the call.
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
        let (id, call) = self.select_constructor(ty, &name, args, caller, None, exprs)?;
        for field in self.class.own_fields() {
            self.require_field_unassigned(field.id, span)?;
        }
        for index in 0..self.blank_final_count {
            self.mark_blank_field_assigned(ActiveIndex(index));
        }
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
            ClassType::Source(_) => {
                let name = self.class_name_at(class, span);
                let (_, call) =
                    self.select_constructor(ty, &name, args, caller, qualifier, exprs)?;
                Ok(call.with_enclosing(enclosing))
            }
            _ => {
                let name = self.class_name_at(class, span);
                let (_, _, call) =
                    self.select_library_constructor(ty, &name, args, caller, qualifier, exprs)?;
                Ok(call.with_enclosing(enclosing))
            }
        }
    }

    /// Whether a blank `final` field of `unassigned` is no longer definitely unassigned.
    fn assigns_blank_field(&self, unassigned: &LocalBitSet) -> bool {
        let mut fields = (0..self.blank_final_count).map(ActiveIndex);
        fields.any(|it| unassigned.contains(it) && !self.flow.du.contains(it))
    }

    /// Continue after the superclass constructor call and the instance
    /// initializers.
    fn finish_super_call(&mut self, instance_init: &InstanceInit) {
        self.finish_early_construction();
        for index in (0..self.blank_final_count).map(ActiveIndex) {
            if instance_init.assigned.contains(index) {
                self.flow.da.insert(index);
            }
            if !instance_init.unassigned.contains(index) {
                self.flow.du.remove(index);
            }
        }
    }

    /// From here on, `this` is initialized.
    fn finish_early_construction(&mut self) {
        self.early_construction = false;
    }

    fn vacuous(&self) -> DaDuState {
        let all = LocalBitSet::full(self.active_vars.len());
        DaDuState {
            da: all.clone(),
            du: all,
            dep_from: usize::MAX,
        }
    }

    fn enter_scope(&mut self) {
        self.scopes.push(Scope {
            symbols: FxHashMap::default(),
            active_base: self.active_vars.len(),
            local_class: self.scope.local_class,
        });
    }

    fn exit_scope(&mut self) {
        let scope = self.scopes.pop().expect("scope stack underflow");
        assert!(!self.scopes.is_empty(), "cannot exit the root scope");
        debug_assert!(scope.active_base >= self.blank_final_count);
        self.scope.local_class = scope.local_class;
        self.active_vars.truncate(scope.active_base);
        self.flow.truncate_above(scope.active_base);
    }

    fn declare(
        &mut self,
        name: &Name,
        ty: SourceType,
        finality: Finality,
    ) -> SemaResult<ResolvedLocal> {
        if self
            .scopes
            .iter()
            .any(|scope| scope.symbols.contains_key(&name.text))
        {
            return Err(Diagnostic::semantic(
                name.span,
                format!("duplicate local `{}`", name.text),
            )
            .into());
        }
        let id = LocalId(self.locals.len());
        let active = ActiveIndex(self.active_vars.len());
        debug_assert!(
            !self.flow.da.contains(active) && !self.flow.du.contains(active),
            "stale DA/DU bit at reused active index {active:?}"
        );
        let resolved = ResolvedLocal { id, active };
        self.locals.push(LocalInfo {
            name: name.text.clone(),
            declaration: name.span,
            ty: ty.erasure(self.class.classes),
            source_type: ty,
            finality,
            constant: None,
        });
        self.assignments.push(Assignments::WhereUnassigned);
        self.active_vars.push(ActiveVar::Local(id));
        self.scopes
            .last_mut()
            .expect("root scope is missing")
            .symbols
            .insert(name.text.clone(), resolved);
        self.flow.du.insert(active);
        Ok(resolved)
    }

    fn lookup_local(&self, text: &str) -> Option<ResolvedLocal> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.symbols.get(text).copied())
    }

    fn is_variable_in_scope(&self, name: &Name) -> SemaResult<bool> {
        Ok(self.lookup_local(&name.text).is_some()
            || self.class.variable_in_scope(name)?.is_some()
            || self.class.imported_field(name)?.is_some())
    }

    /// Resolve the name `expr` as an imported field.
    fn resolve_imported_field(&mut self, expr: ExprId, name: &Name) -> SemaResult<ActiveTarget> {
        let Some(ImportedField { owner, field }) = self.class.imported_field(name)? else {
            return Err(unknown_symbol(name).into());
        };
        self.record_field(expr, field, owner, FieldAccess::Direct, name, true)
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
        let (target, var, ty, is_inherited) = match field {
            FoundField::Source(id) => {
                let info = &self.class.fields[id.index()];
                let is_inherited = owner != ClassType::Source(info.owner);
                let target = ActiveTarget::Field {
                    id,
                    qualified: is_qualified || !self.class.is_own_field(field),
                };
                let var = ResolvedVar::Field { id, owner, access };
                (target, var, info.source_type, is_inherited)
            }
            FoundField::Library {
                field: record,
                view,
            } => {
                let classes = self.class.classes;
                let (field, ty) = library_field(classes, owner, record, view, name.span)?;
                let id = self.expr_facts.library_field_id(field);
                let target = ActiveTarget::LibraryField {
                    id,
                    ty,
                    object: None,
                    capture: view.capture(),
                };
                let own = self.class.classes.record(owner)?;
                let is_inherited = !own.fields.iter().any(|it| std::ptr::eq(it, record));
                (
                    target,
                    ResolvedVar::LibraryField { id, access },
                    ty,
                    is_inherited,
                )
            }
        };
        // The class file names the field as a member of `owner`, which can have or inherit a
        // synthetic field with this name and type.
        if is_inherited && name.text == ASSERTIONS_DISABLED && ty.is_boolean() {
            let message = format!("an inherited field `{ASSERTIONS_DISABLED}` is unsupported");
            return Err(Diagnostic::unsupported_semantic(name.span, message).into());
        }
        self.expr_facts.record_variable(expr, var);
        Ok(target)
    }

    /// Resolve the name `expr`, which is no local of the analyzed body: as a field that the
    /// analyzed class or one that encloses it declares or inherits, as a local variable around
    /// a local class, or as an imported field. Only the target of a simple assignment can be a
    /// field that is not initialized yet.
    fn resolve_outer_name(
        &mut self,
        expr: ExprId,
        name: &Name,
        usage: FieldUse,
    ) -> SemaResult<OuterTarget> {
        let is_simple_assign = usage == FieldUse::Assign;
        let (class, field) = match self.class.variable_in_scope(name)? {
            Some(NamedVariable::Field(class, field)) => (class, field),
            Some(NamedVariable::Outer(class, variable)) => {
                return Ok(OuterTarget::Variable(class, variable));
            }
            None => return Ok(OuterTarget::Field(self.resolve_imported_field(expr, name)?)),
        };
        let owner = ClassType::Source(class);
        self.check_unqualified_field_context(class, field, name, is_simple_assign)?;
        let is_enclosing = class != self.class.this_class() && !self.class.all.is_static(field);
        let (access, permission) = if is_enclosing {
            let through = self.class.access_through(UpperType::erased(owner))?;
            (FieldAccess::Enclosing(class), through)
        } else {
            (FieldAccess::Direct, self.scope.access)
        };
        let host = self.field_host(owner, field, name, access, permission)?;
        if !is_simple_assign
            && let FoundField::Source(id) = field
            && self.class.is_own_field(field)
        {
            self.check_unqualified_field_order(id, name.span)?;
        }
        let target = self.record_field(expr, field, owner, access, name, false)?;
        if is_enclosing {
            self.use_field_instance(class, target);
        }
        if let Some(host) = host {
            self.use_field_accessors(host, expr, usage)?;
        }
        Ok(OuterTarget::Field(target))
    }

    /// Check a field of `class` selected by simple name: an instance field needs an instance of
    /// `class`. Before the constructor call returns, one of the own class can only be the
    /// target of a simple assignment, if the class declares it itself.
    fn check_unqualified_field_context(
        &self,
        class: ClassId,
        field: FoundField<'_>,
        name: &Name,
        is_simple_assign: bool,
    ) -> SemaResult<()> {
        if self.class.all.is_static(field) {
            return Ok(());
        }
        if !self.reaches_instance(class) {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "non-static field `{}` cannot be referenced {}",
                    name.text,
                    self.why_unreachable(class)
                ),
            )
            .into());
        }
        if class != self.class.this_class() {
            return Ok(());
        }
        if is_simple_assign {
            return self.check_early_assignment(field, name);
        }
        if self.early_construction {
            return Err(early_field_reference(name).into());
        }
        Ok(())
    }

    /// Check a simple assignment to a field selected by simple name or through
    /// `this`. Before the constructor call returns, it cannot assign an instance field
    /// that is inherited or has an initializer.
    fn check_early_assignment(&self, field: FoundField<'_>, name: &Name) -> SemaResult<()> {
        if !self.early_construction || self.class.all.is_static(field) {
            return Ok(());
        }
        let FoundField::Source(id) = field else {
            return Err(early_field_reference(name).into());
        };
        if !self.class.is_own_field(field) {
            return Err(early_field_reference(name).into());
        }
        if self.class.fields[id.index()].init.is_some() {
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
        let field = &self.class.fields[id.index()];
        let is_static = !self.has_this;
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
                ExprKind::Name(name) if self.lookup_local(&name.text).is_none() => {
                    let field = match self.class.variable_in_scope(name)? {
                        Some(NamedVariable::Field(_, field)) => Some(field),
                        Some(NamedVariable::Outer(..)) => None,
                        None => self.class.imported_field(name)?.map(|it| it.field),
                    };
                    matches!(field, Some(FoundField::Library { field, .. }) if field.constant.is_none())
                }
                _ => false,
            };
            if can_be_enum_constant {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn read_name(&mut self, expr: ExprId, name: &Name) -> SemaResult<SourceType> {
        if let Some(local) = self.lookup_local(&name.text) {
            self.expr_facts
                .record_variable(expr, ResolvedVar::Local(local.id));
            self.require_local_assigned(local, name.span)?;
            return Ok(self.local_type(local.id));
        }
        match self.resolve_outer_name(expr, name, FieldUse::Read)? {
            OuterTarget::Field(target) => {
                self.require_target_assigned(target, name.span)?;
                self.record_field_value(expr, target, name.span)?;
                Ok(self.target_type(target))
            }
            OuterTarget::Variable(class, variable) => {
                self.read_outer_variable(expr, name, class, variable)
            }
        }
    }

    fn target_type(&self, target: ActiveTarget) -> SourceType {
        match target {
            ActiveTarget::Local(local) => self.local_type(local.id),
            ActiveTarget::Field { id, .. } => self.class.fields[id.index()].source_type,
            ActiveTarget::LibraryField { ty, .. } | ActiveTarget::ArrayElement(ty) => ty,
        }
    }

    fn local_type(&self, id: LocalId) -> SourceType {
        self.locals[id.0].source_type
    }

    /// Assign the value of a parameter or of the initializer to a local.
    fn initialize_local(&mut self, local: ResolvedLocal) {
        self.assignments[local.id.0] = if self.flow.du.contains(local.active) {
            Assignments::Initializer
        } else {
            Assignments::Repeated
        };
        self.mark_local_assigned(local);
    }

    fn mark_local_assigned(&mut self, local: ResolvedLocal) {
        self.mark_assigned(local.active);
    }

    fn mark_blank_field_assigned(&mut self, active: ActiveIndex) {
        debug_assert!(active.0 < self.blank_final_count);
        self.mark_assigned(active);
    }

    fn mark_assigned(&mut self, active: ActiveIndex) {
        self.flow.da.insert(active);
        self.flow.du.remove(active);
        if let Some(block) = self.try_blocks.last_mut() {
            block.assigned.insert(active);
        }
    }

    fn mark_target_assigned(&mut self, target: ActiveTarget) {
        match target {
            ActiveTarget::Local(local) => self.mark_local_assigned(local),
            ActiveTarget::Field {
                id,
                qualified: false,
            } => {
                if let Some(active) = self.tracked_blank_final(id) {
                    self.mark_blank_field_assigned(active);
                }
            }
            ActiveTarget::Field {
                qualified: true, ..
            }
            | ActiveTarget::LibraryField { .. }
            | ActiveTarget::ArrayElement(_) => {}
        }
    }

    /// Record an assignment to a variable that is blank `final` or not `final`, before the
    /// variable counts as assigned.
    fn record_assignment(&mut self, target: ActiveTarget, span: Span) {
        let active = match target {
            ActiveTarget::Local(local) => {
                let is_first = self.assignments[local.id.0] == Assignments::WhereUnassigned
                    && self.flow.du.contains(local.active);
                if self.locals[local.id.0].finality == Finality::Mutable && !is_first {
                    self.assignments[local.id.0] = Assignments::Repeated;
                    return;
                }
                local.active
            }
            ActiveTarget::Field {
                id,
                qualified: false,
            } => {
                let Some(active) = self.tracked_blank_final(id) else {
                    return;
                };
                active
            }
            ActiveTarget::Field {
                qualified: true, ..
            }
            | ActiveTarget::LibraryField { .. }
            | ActiveTarget::ArrayElement(_) => return,
        };
        let Some(&loop_idx) = self.active_loops.last() else {
            return;
        };
        let d = self.active_loops.len();
        let dep = self.flow.dep_from;
        if dep > d {
            return;
        }
        let ControlTargetKind::Loop(loop_state) = &mut self.control_stack[loop_idx].kind else {
            unreachable!()
        };
        debug_assert_eq!(dep, loop_state.entry_dep);
        loop_state.record_first_assign(active, span);
    }

    fn require_target_writable(&self, target: ActiveTarget, span: Span) -> SemaResult<()> {
        match target {
            ActiveTarget::Local(local) => {
                if self.locals[local.id.0].finality == Finality::NonBlankFinal {
                    return Err(Diagnostic::semantic(
                        span,
                        format!(
                            "cannot assign a value to final variable `{}`",
                            self.locals[local.id.0].name
                        ),
                    )
                    .into());
                }
                Ok(())
            }
            ActiveTarget::Field { id, qualified } => {
                let field = &self.class.fields[id.index()];
                let forbidden = match field.finality {
                    Finality::Mutable => false,
                    Finality::NonBlankFinal => true,
                    Finality::BlankFinal => qualified || self.tracked_blank_final(id).is_none(),
                };
                if forbidden {
                    return Err(Diagnostic::semantic(
                        span,
                        format!("cannot assign a value to final variable `{}`", field.name),
                    )
                    .into());
                }
                Ok(())
            }
            ActiveTarget::LibraryField { id, .. } => {
                let field = self.expr_facts.library_field(id);
                if field.is_final {
                    return Err(Diagnostic::semantic(
                        span,
                        format!("cannot assign a value to final variable `{}`", field.name),
                    )
                    .into());
                }
                Ok(())
            }
            ActiveTarget::ArrayElement(_) => Ok(()),
        }
    }

    fn require_local_assigned(&self, local: ResolvedLocal, span: Span) -> SemaResult<()> {
        if !self.flow.da.contains(local.active) {
            return Err(Diagnostic::semantic(
                span,
                format!(
                    "local `{}` might not have been initialized",
                    self.locals[local.id.0].name
                ),
            )
            .into());
        }
        Ok(())
    }

    fn require_target_assigned(&self, target: ActiveTarget, span: Span) -> SemaResult<()> {
        match target {
            ActiveTarget::Local(local) => self.require_local_assigned(local, span),
            ActiveTarget::Field {
                id,
                qualified: false,
            } => self.require_field_assigned(id, span),
            ActiveTarget::Field {
                qualified: true, ..
            }
            | ActiveTarget::LibraryField { .. }
            | ActiveTarget::ArrayElement(_) => Ok(()),
        }
    }

    fn require_target_blank_final_unassigned(
        &self,
        target: ActiveTarget,
        span: Span,
    ) -> SemaResult<()> {
        match target {
            ActiveTarget::Local(local) => {
                if self.locals[local.id.0].finality == Finality::BlankFinal
                    && !self.flow.du.contains(local.active)
                {
                    return Err(Diagnostic::semantic(
                        span,
                        format!(
                            "variable `{}` might already have been assigned",
                            self.locals[local.id.0].name
                        ),
                    )
                    .into());
                }
                Ok(())
            }
            ActiveTarget::Field {
                id,
                qualified: false,
            } => self.require_field_unassigned(id, span),
            ActiveTarget::Field {
                qualified: true, ..
            }
            | ActiveTarget::LibraryField { .. }
            | ActiveTarget::ArrayElement(_) => Ok(()),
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
            self.expr_facts.record_local(item.id, local.id);
            if let Some(init) = item.init {
                self.validate_var_init(init, target, Holder::None, exprs)?;
                let constant = match init {
                    VarInit::Expr(expr) if decl.is_final => {
                        match (target, self.expr_facts.expr_constant(expr)) {
                            (SourceType::Primitive(p), Some(CompileConstant::Primitive(val))) => {
                                Some(CompileConstant::Primitive(val.convert(p)))
                            }
                            (t, Some(CompileConstant::String(s))) if t == SourceType::string() => {
                                Some(CompileConstant::String(s.clone()))
                            }
                            _ => None,
                        }
                    }
                    VarInit::Expr(_) | VarInit::ArrayInit(_) => None,
                };
                self.locals[local.id.0].constant = constant;
                self.initialize_local(local);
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
                self.validate_assigned(expr, target, holder, exprs)?;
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

    fn push_loop(
        &mut self,
        immediate_label: Option<&'m str>,
        break_active_base: usize,
        continue_active_base: usize,
    ) {
        let loop_idx = self.control_stack.len();
        let d = self.active_loops.len() + 1;
        let entry_dep = self.flow.dep_from.min(d);
        self.flow.dep_from = entry_dep;
        self.control_stack.push(ControlTarget {
            kind: ControlTargetKind::Loop(Box::new(LoopState {
                immediate_label,
                continue_active_base,
                entry_dep,
                continue_state: None,
                first_assigns: BTreeMap::new(),
                outer_jumps: Vec::new(),
            })),
            break_active_base,
            break_state: None,
        });
        self.active_loops.push(loop_idx);
    }

    fn take_top_loop_continue(&mut self) -> Option<DaDuState> {
        let &loop_idx = self.active_loops.last().expect("no active loop");
        let ControlTargetKind::Loop(loop_state) = &mut self.control_stack[loop_idx].kind else {
            unreachable!()
        };
        loop_state.continue_state.take()
    }

    /// Validate a `break` or `continue`.
    fn validate_jump(&mut self, jump: Jump) {
        let after = self.vacuous();
        let state = std::mem::replace(&mut self.flow, after);
        self.forward_jump(jump, state);
    }

    /// Bring a jump with `state` to its target, or to the end of the innermost loop or block
    /// with a `finally` clause that it leaves.
    fn forward_jump(&mut self, jump: Jump, mut state: DaDuState) {
        let Jump {
            target,
            is_continue,
        } = jump;
        let finally = innermost_finally(&mut self.try_blocks).filter(|it| !it.contains(target));
        let left_loop = self.active_loops.last().copied().filter(|&it| {
            it > target && finally.as_ref().is_none_or(|finally| finally.contains(it))
        });
        if let Some(left_loop) = left_loop {
            let ControlTargetKind::Loop(left_loop) = &mut self.control_stack[left_loop].kind else {
                unreachable!()
            };
            merge_jump(&mut left_loop.outer_jumps, jump, state);
        } else if let Some(finally) = finally {
            merge_jump(&mut finally.jumps, jump, state);
        } else {
            let target = &mut self.control_stack[target];
            match &mut target.kind {
                ControlTargetKind::Loop(target) if is_continue => {
                    state.truncate_above(target.continue_active_base);
                    merge_opt(&mut target.continue_state, state);
                }
                _ => {
                    assert!(!is_continue, "only a loop can be continued");
                    state.truncate_above(target.break_active_base);
                    merge_opt(&mut target.break_state, state);
                }
            }
        }
    }

    /// Validate a `return` that leaves the body with the state `flow`, or the innermost block
    /// with a `finally` clause, which can still assign fields.
    fn validate_return_state(&mut self, span: Span) -> SemaResult<()> {
        let mut fields = (0..self.blank_final_count).map(ActiveIndex);
        if fields.any(|it| !self.flow.da.contains(it))
            && let Some(finally) = innermost_finally(&mut self.try_blocks)
        {
            finally.returns.push((span, self.flow.clone()));
            return Ok(());
        }
        self.require_blank_fields_assigned(Some(span))
    }

    fn finalize_loop(&mut self, mut close: LoopClose) -> SemaResult<bool> {
        let d = self.active_loops.len();
        let popped_loop_idx = self.active_loops.pop().expect("active_loops underflow");
        let target = self.control_stack.pop().expect("control_stack underflow");
        debug_assert_eq!(popped_loop_idx, self.control_stack.len());
        let ControlTargetKind::Loop(loop_state) = target.kind else {
            unreachable!()
        };

        let propagate_to_parent = loop_state.entry_dep < d;
        for (active, span) in loop_state.first_assigns {
            if !close.du_back_edge.contains(active) {
                let var_name = match self.active_vars[active.0] {
                    ActiveVar::BlankField(fid) => &self.class.fields[fid.index()].name,
                    ActiveVar::Local(id) if self.locals[id.0].finality == Finality::Mutable => {
                        self.assignments[id.0] = Assignments::Repeated;
                        continue;
                    }
                    ActiveVar::Local(id) => &self.locals[id.0].name,
                };
                return Err(Diagnostic::semantic(
                    span,
                    format!("variable `{var_name}` might be assigned in loop"),
                )
                .into());
            }
            if propagate_to_parent && let Some(&parent_idx) = self.active_loops.last() {
                let ControlTargetKind::Loop(parent_loop) = &mut self.control_stack[parent_idx].kind
                else {
                    unreachable!()
                };
                parent_loop.record_first_assign(active, span);
            }
        }

        if close.has_for_scope {
            self.exit_scope();
            close
                .cond_when_false
                .truncate_above(target.break_active_base);
        }

        let has_jls_break = target.break_state.is_some();
        let mut exit_state = merge_with_opt(close.cond_when_false, target.break_state);
        if exit_state.dep_from <= d {
            exit_state.du.intersect_with(&close.du_back_edge);
        }
        if exit_state.dep_from == d {
            exit_state.dep_from = usize::MAX;
        }
        self.flow = exit_state;
        for (jump, mut state) in loop_state.outer_jumps {
            if state.dep_from <= d {
                state.du.intersect_with(&close.du_back_edge);
            }
            if state.dep_from == d {
                state.dep_from = usize::MAX;
            }
            self.forward_jump(jump, state);
        }

        Ok(has_jls_break)
    }

    fn const_bool_value(&self, expr: ExprId) -> Option<bool> {
        match self.expr_facts.expr_primitive_constant(expr) {
            Some(PrimitiveConstant::Boolean(b)) => Some(b),
            _ => None,
        }
    }

    fn validate_stmt(
        &mut self,
        stmt: &'m Stmt,
        exprs: &ExprArena,
        jls_reachable: bool,
    ) -> SemaResult<bool> {
        let around = self.start_captures();
        let result = self.validate_stmt_with_label(stmt, exprs, jls_reachable, None);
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
        let mut reachable = true;
        for inner in stmts {
            reachable = self.validate_stmt(inner, exprs, reachable)?;
        }
        self.exit_scope();
        Ok(reachable)
    }

    fn validate_stmt_with_label(
        &mut self,
        stmt: &'m Stmt,
        exprs: &ExprArena,
        jls_reachable: bool,
        immediate_label: Option<&'m str>,
    ) -> SemaResult<bool> {
        if !jls_reachable {
            return Err(unreachable_statement(stmt.span).into());
        }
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
                    AnalyzerMode::Method { .. } if self.early_construction => {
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
                                self.validate_assigned(*expr_id, return_type, Holder::None, exprs)?;
                            }
                        }
                    }
                }
                self.validate_return_state(stmt.span)?;
                self.flow = self.vacuous();
                Ok(false)
            }
            StmtKind::Try { block, catches } => self.validate_try(block, catches, exprs),
            StmtKind::TryFinally { block, finally } => self.validate_finally(block, finally, exprs),
            StmtKind::TryResource(statement) => self.validate_try_resource(statement, exprs),
            StmtKind::Synchronized(statement) => self.validate_synchronized(statement, exprs),
            StmtKind::Assert { condition, message } => {
                self.validate_assert(*condition, *message, stmt.span, exprs)?;
                Ok(true)
            }
            StmtKind::Throw { expr } => {
                self.validate_throw(*expr, stmt.span, exprs)?;
                self.flow = self.vacuous();
                Ok(false)
            }
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let cond_bool = self.validate_condition(*cond, exprs, "if condition")?;

                let taken = self.expr_facts.boolean_flow(*cond).code_free();
                let is_omitted = self.is_omitted;

                self.flow = cond_bool.when_true;
                self.is_omitted = is_omitted || taken == Some(false);
                let then_completes = self.validate_stmt(then_branch, exprs, true)?;
                let then_after = std::mem::replace(&mut self.flow, cond_bool.when_false);

                self.is_omitted = is_omitted || taken == Some(true);
                let else_completes = if let Some(else_branch) = else_branch {
                    self.validate_stmt(else_branch, exprs, true)?
                } else {
                    true
                };
                self.is_omitted = is_omitted;
                let else_after = std::mem::replace(&mut self.flow, DaDuState::entry());

                self.flow = intersect(then_after, &else_after);
                Ok(then_completes || else_completes)
            }
            StmtKind::Labeled { label, body } => {
                if self.control_stack.iter().any(|target| {
                    matches!(target.kind, ControlTargetKind::Labeled { name } if name == label.text.as_str())
                }) {
                    return Err(Diagnostic::semantic(
                        label.span,
                        format!("duplicate label `{}`", label.text),
                    ).into());
                }
                let active_base = self.active_vars.len();
                self.control_stack.push(ControlTarget {
                    kind: ControlTargetKind::Labeled {
                        name: label.text.as_str(),
                    },
                    break_active_base: active_base,
                    break_state: None,
                });
                let child_label = body.kind.is_loop().then_some(label.text.as_str());
                let body_completes =
                    self.validate_stmt_with_label(body, exprs, true, child_label)?;
                let target = self.control_stack.pop().expect("control_stack underflow");
                let has_jls_break = target.break_state.is_some();
                let body_after = std::mem::replace(&mut self.flow, DaDuState::entry());
                self.flow = merge_with_opt(body_after, target.break_state);
                Ok(body_completes || has_jls_break)
            }
            StmtKind::Break { label } => {
                let target = match label {
                    None => self
                        .control_stack
                        .iter()
                        .enumerate()
                        .rev()
                        .find_map(|(idx, target)| {
                            matches!(
                                target.kind,
                                ControlTargetKind::Loop(_) | ControlTargetKind::Switch
                            )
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
                        .find_map(|(idx, target)| match target.kind {
                            ControlTargetKind::Labeled { name: target_name }
                                if target_name == name.text.as_str() =>
                            {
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
                self.validate_jump(Jump {
                    target,
                    is_continue: false,
                });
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
                            matches!(target.kind, ControlTargetKind::Loop(_)).then_some(idx)
                        })
                        .ok_or_else(|| {
                            Diagnostic::semantic(stmt.span, "continue outside of loop")
                        })?,
                    Some(name) => {
                        if let Some(found) =
                            self.control_stack.iter().enumerate().rev().find_map(
                                |(idx, target)| match &target.kind {
                                    ControlTargetKind::Loop(loop_state)
                                        if loop_state.immediate_label == Some(name.text.as_str()) =>
                                    {
                                        Some(idx)
                                    }
                                    _ => None,
                                },
                            )
                        {
                            found
                        } else if self.control_stack.iter().any(|target| {
                            matches!(target.kind, ControlTargetKind::Labeled { name: target_name } if target_name == name.text.as_str())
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
                self.validate_jump(Jump {
                    target,
                    is_continue: true,
                });
                Ok(false)
            }
            StmtKind::While { cond, body, .. } => {
                let active_base = self.active_vars.len();
                self.push_loop(immediate_label, active_base, active_base);

                let cond_bool = self.validate_condition(*cond, exprs, "while condition")?;
                let const_bool = self.const_bool_value(*cond);

                self.flow = cond_bool.when_true;
                let _ = self.validate_stmt(body, exprs, const_bool != Some(false))?;
                let after_body = std::mem::replace(&mut self.flow, DaDuState::entry());

                let cont_state = self.take_top_loop_continue();
                let mut back_state = merge_with_opt(after_body, cont_state);
                back_state.truncate_above(active_base);
                let du_back_edge = back_state.du;

                let has_jls_break = self.finalize_loop(LoopClose {
                    cond_when_false: cond_bool.when_false,
                    du_back_edge,
                    has_for_scope: false,
                })?;
                Ok(const_bool != Some(true) || has_jls_break)
            }
            StmtKind::For(for_stmt) => {
                let break_active_base = self.active_vars.len();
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
                let continue_active_base = self.active_vars.len();
                self.push_loop(immediate_label, break_active_base, continue_active_base);

                let (cond_when_true, cond_when_false, const_bool) = if let Some(cond) =
                    &for_stmt.cond
                {
                    let cond_bool = self.validate_condition(cond.expr, exprs, "for condition")?;
                    let const_bool = self.const_bool_value(cond.expr);
                    (cond_bool.when_true, cond_bool.when_false, const_bool)
                } else {
                    (self.flow.clone(), self.vacuous(), Some(true))
                };

                self.flow = cond_when_true;
                let _ = self.validate_stmt(&for_stmt.body, exprs, const_bool != Some(false))?;
                let after_body = std::mem::replace(&mut self.flow, DaDuState::entry());

                let cont_state = self.take_top_loop_continue();
                let mut after_body_and_cont = merge_with_opt(after_body, cont_state);
                after_body_and_cont.truncate_above(continue_active_base);

                self.flow = after_body_and_cont;
                for item in &for_stmt.update {
                    self.validate_stmt_expr(item.expr, exprs)?;
                }
                self.flow.truncate_above(continue_active_base);
                let du_back_edge = self.flow.du.clone();

                let has_jls_break = self.finalize_loop(LoopClose {
                    cond_when_false,
                    du_back_edge,
                    has_for_scope: true,
                })?;
                Ok(const_bool != Some(true) || has_jls_break)
            }
            StmtKind::EnhancedFor(statement) => {
                self.validate_enhanced_for(statement, immediate_label, exprs)?;
                Ok(true)
            }
            StmtKind::Do { body, cond, .. } => {
                let active_base = self.active_vars.len();
                self.push_loop(immediate_label, active_base, active_base);

                let body_completes = self.validate_stmt(body, exprs, true)?;
                let after_body = std::mem::replace(&mut self.flow, DaDuState::entry());

                let cont_state = self.take_top_loop_continue();
                let has_jls_continue = cont_state.is_some();
                let mut before_cond = merge_with_opt(after_body, cont_state);
                before_cond.truncate_above(active_base);

                self.flow = before_cond;
                let cond_bool = self.validate_condition(*cond, exprs, "do-while condition")?;
                let const_bool = self.const_bool_value(*cond);
                let du_back_edge = cond_bool.when_true.du;

                let has_jls_break = self.finalize_loop(LoopClose {
                    cond_when_false: cond_bool.when_false,
                    du_back_edge,
                    has_for_scope: false,
                })?;
                Ok(
                    ((body_completes || has_jls_continue) && const_bool != Some(true))
                        || has_jls_break,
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

                let after_selector = self.flow.clone();
                let before_switch_active_base = self.active_vars.len();

                self.enter_scope();
                self.control_stack.push(ControlTarget {
                    kind: ControlTargetKind::Switch,
                    break_active_base: before_switch_active_base,
                    break_state: None,
                });

                let mut seen_int_cases: BTreeMap<i32, usize> = BTreeMap::new();
                let mut seen_string_cases: FxHashSet<JavaString> = FxHashSet::default();
                let mut seen_string_buckets: BTreeMap<i32, Vec<(JavaString, usize)>> =
                    BTreeMap::new();
                let mut default_group: Option<usize> = None;
                // The state after the block and whether it can complete normally: for groups after
                // the last one, and for rules after all of them.
                let (mut exit, mut completes) = match form {
                    SwitchForm::Groups => (after_selector.clone(), true),
                    SwitchForm::Rules => (self.vacuous(), false),
                };
                let mut direct_entry = after_selector.clone();
                let mut direct_entry_du_end = before_switch_active_base;

                for (group_idx, group) in groups.iter().enumerate() {
                    for label in &group.labels {
                        match label {
                            SwitchLabel::Case(expr) => {
                                let span = exprs.span(*expr);
                                self.flow = after_selector.clone();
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

                    debug_assert!(self.active_vars.len() >= direct_entry_du_end);
                    for i in direct_entry_du_end..self.active_vars.len() {
                        direct_entry.du.insert(ActiveIndex(i));
                    }
                    direct_entry_du_end = self.active_vars.len();
                    self.flow = match form {
                        SwitchForm::Groups => intersect(exit.clone(), &direct_entry),
                        SwitchForm::Rules => direct_entry.clone(),
                    };

                    let mut group_jls_reachable = true;
                    let local_class = self.scope.local_class;
                    for inner in &group.stmts {
                        group_jls_reachable =
                            self.validate_stmt(inner, exprs, group_jls_reachable)?;
                    }
                    self.scope.local_class = local_class;
                    match form {
                        SwitchForm::Groups => {
                            exit = self.flow.clone();
                            completes = group_jls_reachable;
                        }
                        SwitchForm::Rules => {
                            exit = intersect(exit, &self.flow);
                            completes |= group_jls_reachable;
                        }
                    }
                }

                let target = self.control_stack.pop().expect("control_stack underflow");
                let has_jls_break = target.break_state.is_some();
                self.flow = exit;
                self.exit_scope();

                let mut exit = self.flow.clone();
                if default_group.is_none() {
                    exit = intersect(exit, &after_selector);
                }
                if let Some(b_state) = target.break_state {
                    exit = intersect(exit, &b_state);
                }
                self.flow = exit;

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

                Ok(default_group.is_none() || completes || has_jls_break)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::{ActiveIndex, LocalBitSet, MethodAnalyzer};
    use crate::ast::{ArrayInitArena, Name};
    use crate::primitive::PrimitiveType;
    use crate::sema::member::Members;
    use crate::sema::scope::{Scope, UnitScope};
    use crate::sema::{ClassContext, ClassMembers, ExprFacts, Finality};
    use crate::source_type::{ClassType, SourceType};
    use crate::span::Span;
    use crate::types::ClassTable;

    fn string_array() -> SourceType {
        SourceType::with_dims(ClassType::String.into(), 1)
    }

    fn empty_class_ctx<'a>(
        classes: &'a ClassTable,
        members: &'a [ClassMembers<'a>],
        array_inits: &'a ArrayInitArena,
    ) -> ClassContext<'a> {
        static UNIT: LazyLock<UnitScope> = LazyLock::new(UnitScope::unnamed);
        ClassContext {
            scope: Scope::outside(classes, &UNIT),
            classes,
            members: &members[0],
            all: Members {
                classes,
                declared: members,
                fields: &[],
            },
            fields: &[],
            array_inits,
            source_classes: &[],
            scopes: &[],
            environment: None,
        }
    }

    fn bitset(ids: &[usize]) -> LocalBitSet {
        let mut set = LocalBitSet::default();
        for &id in ids {
            set.insert(ActiveIndex(id));
        }
        set
    }

    #[test]
    fn local_bitset_tracks_multi_word_trimming_and_truncation() {
        let mut set = LocalBitSet::default();
        assert!(!set.contains(ActiveIndex(0)));
        set.remove(ActiveIndex(500));
        assert_eq!(set, LocalBitSet::default());

        let ordered = [0usize, 63, 64, 65, 127, 128, 500];
        for &id in ordered.iter().rev() {
            set.insert(ActiveIndex(id));
            assert!(set.contains(ActiveIndex(id)));
        }
        assert!(!set.contains(ActiveIndex(1)));
        assert!(!set.contains(ActiveIndex(62)));
        assert!(!set.contains(ActiveIndex(499)));
        assert!(!set.contains(ActiveIndex(501)));

        let mut high = bitset(&[0, 500]);
        assert_eq!(high.words.len(), 8);
        high.remove(ActiveIndex(501));
        assert_eq!(high, bitset(&[0, 500]));
        high.remove(ActiveIndex(500));
        assert_eq!(high.words.len(), 1);
        assert_eq!(high, bitset(&[0]));

        let mut trimmed = bitset(&[0, 500]);
        trimmed.intersect_with(&bitset(&[0, 499]));
        assert_eq!(trimmed.words.len(), 1);
        assert_eq!(trimmed, bitset(&[0]));

        let mut keep_high = bitset(&[0, 500, 501]);
        keep_high.remove(ActiveIndex(500));
        assert!(!keep_high.contains(ActiveIndex(500)));
        assert!(keep_high.contains(ActiveIndex(501)));
        assert_eq!(keep_high.words.len(), 8);

        let mut single_high = bitset(&[64]);
        single_high.remove(ActiveIndex(64));
        assert!(single_high.words.is_empty());
        assert_eq!(single_high, LocalBitSet::default());

        assert!(LocalBitSet::full(0).words.is_empty());
        assert_eq!(LocalBitSet::full(1), bitset(&[0]));
        assert_eq!(LocalBitSet::full(64).words, vec![u64::MAX]);
        assert_eq!(LocalBitSet::full(65).words, vec![u64::MAX, 1]);
        let mut trunc = LocalBitSet::full(65);
        trunc.truncate_above(65);
        assert_eq!(trunc, LocalBitSet::full(65));
        for len in [64, 63, 1, 0] {
            trunc.truncate_above(len);
            assert_eq!(trunc, LocalBitSet::full(len));
        }

        let mut upper = bitset(&[0, 64]);
        upper.truncate_above(1);
        assert_eq!(upper, bitset(&[0]));

        let mut long_left = bitset(&[0, 500]);
        long_left.intersect_with(&bitset(&[0]));
        assert_eq!(long_left.words.len(), 1);
        assert_eq!(long_left, bitset(&[0]));

        let mut short_left = bitset(&[0]);
        short_left.intersect_with(&bitset(&[0, 500]));
        assert_eq!(short_left.words.len(), 1);
        assert_eq!(short_left, bitset(&[0]));

        let mut multi = bitset(&[0, 64, 128, 500]);
        multi.intersect_with(&bitset(&[0, 64, 129, 499]));
        assert_eq!(multi.words.len(), 2);
        assert_eq!(multi, bitset(&[0, 64]));
    }

    #[test]
    fn exit_scope_forgets_the_assignment_of_its_locals() {
        let array_inits = ArrayInitArena::default();
        let mut classes = ClassTable::default();
        let members = [ClassMembers::empty(classes.declare("", "Test", 0).unwrap())];
        let ctx = empty_class_ctx(&classes, &members, &array_inits);
        let mut expr_facts = ExprFacts::new(0, 0, 0, 1);
        let mut analyzer = MethodAnalyzer::new_initializer(&ctx, true, &mut expr_facts);
        let name = |text: &str, start: usize| Name {
            text: text.into(),
            span: Span::new(start, start + text.len()),
        };

        let args_local = analyzer
            .declare(&name("args", 0), string_array(), Finality::Mutable)
            .unwrap();
        analyzer.mark_local_assigned(args_local);

        analyzer.enter_scope();
        let u = analyzer
            .declare(
                &name("u", 5),
                PrimitiveType::Int.into(),
                Finality::BlankFinal,
            )
            .unwrap();
        assert_eq!(analyzer.active_vars.len(), 2);
        assert!(analyzer.flow.du.contains(u.active));
        assert!(!analyzer.flow.da.contains(u.active));
        analyzer.exit_scope();
        assert_eq!(analyzer.active_vars.len(), 1);
        assert!(!analyzer.flow.da.contains(u.active));
        assert!(!analyzer.flow.du.contains(u.active));

        analyzer.enter_scope();
        let v1 = analyzer
            .declare(&name("v1", 7), PrimitiveType::Int.into(), Finality::Mutable)
            .unwrap();
        let v2 = analyzer
            .declare(
                &name("v2", 10),
                PrimitiveType::Int.into(),
                Finality::Mutable,
            )
            .unwrap();
        let v3 = analyzer
            .declare(
                &name("v3", 13),
                PrimitiveType::Int.into(),
                Finality::BlankFinal,
            )
            .unwrap();
        analyzer.mark_local_assigned(v1);
        analyzer.mark_local_assigned(v3);
        analyzer.exit_scope();
        assert_eq!(analyzer.active_vars.len(), 1);
        for local in [v1, v2, v3] {
            assert!(!analyzer.flow.da.contains(local.active));
            assert!(!analyzer.flow.du.contains(local.active));
        }
        assert!(analyzer.flow.da.contains(args_local.active));

        analyzer.enter_scope();
        for i in 0..63usize {
            let text = format!("u{i}");
            let start = 100 + i * 4;
            let _ = analyzer
                .declare(
                    &Name {
                        span: Span::new(start, start + text.len()),
                        text,
                    },
                    PrimitiveType::Int.into(),
                    Finality::Mutable,
                )
                .unwrap();
        }
        let high = analyzer
            .declare(
                &name("hi", 400),
                PrimitiveType::Int.into(),
                Finality::Mutable,
            )
            .unwrap();
        assert_eq!(high.active, ActiveIndex(64));
        analyzer.mark_local_assigned(high);
        analyzer.exit_scope();
        assert_eq!(analyzer.active_vars.len(), 1);
        assert!(!analyzer.flow.da.contains(high.active));
    }

    #[test]
    fn sequential_sibling_scopes_keep_local_bitsets_bounded_to_active_depth() {
        let array_inits = ArrayInitArena::default();
        let mut classes = ClassTable::default();
        let members = [ClassMembers::empty(classes.declare("", "Test", 0).unwrap())];
        let ctx = empty_class_ctx(&classes, &members, &array_inits);
        let mut expr_facts = ExprFacts::new(0, 0, 0, 1);
        let mut analyzer = MethodAnalyzer::new_initializer(&ctx, true, &mut expr_facts);
        let args = analyzer
            .declare(
                &Name {
                    text: "args".into(),
                    span: Span::new(0, 4),
                },
                string_array(),
                Finality::Mutable,
            )
            .unwrap();
        analyzer.mark_local_assigned(args);

        for i in 0..1_000usize {
            analyzer.enter_scope();
            let start = 10 + i * 2;
            let local = analyzer
                .declare(
                    &Name {
                        text: "x".into(),
                        span: Span::new(start, start + 1),
                    },
                    PrimitiveType::Int.into(),
                    Finality::Mutable,
                )
                .unwrap();
            assert_eq!(local.active, ActiveIndex(1));
            assert_eq!(analyzer.active_vars.len(), 2);
            assert!(analyzer.flow.da.words.len() <= 1);
            assert!(analyzer.flow.du.words.len() <= 1);
            if i % 2 == 0 {
                analyzer.mark_local_assigned(local);
                assert!(analyzer.flow.da.words.len() <= 1);
            }
            let vac = analyzer.vacuous();
            assert_eq!(vac.da.words.len(), 1);
            assert_eq!(vac.du.words.len(), 1);
            analyzer.exit_scope();
            assert_eq!(analyzer.active_vars.len(), 1);
            assert!(analyzer.flow.da.words.len() <= 1);
            assert!(analyzer.flow.du.words.len() <= 1);
        }
        assert_eq!(analyzer.locals.len(), 1_001);
    }
}
