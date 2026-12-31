//! Expressions (JLS 25 §16.1).

use super::super::constants::PrimitiveConstant;
use super::super::{DeclaredField, ResolvedVar, SelectedField};
use super::{Branches, Step, Variable, Walk};
use crate::ast::{ExprId, ExprKind, LogOp, NewArrayKind, UnaryOp, VarInit};
use crate::diagnostic::SemaResult;
use crate::span::Span;

impl Walk<'_, '_> {
    pub(super) fn visit_init(&mut self, init: VarInit) -> SemaResult<()> {
        self.visit(init_step(init))
    }

    pub(super) fn visit_expr(&mut self, expr: ExprId) -> SemaResult<()> {
        self.visit(Step::Visit(expr))
    }

    /// Visit each expression in the order of evaluation. Only conditions, `?:` and the
    /// bodies of anonymous classes add to the native stack.
    fn visit(&mut self, first: Step) -> SemaResult<()> {
        let done = self.steps.len();
        self.steps.push(first);
        while self.steps.len() > done {
            match self.steps.pop().expect("a step is left") {
                Step::Visit(expr) => self.enter(expr)?,
                Step::Elements(id) => {
                    let elements = &self.program.array_inits[id].elements;
                    self.steps
                        .extend(elements.iter().rev().map(|&it| init_step(it)));
                }
                Step::Assign(target) => {
                    if let Some(variable) = self.variable(target) {
                        self.assign(variable, self.program.exprs.span(target))?;
                    }
                }
                Step::Class(position) => self.visit_class(position)?,
            }
        }
        Ok(())
    }

    /// Visit `expr`, and push its operands in reverse order, because the last step runs first.
    fn enter(&mut self, expr: ExprId) -> SemaResult<()> {
        let exprs = self.program.exprs;
        match &exprs[expr] {
            ExprKind::IntLit(_)
            | ExprKind::LongLit(_)
            | ExprKind::FloatLit(_)
            | ExprKind::DoubleLit(_)
            | ExprKind::BoolLit(_)
            | ExprKind::NullLit
            | ExprKind::CharLit(_)
            | ExprKind::StringLit(_)
            | ExprKind::ClassLiteral(_)
            | ExprKind::This(_)
            | ExprKind::Super(_) => {}
            ExprKind::Name(name) => self.read(expr, name.span)?,
            ExprKind::Select { qualifier, name } => {
                self.read(expr, name.span)?;
                self.steps.push(Step::Visit(*qualifier));
            }
            ExprKind::Index { array, index } => {
                self.steps
                    .extend([Step::Visit(*index), Step::Visit(*array)]);
            }
            ExprKind::NewObject(new_object) => {
                self.steps.extend(new_object.body.map(Step::Class));
                self.leave_all(&new_object.args);
                self.steps.extend(new_object.qualifier.map(Step::Visit));
            }
            ExprKind::NewArray(new_array) => match &new_array.kind {
                NewArrayKind::Dims { dim_exprs, .. } => self.leave_all(dim_exprs),
                NewArrayKind::Init { init, .. } => self.steps.push(Step::Elements(*init)),
            },
            ExprKind::Unary { expr: inner, .. }
            | ExprKind::Paren(inner)
            | ExprKind::Cast { expr: inner, .. }
            | ExprKind::ReferenceCast { expr: inner, .. }
            | ExprKind::InstanceOf { expr: inner, .. } => self.steps.push(Step::Visit(*inner)),
            ExprKind::Binary { left, right, .. } | ExprKind::Compare { left, right, .. } => {
                self.steps.extend([Step::Visit(*right), Step::Visit(*left)]);
            }
            ExprKind::Logical { .. } => self.state = self.visit_condition(expr)?.joined(),
            ExprKind::Conditional { .. } if self.is_boolean(expr) => {
                self.state = self.visit_condition(expr)?.joined();
            }
            &ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } => {
                let Branches {
                    when_true,
                    when_false,
                } = self.visit_condition(cond)?;
                self.state = when_true;
                self.visit_expr(then_expr)?;
                let after_then = std::mem::replace(&mut self.state, when_false);
                self.visit_expr(else_expr)?;
                self.state.join(&after_then);
            }
            ExprKind::Assign { target, value } => {
                self.leave_assignment(*target, Some(*value));
            }
            ExprKind::CompoundAssign { target, value, .. } => {
                self.read_target(*target)?;
                self.leave_assignment(*target, Some(*value));
            }
            ExprKind::Update { target, .. } => {
                self.read_target(*target)?;
                self.leave_assignment(*target, None);
            }
            ExprKind::Call { target, args } => {
                self.leave_all(args);
                if let ExprKind::Select { qualifier, .. } = exprs[*target] {
                    self.steps.push(Step::Visit(qualifier));
                }
            }
        }
        Ok(())
    }

    fn leave_all(&mut self, exprs: &[ExprId]) {
        self.steps
            .extend(exprs.iter().rev().map(|&it| Step::Visit(it)));
    }

    /// Leave the operands of `target`, the value, and the assignment as steps.
    fn leave_assignment(&mut self, target: ExprId, value: Option<ExprId>) {
        let target = self.program.exprs.unwrap_parens(target);
        self.steps.push(Step::Assign(target));
        self.steps.extend(value.map(Step::Visit));
        match self.program.exprs[target] {
            ExprKind::Index { array, index } => {
                self.steps.extend([Step::Visit(index), Step::Visit(array)]);
            }
            ExprKind::Select { qualifier, .. } => self.steps.push(Step::Visit(qualifier)),
            _ => {}
        }
    }

    /// The variable that `expr` denotes, if the walk follows it: a local, or a blank `final` field
    /// that the body can assign, with a simple name or `this`.
    pub(super) fn variable(&self, expr: ExprId) -> Option<Variable> {
        match self.program.facts.variable(expr)? {
            ResolvedVar::Local(local) if self.declares(local) => Some(Variable::Local(local)),
            ResolvedVar::Field(SelectedField {
                field: DeclaredField::Source(field),
                ..
            }) if !self.is_qualified(expr) && self.fields.binary_search(&field).is_ok() => {
                Some(Variable::BlankField(field))
            }
            _ => None,
        }
    }

    /// Whether anything but `this` qualifies the field `expr`.
    fn is_qualified(&self, expr: ExprId) -> bool {
        let exprs = self.program.exprs;
        matches!(exprs[expr], ExprKind::Select { qualifier, .. } if !exprs.is_this(qualifier))
    }

    fn read(&self, expr: ExprId, span: Span) -> SemaResult<()> {
        if let Some(ResolvedVar::Local(local)) = self.program.facts.variable(expr)
            && !self.declares(local)
        {
            return self.read_outer(local, span);
        }
        match self.variable(expr) {
            Some(variable) => self.require_assigned(variable, span),
            None => Ok(()),
        }
    }

    /// Read the variable `target` of an assignment before its value is evaluated.
    fn read_target(&self, target: ExprId) -> SemaResult<()> {
        let exprs = self.program.exprs;
        let target = exprs.unwrap_parens(target);
        self.read(target, exprs.span(target))
    }

    fn is_boolean(&self, expr: ExprId) -> bool {
        let ty = self.program.facts.types[expr.index()];
        ty.is_some_and(|it| it.is_boolean())
    }

    /// Visit a condition. One of the type `Boolean` has the same state for both values.
    pub(super) fn visit_condition(&mut self, expr: ExprId) -> SemaResult<Branches> {
        let exprs = self.program.exprs;
        let expr = exprs.unwrap_parens(expr);
        let constant = match self.program.facts.expr_primitive_constant(expr) {
            Some(PrimitiveConstant::Boolean(value)) => Some((value, self.state.clone())),
            _ => None,
        };
        let branches = match exprs[expr] {
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr: inner,
            } => {
                let inner = self.visit_condition(inner)?;
                Branches {
                    when_true: inner.when_false,
                    when_false: inner.when_true,
                }
            }
            ExprKind::Logical { op, left, right } => self.visit_logical(op, left, right)?,
            ExprKind::Conditional {
                cond,
                then_expr,
                else_expr,
            } if self.is_boolean(expr) => self.visit_choice(cond, then_expr, else_expr)?,
            _ => {
                self.visit_expr(expr)?;
                Branches {
                    when_true: self.state.clone(),
                    when_false: std::mem::take(&mut self.state),
                }
            }
        };
        // A constant expression assigns nothing.
        Ok(match constant {
            Some((true, state)) => Branches {
                when_true: state,
                when_false: self.unreachable(),
            },
            Some((false, state)) => Branches {
                when_true: self.unreachable(),
                when_false: state,
            },
            None => branches,
        })
    }

    fn visit_logical(&mut self, op: LogOp, left: ExprId, right: ExprId) -> SemaResult<Branches> {
        let Branches {
            when_true,
            when_false,
        } = self.visit_condition(left)?;
        let (before_right, decided) = match op {
            LogOp::And => (when_true, when_false),
            LogOp::Or => (when_false, when_true),
        };
        self.state = before_right;
        let mut branches = self.visit_condition(right)?;
        match op {
            LogOp::And => branches.when_false.join(&decided),
            LogOp::Or => branches.when_true.join(&decided),
        }
        Ok(branches)
    }

    /// Visit a conditional expression of the type `boolean`.
    fn visit_choice(
        &mut self,
        condition: ExprId,
        then_expr: ExprId,
        else_expr: ExprId,
    ) -> SemaResult<Branches> {
        let Branches {
            when_true,
            when_false,
        } = self.visit_condition(condition)?;
        self.state = when_true;
        let after_then = self.visit_condition(then_expr)?;
        self.state = when_false;
        let mut branches = self.visit_condition(else_expr)?;
        branches.when_true.join(&after_then.when_true);
        branches.when_false.join(&after_then.when_false);
        Ok(branches)
    }
}

fn init_step(init: VarInit) -> Step {
    match init {
        VarInit::Expr(expr) => Step::Visit(expr),
        VarInit::ArrayInit(id) => Step::Elements(id),
    }
}
