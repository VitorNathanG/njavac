//! Statements (JLS 25 §16.2).

use std::collections::BTreeMap;

use super::super::{Jump, ResolvedVar};
use super::variable_set::{VariableIndex, VariableSet};
use super::{Branches, Exits, FinalUse, State, Target, TryBlock, Walk};
use crate::ast::{
    CatchClause, ConstructorCallee, ExprId, ForInit, LocalDecl, Resource, StatementId, Stmt,
    StmtKind, SwitchForm, SwitchGroup, SwitchLabel, TryResource,
};
use crate::diagnostic::SemaResult;
use crate::span::Span;

impl Walk<'_, '_> {
    pub(super) fn visit_stmts(&mut self, stmts: &[Stmt]) -> SemaResult<()> {
        stmts.iter().try_for_each(|it| self.visit_stmt(it))
    }

    /// Visit the statements of a scope.
    pub(super) fn visit_block(&mut self, stmts: &[Stmt]) -> SemaResult<()> {
        let variable_count = self.variable_count;
        self.visit_stmts(stmts)?;
        self.leave_scope(variable_count);
        Ok(())
    }

    /// Visit a statement. The larger kinds are in functions that are not inlined, because the stack
    /// frame of this one repeats for nested statements.
    fn visit_stmt(&mut self, stmt: &Stmt) -> SemaResult<()> {
        match &stmt.kind {
            StmtKind::Empty => Ok(()),
            StmtKind::Block(stmts) => self.visit_block(stmts),
            StmtKind::LocalDecl(decl) => self.visit_local_decl(decl),
            StmtKind::LocalClass(position) => self.visit_class(*position),
            StmtKind::Expr(expr) => self.visit_expr(*expr),
            StmtKind::ConstructorCall {
                callee,
                qualifier,
                args,
                ..
            } => self.visit_constructor_call(*callee, *qualifier, args, stmt.span),
            StmtKind::Return { expr } => {
                record_exit(&mut self.try_blocks, &self.state.unassigned, 0);
                expr.map_or(Ok(()), |it| self.visit_expr(it))?;
                self.visit_return(stmt.span)
            }
            StmtKind::Throw { expr } => {
                self.visit_expr(*expr)?;
                record_exit(&mut self.try_blocks, &self.state.unassigned, 0);
                self.state = self.unreachable();
                Ok(())
            }
            StmtKind::Try { block, catches } => self.visit_try(block, catches),
            StmtKind::TryFinally { id, block, finally } => self.visit_finally(*id, block, finally),
            StmtKind::TryResource(statement) => self.visit_try_resource(statement),
            StmtKind::Synchronized(statement) => {
                self.visit_expr(statement.object)?;
                self.visit_block(&statement.block)
            }
            StmtKind::Assert { condition, message } => self.visit_assert(*condition, *message),
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => self.visit_if(*cond, then_branch, else_branch.as_deref()),
            StmtKind::Labeled { body, .. } => {
                self.targets.push(Target::default());
                self.visit_stmt(body)?;
                self.leave_target();
                Ok(())
            }
            StmtKind::Break { id, .. } | StmtKind::Continue { id, .. } => {
                self.visit_jump(*id);
                Ok(())
            }
            StmtKind::While { .. } | StmtKind::Do { .. } => self.visit_loop(stmt),
            StmtKind::For(statement) => {
                let variable_count = self.variable_count;
                match &statement.init {
                    ForInit::None => {}
                    ForInit::LocalDecl(decl) => self.visit_local_decl(decl)?,
                    ForInit::Exprs(exprs) => {
                        exprs.iter().try_for_each(|it| self.visit_expr(it.expr))?;
                    }
                }
                self.visit_loop(stmt)?;
                self.leave_scope(variable_count);
                Ok(())
            }
            StmtKind::EnhancedFor(statement) => {
                self.visit_expr(statement.array)?;
                let variable_count = self.variable_count;
                let variable = self.declare_local(statement.id);
                self.initialize(variable);
                self.visit_loop(stmt)?;
                self.leave_scope(variable_count);
                Ok(())
            }
            StmtKind::Switch {
                selector,
                form,
                groups,
            } => self.visit_switch(*selector, *form, groups),
        }
    }

    #[inline(never)]
    fn visit_local_decl(&mut self, decl: &LocalDecl) -> SemaResult<()> {
        for declarator in &decl.declarators {
            let local = self.declare_local(declarator.id);
            if let Some(init) = declarator.init {
                self.visit_init(init)?;
                self.initialize(local);
            }
        }
        Ok(())
    }

    /// Visit `this(args)` or `super(args)`.
    #[inline(never)]
    fn visit_constructor_call(
        &mut self,
        callee: ConstructorCallee,
        qualifier: Option<ExprId>,
        args: &[ExprId],
        span: Span,
    ) -> SemaResult<()> {
        let before = self.state.unassigned.clone();
        for &expr in qualifier.iter().chain(args) {
            self.visit_expr(expr)?;
        }
        match callee {
            ConstructorCallee::This => self.follow_alternate_call(span),
            ConstructorCallee::Super => {
                let mut fields = (0..self.fields.len()).map(VariableIndex);
                self.assigns_in_arguments =
                    fields.any(|it| before.contains(it) && !self.state.unassigned.contains(it));
                self.follow_super_call();
                Ok(())
            }
        }
    }

    /// Leave the body with a `return` at `span`, or the innermost block with a `finally` clause,
    /// which can still assign fields.
    #[inline(never)]
    fn visit_return(&mut self, span: Span) -> SemaResult<()> {
        let mut fields = (0..self.fields.len()).map(VariableIndex);
        if fields.any(|it| !self.state.assigned.contains(it))
            && let Some((_, exits)) = innermost_finally(&mut self.try_blocks)
        {
            exits.returns.push((span, self.state.clone()));
        } else {
            self.require_fields_assigned(Some(span))?;
        }
        self.state = self.unreachable();
        Ok(())
    }

    #[inline(never)]
    fn visit_if(
        &mut self,
        condition: ExprId,
        then_branch: &Stmt,
        else_branch: Option<&Stmt>,
    ) -> SemaResult<()> {
        let Branches {
            when_true,
            when_false,
        } = self.visit_condition(condition)?;
        self.state = when_true;
        self.visit_stmt(then_branch)?;
        let after_then = std::mem::replace(&mut self.state, when_false);
        else_branch.map_or(Ok(()), |it| self.visit_stmt(it))?;
        self.state.join(&after_then);
        Ok(())
    }

    #[inline(never)]
    fn visit_assert(&mut self, condition: ExprId, message: Option<ExprId>) -> SemaResult<()> {
        let before = self.state.clone();
        let Branches {
            when_true,
            when_false,
        } = self.visit_condition(condition)?;
        if let Some(message) = message {
            self.state = when_false;
            self.visit_expr(message)?;
        }
        // The statement does not complete after the message, and a disabled one evaluates
        // nothing (JLS 25 §16.2.8).
        self.state = before.joined(Some(&when_true));
        record_exit(&mut self.try_blocks, &self.state.unassigned, 0);
        Ok(())
    }

    /// Visit a `break` or `continue` statement.
    #[inline(never)]
    fn visit_jump(&mut self, statement: StatementId) {
        let jump = self.program.facts.statements.jumps[&statement];
        record_exit(
            &mut self.try_blocks,
            &self.state.unassigned,
            jump.target + 1,
        );
        let after = self.unreachable();
        let state = std::mem::replace(&mut self.state, after);
        self.jump(jump, state);
    }

    /// Bring a jump with `state` to its target, or to the end of the innermost block with a
    /// `finally` clause that it leaves.
    fn jump(&mut self, jump: Jump, state: State) {
        match innermost_finally(&mut self.try_blocks) {
            Some((target_count, exits)) if jump.target < target_count => {
                let known = exits.jumps.get(&jump);
                exits.jumps.insert(jump, state.joined(known));
            }
            _ => self.targets[jump.target].add(jump.is_continue, state),
        }
    }

    /// End the innermost statement that is the target of jumps, and continue after it.
    fn leave_target(&mut self) {
        let target = self.targets.pop().expect("the statement was entered");
        if let Some(state) = target.after_breaks {
            self.state.join(&state);
        }
    }

    /// Visit a loop from its condition or body on. A variable is definitely unassigned there if
    /// it is before the loop, and also where the loop repeats if it is at the start (JLS 25
    /// §16.2.10, §16.2.11, §16.2.12). The first visit supposes that it is. If the loop assigns
    /// variables again, another visit follows without them. What it assigns is kept, so that the
    /// visits of a loop around it do not each start again with the supposition.
    #[inline(never)]
    fn visit_loop(&mut self, stmt: &Stmt) -> SemaResult<()> {
        let mut before = self.state.clone();
        let repeated = match self.repeated.get(&stmt.span) {
            Some(known) => known.clone(),
            None => {
                let mut repeated = before.unassigned.clone();
                repeated.remove_all(&self.visit_iteration(stmt)?);
                self.repeated.insert(stmt.span, repeated.clone());
                if repeated.is_empty() {
                    return Ok(());
                }
                repeated
            }
        };
        before.unassigned.remove_all(&repeated);
        self.state = before;
        let is_repeat = std::mem::replace(&mut self.is_repeat, true);
        self.visit_iteration(stmt)?;
        self.is_repeat = is_repeat;
        Ok(())
    }

    /// Visit the condition, the body and the update of a loop, and continue after the loop. Return
    /// the variables that are unassigned where the loop repeats.
    #[inline(never)]
    fn visit_iteration(&mut self, stmt: &Stmt) -> SemaResult<VariableSet> {
        self.targets.push(Target::default());
        let (repeats, exit) = match &stmt.kind {
            StmtKind::While { cond, body, .. } => {
                let branches = self.visit_condition(*cond)?;
                self.state = branches.when_true;
                self.visit_loop_body(body)?;
                (std::mem::take(&mut self.state), branches.when_false)
            }
            StmtKind::Do { cond, body, .. } => {
                self.visit_loop_body(body)?;
                let branches = self.visit_condition(*cond)?;
                (branches.when_true, branches.when_false)
            }
            StmtKind::For(statement) => {
                let exit = match &statement.cond {
                    Some(condition) => {
                        let branches = self.visit_condition(condition.expr)?;
                        self.state = branches.when_true;
                        branches.when_false
                    }
                    None => self.unreachable(),
                };
                self.visit_loop_body(&statement.body)?;
                for update in &statement.update {
                    self.visit_expr(update.expr)?;
                }
                (std::mem::take(&mut self.state), exit)
            }
            StmtKind::EnhancedFor(statement) => {
                // Only the array decides whether the loop goes on.
                let exit = self.state.clone();
                self.visit_loop_body(&statement.body)?;
                (std::mem::take(&mut self.state), exit)
            }
            _ => unreachable!("the statement is a loop"),
        };
        self.state = exit;
        self.leave_target();
        Ok(repeats.unassigned)
    }

    /// Visit the body of the innermost loop, up to where a `continue` leads.
    fn visit_loop_body(&mut self, body: &Stmt) -> SemaResult<()> {
        self.visit_stmt(body)?;
        let target = self.targets.last_mut().expect("the loop was entered");
        if let Some(state) = target.after_continues.take() {
            self.state.join(&state);
        }
        Ok(())
    }

    #[inline(never)]
    fn visit_switch(
        &mut self,
        selector: ExprId,
        form: SwitchForm,
        groups: &[SwitchGroup],
    ) -> SemaResult<()> {
        self.visit_expr(selector)?;
        let after_selector = self.state.clone();
        let variable_count = self.variable_count;
        self.targets.push(Target::default());
        // The state after the block: for groups after the last one, and for rules after all of
        // them.
        let mut exit = match form {
            SwitchForm::Groups => after_selector.clone(),
            SwitchForm::Rules => self.unreachable(),
        };
        for group in groups {
            // The variables of the groups before are in scope.
            let mut before = after_selector.clone();
            for index in variable_count..self.variable_count {
                before.unassigned.insert(VariableIndex(index));
            }
            self.state = before;
            for label in &group.labels {
                if let SwitchLabel::Case(constant) = label {
                    self.visit_expr(*constant)?;
                }
            }
            if form == SwitchForm::Groups {
                self.state.join(&exit);
            }
            self.visit_stmts(&group.stmts)?;
            exit = match form {
                SwitchForm::Groups => self.state.clone(),
                SwitchForm::Rules => exit.joined(Some(&self.state)),
            };
        }
        self.state = exit;
        self.leave_scope(variable_count);
        if self
            .program
            .facts
            .statements
            .switch_plan(selector)
            .default_group
            .is_none()
        {
            self.state.join(&after_selector);
        }
        self.leave_target();
        Ok(())
    }

    #[inline(never)]
    fn visit_try(&mut self, block: &[Stmt], catches: &[CatchClause]) -> SemaResult<()> {
        let (before_clause, _) = self.visit_try_block(block, None)?;
        for clause in catches {
            let after = std::mem::replace(&mut self.state, before_clause.clone());
            let variable_count = self.variable_count;
            let parameter = self.declare_local(clause.id);
            self.initialize(parameter);
            self.visit_block(&clause.block)?;
            self.leave_scope(variable_count);
            self.state.join(&after);
        }
        Ok(())
    }

    /// Visit a `try` statement with a `finally` clause.
    #[inline(never)]
    fn visit_finally(
        &mut self,
        statement: StatementId,
        block: &[Stmt],
        finally: &[Stmt],
    ) -> SemaResult<()> {
        let exits = Exits {
            jumps: BTreeMap::new(),
            returns: Vec::new(),
        };
        let (before_finally, exits) = self.visit_try_block(block, Some(exits))?;
        let after_block = std::mem::replace(&mut self.state, before_finally);
        self.visit_block(finally)?;
        if self
            .program
            .facts
            .statements
            .abrupt_finally
            .contains(&statement)
        {
            return Ok(());
        }

        let exits = exits.expect("the block has a `finally` clause");
        let after_finally = std::mem::take(&mut self.state);
        for (jump, state) in exits.jumps {
            self.jump(jump, state.followed_by(&after_finally));
        }
        for (span, state) in exits.returns {
            self.state = state.followed_by(&after_finally);
            self.visit_return(span)?;
        }
        self.state = after_block.followed_by(&after_finally);
        Ok(())
    }

    /// Visit the block of a `try` statement. Return the state before each clause, and the ways out
    /// of the block if it has a `finally` clause.
    #[inline(never)]
    fn visit_try_block(
        &mut self,
        block: &[Stmt],
        finally: Option<Exits>,
    ) -> SemaResult<(State, Option<Exits>)> {
        let mut before_clause = self.state.clone();
        self.try_blocks.push(TryBlock {
            target_count: self.targets.len(),
            unassigned: before_clause.unassigned,
            finally,
        });
        self.visit_block(block)?;
        let block = self.try_blocks.pop().expect("the block was entered");
        before_clause.unassigned = block.unassigned;
        before_clause
            .unassigned
            .intersect_with(&self.state.unassigned);
        Ok((before_clause, block.finally))
    }

    /// Closing the resource assigns nothing, so each way out of the block keeps its state. An
    /// exception that leaves the block is thrown again after that (JLS 25 §14.20.3.1).
    #[inline(never)]
    fn visit_try_resource(&mut self, statement: &TryResource) -> SemaResult<()> {
        let variable_count = self.variable_count;
        match &statement.resource {
            Resource::Declaration(decl) => self.visit_local_decl(decl)?,
            Resource::Variable(expr) => {
                self.visit_expr(*expr)?;
                if let Some(ResolvedVar::Local(local)) = self.program.facts.denoted_variable(*expr)
                    && self.declares(local)
                {
                    let span = self.program.exprs.span(*expr);
                    self.final_uses.push((local, span, FinalUse::Resource));
                }
            }
        }
        let (before_throw, _) = self.visit_try_block(&statement.block, None)?;
        record_exit(&mut self.try_blocks, &before_throw.unassigned, 0);
        self.leave_scope(variable_count);
        Ok(())
    }
}

/// The number of targets around the innermost block with a `finally` clause, and the ways out of
/// the block.
fn innermost_finally(try_blocks: &mut [TryBlock]) -> Option<(usize, &mut Exits)> {
    let mut blocks = try_blocks.iter_mut().rev();
    blocks.find_map(|it| Some((it.target_count, it.finally.as_mut()?)))
}

/// Record that only the variables in `unassigned` are unassigned where control can leave the
/// blocks with at least `target_count` targets around them, which are all of them for zero (JLS 25
/// §16.2.15).
fn record_exit(try_blocks: &mut [TryBlock], unassigned: &VariableSet, target_count: usize) {
    let blocks = try_blocks.iter_mut().rev();
    for block in blocks.take_while(|it| it.target_count >= target_count) {
        block.unassigned.intersect_with(unassigned);
    }
}
