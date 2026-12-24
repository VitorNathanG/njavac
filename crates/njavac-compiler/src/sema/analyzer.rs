mod attribution;

pub(super) use attribution::{OBJECT_METHODS, ObjectMethodCall};

use attribution::ResultUse;

use std::collections::BTreeMap;

use crate::ast::{
    ArrayInitId, Class, ClassMember, ClassType, ConstructorCallee, ConstructorDecl, ExprArena,
    ExprId, ExprKind, ForInit, LocalDecl, MethodBody, MethodDecl, Name, Param, PrimitiveType, Stmt,
    StmtKind, SwitchGroup, SwitchLabel, Type, VarInit,
};
use crate::diagnostic::{Diagnostic, SemaResult, TOO_MANY_LOCALS};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::java_string::JavaString;
use crate::span::Span;

use super::constants::{BooleanFlow, CompileConstant, PrimitiveConstant};
use super::library_member::library_field;
use super::member::FoundField;
use super::static_import::ImportedField;
use super::subtyping::uses_library;
use super::{
    ArrayInitFacts, CallReceiver, ClassContext, ConstructorCall, ConstructorId, ConstructorInfo,
    ExprFacts, FieldAccess, FieldId, Finality, FrameLocal, FrameLocalsId, LibraryFieldId, LocalId,
    LocalInfo, LoopFrames, MemberOrder, MethodHeader, MethodInfo, ResolvedCall, ResolvedInvocation,
    ResolvedVar, StmtFrames, SwitchDispatch, SwitchPlan, SwitchPlanId, ValueConversion,
    fits_integral_target, java_string_hash, resolve_declared_type,
};

/// Dense active-scope index for DA/DU tracking. Indices `0..blank_final_count`
/// hold the blank `final` fields that the analyzed body can assign (zero physical
/// JVM local slots); indices `blank_final_count..` hold active physical locals.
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
    LibraryField(LibraryFieldId),
    /// An array element of this type: never `final` and always initialized.
    ArrayElement(Type),
}

enum AnalyzerMode {
    /// A method, or a constructor, whose return type is `void`.
    Method { return_type: Type },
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

    fn insert(&mut self, index: ActiveIndex) -> bool {
        let word = index.0 / 64;
        let mask = 1u64 << (index.0 % 64);
        if word >= self.words.len() {
            self.words.resize(word + 1, 0);
        }
        let bits = &mut self.words[word];
        let was_set = (*bits & mask) != 0;
        *bits |= mask;
        !was_set
    }

    fn remove(&mut self, index: ActiveIndex) -> bool {
        let word = index.0 / 64;
        let Some(bits) = self.words.get_mut(word) else {
            return false;
        };
        let mask = 1u64 << (index.0 % 64);
        let was_set = (*bits & mask) != 0;
        *bits &= !mask;
        if was_set {
            self.trim_trailing_zeros();
        }
        was_set
    }

    fn truncate_above(&mut self, len: usize) -> bool {
        let word_idx = len / 64;
        if word_idx >= self.words.len() {
            return false;
        }
        let bit_idx = len % 64;
        let changed = if bit_idx == 0 {
            let any = self.words[word_idx..].iter().any(|&w| w != 0);
            self.words.truncate(word_idx);
            any
        } else {
            let keep_mask = (1u64 << bit_idx) - 1;
            let cleared_in_boundary = self.words[word_idx] & !keep_mask;
            let cleared_after = self.words[word_idx + 1..].iter().any(|&w| w != 0);
            self.words[word_idx] &= keep_mask;
            self.words.truncate(word_idx + 1);
            cleared_in_boundary != 0 || cleared_after
        };
        self.trim_trailing_zeros();
        changed
    }

    fn contains(&self, index: ActiveIndex) -> bool {
        let word = index.0 / 64;
        let mask = 1u64 << (index.0 % 64);
        self.words.get(word).is_some_and(|bits| (*bits & mask) != 0)
    }

    fn is_subset_of(&self, other: &Self) -> bool {
        if self.words.len() > other.words.len() {
            return false;
        }
        self.words
            .iter()
            .zip(&other.words)
            .all(|(&a, &b)| (a & !b) == 0)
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

    fn iter(&self) -> impl Iterator<Item = ActiveIndex> + '_ {
        self.words.iter().enumerate().flat_map(|(word_idx, &word)| {
            let mut bits = word;
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                Some(ActiveIndex(word_idx * 64 + tz))
            })
        })
    }
}

/// JLS 16 definite-assignment and definite-unassignment state paired with its
/// loop-back-edge DU dependency depth (`dep_from`) and optional cached
/// verifier-local snapshot. Whenever `frame_locals` is `Some(id)`,
/// `frame_locals[id]` equals `build_frame_locals_for(&da)`. `dep_from` is
/// `usize::MAX` when DU is independent of enclosing loop back-edges, or the
/// 1-based depth `k` of the outermost active loop whose back-edge DU closes
/// over this state.
#[derive(Clone, Debug)]
struct DaDuState {
    da: LocalBitSet,
    du: LocalBitSet,
    dep_from: usize,
    frame_locals: Option<FrameLocalsId>,
}

impl DaDuState {
    fn entry() -> Self {
        Self {
            da: LocalBitSet::default(),
            du: LocalBitSet::default(),
            dep_from: usize::MAX,
            frame_locals: None,
        }
    }

    fn truncate_above(&mut self, active_base: usize) {
        let da_changed = self.da.truncate_above(active_base);
        self.du.truncate_above(active_base);
        if da_changed {
            self.frame_locals = None;
        }
    }
}

struct BoolFlowState {
    when_true: DaDuState,
    when_false: DaDuState,
}

fn intersect(mut a: DaDuState, b: &DaDuState, incoming_hint: Option<&DaDuState>) -> DaDuState {
    a.du.intersect_with(&b.du);
    let dep_from = a.dep_from.min(b.dep_from);
    let a_sub_b = a.da.is_subset_of(&b.da);
    let b_sub_a = b.da.is_subset_of(&a.da);
    let (da, mut frame_locals) = match (a_sub_b, b_sub_a) {
        (true, true) => (a.da, a.frame_locals.or(b.frame_locals)),
        (true, false) => (a.da, a.frame_locals),
        (false, true) => (b.da.clone(), b.frame_locals),
        (false, false) => {
            a.da.intersect_with(&b.da);
            (a.da, None)
        }
    };
    if frame_locals.is_none()
        && let Some(hint) = incoming_hint
        && da == hint.da
    {
        frame_locals = hint.frame_locals;
    }
    DaDuState {
        da,
        du: a.du,
        dep_from,
        frame_locals,
    }
}

fn merge_opt(acc: &mut Option<DaDuState>, incoming: DaDuState) {
    match acc.take() {
        None => *acc = Some(incoming),
        Some(prev) => *acc = Some(intersect(prev, &incoming, None)),
    }
}

fn merge_with_opt(
    base: DaDuState,
    opt: Option<DaDuState>,
    incoming_hint: Option<&DaDuState>,
) -> DaDuState {
    match opt {
        None => base,
        Some(other) => intersect(base, &other, incoming_hint),
    }
}

fn merge_outer_transfer(
    transfers: &mut Vec<(usize, DaDuState)>,
    target_idx: usize,
    state: DaDuState,
) {
    if let Some((_, existing)) = transfers.iter_mut().find(|(idx, _)| *idx == target_idx) {
        let prev = std::mem::replace(existing, DaDuState::entry());
        *existing = intersect(prev, &state, None);
    } else {
        transfers.push((target_idx, state));
    }
}

struct LoopState<'m> {
    /// Label attached directly to this loop (`L: while (...)`), never a chained outer label.
    immediate_label: Option<&'m str>,
    /// Active vars at the loop header (before `while`/`do`, or after `for` `init`).
    continue_active_base: usize,
    /// Single `dep_from` value shared by every non-vacuous state inside this loop.
    entry_dep: usize,
    continue_state: Option<DaDuState>,
    has_bytecode_continue: bool,
    /// First recorded assignment span per active outer blank-`final` variable (`< continue_active_base`).
    blank_final_assigns: BTreeMap<ActiveIndex, Span>,
    /// Transfers (`break L` targeting `Labeled`, `continue L` targeting outer `Loop`) with
    /// `target_idx < loop_control_idx`. Target index sets are disjoint between `Labeled` and `Loop`.
    outer_transfers: Vec<(usize, DaDuState)>,
}

impl LoopState<'_> {
    fn record_blank_final_assign(&mut self, active: ActiveIndex, span: Span) {
        if active.0 >= self.continue_active_base {
            return;
        }
        self.blank_final_assigns.entry(active).or_insert(span);
    }
}

struct LoopClose {
    stmt_span: Span,
    entry_state: DaDuState,
    cond_when_false: DaDuState,
    du_back_edge: LocalBitSet,
    head_needed: bool,
    cont_frame: Option<FrameLocalsId>,
    exit_needed: bool,
    exit_bytecode_reachable: bool,
    has_for_scope: bool,
}

enum ControlTargetKind<'m> {
    Labeled { name: &'m str },
    Loop(Box<LoopState<'m>>),
    Switch,
}

struct ControlTarget<'m> {
    kind: ControlTargetKind<'m>,
    /// Active vars before this statement (`For` captures this before `enter_scope()`).
    break_active_base: usize,
    break_state: Option<DaDuState>,
    has_bytecode_break: bool,
}

pub(super) fn analyze_clinit(
    decl: &Class,
    class: &ClassContext<'_>,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
    field_init_conversions: &mut [Option<ValueConversion>],
) -> SemaResult<MethodInfo> {
    let mut analyzer = MethodAnalyzer::new_initializer(class, true, expr_facts);
    let entry_frame_locals = analyzer.materialize_frame_locals();
    analyzer.validate_initializers(decl, exprs, field_init_conversions)?;
    analyzer.require_blank_fields_assigned(None)?;
    Ok(analyzer.finish(entry_frame_locals))
}

/// The analyzed instance initializers of a class.
pub(super) struct InstanceInit {
    body: MethodInfo,
    /// The blank `final` instance fields that are definitely assigned afterwards.
    assigned: LocalBitSet,
    /// The blank `final` instance fields that are definitely unassigned afterwards.
    unassigned: LocalBitSet,
    /// Whether the emitted code can complete.
    completes: bool,
}

impl InstanceInit {
    pub(super) fn into_body(self) -> MethodInfo {
        self.body
    }
}

/// Analyze the instance field initializers and initializer blocks in textual
/// order. On entry their only local is the initialized `this`.
pub(super) fn analyze_instance_init(
    decl: &Class,
    class: &ClassContext<'_>,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
    field_init_conversions: &mut [Option<ValueConversion>],
) -> SemaResult<InstanceInit> {
    let mut analyzer = MethodAnalyzer::new_initializer(class, false, expr_facts);
    let entry_frame_locals = analyzer.materialize_frame_locals();
    analyzer.validate_initializers(decl, exprs, field_init_conversions)?;
    Ok(InstanceInit {
        assigned: analyzer.flow.da.clone(),
        unassigned: analyzer.flow.du.clone(),
        completes: analyzer.bytecode_reachable,
        body: analyzer.finish(entry_frame_locals),
    })
}

/// The analysis of one constructor, before it is joined with its header.
pub(super) struct AnalyzedConstructor {
    body: MethodInfo,
    call: ConstructorCall,
    /// The constructor that `this(...)` calls, and the position of the call.
    alternate: Option<(ConstructorId, Span)>,
}

impl AnalyzedConstructor {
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
    let mut analyzer = MethodAnalyzer::new_method(class, Type::Void, true, expr_facts);
    analyzer.track_blank_finals(false);
    analyzer.early_construction = true;
    analyzer.declare_params(params, &header.params)?;
    let entry = analyzer.materialize_frame_locals();

    let call_index = stmts
        .iter()
        .position(|stmt| matches!(stmt.kind, StmtKind::ConstructorCall { .. }));
    let (prologue, stmts) = stmts.split_at(call_index.unwrap_or(0));
    let (explicit_call, stmts) = match stmts.split_first() {
        Some((
            Stmt {
                span,
                kind: StmtKind::ConstructorCall { callee, args, .. },
                ..
            },
            rest,
        )) => (Some((*callee, args, *span)), rest),
        _ => (None, stmts),
    };

    let mut jls_reachable = true;
    for stmt in prologue {
        jls_reachable = analyzer.validate_stmt(stmt, exprs, jls_reachable)?;
    }
    let mut assigns_in_arguments = false;
    let (call, alternate) = match explicit_call {
        Some((_, _, span)) if !jls_reachable => return Err(unreachable_statement(span).into()),
        Some((ConstructorCallee::This, args, span)) => {
            let (target, call) = analyzer.validate_alternate_call(args, span, exprs)?;
            (ConstructorCall::This(call), Some((target, span)))
        }
        _ => {
            let (args, span) =
                explicit_call.map_or((&[][..], name_span), |(_, args, span)| (args, span));
            let unassigned = analyzer.flow.du.clone();
            let call = analyzer.validate_super_call(args, span, exprs)?;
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
    // Reported last, so that an invalid program is not refused as unsupported.
    if let Some((_, _, span)) = explicit_call {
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
        body: analyzer.finish(entry),
        call,
        alternate,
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
    let mut analyzer =
        MethodAnalyzer::new_method(class, header.return_type, !header.is_static, expr_facts);
    analyzer.declare_params(&method.params, &header.params)?;
    let entry_frame_locals = analyzer.materialize_frame_locals();
    let mut jls_reachable = true;
    match &method.body {
        MethodBody::Block { stmts, .. } => {
            for stmt in stmts {
                jls_reachable = analyzer.validate_stmt(stmt, exprs, jls_reachable)?;
            }
        }
        MethodBody::Abstract => return Ok(analyzer.finish(entry_frame_locals)),
        MethodBody::Native => unreachable!("native method reached analyzer"),
    }
    if !header.return_type.is_void() && jls_reachable {
        return Err(Diagnostic::semantic(method.span, "missing return statement").into());
    }
    Ok(analyzer.finish(entry_frame_locals))
}

struct Scope {
    symbols: FxHashMap<String, ResolvedLocal>,
    allocator_base: u16,
    active_base: usize,
}

struct MethodAnalyzer<'a, 'c, 'm> {
    class: &'c ClassContext<'c>,
    mode: AnalyzerMode,
    /// Whether the body runs on an object, which takes local slot 0.
    has_this: bool,
    /// Whether the analyzed code runs before the constructor call returns, when
    /// `this` is uninitialized.
    early_construction: bool,
    /// The operand of the last cast that was reached, without parentheses, and the type of
    /// the cast. It stays set, because an expression is the operand of one cast at most.
    cast_operand: Option<(ExprId, Type)>,
    locals: Vec<LocalInfo>,
    resolutions: FxHashMap<Span, ResolvedVar>,
    return_conversions: FxHashMap<Span, ValueConversion>,
    stmt_frames: FxHashMap<Span, StmtFrames>,
    switch_plans: Vec<SwitchPlan>,
    scopes: Vec<Scope>,
    active_vars: Vec<ActiveVar>,
    blank_final_count: usize,
    /// The active index of each field of the analyzed class that is tracked.
    blank_final_active: Vec<Option<ActiveIndex>>,
    control_stack: Vec<ControlTarget<'m>>,
    active_loops: Vec<usize>,
    flow: DaDuState,
    /// Tracks whether bytecode lowering emits instructions here in lockstep with
    /// codegen: drives lazy `FrameLocalsId`/`LoopFrames`/`SwitchPlan` creation,
    /// `has_bytecode_break`/`has_bytecode_continue`, and dead-tail or trailing-`RETURN`
    /// suppression. Never bypasses JLS 14.22 or JLS 16 checks.
    bytecode_reachable: bool,
    /// Arena of immutable verifier-local snapshots materialized lazily at method
    /// entry and reachable control-flow boundaries.
    frame_locals: Vec<Vec<FrameLocal>>,
    expr_facts: &'a mut ExprFacts,
    next_slot: u16,
    max_locals: u16,
}

fn frame_local(ty: Type) -> FrameLocal {
    match ty {
        Type::Void | Type::Null => panic!("invalid verifier local type: {ty:?}"),
        Type::Primitive(PrimitiveType::Long) => FrameLocal::Long,
        Type::Primitive(PrimitiveType::Float) => FrameLocal::Float,
        Type::Primitive(PrimitiveType::Double) => FrameLocal::Double,
        Type::Primitive(_) => FrameLocal::Integer,
        Type::Class(class) => FrameLocal::Class(class.erased()),
        Type::Array(array) => FrameLocal::Array(array.erased()),
    }
}

fn frame_locals_slot_span(locals: &[FrameLocal]) -> usize {
    locals
        .iter()
        .map(|local| match local {
            FrameLocal::Long | FrameLocal::Double => 2,
            FrameLocal::Top
            | FrameLocal::Integer
            | FrameLocal::Float
            | FrameLocal::Class(_)
            | FrameLocal::Array(_)
            | FrameLocal::UninitializedThis => 1,
        })
        .sum()
}

impl<'a, 'c, 'm> MethodAnalyzer<'a, 'c, 'm> {
    fn new_method(
        class: &'c ClassContext<'c>,
        return_type: Type,
        has_this: bool,
        expr_facts: &'a mut ExprFacts,
    ) -> Self {
        let first_slot = u16::from(has_this);
        Self {
            class,
            mode: AnalyzerMode::Method { return_type },
            has_this,
            early_construction: false,
            cast_operand: None,
            locals: Vec::new(),
            resolutions: FxHashMap::default(),
            return_conversions: FxHashMap::default(),
            stmt_frames: FxHashMap::default(),
            switch_plans: Vec::new(),
            scopes: vec![Scope {
                symbols: FxHashMap::default(),
                allocator_base: 0,
                active_base: 0,
            }],
            active_vars: Vec::new(),
            blank_final_count: 0,
            blank_final_active: vec![None; class.members.fields.len()],
            control_stack: Vec::new(),
            active_loops: Vec::new(),
            flow: DaDuState::entry(),
            bytecode_reachable: true,
            frame_locals: Vec::with_capacity(1),
            expr_facts,
            next_slot: first_slot,
            max_locals: first_slot,
        }
    }

    fn finish(self, entry_frame_locals: FrameLocalsId) -> MethodInfo {
        debug_assert!(self.control_stack.is_empty());
        debug_assert!(self.active_loops.is_empty());
        MethodInfo {
            locals: self.locals,
            resolutions: self.resolutions,
            return_conversions: self.return_conversions,
            stmt_frames: self.stmt_frames,
            switch_plans: self.switch_plans,
            frame_locals: self.frame_locals,
            entry_frame_locals,
            max_locals: self.max_locals,
        }
    }

    /// Declare the parameters, which take the first free slots and are assigned
    /// on entry.
    fn declare_params(&mut self, params: &[Param], types: &[Type]) -> SemaResult<()> {
        for (param, &ty) in params.iter().zip(types) {
            let finality = if param.is_final {
                Finality::NonBlankFinal
            } else {
                Finality::Mutable
            };
            let local = self.declare(&param.name, ty, finality)?;
            self.mark_local_assigned(local);
        }
        Ok(())
    }

    /// The type of `this`.
    fn this_type(&self) -> Type {
        Type::Class(ClassType::Source(self.class.this_class()))
    }

    /// An analyzer for the static or the instance initializers.
    fn new_initializer(
        class: &'c ClassContext<'c>,
        is_static: bool,
        expr_facts: &'a mut ExprFacts,
    ) -> Self {
        let mut analyzer = Self::new_method(class, Type::Void, !is_static, expr_facts);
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
    fn validate_initializers(
        &mut self,
        class: &'m Class,
        exprs: &ExprArena,
        field_init_conversions: &mut [Option<ValueConversion>],
    ) -> SemaResult<()> {
        assert_eq!(
            self.expr_facts.len(),
            exprs.len(),
            "expression fact table length does not match expression arena"
        );
        assert_eq!(field_init_conversions.len(), self.class.fields.len());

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
                        let previously_reachable = self.bytecode_reachable;
                        if is_static && field.constant_value.is_some() {
                            // The class file initializes the field without code.
                            self.bytecode_reachable = false;
                        }
                        let conversion =
                            self.validate_var_init(init, field.ty, decl.span, exprs)?;
                        self.bytecode_reachable = previously_reachable;
                        field_init_conversions[field.id.index()] = Some(conversion);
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
            text: Type::Class(class).source_name(self.class.classes),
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
        let selected =
            self.select_constructor(class, &name, args, CallReceiver::This, span, exprs)?;
        for field in self.class.own_fields() {
            self.require_field_unassigned(field.id, span)?;
        }
        for index in 0..self.blank_final_count {
            self.mark_blank_field_assigned(ActiveIndex(index));
        }
        self.finish_early_construction();
        Ok(selected)
    }

    /// Validate `super(args)`, or the implicit call without arguments.
    fn validate_super_call(
        &mut self,
        args: &[ExprId],
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<ResolvedCall> {
        let class = self.class.classes.superclass(self.class.this_class());
        let receiver = CallReceiver::This;
        match class {
            ClassType::Object if args.is_empty() => {
                let constructor = ResolvedInvocation::object_constructor(self.class.classes);
                Ok(ResolvedCall::new(receiver, constructor, &[]))
            }
            ClassType::Object => Err(Diagnostic::semantic(
                span,
                "the constructor of `java.lang.Object` takes no arguments",
            )
            .into()),
            ClassType::Source(source) => {
                let name = self.class_name_at(class, span);
                let selected =
                    self.select_constructor(source, &name, args, receiver, span, exprs)?;
                Ok(selected.1)
            }
            _ => {
                let name = self.class_name_at(class, span);
                self.select_library_constructor(class, &name, args, receiver, span, exprs)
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
        self.bytecode_reachable = instance_init.completes;
    }

    /// From here on, `this` is initialized.
    fn finish_early_construction(&mut self) {
        self.early_construction = false;
        self.flow.frame_locals = None;
    }

    fn vacuous(&self) -> DaDuState {
        let all = LocalBitSet::full(self.active_vars.len());
        DaDuState {
            da: all.clone(),
            du: all,
            dep_from: usize::MAX,
            frame_locals: None,
        }
    }

    fn enter_scope(&mut self) {
        self.scopes.push(Scope {
            symbols: FxHashMap::default(),
            allocator_base: self.next_slot,
            active_base: self.active_vars.len(),
        });
    }

    fn exit_scope(&mut self) {
        let scope = self.scopes.pop().expect("scope stack underflow");
        assert!(!self.scopes.is_empty(), "cannot exit the root scope");
        debug_assert!(scope.active_base >= self.blank_final_count);
        self.active_vars.truncate(scope.active_base);
        self.flow.truncate_above(scope.active_base);
        self.next_slot = scope.allocator_base;
    }

    fn declare(&mut self, name: &Name, ty: Type, finality: Finality) -> SemaResult<ResolvedLocal> {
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
        let next = self
            .next_slot
            .checked_add(ty.width())
            .ok_or_else(|| Diagnostic::codegen(name.span, TOO_MANY_LOCALS))?;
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
            ty,
            slot: self.next_slot,
            finality,
            constant: None,
            init_conversion: None,
        });
        self.active_vars.push(ActiveVar::Local(id));
        self.scopes
            .last_mut()
            .expect("root scope is missing")
            .symbols
            .insert(name.text.clone(), resolved);
        self.record_var_resolution(name.span, ResolvedVar::Local(id));
        self.flow.du.insert(active);
        self.next_slot = next;
        self.max_locals = self.max_locals.max(next);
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
            || self.class.member_field(name)?.is_some()
            || self.class.imported_field(name)?.is_some())
    }

    /// Resolve `name` as an imported field.
    fn resolve_imported_field(&mut self, name: &Name) -> SemaResult<ActiveTarget> {
        let Some(ImportedField { owner, field }) = self.class.imported_field(name)? else {
            return Err(unknown_symbol(name).into());
        };
        self.record_field(field, owner, FieldAccess::Direct, name, true)
    }

    /// Record that `name` selects `field` as a member of `owner`. `is_qualified` tells
    /// whether anything but `this` qualifies the name.
    fn record_field(
        &mut self,
        field: FoundField<'c>,
        owner: ClassType,
        access: FieldAccess,
        name: &Name,
        is_qualified: bool,
    ) -> SemaResult<ActiveTarget> {
        let (target, var) = match field {
            FoundField::Source(id) => {
                let target = ActiveTarget::Field {
                    id,
                    qualified: is_qualified || !self.class.is_own_field(field),
                };
                (target, ResolvedVar::Field { id, owner, access })
            }
            FoundField::Library(record) => {
                let field = library_field(self.class.classes, owner, record, name.span)?;
                let id = self.expr_facts.library_field_id(field);
                let target = ActiveTarget::LibraryField(id);
                (target, ResolvedVar::LibraryField { id, access })
            }
        };
        self.record_var_resolution(name.span, var);
        Ok(target)
    }

    /// Resolve `name` as a field that the analyzed class declares or inherits, or as an
    /// imported one. Only the target of a simple assignment can be a field that is not
    /// initialized yet.
    fn resolve_simple_field(
        &mut self,
        name: &Name,
        is_simple_assign: bool,
    ) -> SemaResult<ActiveTarget> {
        let Some(field) = self.class.member_field(name)? else {
            return self.resolve_imported_field(name);
        };
        self.check_unqualified_field_context(field, name, is_simple_assign)?;
        if !is_simple_assign
            && let FoundField::Source(id) = field
            && self.class.is_own_field(field)
        {
            self.check_unqualified_field_order(id, name.span)?;
        }
        let owner = ClassType::Source(self.class.this_class());
        self.record_field(field, owner, FieldAccess::Direct, name, false)
    }

    fn record_var_resolution(&mut self, span: Span, var: ResolvedVar) {
        let previous = self.resolutions.insert(span, var);
        assert!(
            previous.is_none(),
            "name occurrence resolved more than once at {span:?}"
        );
    }

    /// Check a field selected by simple name: an instance field needs `this`, and
    /// before the constructor call returns, it can only be the target of a simple
    /// assignment, if the class declares it itself.
    fn check_unqualified_field_context(
        &self,
        field: FoundField<'_>,
        name: &Name,
        is_simple_assign: bool,
    ) -> SemaResult<()> {
        if self.class.all.is_static(field) {
            return Ok(());
        }
        if !self.has_this {
            return Err(Diagnostic::semantic(
                name.span,
                format!(
                    "non-static field `{}` cannot be referenced from a static context",
                    name.text
                ),
            )
            .into());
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

    /// Whether a `switch` can be valid in a way that the compiler does not decide: its
    /// selector has a type of the library, or a label can name an enum constant of a
    /// subclass of the selector's type (JLS 25 §14.11.1).
    fn is_unsupported_selector(
        &self,
        ty: Type,
        groups: &[SwitchGroup],
        exprs: &ExprArena,
    ) -> SemaResult<bool> {
        if uses_library(ty) {
            return Ok(true);
        }
        let has_subclasses = matches!(
            ty,
            Type::Class(
                ClassType::Object | ClassType::Serializable | ClassType::CloneableSerializable
            )
        );
        if !has_subclasses {
            return Ok(false);
        }
        for label in groups.iter().flat_map(|group| &group.labels) {
            let SwitchLabel::Case { expr, .. } = label else {
                continue;
            };
            let can_be_enum_constant = match &exprs[exprs.unwrap_parens(*expr)] {
                ExprKind::Select { .. } => true,
                ExprKind::Name(name) if self.lookup_local(&name.text).is_none() => {
                    let field = match self.class.member_field(name)? {
                        Some(field) => Some(field),
                        None => self.class.imported_field(name)?.map(|it| it.field),
                    };
                    matches!(field, Some(FoundField::Library(record)) if record.constant.is_none())
                }
                _ => false,
            };
            if can_be_enum_constant {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn read_name(&mut self, name: &Name) -> SemaResult<Type> {
        if let Some(local) = self.lookup_local(&name.text) {
            self.record_var_resolution(name.span, ResolvedVar::Local(local.id));
            self.require_local_assigned(local, name.span)?;
            return Ok(self.local_type(local.id));
        }
        let target = self.resolve_simple_field(name, false)?;
        self.require_target_assigned(target, name.span)?;
        Ok(self.target_type(target))
    }

    fn target_type(&self, target: ActiveTarget) -> Type {
        match target {
            ActiveTarget::Local(local) => self.local_type(local.id),
            ActiveTarget::Field { id, .. } => self.class.fields[id.index()].ty,
            ActiveTarget::LibraryField(id) => self.expr_facts.library_field(id).ty,
            ActiveTarget::ArrayElement(ty) => ty,
        }
    }

    fn record_stmt_frames(&mut self, span: Span, frames: StmtFrames) {
        let previous = self.stmt_frames.insert(span, frames);
        assert!(
            previous.is_none(),
            "duplicate statement frame entry at {span:?}"
        );
    }

    fn local_type(&self, id: LocalId) -> Type {
        self.locals[id.0].ty
    }

    /// Build verifier locals from definite assignment and physical slot positions,
    /// ignoring `BlankField` bits. Unassigned interior slots become `Top`;
    /// trailing `Top` entries are omitted. A category-2 local advances two slots
    /// but contributes one verifier entry. `this` takes slot 0.
    fn build_frame_locals_for(&self, da: &LocalBitSet) -> Vec<FrameLocal> {
        let last_assigned_slot = da
            .iter()
            .filter_map(|active| match self.active_vars[active.0] {
                ActiveVar::BlankField(_) => None,
                ActiveVar::Local(id) => {
                    let local = &self.locals[id.0];
                    Some(usize::from(local.slot) + usize::from(local.ty.width()))
                }
            })
            .max()
            .unwrap_or(0)
            .max(usize::from(self.has_this));
        let mut starts: Vec<Option<FrameLocal>> = vec![None; last_assigned_slot];
        if self.has_this {
            starts[0] = Some(if self.early_construction {
                FrameLocal::UninitializedThis
            } else {
                frame_local(self.this_type())
            });
        }
        for active in da.iter() {
            let ActiveVar::Local(id) = self.active_vars[active.0] else {
                continue;
            };
            let local = &self.locals[id.0];
            let previous = starts[usize::from(local.slot)].replace(frame_local(local.ty));
            assert!(
                previous.is_none(),
                "assigned locals overlap at slot {}",
                local.slot
            );
        }

        let mut locals = Vec::new();
        let mut slot = 0usize;
        while slot < starts.len() {
            match starts[slot].take() {
                Some(frame @ (FrameLocal::Long | FrameLocal::Double)) => {
                    locals.push(frame);
                    slot += 2;
                }
                Some(frame) => {
                    locals.push(frame);
                    slot += 1;
                }
                None => {
                    locals.push(FrameLocal::Top);
                    slot += 1;
                }
            }
        }
        while locals.last() == Some(&FrameLocal::Top) {
            locals.pop();
        }
        locals
    }

    fn materialize_frame_locals(&mut self) -> FrameLocalsId {
        if let Some(id) = self.flow.frame_locals {
            return id;
        }
        let mut flow = std::mem::replace(&mut self.flow, DaDuState::entry());
        let id = self.materialize_state(&mut flow);
        self.flow = flow;
        id
    }

    fn materialize_state(&mut self, state: &mut DaDuState) -> FrameLocalsId {
        if let Some(id) = state.frame_locals {
            return id;
        }
        let built = self.build_frame_locals_for(&state.da);
        let id = FrameLocalsId::new(self.frame_locals.len());
        self.frame_locals.push(built);
        state.frame_locals = Some(id);
        id
    }

    fn record_bool_frames(
        &mut self,
        expr: ExprId,
        flow: BooleanFlow,
        bool_state: &mut BoolFlowState,
    ) {
        debug_assert!(self.bytecode_reachable);
        debug_assert!(flow.code_free().is_none());
        let after_id = self.materialize_frame_locals();
        match flow {
            BooleanFlow::Always(true) => {
                debug_assert_eq!(bool_state.when_true.da, self.flow.da);
                bool_state.when_true.frame_locals = Some(after_id);
                self.expr_facts.record_same_frame(expr, after_id);
            }
            BooleanFlow::Always(false) => {
                debug_assert_eq!(bool_state.when_false.da, self.flow.da);
                bool_state.when_false.frame_locals = Some(after_id);
                self.expr_facts.record_same_frame(expr, after_id);
            }
            BooleanFlow::Dynamic => {
                let wt_id = if bool_state.when_true.da == self.flow.da {
                    bool_state.when_true.frame_locals = Some(after_id);
                    after_id
                } else {
                    self.materialize_state(&mut bool_state.when_true)
                };
                let wf_id = if bool_state.when_false.da == self.flow.da {
                    bool_state.when_false.frame_locals = Some(after_id);
                    after_id
                } else {
                    self.materialize_state(&mut bool_state.when_false)
                };
                if wt_id == after_id && wf_id == after_id {
                    self.expr_facts.record_same_frame(expr, after_id);
                } else {
                    self.expr_facts
                        .record_split_frame(expr, wt_id, wf_id, after_id);
                }
            }
            BooleanFlow::CodeFree(_) => {
                unreachable!("code-free boolean passed to record_bool_frames")
            }
        }
    }

    fn mark_local_assigned(&mut self, local: ResolvedLocal) {
        if self.flow.da.insert(local.active) {
            self.flow.frame_locals = None;
        }
        self.flow.du.remove(local.active);
    }

    fn mark_blank_field_assigned(&mut self, active: ActiveIndex) {
        debug_assert!(active.0 < self.blank_final_count);
        self.flow.da.insert(active);
        self.flow.du.remove(active);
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
            | ActiveTarget::LibraryField(_)
            | ActiveTarget::ArrayElement(_) => {}
        }
    }

    fn record_blank_final_assign(&mut self, target: ActiveTarget, span: Span) {
        let active = match target {
            ActiveTarget::Local(local) => {
                if self.locals[local.id.0].finality != Finality::BlankFinal {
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
            | ActiveTarget::LibraryField(_)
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
        loop_state.record_blank_final_assign(active, span);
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
            ActiveTarget::LibraryField(id) => {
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
            | ActiveTarget::LibraryField(_)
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
            | ActiveTarget::LibraryField(_)
            | ActiveTarget::ArrayElement(_) => Ok(()),
        }
    }

    fn validate_local_decl(&mut self, decl: &LocalDecl, exprs: &ExprArena) -> SemaResult<()> {
        for item in &decl.declarators {
            let target = resolve_declared_type(&decl.ty, item.extra_dims, self.class.scope)?;
            let finality = match (decl.is_final, item.init.is_some()) {
                (true, true) => Finality::NonBlankFinal,
                (true, false) => Finality::BlankFinal,
                (false, _) => Finality::Mutable,
            };
            let local = self.declare(&item.name, target, finality)?;
            if let Some(init) = item.init {
                let conversion = self.validate_var_init(init, target, item.span, exprs)?;
                let constant = match init {
                    VarInit::Expr(expr) if decl.is_final => {
                        match (target, self.expr_facts.expr_constant(expr)) {
                            (Type::Primitive(p), Some(CompileConstant::Primitive(val))) => {
                                Some(CompileConstant::Primitive(val.convert(p)))
                            }
                            (t, Some(CompileConstant::String(s))) if t.is_string() => {
                                Some(CompileConstant::String(s.clone()))
                            }
                            _ => None,
                        }
                    }
                    VarInit::Expr(_) | VarInit::ArrayInit(_) => None,
                };
                self.locals[local.id.0].init_conversion = Some(conversion);
                self.locals[local.id.0].constant = constant;
                self.mark_local_assigned(local);
            }
        }
        Ok(())
    }

    /// Validate an initializer against the type of the variable or array element
    /// it initializes.
    fn validate_var_init(
        &mut self,
        init: VarInit,
        target: Type,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<ValueConversion> {
        match init {
            VarInit::Expr(expr) => {
                let source = self.validate_expr_value(expr, span, exprs)?;
                self.require_assignable(target, source, expr, span)
            }
            VarInit::ArrayInit(id) => {
                self.validate_array_init(id, target, exprs)?;
                Ok(ValueConversion::Reference)
            }
        }
    }

    fn validate_array_init(
        &mut self,
        id: ArrayInitId,
        target: Type,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        let init = &self.class.array_inits[id];
        let Some(array_type) = target.as_array() else {
            return Err(Diagnostic::semantic(
                init.span,
                "illegal initializer for a non-array type",
            )
            .into());
        };
        let component = array_type.component_type();
        let mut element_conversions = Vec::with_capacity(init.elements.len());
        for &element in &init.elements {
            element_conversions.push(self.validate_var_init(element, component, init.span, exprs)?);
        }
        self.expr_facts.record_array_init(
            id,
            ArrayInitFacts {
                array_type,
                element_conversions,
            },
        );
        Ok(())
    }

    fn validate_stmt_expr(
        &mut self,
        expr: ExprId,
        span: Span,
        exprs: &ExprArena,
    ) -> SemaResult<()> {
        match &exprs[expr] {
            ExprKind::Call { target, args } => {
                let _ =
                    self.validate_call(expr, *target, args, span, exprs, ResultUse::Discarded)?;
                Ok(())
            }
            ExprKind::NewObject(_)
            | ExprKind::Assign { .. }
            | ExprKind::CompoundAssign { .. }
            | ExprKind::Update { .. } => {
                let _ = self.validate_expr_value(expr, span, exprs)?;
                Ok(())
            }
            _ => Err(Diagnostic::semantic(span, "not a statement expression").into()),
        }
    }

    fn push_loop(
        &mut self,
        immediate_label: Option<&'m str>,
        break_active_base: usize,
        continue_active_base: usize,
    ) -> DaDuState {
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
                has_bytecode_continue: false,
                blank_final_assigns: BTreeMap::new(),
                outer_transfers: Vec::new(),
            })),
            break_active_base,
            break_state: None,
            has_bytecode_break: false,
        });
        self.active_loops.push(loop_idx);
        self.flow.clone()
    }

    fn take_top_loop_continue(&mut self) -> (Option<DaDuState>, bool) {
        let &loop_idx = self.active_loops.last().expect("no active loop");
        let ControlTargetKind::Loop(loop_state) = &mut self.control_stack[loop_idx].kind else {
            unreachable!()
        };
        (
            loop_state.continue_state.take(),
            loop_state.has_bytecode_continue,
        )
    }

    fn top_loop_has_bytecode_break(&self) -> bool {
        let &loop_idx = self.active_loops.last().expect("no active loop");
        self.control_stack[loop_idx].has_bytecode_break
    }

    fn record_control_transfer(
        &mut self,
        target_idx: usize,
        target_active_base: usize,
        is_continue: bool,
    ) {
        if self.bytecode_reachable {
            if is_continue {
                let ControlTargetKind::Loop(target_loop) = &mut self.control_stack[target_idx].kind
                else {
                    unreachable!()
                };
                target_loop.has_bytecode_continue = true;
            } else {
                self.control_stack[target_idx].has_bytecode_break = true;
            }
        }
        let mut state = self.flow.clone();
        state.truncate_above(target_active_base);
        if let Some(&inner_loop_idx) = self.active_loops.last()
            && target_idx < inner_loop_idx
        {
            let ControlTargetKind::Loop(inner_loop) = &mut self.control_stack[inner_loop_idx].kind
            else {
                unreachable!()
            };
            merge_outer_transfer(&mut inner_loop.outer_transfers, target_idx, state);
        } else if is_continue {
            let ControlTargetKind::Loop(target_loop) = &mut self.control_stack[target_idx].kind
            else {
                unreachable!()
            };
            merge_opt(&mut target_loop.continue_state, state);
        } else {
            merge_opt(&mut self.control_stack[target_idx].break_state, state);
        }
        self.flow = self.vacuous();
        self.bytecode_reachable = false;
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
        for (active, span) in loop_state.blank_final_assigns {
            if !close.du_back_edge.contains(active) {
                let var_name = match self.active_vars[active.0] {
                    ActiveVar::BlankField(fid) => &self.class.fields[fid.index()].name,
                    ActiveVar::Local(local_id) => &self.locals[local_id.0].name,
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
                parent_loop.record_blank_final_assign(active, span);
            }
        }

        let head = close
            .head_needed
            .then(|| self.materialize_state(&mut close.entry_state));
        if close.has_for_scope {
            self.exit_scope();
            close
                .cond_when_false
                .truncate_above(target.break_active_base);
        }

        let has_jls_break = target.break_state.is_some();
        let mut exit_state = merge_with_opt(close.cond_when_false, target.break_state, None);
        if exit_state.dep_from <= d {
            exit_state.du.intersect_with(&close.du_back_edge);
        }
        if exit_state.dep_from == d {
            exit_state.dep_from = usize::MAX;
        }
        self.flow = exit_state;
        self.bytecode_reachable = close.exit_bytecode_reachable;
        let exit = close.exit_needed.then(|| self.materialize_frame_locals());
        if head.is_some() || close.cont_frame.is_some() || exit.is_some() {
            self.record_stmt_frames(
                close.stmt_span,
                StmtFrames::Loop(LoopFrames {
                    head,
                    cont: close.cont_frame,
                    exit,
                }),
            );
        }

        for (target_idx, mut state) in loop_state.outer_transfers {
            if state.dep_from <= d {
                state.du.intersect_with(&close.du_back_edge);
            }
            if state.dep_from == d {
                state.dep_from = usize::MAX;
            }
            if let Some(&parent_idx) = self.active_loops.last()
                && target_idx < parent_idx
            {
                let ControlTargetKind::Loop(parent_loop) = &mut self.control_stack[parent_idx].kind
                else {
                    unreachable!()
                };
                merge_outer_transfer(&mut parent_loop.outer_transfers, target_idx, state);
            } else {
                match &mut self.control_stack[target_idx] {
                    ControlTarget {
                        kind: ControlTargetKind::Labeled { .. },
                        break_state,
                        ..
                    } => merge_opt(break_state, state),
                    ControlTarget {
                        kind: ControlTargetKind::Loop(outer_loop),
                        ..
                    } => merge_opt(&mut outer_loop.continue_state, state),
                    ControlTarget {
                        kind: ControlTargetKind::Switch,
                        ..
                    } => unreachable!("outer transfer cannot target Switch"),
                }
            }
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
        self.validate_stmt_with_label(stmt, exprs, jls_reachable, None)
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
            StmtKind::Block(stmts) => {
                self.enter_scope();
                let mut reachable = true;
                for inner in stmts {
                    reachable = self.validate_stmt(inner, exprs, reachable)?;
                }
                self.exit_scope();
                Ok(reachable)
            }
            StmtKind::LocalDecl(decl) => {
                self.validate_local_decl(decl, exprs)?;
                Ok(true)
            }
            StmtKind::Expr(expr) => {
                self.validate_stmt_expr(*expr, stmt.span, exprs)?;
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
                            (true, Some(_)) => {
                                return Err(Diagnostic::semantic(
                                    stmt.span,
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
                                let source =
                                    self.validate_expr_value(*expr_id, stmt.span, exprs)?;
                                let conv = self.require_assignable(
                                    return_type,
                                    source,
                                    *expr_id,
                                    stmt.span,
                                )?;
                                let previous = self.return_conversions.insert(stmt.span, conv);
                                assert!(
                                    previous.is_none(),
                                    "duplicate return conversion at {:?}",
                                    stmt.span
                                );
                            }
                        }
                    }
                }
                self.require_blank_fields_assigned(Some(stmt.span))?;
                self.flow = self.vacuous();
                self.bytecode_reachable = false;
                Ok(false)
            }
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let incoming_reachable = self.bytecode_reachable;
                let (cond_ty, cond_bool) = self.validate_expr(*cond, stmt.span, exprs, true)?;
                self.require_boolean(cond_ty, stmt.span, "if condition")?;
                let post_cond = self.flow.clone();
                let cond_bool = cond_bool.expect("boolean condition must yield BoolFlowState");
                let cond_flow = self.expr_facts.boolean_flow(*cond);

                self.flow = cond_bool.when_true;
                self.bytecode_reachable = incoming_reachable && cond_flow.when_true();
                let then_completes = self.validate_stmt(then_branch, exprs, true)?;
                let then_end_reachable = self.bytecode_reachable;
                let then_after = std::mem::replace(&mut self.flow, cond_bool.when_false);

                self.bytecode_reachable = incoming_reachable && cond_flow.when_false();
                let else_completes = if let Some(else_branch) = else_branch {
                    self.validate_stmt(else_branch, exprs, true)?
                } else {
                    true
                };
                let else_end_reachable = self.bytecode_reachable;
                let else_after = std::mem::replace(&mut self.flow, DaDuState::entry());

                let exit_bytecode_reachable = then_end_reachable || else_end_reachable;
                self.bytecode_reachable = exit_bytecode_reachable;
                self.flow = intersect(then_after, &else_after, Some(&post_cond));
                if incoming_reachable
                    && cond_flow == BooleanFlow::Dynamic
                    && exit_bytecode_reachable
                {
                    let exit_id = self.materialize_frame_locals();
                    self.record_stmt_frames(stmt.span, StmtFrames::Exit(exit_id));
                }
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
                let incoming_reachable = self.bytecode_reachable;
                let pre_label = self.flow.clone();
                let active_base = self.active_vars.len();
                self.control_stack.push(ControlTarget {
                    kind: ControlTargetKind::Labeled {
                        name: label.text.as_str(),
                    },
                    break_active_base: active_base,
                    break_state: None,
                    has_bytecode_break: false,
                });
                let child_label = body.kind.is_loop().then_some(label.text.as_str());
                let body_completes =
                    self.validate_stmt_with_label(body, exprs, true, child_label)?;
                let body_end_reachable = self.bytecode_reachable;
                let target = self.control_stack.pop().expect("control_stack underflow");
                let has_jls_break = target.break_state.is_some();
                let body_after = std::mem::replace(&mut self.flow, DaDuState::entry());
                self.flow = merge_with_opt(body_after, target.break_state, Some(&pre_label));
                self.bytecode_reachable = body_end_reachable || target.has_bytecode_break;
                if incoming_reachable && target.has_bytecode_break {
                    let exit_id = self.materialize_frame_locals();
                    self.record_stmt_frames(stmt.span, StmtFrames::Exit(exit_id));
                }
                Ok(body_completes || has_jls_break)
            }
            StmtKind::Break { label } => {
                let (target_idx, active_base) = match label {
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
                            .then_some((idx, target.break_active_base))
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
                                Some((idx, target.break_active_base))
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
                self.record_control_transfer(target_idx, active_base, false);
                Ok(false)
            }
            StmtKind::Continue { label } => {
                let (target_idx, active_base) = match label {
                    None => self
                        .control_stack
                        .iter()
                        .enumerate()
                        .rev()
                        .find_map(|(idx, target)| match &target.kind {
                            ControlTargetKind::Loop(loop_state) => {
                                Some((idx, loop_state.continue_active_base))
                            }
                            _ => None,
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
                                        Some((idx, loop_state.continue_active_base))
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
                self.record_control_transfer(target_idx, active_base, true);
                Ok(false)
            }
            StmtKind::While { cond, body, .. } => {
                let incoming_reachable = self.bytecode_reachable;
                let active_base = self.active_vars.len();
                let entry_state = self.push_loop(immediate_label, active_base, active_base);

                let (cond_ty, cond_bool) = self.validate_expr(*cond, stmt.span, exprs, true)?;
                self.require_boolean(cond_ty, stmt.span, "while condition")?;
                let cond_bool = cond_bool.expect("boolean condition must yield BoolFlowState");
                let cond_flow = self.expr_facts.boolean_flow(*cond);
                let const_bool = self.const_bool_value(*cond);

                self.flow = cond_bool.when_true;
                self.bytecode_reachable = incoming_reachable && cond_flow.when_true();
                let _ = self.validate_stmt(body, exprs, const_bool != Some(false))?;
                let body_end_reachable = self.bytecode_reachable;
                let after_body = std::mem::replace(&mut self.flow, DaDuState::entry());

                let (cont_state, has_bytecode_continue) = self.take_top_loop_continue();
                let mut back_state = merge_with_opt(after_body, cont_state, None);
                back_state.truncate_above(active_base);
                let du_back_edge = back_state.du;

                let has_bytecode_break = self.top_loop_has_bytecode_break();
                let exit_bytecode_reachable =
                    incoming_reachable && (cond_flow.when_false() || has_bytecode_break);
                let head_needed = incoming_reachable
                    && cond_flow.when_true()
                    && (body_end_reachable || has_bytecode_continue);
                let exit_needed = exit_bytecode_reachable
                    && (cond_flow == BooleanFlow::Dynamic || has_bytecode_break);

                let has_jls_break = self.finalize_loop(LoopClose {
                    stmt_span: stmt.span,
                    entry_state,
                    cond_when_false: cond_bool.when_false,
                    du_back_edge,
                    head_needed,
                    cont_frame: None,
                    exit_needed,
                    exit_bytecode_reachable,
                    has_for_scope: false,
                })?;
                Ok(const_bool != Some(true) || has_jls_break)
            }
            StmtKind::For(for_stmt) => {
                let incoming_reachable = self.bytecode_reachable;
                let break_active_base = self.active_vars.len();
                self.enter_scope();
                match &for_stmt.init {
                    ForInit::None => {}
                    ForInit::LocalDecl(decl) => self.validate_local_decl(decl, exprs)?,
                    ForInit::Exprs(init_exprs) => {
                        for item in init_exprs {
                            self.validate_stmt_expr(item.expr, item.span, exprs)?;
                        }
                    }
                }
                let continue_active_base = self.active_vars.len();
                let entry_state =
                    self.push_loop(immediate_label, break_active_base, continue_active_base);

                let (cond_when_true, cond_when_false, cond_flow, const_bool) = if let Some(cond) =
                    &for_stmt.cond
                {
                    let (cond_ty, cond_bool) =
                        self.validate_expr(cond.expr, cond.span, exprs, true)?;
                    self.require_boolean(cond_ty, cond.span, "for condition")?;
                    let cond_bool = cond_bool.expect("boolean condition must yield BoolFlowState");
                    let cond_flow = self.expr_facts.boolean_flow(cond.expr);
                    let const_bool = self.const_bool_value(cond.expr);
                    (
                        cond_bool.when_true,
                        cond_bool.when_false,
                        cond_flow,
                        const_bool,
                    )
                } else {
                    (
                        self.flow.clone(),
                        self.vacuous(),
                        BooleanFlow::CodeFree(true),
                        Some(true),
                    )
                };

                self.flow = cond_when_true;
                self.bytecode_reachable = incoming_reachable && cond_flow.when_true();
                let _ = self.validate_stmt(&for_stmt.body, exprs, const_bool != Some(false))?;
                let body_end_reachable = self.bytecode_reachable;
                let after_body = std::mem::replace(&mut self.flow, DaDuState::entry());

                let (cont_state, has_bytecode_continue) = self.take_top_loop_continue();
                let mut after_body_and_cont = merge_with_opt(after_body, cont_state, None);
                after_body_and_cont.truncate_above(continue_active_base);
                let cont_frame =
                    (incoming_reachable && !for_stmt.update.is_empty() && has_bytecode_continue)
                        .then(|| self.materialize_state(&mut after_body_and_cont));

                self.flow = after_body_and_cont;
                self.bytecode_reachable =
                    incoming_reachable && (body_end_reachable || has_bytecode_continue);
                for item in &for_stmt.update {
                    self.validate_stmt_expr(item.expr, item.span, exprs)?;
                }
                self.flow.truncate_above(continue_active_base);
                let du_back_edge = self.flow.du.clone();

                let has_bytecode_break = self.top_loop_has_bytecode_break();
                let exit_bytecode_reachable =
                    incoming_reachable && (cond_flow.when_false() || has_bytecode_break);
                let head_needed = incoming_reachable
                    && cond_flow.when_true()
                    && (body_end_reachable || has_bytecode_continue);
                let exit_needed = exit_bytecode_reachable
                    && (cond_flow == BooleanFlow::Dynamic || has_bytecode_break);

                let has_jls_break = self.finalize_loop(LoopClose {
                    stmt_span: stmt.span,
                    entry_state,
                    cond_when_false,
                    du_back_edge,
                    head_needed,
                    cont_frame,
                    exit_needed,
                    exit_bytecode_reachable,
                    has_for_scope: true,
                })?;
                Ok(const_bool != Some(true) || has_jls_break)
            }
            StmtKind::Do { body, cond, .. } => {
                let incoming_reachable = self.bytecode_reachable;
                let active_base = self.active_vars.len();
                let entry_state = self.push_loop(immediate_label, active_base, active_base);

                let body_completes = self.validate_stmt(body, exprs, true)?;
                let body_end_reachable = self.bytecode_reachable;
                let after_body = std::mem::replace(&mut self.flow, DaDuState::entry());

                let (cont_state, has_bytecode_continue) = self.take_top_loop_continue();
                let has_jls_continue = cont_state.is_some();
                let mut before_cond = merge_with_opt(after_body, cont_state, None);
                before_cond.truncate_above(active_base);
                let cont_frame = (incoming_reachable && has_bytecode_continue)
                    .then(|| self.materialize_state(&mut before_cond));

                let cond_reachable =
                    incoming_reachable && (body_end_reachable || has_bytecode_continue);
                self.flow = before_cond;
                self.bytecode_reachable = cond_reachable;
                let (cond_ty, cond_bool) = self.validate_expr(*cond, stmt.span, exprs, true)?;
                self.require_boolean(cond_ty, stmt.span, "do-while condition")?;
                let cond_bool = cond_bool.expect("boolean condition must yield BoolFlowState");
                let cond_flow = self.expr_facts.boolean_flow(*cond);
                let const_bool = self.const_bool_value(*cond);
                let du_back_edge = cond_bool.when_true.du;

                let has_bytecode_break = self.top_loop_has_bytecode_break();
                let exit_bytecode_reachable =
                    (cond_reachable && cond_flow.when_false()) || has_bytecode_break;
                let head_needed = cond_reachable && cond_flow.when_true();
                let exit_needed = has_bytecode_break;

                let has_jls_break = self.finalize_loop(LoopClose {
                    stmt_span: stmt.span,
                    entry_state,
                    cond_when_false: cond_bool.when_false,
                    du_back_edge,
                    head_needed,
                    cont_frame,
                    exit_needed,
                    exit_bytecode_reachable,
                    has_for_scope: false,
                })?;
                Ok(
                    ((body_completes || has_jls_continue) && const_bool != Some(true))
                        || has_jls_break,
                )
            }
            StmtKind::Switch { selector, groups } => {
                #[derive(Clone, Copy)]
                enum SwitchSelector {
                    Integral(PrimitiveType),
                    String,
                }

                let incoming_reachable = self.bytecode_reachable;
                let selector_ty = self.validate_expr_value(*selector, stmt.span, exprs)?;
                let selector_kind = if selector_ty.is_string() {
                    SwitchSelector::String
                } else if self.is_unsupported_selector(selector_ty, groups, exprs)? {
                    return Err(Diagnostic::unsupported_semantic(
                        stmt.span,
                        "a switch over this type is unsupported",
                    )
                    .into());
                } else if selector_ty.is_reference() {
                    let mut default_count = 0usize;
                    for group in groups {
                        for label in &group.labels {
                            match label {
                                SwitchLabel::Case { span, .. } => {
                                    return Err(Diagnostic::semantic(
                                        *span,
                                        "incompatible switch case label for reference selector",
                                    )
                                    .into());
                                }
                                SwitchLabel::Default { span } => {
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
                        stmt.span,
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
                        stmt.span,
                        "switch selector must have type byte, short, char, int, or String",
                    )
                    .into());
                };

                let has_string_cases = matches!(selector_kind, SwitchSelector::String)
                    && groups.iter().any(|group| {
                        group
                            .labels
                            .iter()
                            .any(|label| matches!(label, SwitchLabel::Case { .. }))
                    });
                let needs_entry_frame =
                    matches!(selector_kind, SwitchSelector::Integral(_)) || has_string_cases;
                let entry_frame = (incoming_reachable && needs_entry_frame)
                    .then(|| self.materialize_frame_locals());
                let after_selector = self.flow.clone();
                let before_switch_active_base = self.active_vars.len();

                self.enter_scope();
                self.control_stack.push(ControlTarget {
                    kind: ControlTargetKind::Switch,
                    break_active_base: before_switch_active_base,
                    break_state: None,
                    has_bytecode_break: false,
                });

                let mut seen_int_cases: BTreeMap<i32, usize> = BTreeMap::new();
                let mut seen_string_cases: FxHashSet<JavaString> = FxHashSet::default();
                let mut seen_string_buckets: BTreeMap<i32, Vec<(JavaString, usize)>> =
                    BTreeMap::new();
                let mut default_group: Option<usize> = None;
                let mut fallthrough = self.vacuous();
                let mut direct_entry = after_selector.clone();
                let mut direct_entry_du_end = before_switch_active_base;
                let mut last_group_completes = true;
                let mut last_group_bytecode_reachable = incoming_reachable;

                for (group_idx, group) in groups.iter().enumerate() {
                    for label in &group.labels {
                        match label {
                            SwitchLabel::Case { expr, span } => {
                                self.flow = after_selector.clone();
                                self.bytecode_reachable = false;
                                let case_ty = self.validate_expr_value(*expr, *span, exprs)?;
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
                                                *span,
                                                "switch case label must be an integral constant expression",
                                            ).into());
                                        }
                                        let Some(val) = self
                                            .expr_facts
                                            .expr_primitive_constant(*expr)
                                            .and_then(PrimitiveConstant::as_int_value)
                                        else {
                                            return Err(Diagnostic::semantic(
                                                *span,
                                                "switch case label must be a constant expression",
                                            )
                                            .into());
                                        };
                                        if !fits_integral_target(selector_prim, val) {
                                            return Err(Diagnostic::semantic(
                                                *span,
                                                "switch case constant is out of range for selector type",
                                            ).into());
                                        }
                                        if seen_int_cases.insert(val, group_idx).is_some() {
                                            return Err(Diagnostic::semantic(
                                                *span,
                                                format!("duplicate case label `{val}`"),
                                            )
                                            .into());
                                        }
                                    }
                                    SwitchSelector::String => {
                                        if !case_ty.is_string() {
                                            return Err(Diagnostic::semantic(
                                                *span,
                                                "switch case label must be a String constant expression",
                                            ).into());
                                        }
                                        let Some(CompileConstant::String(val)) =
                                            self.expr_facts.expr_constant(*expr)
                                        else {
                                            return Err(Diagnostic::semantic(
                                                *span,
                                                "switch case label must be a constant expression",
                                            )
                                            .into());
                                        };
                                        let val = val.clone();
                                        if !seen_string_cases.insert(val.clone()) {
                                            return Err(Diagnostic::semantic(
                                                *span,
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
                            SwitchLabel::Default { span } => {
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
                    self.flow = intersect(fallthrough, &direct_entry, Some(&after_selector));
                    self.bytecode_reachable = incoming_reachable;

                    let mut group_jls_reachable = true;
                    for inner in &group.stmts {
                        group_jls_reachable =
                            self.validate_stmt(inner, exprs, group_jls_reachable)?;
                    }
                    fallthrough = self.flow.clone();
                    last_group_completes = group_jls_reachable;
                    last_group_bytecode_reachable = self.bytecode_reachable;
                }

                let target = self.control_stack.pop().expect("control_stack underflow");
                let has_jls_break = target.break_state.is_some();
                self.exit_scope();

                let mut exit = self.flow.clone();
                if default_group.is_none() {
                    exit = intersect(exit, &after_selector, Some(&after_selector));
                }
                if let Some(b_state) = target.break_state {
                    exit = intersect(exit, &b_state, Some(&after_selector));
                }
                if exit.frame_locals.is_none() && exit.da == after_selector.da {
                    exit.frame_locals = after_selector.frame_locals;
                }
                self.flow = exit;

                let exit_bytecode_reachable = incoming_reachable
                    && (default_group.is_none()
                        || last_group_bytecode_reachable
                        || target.has_bytecode_break);
                self.bytecode_reachable = exit_bytecode_reachable;

                if incoming_reachable {
                    let dispatch = match selector_kind {
                        SwitchSelector::Integral(_) => SwitchDispatch::Integral {
                            cases: seen_int_cases.into_iter().collect(),
                            entry_frame: entry_frame
                                .expect("reachable integral switch has entry_frame"),
                        },
                        SwitchSelector::String if seen_string_buckets.is_empty() => {
                            SwitchDispatch::StringEmpty
                        }
                        SwitchSelector::String => {
                            let entry_frame = entry_frame
                                .expect("reachable non-empty String switch has entry_frame");
                            let slot_span =
                                frame_locals_slot_span(&self.frame_locals[entry_frame.index()]);
                            let tmp_slot = u16::try_from(slot_span)
                                .expect("frame locals slot span exceeds u16");
                            let end_slot = tmp_slot.checked_add(1).ok_or_else(|| {
                                Diagnostic::codegen(stmt.span, "method local slots exceed 65535")
                            })?;
                            self.max_locals = self.max_locals.max(end_slot);
                            let mut dispatch_locals =
                                self.frame_locals[entry_frame.index()].clone();
                            dispatch_locals.push(FrameLocal::Class(ClassType::String));
                            let dispatch_frame = FrameLocalsId::new(self.frame_locals.len());
                            self.frame_locals.push(dispatch_locals);
                            SwitchDispatch::String {
                                buckets: seen_string_buckets.into_iter().collect(),
                                entry_frame,
                                tmp_slot,
                                dispatch_frame,
                            }
                        }
                    };
                    let exit_target_needed = target.has_bytecode_break
                        || (!matches!(dispatch, SwitchDispatch::StringEmpty)
                            && (default_group.is_none()
                                || groups.last().is_some_and(|g| g.stmts.is_empty())));
                    let exit_frame = exit_target_needed.then(|| self.materialize_frame_locals());
                    let plan_id = SwitchPlanId::new(self.switch_plans.len());
                    self.switch_plans.push(SwitchPlan {
                        dispatch,
                        default_group,
                        exit_frame,
                    });
                    self.record_stmt_frames(stmt.span, StmtFrames::Switch(plan_id));
                }

                Ok(default_group.is_none() || last_group_completes || has_jls_break)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU8;
    use std::sync::LazyLock;

    use super::{ActiveIndex, LocalBitSet, MethodAnalyzer};
    use crate::ast::{
        ArrayElement, ArrayInitArena, ClassTable, ClassType, Name, PrimitiveType, Type,
    };
    use crate::sema::member::Members;
    use crate::sema::scope::{Scope, UnitScope};
    use crate::sema::{ClassContext, ClassMembers, ExprFacts, Finality, FrameLocal};
    use crate::span::Span;

    fn string_array() -> Type {
        Type::array(ArrayElement::Class(ClassType::String), NonZeroU8::MIN)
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
    fn local_bitset_tracks_multi_word_trimming_truncation_and_subsets() {
        let mut set = LocalBitSet::default();
        assert!(!set.contains(ActiveIndex(0)));
        assert!(!set.remove(ActiveIndex(500)));

        let ordered = [0usize, 63, 64, 65, 127, 128, 500];
        for &id in ordered.iter().rev() {
            assert!(set.insert(ActiveIndex(id)));
            assert!(!set.insert(ActiveIndex(id)));
            assert!(set.contains(ActiveIndex(id)));
        }
        assert!(!set.contains(ActiveIndex(1)));
        assert!(!set.contains(ActiveIndex(62)));
        assert!(!set.contains(ActiveIndex(499)));
        assert!(!set.contains(ActiveIndex(501)));
        let collected: Vec<usize> = set.iter().map(|id| id.0).collect();
        assert_eq!(collected, ordered);

        let mut high = bitset(&[0, 500]);
        assert_eq!(high.words.len(), 8);
        assert!(!high.remove(ActiveIndex(501)));
        assert!(high.remove(ActiveIndex(500)));
        assert!(!high.remove(ActiveIndex(500)));
        assert_eq!(high.words.len(), 1);
        assert_eq!(high, bitset(&[0]));
        assert!(!high.remove(ActiveIndex(500)));

        let mut trimmed = bitset(&[0, 500]);
        trimmed.intersect_with(&bitset(&[0, 499]));
        assert_eq!(trimmed.words.len(), 1);
        assert_eq!(trimmed, bitset(&[0]));

        let mut keep_high = bitset(&[0, 500, 501]);
        assert!(keep_high.remove(ActiveIndex(500)));
        assert!(!keep_high.contains(ActiveIndex(500)));
        assert!(keep_high.contains(ActiveIndex(501)));
        assert_eq!(keep_high.words.len(), 8);

        let mut single_high = bitset(&[64]);
        assert!(single_high.remove(ActiveIndex(64)));
        assert!(single_high.words.is_empty());
        assert_eq!(single_high, LocalBitSet::default());

        assert!(LocalBitSet::full(0).words.is_empty());
        assert_eq!(LocalBitSet::full(1), bitset(&[0]));
        assert_eq!(LocalBitSet::full(64).words, vec![u64::MAX]);
        assert_eq!(LocalBitSet::full(65).words, vec![u64::MAX, 1]);
        let mut trunc = LocalBitSet::full(65);
        assert!(!trunc.truncate_above(65));
        assert!(trunc.truncate_above(64));
        assert_eq!(trunc.words, vec![u64::MAX]);
        assert!(!trunc.truncate_above(64));
        assert!(trunc.truncate_above(63));
        assert_eq!(trunc.words, vec![(1u64 << 63) - 1]);
        assert!(trunc.truncate_above(1));
        assert_eq!(trunc, bitset(&[0]));
        assert!(!trunc.truncate_above(1));
        assert!(trunc.truncate_above(0));
        assert!(trunc.words.is_empty());

        let mut upper = bitset(&[0, 64]);
        assert!(upper.truncate_above(1));
        assert_eq!(upper, bitset(&[0]));
        assert!(!upper.truncate_above(1));

        let empty = LocalBitSet::default();
        let low = bitset(&[0]);
        let high_only = bitset(&[64]);
        let both = bitset(&[0, 64]);
        assert!(!both.is_subset_of(&low));
        assert!(!both.is_subset_of(&empty));
        assert!(!low.is_subset_of(&high_only));
        assert!(!bitset(&[0, 65]).is_subset_of(&bitset(&[0, 64])));
        assert!(!bitset(&[1, 64]).is_subset_of(&bitset(&[0, 64])));
        assert!(!bitset(&[0, 1, 64]).is_subset_of(&bitset(&[0, 64])));
        assert!(low.is_subset_of(&both));
        assert!(empty.is_subset_of(&high_only));
        assert!(both.is_subset_of(&both));
        assert!(bitset(&[0, 64]).is_subset_of(&bitset(&[0, 1, 64, 65])));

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
    fn exit_scope_invalidates_cached_frame_locals_only_when_assigned_locals_leave() {
        let array_inits = ArrayInitArena::default();
        let mut classes = ClassTable::default();
        let members = [ClassMembers::empty(classes.declare("", "Test", 0).unwrap())];
        let ctx = empty_class_ctx(&classes, &members, &array_inits);
        let mut expr_facts = ExprFacts::new(0, 0);
        let mut analyzer = MethodAnalyzer::new_method(&ctx, Type::Void, false, &mut expr_facts);
        let name = |text: &str, start: usize| Name {
            text: text.into(),
            span: Span::new(start, start + text.len()),
        };

        let args_local = analyzer
            .declare(&name("args", 0), string_array(), Finality::Mutable)
            .unwrap();
        analyzer.mark_local_assigned(args_local);
        let entry_id = analyzer.materialize_frame_locals();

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
        assert_eq!(analyzer.flow.frame_locals, Some(entry_id));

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
        let with_inner = analyzer.materialize_frame_locals();
        assert_eq!(
            analyzer.frame_locals[with_inner.index()],
            vec![
                super::frame_local(string_array()),
                FrameLocal::Integer,
                FrameLocal::Top,
                FrameLocal::Integer,
            ]
        );
        analyzer.exit_scope();
        assert_eq!(analyzer.active_vars.len(), 1);
        for local in [v1, v2, v3] {
            assert!(!analyzer.flow.da.contains(local.active));
            assert!(!analyzer.flow.du.contains(local.active));
        }
        assert!(analyzer.flow.frame_locals.is_none());
        let after_exit = analyzer.materialize_frame_locals();
        assert_eq!(
            analyzer.frame_locals[after_exit.index()],
            vec![super::frame_local(string_array())]
        );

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
        let _ = analyzer.materialize_frame_locals();
        assert!(analyzer.flow.frame_locals.is_some());
        analyzer.exit_scope();
        assert!(analyzer.flow.frame_locals.is_none());
        assert_eq!(analyzer.active_vars.len(), 1);
        assert!(!analyzer.flow.da.contains(high.active));
    }

    #[test]
    fn sequential_sibling_scopes_keep_local_bitsets_bounded_to_active_depth() {
        let array_inits = ArrayInitArena::default();
        let mut classes = ClassTable::default();
        let members = [ClassMembers::empty(classes.declare("", "Test", 0).unwrap())];
        let ctx = empty_class_ctx(&classes, &members, &array_inits);
        let mut expr_facts = ExprFacts::new(0, 0);
        let mut analyzer = MethodAnalyzer::new_method(&ctx, Type::Void, false, &mut expr_facts);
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
        assert_eq!(analyzer.max_locals, 2);
    }
}
