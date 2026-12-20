mod attribution;

use crate::ast::{
    BranchBody, ExprArena, ExprId, ExprKind, Method, Name, PrimitiveType, Stmt, StmtKind, Type,
};
use crate::diagnostic::{CompileResult, Diagnostic};
use crate::fxhash::FxHashMap;
use crate::span::Span;

use super::constants::BooleanFlow;
use super::{
    ExprFacts, FrameLocal, FrameLocalsId, LocalId, LocalInfo, MethodInfo, StmtAttribution,
    StmtFrameLocals,
};

/// Deterministic set of definitely-assigned `LocalId`s backed by canonical
/// `u64` words with no trailing zero words (`words.last() != Some(&0)`).
#[derive(Default, PartialEq, Eq, Debug)]
struct LocalBitSet {
    words: Vec<u64>,
}

impl Clone for LocalBitSet {
    fn clone(&self) -> Self {
        Self {
            words: self.words.clone(),
        }
    }

    fn clone_from(&mut self, source: &Self) {
        self.words.clone_from(&source.words);
    }
}

impl LocalBitSet {
    fn insert(&mut self, id: LocalId) -> bool {
        let word = id.0 / 64;
        let mask = 1u64 << (id.0 % 64);
        if word >= self.words.len() {
            self.words.resize(word + 1, 0);
        }
        let bits = &mut self.words[word];
        let was_set = (*bits & mask) != 0;
        *bits |= mask;
        !was_set
    }

    fn remove(&mut self, id: LocalId) -> bool {
        let word = id.0 / 64;
        let Some(bits) = self.words.get_mut(word) else {
            return false;
        };
        let mask = 1u64 << (id.0 % 64);
        let was_set = (*bits & mask) != 0;
        *bits &= !mask;
        if was_set {
            self.trim_trailing_zeros();
        }
        was_set
    }

    fn contains(&self, id: LocalId) -> bool {
        let word = id.0 / 64;
        let mask = 1u64 << (id.0 % 64);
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

    fn iter(&self) -> impl Iterator<Item = LocalId> + '_ {
        self.words.iter().enumerate().flat_map(|(word_idx, &word)| {
            let mut bits = word;
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let tz = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                Some(LocalId(word_idx * 64 + tz))
            })
        })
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

    // Parameters take the low slots and are definitely assigned at method entry.
    for param in &method.params {
        let id = analyzer.declare(&param.name, param.ty.clone())?;
        analyzer.assigned.insert(id);
    }
    let entry_frame_locals = analyzer.materialize_frame_locals();
    for stmt in &method.body {
        analyzer.validate_stmt(stmt, false, exprs)?;
    }

    Ok(MethodInfo {
        locals: analyzer.locals,
        resolutions: analyzer.resolutions,
        frame_locals: analyzer.frame_locals,
        entry_frame_locals,
        stmt_frame_locals: analyzer.stmt_frame_locals,
        max_locals: analyzer.max_locals,
    })
}

struct Scope {
    symbols: FxHashMap<String, LocalId>,
    allocator_base: u16,
}

struct MethodAnalyzer<'a> {
    locals: Vec<LocalInfo>,
    resolutions: FxHashMap<Span, LocalId>,
    stmt_frame_locals: FxHashMap<Span, StmtFrameLocals>,
    scopes: Vec<Scope>,
    assigned: LocalBitSet,
    /// Whether the current statement or expression can complete from method entry.
    /// Reads on an impossible path are vacuously definitely assigned but still
    /// resolve and type-check.
    reachable: bool,
    /// Arena of immutable snapshots materialized lazily at method entry and
    /// control-flow boundaries.
    frame_locals: Vec<Vec<FrameLocal>>,
    current_frame_locals: Option<FrameLocalsId>,
    expr_facts: &'a mut ExprFacts,
    next_slot: u16,
    max_locals: u16,
}

struct FlowState {
    assigned: LocalBitSet,
    reachable: bool,
    frame_locals: Option<FrameLocalsId>,
}

/// Whether lowering `expr` in value position can emit control-flow branches or
/// labels, based solely on AST structure and semantic folding facts.
fn expr_may_branch(expr: ExprId, exprs: &ExprArena, expr_facts: &ExprFacts) -> bool {
    if expr_facts.expr_constant(expr).is_some()
        || expr_facts.boolean_flow(expr).code_free().is_some()
    {
        return false;
    }
    match &exprs[expr] {
        ExprKind::Compare { .. } | ExprKind::Not(_) | ExprKind::Logical { .. } => true,
        ExprKind::Paren(inner)
        | ExprKind::Neg(inner)
        | ExprKind::BitNot(inner)
        | ExprKind::Cast { expr: inner, .. } => expr_may_branch(*inner, exprs, expr_facts),
        ExprKind::Binary { left, right, .. } => {
            expr_may_branch(*left, exprs, expr_facts) || expr_may_branch(*right, exprs, expr_facts)
        }
        ExprKind::Call { args, .. } => args
            .iter()
            .any(|arg| expr_may_branch(arg, exprs, expr_facts)),
        ExprKind::IntLit(_)
        | ExprKind::LongLit(_)
        | ExprKind::FloatLit(_)
        | ExprKind::DoubleLit(_)
        | ExprKind::BoolLit(_)
        | ExprKind::CharLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::Name(_)
        | ExprKind::Select { .. } => false,
    }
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
            stmt_frame_locals: FxHashMap::default(),
            scopes: vec![Scope {
                symbols: FxHashMap::default(),
                allocator_base: 0,
            }],
            assigned: LocalBitSet::default(),
            reachable: true,
            frame_locals: Vec::with_capacity(1),
            current_frame_locals: None,
            expr_facts,
            next_slot: 0,
            max_locals: 0,
        }
    }

    fn flow_state(&self) -> FlowState {
        FlowState {
            assigned: self.assigned.clone(),
            reachable: self.reachable,
            frame_locals: self.current_frame_locals,
        }
    }

    fn restore_flow(&mut self, flow: &FlowState) {
        self.assigned.clone_from(&flow.assigned);
        self.reachable = flow.reachable;
        self.current_frame_locals = flow.frame_locals;
    }

    fn restore_flow_owned(&mut self, flow: FlowState) {
        self.assigned = flow.assigned;
        self.reachable = flow.reachable;
        self.current_frame_locals = flow.frame_locals;
    }

    fn enter_scope(&mut self) {
        self.scopes.push(Scope {
            symbols: FxHashMap::default(),
            allocator_base: self.next_slot,
        });
    }

    fn exit_scope(&mut self) {
        let scope = self.scopes.pop().expect("scope stack underflow");
        assert!(!self.scopes.is_empty(), "cannot exit the method scope");
        let mut assignment_changed = false;
        for &id in scope.symbols.values() {
            assignment_changed |= self.assigned.remove(id);
        }
        self.next_slot = scope.allocator_base;
        if assignment_changed {
            self.current_frame_locals = None;
        }
    }

    fn declare(&mut self, name: &Name, ty: Type) -> CompileResult<LocalId> {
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
        self.locals.push(LocalInfo {
            name: name.text.clone(),
            declaration: name.span,
            ty,
            slot: self.next_slot,
        });
        self.scopes
            .last_mut()
            .expect("method scope is missing")
            .symbols
            .insert(name.text.clone(), id);
        self.record_resolution(name, id);
        self.next_slot = next;
        self.max_locals = self.max_locals.max(next);
        Ok(id)
    }

    fn resolve(&mut self, name: &Name) -> CompileResult<LocalId> {
        let id = self
            .scopes
            .iter()
            .rev()
            .find_map(|scope| scope.symbols.get(&name.text).copied())
            .ok_or_else(|| {
                Diagnostic::semantic(name.span, format!("undeclared local `{}`", name.text))
            })?;
        self.record_resolution(name, id);
        Ok(id)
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
    fn build_frame_locals(&self) -> Vec<FrameLocal> {
        let last_assigned_slot = self
            .assigned
            .iter()
            .map(|id| {
                let local = &self.locals[id.0];
                usize::from(local.slot) + usize::from(local.ty.width())
            })
            .max()
            .unwrap_or(0);
        let mut starts: Vec<Option<FrameLocal>> = vec![None; last_assigned_slot];
        for id in self.assigned.iter() {
            let local = &self.locals[id.0];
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
        if let Some(id) = self.current_frame_locals {
            return id;
        }
        self.frame_locals.push(self.build_frame_locals());
        let id = FrameLocalsId(self.frame_locals.len() - 1);
        self.current_frame_locals = Some(id);
        id
    }

    fn materialize_for_expr(&mut self, expr: ExprId, exprs: &ExprArena) -> Option<FrameLocalsId> {
        (self.reachable && expr_may_branch(expr, exprs, self.expr_facts))
            .then(|| self.materialize_frame_locals())
    }

    fn mark_assigned(&mut self, id: LocalId) {
        if self.assigned.insert(id) {
            self.current_frame_locals = None;
        }
    }

    fn read_local(&mut self, name: &Name) -> CompileResult<(LocalId, Type)> {
        let id = self.resolve(name)?;
        if self.reachable && !self.assigned.contains(id) {
            return Err(Diagnostic::semantic(
                name.span,
                format!("local `{}` might not have been initialized", name.text),
            ));
        }
        Ok((id, self.local_type(id)))
    }

    fn validate_stmt(
        &mut self,
        stmt: &Stmt,
        in_branch: bool,
        exprs: &ExprArena,
    ) -> CompileResult<()> {
        let (entry, exit, attribution) = match &stmt.kind {
            StmtKind::LocalDecl { ty, name, init } => {
                if in_branch {
                    return Err(Diagnostic::unsupported_semantic(
                        stmt.span,
                        "local declarations inside branches are unsupported",
                    ));
                }
                let target = ty.clone();
                let id = self.declare(name, target.clone())?;
                if let Some(init) = init {
                    let source = self.validate_expr(*init, stmt.span, exprs)?;
                    let conversion = self.require_assignable(&target, &source, *init, stmt.span)?;
                    let entry = self.materialize_for_expr(*init, exprs);
                    self.mark_assigned(id);
                    (entry, None, StmtAttribution::Assignment(conversion))
                } else {
                    (None, None, StmtAttribution::None)
                }
            }
            StmtKind::Assign { name, value } => {
                let id = self.resolve(name)?;
                let target = self.local_type(id);
                let source = self.validate_expr(*value, stmt.span, exprs)?;
                let conversion = self.require_assignable(&target, &source, *value, stmt.span)?;
                let entry = self.materialize_for_expr(*value, exprs);
                self.mark_assigned(id);
                (entry, None, StmtAttribution::Assignment(conversion))
            }
            StmtKind::CompoundAssign { name, op, value } => {
                let (id, target) = self.read_local(name)?;
                let source = self.validate_expr(*value, stmt.span, exprs)?;
                let facts = self.require_compound(*op, &target, &source, stmt.span)?;
                let entry = self.materialize_for_expr(*value, exprs);
                self.mark_assigned(id);
                (entry, None, StmtAttribution::Compound(facts))
            }
            StmtKind::Expr(expr) => {
                if !matches!(&exprs[*expr], ExprKind::Call { .. }) {
                    return Err(Diagnostic::semantic(
                        stmt.span,
                        "only a method invocation may be used as an expression statement",
                    ));
                }
                let ty = self.validate_expr(*expr, stmt.span, exprs)?;
                debug_assert!(
                    ty.is_void(),
                    "supported expression statement returns a value"
                );
                let entry = self.materialize_for_expr(*expr, exprs);
                (entry, None, StmtAttribution::None)
            }
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let ty = self.validate_expr(*cond, stmt.span, exprs)?;
                if !ty.is_boolean() {
                    return Err(Diagnostic::semantic(
                        stmt.span,
                        "if condition must be boolean",
                    ));
                }

                let outcomes = self.expr_facts.boolean_flow(*cond);
                let entry = (self.reachable && outcomes.code_free().is_none())
                    .then(|| self.materialize_frame_locals());
                let incoming = self.flow_state();
                self.reachable = incoming.reachable && outcomes.when_true();
                self.validate_branch(then_branch, exprs)?;
                let mut then_flow = self.flow_state();

                self.restore_flow(&incoming);
                self.reachable = incoming.reachable && outcomes.when_false();
                if let Some(else_branch) = else_branch {
                    self.validate_branch(else_branch, exprs)?;
                }

                match (then_flow.reachable, self.reachable) {
                    (true, false) => self.restore_flow_owned(then_flow),
                    (false, true) => {}
                    (false, false) => self.restore_flow_owned(incoming),
                    (true, true) => {
                        let else_assigned = std::mem::take(&mut self.assigned);
                        let else_frame_locals = self.current_frame_locals;
                        let merged_is_then = then_flow.assigned.is_subset_of(&else_assigned);
                        let merged_is_else = else_assigned.is_subset_of(&then_flow.assigned);
                        let (assigned, mut frame_locals) = match (merged_is_then, merged_is_else) {
                            (true, true) => (
                                then_flow.assigned,
                                then_flow.frame_locals.or(else_frame_locals),
                            ),
                            (true, false) => (then_flow.assigned, then_flow.frame_locals),
                            (false, true) => (else_assigned, else_frame_locals),
                            (false, false) => {
                                then_flow.assigned.intersect_with(&else_assigned);
                                (then_flow.assigned, None)
                            }
                        };
                        if frame_locals.is_none() && assigned == incoming.assigned {
                            frame_locals = incoming.frame_locals;
                        }
                        self.assigned = assigned;
                        self.current_frame_locals = frame_locals;
                    }
                }
                let exit = (self.reachable && outcomes == BooleanFlow::Dynamic)
                    .then(|| self.materialize_frame_locals());
                (entry, exit, StmtAttribution::None)
            }
        };
        let previous = self.stmt_frame_locals.insert(
            stmt.span,
            StmtFrameLocals {
                entry,
                exit,
                attribution,
            },
        );
        assert!(
            previous.is_none(),
            "duplicate statement span recorded at {:?}",
            stmt.span
        );
        Ok(())
    }

    fn validate_branch(&mut self, body: &BranchBody, exprs: &ExprArena) -> CompileResult<()> {
        if body.braced {
            self.enter_scope();
        }
        for stmt in &body.stmts {
            self.validate_stmt(stmt, true, exprs)?;
        }
        if body.braced {
            self.exit_scope();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{LocalBitSet, MethodAnalyzer};
    use crate::ast::{Name, PrimitiveType, Type};
    use crate::sema::{ExprFacts, FrameLocal, LocalId};
    use crate::span::Span;

    fn bitset(ids: &[usize]) -> LocalBitSet {
        let mut set = LocalBitSet::default();
        for &id in ids {
            set.insert(LocalId(id));
        }
        set
    }

    #[test]
    fn local_bitset_tracks_multi_word_trimming_subsets_and_buffer_reuse() {
        let mut set = LocalBitSet::default();
        assert!(!set.contains(LocalId(0)));
        assert!(!set.remove(LocalId(500)));

        // Insert out of order across word boundaries 0, 63, 64, 65, 127, 128, 500.
        let ordered = [0usize, 63, 64, 65, 127, 128, 500];
        for &id in ordered.iter().rev() {
            assert!(set.insert(LocalId(id)));
            assert!(!set.insert(LocalId(id)));
            assert!(set.contains(LocalId(id)));
        }
        assert!(!set.contains(LocalId(1)));
        assert!(!set.contains(LocalId(62)));
        assert!(!set.contains(LocalId(499)));
        assert!(!set.contains(LocalId(501)));
        let collected: Vec<usize> = set.iter().map(|id| id.0).collect();
        assert_eq!(collected, ordered);

        // Removing 500 from {0, 500} trims all 7 upper zero words (words 1..=7).
        let mut high = bitset(&[0, 500]);
        assert_eq!(high.words.len(), 8);
        assert!(!high.remove(LocalId(501)));
        assert!(high.remove(LocalId(500)));
        assert!(!high.remove(LocalId(500)));
        assert_eq!(high.words.len(), 1);
        assert_eq!(high, bitset(&[0]));
        assert!(!high.remove(LocalId(500)));

        // Intersecting {0, 500} with {0, 499} trims all 7 upper zero words.
        let mut trimmed = bitset(&[0, 500]);
        trimmed.intersect_with(&bitset(&[0, 499]));
        assert_eq!(trimmed.words.len(), 1);
        assert_eq!(trimmed, bitset(&[0]));

        // Removing one bit from a multi-bit upper word keeps sibling bits and word length intact.
        let mut keep_high = bitset(&[0, 500, 501]);
        assert!(keep_high.remove(LocalId(500)));
        assert!(!keep_high.contains(LocalId(500)));
        assert!(keep_high.contains(LocalId(501)));
        assert_eq!(keep_high.words.len(), 8);

        // Removing the sole high bit trims back to canonical Default.
        let mut single_high = bitset(&[64]);
        assert!(single_high.remove(LocalId(64)));
        assert!(single_high.words.is_empty());
        assert_eq!(single_high, LocalBitSet::default());

        // Subset checks across length guard and multi-word bit-loop comparisons.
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

        // Asymmetric-length and surviving-upper-word intersect_with checks.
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

        // Manual Clone::clone_from reuses dst's heap allocation when capacity fits.
        let mut dst = bitset(&[0, 500]);
        let src = bitset(&[0]);
        let ptr_before = dst.words.as_ptr();
        let cap_before = dst.words.capacity();
        assert!(cap_before >= 8);
        dst.clone_from(&src);
        assert_eq!(dst, src);
        assert_eq!(dst.words.as_ptr(), ptr_before);
        assert_eq!(dst.words.capacity(), cap_before);
    }

    #[test]
    fn exit_scope_invalidates_cached_frame_locals_only_when_assigned_locals_leave() {
        let mut expr_facts = ExprFacts::new(0);
        let mut analyzer = MethodAnalyzer::new(&mut expr_facts);
        let name = |text: &str, start: usize| Name {
            text: text.into(),
            span: Span::new(start, start + text.len()),
        };

        let args_id = analyzer
            .declare(&name("args", 0), Type::string_array())
            .unwrap();
        analyzer.assigned.insert(args_id);
        let entry_id = analyzer.materialize_frame_locals();

        // Exiting a scope with only an unassigned local keeps current_frame_locals cached.
        analyzer.enter_scope();
        let _ = analyzer
            .declare(&name("u", 5), PrimitiveType::Int.into())
            .unwrap();
        analyzer.exit_scope();
        assert_eq!(analyzer.current_frame_locals, Some(entry_id));

        // Exiting a scope with mixed assigned and unassigned locals clears every assigned bit and invalidates the cache.
        analyzer.enter_scope();
        let v1_id = analyzer
            .declare(&name("v1", 7), PrimitiveType::Int.into())
            .unwrap();
        let v2_id = analyzer
            .declare(&name("v2", 10), PrimitiveType::Int.into())
            .unwrap();
        let v3_id = analyzer
            .declare(&name("v3", 13), PrimitiveType::Int.into())
            .unwrap();
        let ordered: Vec<LocalId> = analyzer
            .scopes
            .last()
            .unwrap()
            .symbols
            .values()
            .copied()
            .collect();
        assert_eq!(ordered.len(), 3);
        let (&unassigned_id, assigned_ids) = ordered.split_last().unwrap();
        for &id in assigned_ids {
            analyzer.mark_assigned(id);
        }
        let with_inner = analyzer.materialize_frame_locals();
        let mut expected_with_inner = vec![FrameLocal::Object("[Ljava/lang/String;".into())];
        for id in [v1_id, v2_id, v3_id] {
            expected_with_inner.push(if id == unassigned_id {
                FrameLocal::Top
            } else {
                FrameLocal::Integer
            });
        }
        while matches!(expected_with_inner.last(), Some(FrameLocal::Top)) {
            expected_with_inner.pop();
        }
        assert_eq!(
            analyzer.frame_locals[with_inner.index()],
            expected_with_inner
        );
        analyzer.exit_scope();
        for id in [v1_id, v2_id, v3_id] {
            assert!(!analyzer.assigned.contains(id));
        }
        assert!(analyzer.current_frame_locals.is_none());
        let after_exit = analyzer.materialize_frame_locals();
        assert_eq!(
            analyzer.frame_locals[after_exit.index()],
            vec![FrameLocal::Object("[Ljava/lang/String;".into())]
        );
    }
}
