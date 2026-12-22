mod attribution;

use std::collections::BTreeMap;

use crate::ast::{
    ArrayInitId, ClassMember, ClassType, CompilationUnit, ExprArena, ExprId, ExprKind, ForInit,
    LocalDecl, MethodBody, MethodDecl, Name, Param, PrimitiveType, Stmt, StmtKind, SwitchLabel,
    Type, VarInit,
};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::java_string::JavaString;
use crate::span::Span;

use super::constants::{BooleanFlow, CompileConstant, PrimitiveConstant};
use super::{
    ArrayInitFacts, ClassContext, ExprFacts, FieldAccess, FieldId, Finality, FrameLocal,
    FrameLocalsId, LocalId, LocalInfo, LoopFrames, MemberOrder, MethodHeader, MethodInfo,
    ResolvedVar, StmtFrames, SwitchDispatch, SwitchPlan, SwitchPlanId, ValueConversion,
    fits_integral_target, java_string_hash, resolve_declared_type,
};

/// Dense active-scope index for DA/DU tracking. Indices `0..blank_final_count`
/// hold blank `static final` fields during `<clinit>` analysis (zero physical
/// JVM local slots); indices `blank_final_count..` hold active physical locals.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct ActiveIndex(usize);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ActiveVar {
    BlankStaticField(FieldId),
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
        qualified: bool,
    },
    /// An array element of this type: never `final` and always initialized.
    ArrayElement(Type),
}

enum AnalyzerMode {
    /// A method, or a constructor, whose return type is `void`.
    Method {
        return_type: Type,
    },
    Clinit {
        current_order: MemberOrder,
    },
    InstanceInit {
        current_order: MemberOrder,
    },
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
    unit: &CompilationUnit,
    class: &ClassContext<'_>,
    static_init_orders: &[MemberOrder],
    expr_facts: &mut ExprFacts,
    field_init_conversions: &mut [Option<ValueConversion>],
) -> CompileResult<MethodInfo> {
    assert_eq!(
        expr_facts.len(),
        unit.exprs.len(),
        "expression fact table length does not match expression arena"
    );
    assert_eq!(field_init_conversions.len(), class.fields.len());

    let mut analyzer = MethodAnalyzer::new_clinit(class, expr_facts);
    let entry_frame_locals = analyzer.materialize_frame_locals();

    let mut field_idx = 0usize;
    let mut static_init_idx = 0usize;
    for member in &unit.class.members {
        match member {
            ClassMember::Field(field_decl) => {
                for decl in &field_decl.declarators {
                    let field_info = &class.fields[field_idx];
                    field_idx += 1;
                    if !field_info.is_static {
                        continue;
                    }
                    analyzer.mode = AnalyzerMode::Clinit {
                        current_order: field_info.member_order,
                    };
                    if let Some(init) = decl.init {
                        let is_const_value = field_info.finality == Finality::NonBlankFinal
                            && field_info.constant_value.is_some();
                        let prev_reachable = analyzer.bytecode_reachable;
                        if is_const_value {
                            analyzer.bytecode_reachable = false;
                        }
                        let conv =
                            analyzer.validate_var_init(init, field_info.ty, decl.span, &unit.exprs);
                        if is_const_value {
                            analyzer.bytecode_reachable = prev_reachable;
                        }
                        field_init_conversions[field_info.id.index()] = Some(conv?);
                    }
                }
            }
            ClassMember::StaticInit(block) => {
                let order = static_init_orders[static_init_idx];
                static_init_idx += 1;
                analyzer.mode = AnalyzerMode::Clinit {
                    current_order: order,
                };
                analyzer.enter_scope();
                let mut jls_reachable = true;
                for stmt in &block.body {
                    jls_reachable = analyzer.validate_stmt(stmt, &unit.exprs, jls_reachable)?;
                }
                analyzer.exit_scope();
                if !jls_reachable {
                    return Err(Diagnostic::semantic(
                        block.span,
                        "initializer must be able to complete normally",
                    ));
                }
            }
            ClassMember::Constructor(_) | ClassMember::Method(_) => {}
        }
    }

    for field in class.fields {
        if let Some(active) = analyzer.blank_final_active[field.id.index()]
            && !analyzer.flow.da.contains(active)
        {
            return Err(Diagnostic::semantic(
                field.declaration,
                format!("variable `{}` might not have been initialized", field.name),
            ));
        }
    }

    Ok(analyzer.finish(entry_frame_locals))
}

/// Analyze the instance field initializers in textual order. Their only local is
/// the initialized `this`, so every constructor can share the result.
pub(super) fn analyze_instance_init(
    unit: &CompilationUnit,
    class: &ClassContext<'_>,
    expr_facts: &mut ExprFacts,
    field_init_conversions: &mut [Option<ValueConversion>],
) -> CompileResult<MethodInfo> {
    let mut analyzer = MethodAnalyzer::new_method(class, Type::Void, true, expr_facts);
    let entry_frame_locals = analyzer.materialize_frame_locals();
    let declarators = unit.class.members.iter().flat_map(|member| match member {
        ClassMember::Field(field) => field.declarators.as_slice(),
        ClassMember::Constructor(_) | ClassMember::Method(_) | ClassMember::StaticInit(_) => &[],
    });
    for (field, declarator) in class.fields.iter().zip(declarators) {
        if field.is_static {
            continue;
        }
        if let Some(init) = declarator.init {
            analyzer.mode = AnalyzerMode::InstanceInit {
                current_order: field.member_order,
            };
            let conversion =
                analyzer.validate_var_init(init, field.ty, declarator.span, &unit.exprs)?;
            field_init_conversions[field.id.index()] = Some(conversion);
        }
    }
    Ok(analyzer.finish(entry_frame_locals))
}

/// Analyze a constructor body and return it with the verifier locals that follow
/// the superclass constructor call.
pub(super) fn analyze_constructor(
    params: &[Param],
    body: &[Stmt],
    header: &MethodHeader,
    class: &ClassContext<'_>,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
) -> CompileResult<(MethodInfo, FrameLocalsId)> {
    let mut analyzer = MethodAnalyzer::new_method(class, Type::Void, true, expr_facts);
    analyzer.declare_params(params, &header.params)?;
    let initialized = analyzer.materialize_frame_locals();
    let mut entry_locals = analyzer.frame_locals[initialized.index()].clone();
    entry_locals[0] = FrameLocal::UninitializedThis;
    let entry = FrameLocalsId::new(analyzer.frame_locals.len());
    analyzer.frame_locals.push(entry_locals);

    let mut has_super_call = false;
    // Reported last, so that an invalid program is not refused as unsupported.
    let mut late_super_call = None;
    let mut jls_reachable = true;
    for (index, stmt) in body.iter().enumerate() {
        let StmtKind::SuperCall { args, .. } = &stmt.kind else {
            jls_reachable = analyzer.validate_stmt(stmt, exprs, jls_reachable)?;
            continue;
        };
        if !jls_reachable {
            return Err(unreachable_statement(stmt.span));
        }
        if has_super_call {
            return Err(Diagnostic::semantic(
                stmt.span,
                "constructor calls `super()` more than once",
            ));
        }
        if !args.is_empty() {
            return Err(Diagnostic::semantic(
                stmt.span,
                "the constructor of `java.lang.Object` takes no arguments",
            ));
        }
        has_super_call = true;
        if index > 0 {
            late_super_call = Some(stmt.span);
        }
    }
    if let Some(span) = late_super_call {
        return Err(Diagnostic::unsupported_semantic(
            span,
            "`super()` after another statement is unsupported",
        ));
    }
    Ok((analyzer.finish(entry), initialized))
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
) -> CompileResult<MethodInfo> {
    assert_eq!(
        expr_facts.len(),
        exprs.len(),
        "expression fact table length does not match expression arena"
    );
    let MethodBody::Block { stmts, .. } = &method.body else {
        unreachable!("non-block method reached analyzer");
    };
    let mut analyzer =
        MethodAnalyzer::new_method(class, header.return_type, !header.is_static, expr_facts);
    analyzer.declare_params(&method.params, &header.params)?;
    let entry_frame_locals = analyzer.materialize_frame_locals();
    let mut jls_reachable = true;
    for stmt in stmts {
        jls_reachable = analyzer.validate_stmt(stmt, exprs, jls_reachable)?;
    }
    if !header.return_type.is_void() && jls_reachable {
        return Err(Diagnostic::semantic(
            method.span,
            "missing return statement",
        ));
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
    locals: Vec<LocalInfo>,
    resolutions: FxHashMap<Span, ResolvedVar>,
    return_conversions: FxHashMap<Span, ValueConversion>,
    stmt_frames: FxHashMap<Span, StmtFrames>,
    switch_plans: Vec<SwitchPlan>,
    scopes: Vec<Scope>,
    active_vars: Vec<ActiveVar>,
    blank_final_count: usize,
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
            blank_final_active: vec![None; class.fields.len()],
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
    fn declare_params(&mut self, params: &[Param], types: &[Type]) -> CompileResult<()> {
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
        Type::Class(ClassType::Source(self.class.this_class))
    }

    fn new_clinit(class: &'c ClassContext<'c>, expr_facts: &'a mut ExprFacts) -> Self {
        let mut active_vars = Vec::new();
        let mut blank_final_active = vec![None; class.fields.len()];
        let mut flow = DaDuState::entry();
        for field in class.fields {
            if field.finality == Finality::BlankFinal {
                let active = ActiveIndex(active_vars.len());
                active_vars.push(ActiveVar::BlankStaticField(field.id));
                blank_final_active[field.id.index()] = Some(active);
                flow.du.insert(active);
            }
        }
        let blank_final_count = active_vars.len();
        Self {
            class,
            mode: AnalyzerMode::Clinit {
                current_order: MemberOrder(0),
            },
            has_this: false,
            locals: Vec::new(),
            resolutions: FxHashMap::default(),
            return_conversions: FxHashMap::default(),
            stmt_frames: FxHashMap::default(),
            switch_plans: Vec::new(),
            scopes: vec![Scope {
                symbols: FxHashMap::default(),
                allocator_base: 0,
                active_base: blank_final_count,
            }],
            active_vars,
            blank_final_count,
            blank_final_active,
            control_stack: Vec::new(),
            active_loops: Vec::new(),
            flow,
            bytecode_reachable: true,
            frame_locals: Vec::with_capacity(1),
            expr_facts,
            next_slot: 0,
            max_locals: 0,
        }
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

    fn declare(
        &mut self,
        name: &Name,
        ty: Type,
        finality: Finality,
    ) -> CompileResult<ResolvedLocal> {
        if self
            .scopes
            .iter()
            .any(|scope| scope.symbols.contains_key(&name.text))
        {
            return Err(Diagnostic::semantic(
                name.span,
                format!("duplicate local `{}`", name.text),
            ));
        }
        let next = self.next_slot.checked_add(ty.width()).ok_or_else(|| {
            Diagnostic::codegen(name.span, "method requires too many local slots")
        })?;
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

    fn lookup_field(&self, text: &str) -> Option<FieldId> {
        self.class.field_by_name.get(text).copied()
    }

    fn is_variable_in_scope(&self, text: &str) -> bool {
        self.lookup_local(text).is_some() || self.lookup_field(text).is_some()
    }

    fn record_var_resolution(&mut self, span: Span, var: ResolvedVar) {
        let previous = self.resolutions.insert(span, var);
        assert!(
            previous.is_none(),
            "name occurrence resolved more than once at {span:?}"
        );
    }

    /// Check a field selected by simple name: an instance field needs `this`.
    fn check_unqualified_field_context(&self, id: FieldId, span: Span) -> CompileResult<()> {
        let field = &self.class.fields[id.index()];
        if !field.is_static && !self.has_this {
            return Err(Diagnostic::semantic(
                span,
                format!(
                    "non-static field `{}` cannot be referenced from a static context",
                    field.name
                ),
            ));
        }
        Ok(())
    }

    fn check_unqualified_field_order(&self, id: FieldId, span: Span) -> CompileResult<()> {
        let field = &self.class.fields[id.index()];
        let (kind, current_order) = match self.mode {
            AnalyzerMode::Clinit { current_order } if field.is_static => ("static", current_order),
            AnalyzerMode::InstanceInit { current_order } if !field.is_static => {
                ("instance", current_order)
            }
            AnalyzerMode::Method { .. }
            | AnalyzerMode::Clinit { .. }
            | AnalyzerMode::InstanceInit { .. } => return Ok(()),
        };
        if field.member_order >= current_order {
            return Err(Diagnostic::semantic(
                span,
                format!("illegal forward reference to {kind} field `{}`", field.name),
            ));
        }
        Ok(())
    }

    fn read_name(&mut self, name: &Name) -> CompileResult<Type> {
        if let Some(local) = self.lookup_local(&name.text) {
            self.record_var_resolution(name.span, ResolvedVar::Local(local.id));
            self.require_local_assigned(local, name.span)?;
            return Ok(self.local_type(local.id));
        }
        if let Some(fid) = self.lookup_field(&name.text) {
            self.check_unqualified_field_context(fid, name.span)?;
            self.check_unqualified_field_order(fid, name.span)?;
            if let Some(active) = self.blank_final_active[fid.index()]
                && !self.flow.da.contains(active)
            {
                return Err(Diagnostic::semantic(
                    name.span,
                    format!(
                        "variable `{}` might not have been initialized",
                        self.class.fields[fid.index()].name
                    ),
                ));
            }
            self.record_var_resolution(
                name.span,
                ResolvedVar::Field {
                    id: fid,
                    access: FieldAccess::Direct,
                },
            );
            return Ok(self.class.fields[fid.index()].ty);
        }
        Err(Diagnostic::semantic(
            name.span,
            format!("cannot find symbol `{}`", name.text),
        ))
    }

    fn target_type(&self, target: ActiveTarget) -> Type {
        match target {
            ActiveTarget::Local(local) => self.local_type(local.id),
            ActiveTarget::Field { id, .. } => self.class.fields[id.index()].ty,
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
    /// ignoring `BlankStaticField` bits. Unassigned interior slots become `Top`;
    /// trailing `Top` entries are omitted. A category-2 local advances two slots
    /// but contributes one verifier entry. `this` takes slot 0 and counts as
    /// initialized.
    fn build_frame_locals_for(&self, da: &LocalBitSet) -> Vec<FrameLocal> {
        let last_assigned_slot = da
            .iter()
            .filter_map(|active| match self.active_vars[active.0] {
                ActiveVar::BlankStaticField(_) => None,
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
            starts[0] = Some(frame_local(self.this_type()));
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
                if let Some(active) = self.blank_final_active[id.index()] {
                    self.mark_blank_field_assigned(active);
                }
            }
            ActiveTarget::Field {
                qualified: true, ..
            }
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
                let Some(active) = self.blank_final_active[id.index()] else {
                    return;
                };
                active
            }
            ActiveTarget::Field {
                qualified: true, ..
            }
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

    fn require_target_writable(&self, target: ActiveTarget, span: Span) -> CompileResult<()> {
        match target {
            ActiveTarget::Local(local) => {
                if self.locals[local.id.0].finality == Finality::NonBlankFinal {
                    return Err(Diagnostic::semantic(
                        span,
                        format!(
                            "cannot assign a value to final variable `{}`",
                            self.locals[local.id.0].name
                        ),
                    ));
                }
                Ok(())
            }
            ActiveTarget::Field { id, qualified } => {
                let field = &self.class.fields[id.index()];
                let forbidden = match field.finality {
                    Finality::Mutable => false,
                    Finality::NonBlankFinal => true,
                    Finality::BlankFinal => {
                        qualified || !matches!(self.mode, AnalyzerMode::Clinit { .. })
                    }
                };
                if forbidden {
                    return Err(Diagnostic::semantic(
                        span,
                        format!("cannot assign a value to final variable `{}`", field.name),
                    ));
                }
                Ok(())
            }
            ActiveTarget::ArrayElement(_) => Ok(()),
        }
    }

    fn require_local_assigned(&self, local: ResolvedLocal, span: Span) -> CompileResult<()> {
        if !self.flow.da.contains(local.active) {
            return Err(Diagnostic::semantic(
                span,
                format!(
                    "local `{}` might not have been initialized",
                    self.locals[local.id.0].name
                ),
            ));
        }
        Ok(())
    }

    fn require_target_assigned(&self, target: ActiveTarget, span: Span) -> CompileResult<()> {
        match target {
            ActiveTarget::Local(local) => self.require_local_assigned(local, span),
            ActiveTarget::Field {
                id,
                qualified: false,
            } => {
                if let Some(active) = self.blank_final_active[id.index()]
                    && !self.flow.da.contains(active)
                {
                    return Err(Diagnostic::semantic(
                        span,
                        format!(
                            "variable `{}` might not have been initialized",
                            self.class.fields[id.index()].name
                        ),
                    ));
                }
                Ok(())
            }
            ActiveTarget::Field {
                qualified: true, ..
            }
            | ActiveTarget::ArrayElement(_) => Ok(()),
        }
    }

    fn require_target_blank_final_unassigned(
        &self,
        target: ActiveTarget,
        span: Span,
    ) -> CompileResult<()> {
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
                    ));
                }
                Ok(())
            }
            ActiveTarget::Field {
                id,
                qualified: false,
            } => {
                if let Some(active) = self.blank_final_active[id.index()]
                    && !self.flow.du.contains(active)
                {
                    return Err(Diagnostic::semantic(
                        span,
                        format!(
                            "variable `{}` might already have been assigned",
                            self.class.fields[id.index()].name
                        ),
                    ));
                }
                Ok(())
            }
            ActiveTarget::Field {
                qualified: true, ..
            }
            | ActiveTarget::ArrayElement(_) => Ok(()),
        }
    }

    fn validate_local_decl(&mut self, decl: &LocalDecl, exprs: &ExprArena) -> CompileResult<()> {
        for item in &decl.declarators {
            let target = resolve_declared_type(&decl.ty, item.extra_dims, self.class.classes)?;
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
    ) -> CompileResult<ValueConversion> {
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
    ) -> CompileResult<()> {
        let init = &self.class.array_inits[id];
        let Some(array_type) = target.as_array() else {
            return Err(Diagnostic::semantic(
                init.span,
                "illegal initializer for a non-array type",
            ));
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
    ) -> CompileResult<()> {
        match &exprs[expr] {
            ExprKind::Call { target, args } => {
                let _ = self.validate_call(expr, *target, args, span, exprs, false)?;
                Ok(())
            }
            ExprKind::NewObject(_)
            | ExprKind::Assign { .. }
            | ExprKind::CompoundAssign { .. }
            | ExprKind::Update { .. } => {
                let _ = self.validate_expr_value(expr, span, exprs)?;
                Ok(())
            }
            _ => Err(Diagnostic::semantic(span, "not a statement expression")),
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

    fn finalize_loop(&mut self, mut close: LoopClose) -> CompileResult<bool> {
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
                    ActiveVar::BlankStaticField(fid) => &self.class.fields[fid.index()].name,
                    ActiveVar::Local(local_id) => &self.locals[local_id.0].name,
                };
                return Err(Diagnostic::semantic(
                    span,
                    format!("variable `{var_name}` might be assigned in loop"),
                ));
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
    ) -> CompileResult<bool> {
        self.validate_stmt_with_label(stmt, exprs, jls_reachable, None)
    }

    fn validate_stmt_with_label(
        &mut self,
        stmt: &'m Stmt,
        exprs: &ExprArena,
        jls_reachable: bool,
        immediate_label: Option<&'m str>,
    ) -> CompileResult<bool> {
        if !jls_reachable {
            return Err(unreachable_statement(stmt.span));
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
            StmtKind::SuperCall { .. } => Err(Diagnostic::semantic(
                stmt.span,
                "`super()` must be a statement of a constructor body",
            )),
            StmtKind::Return { expr } => {
                match &self.mode {
                    AnalyzerMode::Clinit { .. } => {
                        return Err(Diagnostic::semantic(stmt.span, "return outside method"));
                    }
                    AnalyzerMode::InstanceInit { .. } => {
                        unreachable!("a field initializer contains no statements")
                    }
                    AnalyzerMode::Method { return_type } => {
                        let return_type = *return_type;
                        match (return_type.is_void(), expr) {
                            (true, None) => {}
                            (true, Some(_)) => {
                                return Err(Diagnostic::semantic(
                                    stmt.span,
                                    "cannot return a value from a void method",
                                ));
                            }
                            (false, None) => {
                                return Err(Diagnostic::semantic(
                                    stmt.span,
                                    "missing return value",
                                ));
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
                    ));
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
                            ));
                        } else {
                            return Err(Diagnostic::semantic(
                                name.span,
                                format!("undefined label `{}`", name.text),
                            ));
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
                } else if selector_ty.is_reference() {
                    let mut default_count = 0usize;
                    for group in groups {
                        for label in &group.labels {
                            match label {
                                SwitchLabel::Case { span, .. } => {
                                    return Err(Diagnostic::semantic(
                                        *span,
                                        "incompatible switch case label for reference selector",
                                    ));
                                }
                                SwitchLabel::Default { span } => {
                                    default_count += 1;
                                    if default_count > 1 {
                                        return Err(Diagnostic::semantic(
                                            *span,
                                            "duplicate default label",
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    if default_count == 0 {
                        return Err(Diagnostic::semantic(
                            stmt.span,
                            "the switch statement does not cover all possible input values",
                        ));
                    }
                    return Err(Diagnostic::unsupported_semantic(
                        stmt.span,
                        "reference-type switch is unsupported",
                    ));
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
                    ));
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
                                            ));
                                        }
                                        let Some(val) = self
                                            .expr_facts
                                            .expr_primitive_constant(*expr)
                                            .and_then(PrimitiveConstant::as_int_value)
                                        else {
                                            return Err(Diagnostic::semantic(
                                                *span,
                                                "switch case label must be a constant expression",
                                            ));
                                        };
                                        if !fits_integral_target(selector_prim, val) {
                                            return Err(Diagnostic::semantic(
                                                *span,
                                                "switch case constant is out of range for selector type",
                                            ));
                                        }
                                        if seen_int_cases.insert(val, group_idx).is_some() {
                                            return Err(Diagnostic::semantic(
                                                *span,
                                                format!("duplicate case label `{val}`"),
                                            ));
                                        }
                                    }
                                    SwitchSelector::String => {
                                        if !case_ty.is_string() {
                                            return Err(Diagnostic::semantic(
                                                *span,
                                                "switch case label must be a String constant expression",
                                            ));
                                        }
                                        let Some(CompileConstant::String(val)) =
                                            self.expr_facts.expr_constant(*expr)
                                        else {
                                            return Err(Diagnostic::semantic(
                                                *span,
                                                "switch case label must be a constant expression",
                                            ));
                                        };
                                        let val = val.clone();
                                        if !seen_string_cases.insert(val.clone()) {
                                            return Err(Diagnostic::semantic(
                                                *span,
                                                "duplicate case label",
                                            ));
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
                                    ));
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

    use super::{ActiveIndex, LocalBitSet, MethodAnalyzer};
    use crate::ast::{
        ArrayElement, ArrayInitArena, ClassTable, ClassType, Name, PrimitiveType, Type,
    };
    use crate::fxhash::FxHashMap;
    use crate::sema::{ClassContext, ExprFacts, Finality, FrameLocal};
    use crate::span::Span;

    fn string_array() -> Type {
        Type::array(ArrayElement::Class(ClassType::String), NonZeroU8::MIN)
    }

    fn empty_class_ctx<'a>(
        classes: &'a mut ClassTable,
        array_inits: &'a ArrayInitArena,
        field_by_name: &'a FxHashMap<&'a str, super::FieldId>,
        methods_by_name: &'a FxHashMap<&'a str, Vec<crate::sema::MethodId>>,
    ) -> ClassContext<'a> {
        let this_class = classes.declare("Test");
        ClassContext {
            classes,
            this_class,
            fields: &[],
            field_by_name,
            constructor_headers: &[],
            method_headers: &[],
            methods_by_name,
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
        let fields = FxHashMap::default();
        let methods = FxHashMap::default();
        let array_inits = ArrayInitArena::default();
        let mut classes = ClassTable::default();
        let ctx = empty_class_ctx(&mut classes, &array_inits, &fields, &methods);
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
        let fields = FxHashMap::default();
        let methods = FxHashMap::default();
        let array_inits = ArrayInitArena::default();
        let mut classes = ClassTable::default();
        let ctx = empty_class_ctx(&mut classes, &array_inits, &fields, &methods);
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
