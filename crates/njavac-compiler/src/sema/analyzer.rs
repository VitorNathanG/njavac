mod attribution;

use crate::ast::{ExprArena, ExprId, ExprKind, Method, Name, PrimitiveType, Stmt, StmtKind, Type};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::fxhash::FxHashMap;
use crate::span::Span;

use super::constants::BooleanFlow;
use super::{ExprFacts, Finality, FrameLocal, FrameLocalsId, LocalId, LocalInfo, MethodInfo};

/// Dense active-scope index for a currently in-scope local variable. Bounded by
/// active JVM local slots so sequential sibling blocks never inflate `LocalBitSet`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct ActiveLocal(usize);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct ResolvedLocal {
    id: LocalId,
    active: ActiveLocal,
}

/// Deterministic set of `ActiveLocal`s backed by canonical `u64` words with no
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

    fn insert(&mut self, local: ActiveLocal) -> bool {
        let word = local.0 / 64;
        let mask = 1u64 << (local.0 % 64);
        if word >= self.words.len() {
            self.words.resize(word + 1, 0);
        }
        let bits = &mut self.words[word];
        let was_set = (*bits & mask) != 0;
        *bits |= mask;
        !was_set
    }

    fn remove(&mut self, local: ActiveLocal) -> bool {
        let word = local.0 / 64;
        let Some(bits) = self.words.get_mut(word) else {
            return false;
        };
        let mask = 1u64 << (local.0 % 64);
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

    fn contains(&self, local: ActiveLocal) -> bool {
        let word = local.0 / 64;
        let mask = 1u64 << (local.0 % 64);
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

    fn iter(&self) -> impl Iterator<Item = ActiveLocal> + '_ {
        self.words.iter().enumerate().flat_map(|(word_idx, &word)| {
            let mut bits = word;
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                Some(ActiveLocal(word_idx * 64 + tz))
            })
        })
    }
}

/// JLS 16 definite-assignment and definite-unassignment state paired with its
/// optional cached verifier-local snapshot. Whenever `frame_locals` is `Some(id)`,
/// `frame_locals[id]` equals `build_frame_locals_for(&da)`.
#[derive(Default, Clone, Debug)]
struct DaDuState {
    da: LocalBitSet,
    du: LocalBitSet,
    frame_locals: Option<FrameLocalsId>,
}

struct BoolFlowState {
    when_true: DaDuState,
    when_false: DaDuState,
}

fn intersect(mut a: DaDuState, b: &DaDuState, incoming_hint: &DaDuState) -> DaDuState {
    a.du.intersect_with(&b.du);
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
    if frame_locals.is_none() && da == incoming_hint.da {
        frame_locals = incoming_hint.frame_locals;
    }
    DaDuState {
        da,
        du: a.du,
        frame_locals,
    }
}

pub(super) fn analyze_method(
    method: &Method,
    exprs: &ExprArena,
    expr_facts: &mut ExprFacts,
) -> CompileResult<MethodInfo> {
    assert_eq!(
        expr_facts.len(),
        exprs.len(),
        "expression fact table length does not match expression arena"
    );
    let mut analyzer = MethodAnalyzer::new(expr_facts);

    // Parameters take the low slots and enter DA (and not DU) at method entry.
    for param in &method.params {
        let finality = if param.is_final {
            Finality::NonBlankFinal
        } else {
            Finality::Mutable
        };
        let local = analyzer.declare(&param.name, param.ty.clone(), finality)?;
        analyzer.mark_assigned(local);
    }
    let entry_frame_locals = analyzer.materialize_frame_locals();
    for stmt in &method.body {
        analyzer.validate_stmt(stmt, exprs)?;
    }

    Ok(MethodInfo {
        locals: analyzer.locals,
        resolutions: analyzer.resolutions,
        if_exit_frames: analyzer.if_exit_frames,
        frame_locals: analyzer.frame_locals,
        entry_frame_locals,
        max_locals: analyzer.max_locals,
    })
}

struct Scope {
    symbols: FxHashMap<String, ResolvedLocal>,
    allocator_base: u16,
    active_base: usize,
}

struct MethodAnalyzer<'a> {
    locals: Vec<LocalInfo>,
    resolutions: FxHashMap<Span, LocalId>,
    if_exit_frames: FxHashMap<Span, FrameLocalsId>,
    scopes: Vec<Scope>,
    active_locals: Vec<LocalId>,
    flow: DaDuState,
    /// Tracks whether bytecode lowering emits instructions here, solely to avoid
    /// materializing `FrameLocalsId` snapshots on dead paths. Never bypasses JLS 16 checks.
    bytecode_reachable: bool,
    /// Arena of immutable verifier-local snapshots materialized lazily at method
    /// entry and reachable control-flow boundaries.
    frame_locals: Vec<Vec<FrameLocal>>,
    expr_facts: &'a mut ExprFacts,
    next_slot: u16,
    max_locals: u16,
}

fn frame_local(ty: &Type) -> FrameLocal {
    match ty {
        Type::Void => panic!("void used as a verifier local"),
        Type::Primitive(PrimitiveType::Long) => FrameLocal::Long,
        Type::Primitive(PrimitiveType::Float) => FrameLocal::Float,
        Type::Primitive(PrimitiveType::Double) => FrameLocal::Double,
        Type::Primitive(_) => FrameLocal::Integer,
        Type::Class(_) | Type::Array(_) => FrameLocal::Object(
            ty.verifier_name()
                .expect("reference type has no verifier name"),
        ),
    }
}

impl<'a> MethodAnalyzer<'a> {
    fn new(expr_facts: &'a mut ExprFacts) -> Self {
        Self {
            locals: Vec::new(),
            resolutions: FxHashMap::default(),
            if_exit_frames: FxHashMap::default(),
            scopes: vec![Scope {
                symbols: FxHashMap::default(),
                allocator_base: 0,
                active_base: 0,
            }],
            active_locals: Vec::new(),
            flow: DaDuState::default(),
            bytecode_reachable: true,
            frame_locals: Vec::with_capacity(1),
            expr_facts,
            next_slot: 0,
            max_locals: 0,
        }
    }

    fn vacuous(&self) -> DaDuState {
        let all = LocalBitSet::full(self.active_locals.len());
        DaDuState {
            da: all.clone(),
            du: all,
            frame_locals: None,
        }
    }

    fn enter_scope(&mut self) {
        self.scopes.push(Scope {
            symbols: FxHashMap::default(),
            allocator_base: self.next_slot,
            active_base: self.active_locals.len(),
        });
    }

    fn exit_scope(&mut self) {
        let scope = self.scopes.pop().expect("scope stack underflow");
        assert!(!self.scopes.is_empty(), "cannot exit the method scope");
        self.active_locals.truncate(scope.active_base);
        let da_changed = self.flow.da.truncate_above(scope.active_base);
        self.flow.du.truncate_above(scope.active_base);
        self.next_slot = scope.allocator_base;
        if da_changed {
            self.flow.frame_locals = None;
        }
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
        let active = ActiveLocal(self.active_locals.len());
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
        self.active_locals.push(id);
        self.scopes
            .last_mut()
            .expect("method scope is missing")
            .symbols
            .insert(name.text.clone(), resolved);
        self.record_resolution(name, id);
        self.flow.du.insert(active);
        self.next_slot = next;
        self.max_locals = self.max_locals.max(next);
        Ok(resolved)
    }

    fn resolve(&mut self, name: &Name) -> CompileResult<ResolvedLocal> {
        let resolved = self
            .scopes
            .iter()
            .rev()
            .find_map(|scope| scope.symbols.get(&name.text).copied())
            .ok_or_else(|| {
                Diagnostic::semantic(name.span, format!("undeclared local `{}`", name.text))
            })?;
        self.record_resolution(name, resolved.id);
        Ok(resolved)
    }

    fn record_resolution(&mut self, name: &Name, id: LocalId) {
        let previous = self.resolutions.insert(name.span, id);
        assert!(
            previous.is_none(),
            "name occurrence resolved more than once"
        );
    }

    fn local_type(&self, id: LocalId) -> Type {
        self.locals[id.0].ty.clone()
    }

    /// Build verifier locals from definite assignment and physical slot positions.
    /// Unassigned interior slots become `Top`; trailing `Top` entries are omitted.
    /// A category-2 local advances two slots but contributes one verifier entry.
    fn build_frame_locals_for(&self, da: &LocalBitSet) -> Vec<FrameLocal> {
        let last_assigned_slot = da
            .iter()
            .map(|active| {
                let local = &self.locals[self.active_locals[active.0].0];
                usize::from(local.slot) + usize::from(local.ty.width())
            })
            .max()
            .unwrap_or(0);
        let mut starts: Vec<Option<FrameLocal>> = vec![None; last_assigned_slot];
        for active in da.iter() {
            let local = &self.locals[self.active_locals[active.0].0];
            let previous = starts[usize::from(local.slot)].replace(frame_local(&local.ty));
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
        let mut flow = std::mem::take(&mut self.flow);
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

    fn mark_assigned(&mut self, local: ResolvedLocal) {
        if self.flow.da.insert(local.active) {
            self.flow.frame_locals = None;
        }
        self.flow.du.remove(local.active);
    }

    fn require_not_nonblank_final(&self, local: ResolvedLocal, span: Span) -> CompileResult<()> {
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

    fn require_assigned(&self, local: ResolvedLocal, span: Span) -> CompileResult<()> {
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

    fn require_blank_final_unassigned(
        &self,
        local: ResolvedLocal,
        span: Span,
    ) -> CompileResult<()> {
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

    fn read_local(&mut self, name: &Name) -> CompileResult<(ResolvedLocal, Type)> {
        let local = self.resolve(name)?;
        self.require_assigned(local, name.span)?;
        Ok((local, self.local_type(local.id)))
    }

    fn validate_stmt(&mut self, stmt: &Stmt, exprs: &ExprArena) -> CompileResult<()> {
        match &stmt.kind {
            StmtKind::Empty => Ok(()),
            StmtKind::Block(stmts) => {
                self.enter_scope();
                for inner in stmts {
                    self.validate_stmt(inner, exprs)?;
                }
                self.exit_scope();
                Ok(())
            }
            StmtKind::LocalDecl {
                is_final,
                ty,
                declarators,
            } => {
                for decl in declarators {
                    let finality = match (*is_final, decl.init.is_some()) {
                        (true, true) => Finality::NonBlankFinal,
                        (true, false) => Finality::BlankFinal,
                        (false, _) => Finality::Mutable,
                    };
                    let target = ty.clone();
                    let local = self.declare(&decl.name, target.clone(), finality)?;
                    if let Some(init) = decl.init {
                        let source = self.validate_expr_value(init, decl.span, exprs)?;
                        let conversion =
                            self.require_assignable(&target, &source, init, decl.span)?;
                        let constant = if *is_final {
                            self.expr_facts
                                .expr_constant(init)
                                .map(|val| val.convert(target.primitive()))
                        } else {
                            None
                        };
                        self.locals[local.id.0].init_conversion = Some(conversion);
                        self.locals[local.id.0].constant = constant;
                        self.mark_assigned(local);
                    }
                }
                Ok(())
            }
            StmtKind::Expr(expr) => match &exprs[*expr] {
                ExprKind::Call { target, args } => {
                    let _ = self.validate_call(*expr, *target, args, stmt.span, exprs)?;
                    Ok(())
                }
                ExprKind::Assign { .. }
                | ExprKind::CompoundAssign { .. }
                | ExprKind::Update { .. } => {
                    let _ = self.validate_expr_value(*expr, stmt.span, exprs)?;
                    Ok(())
                }
                _ => Err(Diagnostic::semantic(
                    stmt.span,
                    "not a statement expression",
                )),
            },
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let incoming_reachable = self.bytecode_reachable;
                let (cond_ty, cond_bool) = self.validate_expr(*cond, stmt.span, exprs, true)?;
                self.require_boolean(&cond_ty, stmt.span, "if condition")?;
                let post_cond = self.flow.clone();
                let cond_bool = cond_bool.expect("boolean condition must yield BoolFlowState");
                let cond_flow = self.expr_facts.boolean_flow(*cond);

                self.flow = cond_bool.when_true;
                self.bytecode_reachable = incoming_reachable && cond_flow.when_true();
                self.validate_stmt(then_branch, exprs)?;
                let then_after = std::mem::replace(&mut self.flow, cond_bool.when_false);

                self.bytecode_reachable = incoming_reachable && cond_flow.when_false();
                if let Some(else_branch) = else_branch {
                    self.validate_stmt(else_branch, exprs)?;
                }
                let else_after = std::mem::take(&mut self.flow);

                self.bytecode_reachable = incoming_reachable;
                self.flow = intersect(then_after, &else_after, &post_cond);
                if incoming_reachable && cond_flow == BooleanFlow::Dynamic {
                    let exit_id = self.materialize_frame_locals();
                    let previous = self.if_exit_frames.insert(stmt.span, exit_id);
                    assert!(
                        previous.is_none(),
                        "duplicate if span recorded at {:?}",
                        stmt.span
                    );
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ActiveLocal, LocalBitSet, MethodAnalyzer};
    use crate::ast::{Name, PrimitiveType, Type};
    use crate::sema::{ExprFacts, Finality, FrameLocal};
    use crate::span::Span;

    fn bitset(ids: &[usize]) -> LocalBitSet {
        let mut set = LocalBitSet::default();
        for &id in ids {
            set.insert(ActiveLocal(id));
        }
        set
    }

    #[test]
    fn local_bitset_tracks_multi_word_trimming_truncation_and_subsets() {
        let mut set = LocalBitSet::default();
        assert!(!set.contains(ActiveLocal(0)));
        assert!(!set.remove(ActiveLocal(500)));

        let ordered = [0usize, 63, 64, 65, 127, 128, 500];
        for &id in ordered.iter().rev() {
            assert!(set.insert(ActiveLocal(id)));
            assert!(!set.insert(ActiveLocal(id)));
            assert!(set.contains(ActiveLocal(id)));
        }
        assert!(!set.contains(ActiveLocal(1)));
        assert!(!set.contains(ActiveLocal(62)));
        assert!(!set.contains(ActiveLocal(499)));
        assert!(!set.contains(ActiveLocal(501)));
        let collected: Vec<usize> = set.iter().map(|id| id.0).collect();
        assert_eq!(collected, ordered);

        let mut high = bitset(&[0, 500]);
        assert_eq!(high.words.len(), 8);
        assert!(!high.remove(ActiveLocal(501)));
        assert!(high.remove(ActiveLocal(500)));
        assert!(!high.remove(ActiveLocal(500)));
        assert_eq!(high.words.len(), 1);
        assert_eq!(high, bitset(&[0]));
        assert!(!high.remove(ActiveLocal(500)));

        let mut trimmed = bitset(&[0, 500]);
        trimmed.intersect_with(&bitset(&[0, 499]));
        assert_eq!(trimmed.words.len(), 1);
        assert_eq!(trimmed, bitset(&[0]));

        let mut keep_high = bitset(&[0, 500, 501]);
        assert!(keep_high.remove(ActiveLocal(500)));
        assert!(!keep_high.contains(ActiveLocal(500)));
        assert!(keep_high.contains(ActiveLocal(501)));
        assert_eq!(keep_high.words.len(), 8);

        let mut single_high = bitset(&[64]);
        assert!(single_high.remove(ActiveLocal(64)));
        assert!(single_high.words.is_empty());
        assert_eq!(single_high, LocalBitSet::default());

        // `full` and `truncate_above` handle empty, exact word boundaries, and interior bits.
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

        // Multi-word interior-boundary truncation clears bits in higher words even when the
        // boundary word itself has no bits above `len`.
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
        let mut expr_facts = ExprFacts::new(0);
        let mut analyzer = MethodAnalyzer::new(&mut expr_facts);
        let name = |text: &str, start: usize| Name {
            text: text.into(),
            span: Span::new(start, start + text.len()),
        };

        let args_local = analyzer
            .declare(&name("args", 0), Type::string_array(), Finality::Mutable)
            .unwrap();
        analyzer.mark_assigned(args_local);
        let entry_id = analyzer.materialize_frame_locals();

        // Exiting a scope with only an unassigned local keeps flow.frame_locals cached
        // while truncating active_locals and flow.du.
        analyzer.enter_scope();
        let u = analyzer
            .declare(
                &name("u", 5),
                PrimitiveType::Int.into(),
                Finality::BlankFinal,
            )
            .unwrap();
        assert_eq!(analyzer.active_locals.len(), 2);
        assert!(analyzer.flow.du.contains(u.active));
        assert!(!analyzer.flow.da.contains(u.active));
        analyzer.exit_scope();
        assert_eq!(analyzer.active_locals.len(), 1);
        assert!(!analyzer.flow.da.contains(u.active));
        assert!(!analyzer.flow.du.contains(u.active));
        assert_eq!(analyzer.flow.frame_locals, Some(entry_id));

        // Exiting a scope with mixed assigned and unassigned locals clears every active bit
        // across active_locals, flow.da, and flow.du and invalidates the cache.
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
        analyzer.mark_assigned(v1);
        analyzer.mark_assigned(v3);
        let with_inner = analyzer.materialize_frame_locals();
        assert_eq!(
            analyzer.frame_locals[with_inner.index()],
            vec![
                FrameLocal::Object("[Ljava/lang/String;".into()),
                FrameLocal::Integer,
                FrameLocal::Top,
                FrameLocal::Integer,
            ]
        );
        analyzer.exit_scope();
        assert_eq!(analyzer.active_locals.len(), 1);
        for local in [v1, v2, v3] {
            assert!(!analyzer.flow.da.contains(local.active));
            assert!(!analyzer.flow.du.contains(local.active));
        }
        assert!(analyzer.flow.frame_locals.is_none());
        let after_exit = analyzer.materialize_frame_locals();
        assert_eq!(
            analyzer.frame_locals[after_exit.index()],
            vec![FrameLocal::Object("[Ljava/lang/String;".into())]
        );

        // Exiting a multi-word scope whose only assigned local sits in a higher word
        // (active index 64 with active_base == 1) still invalidates flow.frame_locals.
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
        assert_eq!(high.active, ActiveLocal(64));
        analyzer.mark_assigned(high);
        let _ = analyzer.materialize_frame_locals();
        assert!(analyzer.flow.frame_locals.is_some());
        analyzer.exit_scope();
        assert!(analyzer.flow.frame_locals.is_none());
        assert_eq!(analyzer.active_locals.len(), 1);
        assert!(!analyzer.flow.da.contains(high.active));
    }

    #[test]
    fn sequential_sibling_scopes_keep_local_bitsets_bounded_to_active_depth() {
        let mut expr_facts = ExprFacts::new(0);
        let mut analyzer = MethodAnalyzer::new(&mut expr_facts);
        let args = analyzer
            .declare(
                &Name {
                    text: "args".into(),
                    span: Span::new(0, 4),
                },
                Type::string_array(),
                Finality::Mutable,
            )
            .unwrap();
        analyzer.mark_assigned(args);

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
            assert_eq!(local.active, ActiveLocal(1));
            assert_eq!(analyzer.active_locals.len(), 2);
            assert!(analyzer.flow.da.words.len() <= 1);
            assert!(analyzer.flow.du.words.len() <= 1);
            if i % 2 == 0 {
                analyzer.mark_assigned(local);
                assert!(analyzer.flow.da.words.len() <= 1);
            }
            let vac = analyzer.vacuous();
            assert_eq!(vac.da.words.len(), 1);
            assert_eq!(vac.du.words.len(), 1);
            analyzer.exit_scope();
            assert_eq!(analyzer.active_locals.len(), 1);
            assert!(analyzer.flow.da.words.len() <= 1);
            assert!(analyzer.flow.du.words.len() <= 1);
        }
        assert_eq!(analyzer.locals.len(), 1_001);
        assert_eq!(analyzer.max_locals, 2);
    }
}
