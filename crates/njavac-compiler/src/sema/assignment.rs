//! Definite assignment (JLS 25 §16) and effectively final variables (§4.12.4).
//!
//! A walk over each analyzed body, in the order of evaluation. It only finds errors: no type,
//! constant or call depends on it.

mod expressions;
mod statements;
mod variable_set;

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::member::Members;
use super::{ExprFacts, FieldId, FieldInfo, Finality, Jump, LocalId, MethodInfo};
use crate::ast::{
    ArrayInitArena, ArrayInitId, Class, ClassMember, ConstructorDecl, ExprArena, ExprId,
    LocalDeclId, MethodBody, MethodDecl,
};
use crate::diagnostic::{Diagnostic, SemaResult};
use crate::fxhash::FxHashMap;
use crate::source_type::ClassId;
use crate::span::Span;
use variable_set::{VariableIndex, VariableSet};

/// An analyzed program.
#[derive(Clone, Copy)]
pub(super) struct AnalyzedProgram<'a> {
    pub(super) declarations: &'a [Class],
    pub(super) exprs: &'a ExprArena,
    pub(super) array_inits: &'a ArrayInitArena,
    pub(super) members: Members<'a>,
    pub(super) facts: &'a ExprFacts,
}

/// The errors of two kinds that come first in the source. They are only returned if a top-level
/// class has no other error.
#[must_use]
#[derive(Default)]
pub(super) struct LateErrors {
    /// A use that requires a `final` or effectively final variable.
    not_final: Option<Diagnostic>,
    unsupported: Option<Diagnostic>,
}

impl LateErrors {
    fn add(&mut self, other: Self) {
        let first = |a: Option<Diagnostic>, b: Option<Diagnostic>| {
            a.into_iter().chain(b).min_by_key(|it| it.span.start)
        };
        self.not_final = first(self.not_final.take(), other.not_final);
        self.unsupported = first(self.unsupported.take(), other.unsupported);
    }

    pub(super) fn into_result(self) -> SemaResult<()> {
        match self.not_final.or(self.unsupported) {
            Some(error) => Err(error.into()),
            None => Ok(()),
        }
    }
}

impl<'a> AnalyzedProgram<'a> {
    /// Check the bodies of `class`, which is no member class, and of the classes inside it.
    pub(super) fn check_assignments(self, class: ClassId) -> SemaResult<LateErrors> {
        self.check_class(class, None)
    }

    /// Check the bodies of `class` and of its member classes. `around` is the code that declares
    /// it, if it is a local or anonymous class.
    fn check_class(self, class: ClassId, around: Option<&Around<'_>>) -> SemaResult<LateErrors> {
        let mut late = LateErrors::default();
        for class in self.members.classes.with_member_classes(class) {
            late.add(self.check_bodies(class, around)?);
        }
        Ok(late)
    }

    fn check_bodies(self, class: ClassId, around: Option<&Around<'_>>) -> SemaResult<LateErrors> {
        let mut late = LateErrors::default();
        let declaration = &self.declarations[class.index()];
        let bodies = self.facts.class_bodies[class.index()].as_ref();
        let bodies = bodies.expect("the class is analyzed");
        if let Some(body) = &bodies.clinit {
            let mut walk = Walk::new(self, body, self.blank_fields(class, true), around);
            walk.visit_initializers(declaration, class, true)?;
            walk.require_fields_assigned(None)?;
            late.add(walk.finish());
        }
        let fields = self.blank_fields(class, false);
        let (initialized, late_init) = self.check_instance_init(
            declaration,
            class,
            &bodies.instance_init,
            fields.clone(),
            around,
        )?;
        late.add(late_init);

        let mut constructors = bodies.constructors.iter().map(|it| it.body());
        let mut methods = bodies.methods.iter();
        for member in &declaration.members {
            match member {
                ClassMember::Constructor(constructor) => {
                    let body = constructors.next().expect("each constructor is analyzed");
                    let walk = Walk::constructor(self, body, &initialized, fields.clone(), around);
                    late.add(walk.check_constructor(constructor)?);
                }
                ClassMember::Method(method) => {
                    let body = methods.next().expect("each method is analyzed");
                    let walk = Walk::new(self, body, Vec::new(), around);
                    late.add(walk.check_method(method)?);
                }
                ClassMember::Field(_)
                | ClassMember::StaticInit(_)
                | ClassMember::InstanceInit(_) => {}
            }
        }
        if let Some(implicit) = constructors.next() {
            let mut walk = Walk::constructor(self, implicit, &initialized, fields, around);
            walk.follow_super_call();
            walk.require_fields_assigned(None)?;
        }
        Ok(late)
    }

    /// Return the state after the instance initializers.
    fn check_instance_init(
        self,
        declaration: &'a Class,
        class: ClassId,
        init: &'a MethodInfo,
        fields: Vec<FieldId>,
        around: Option<&Around<'_>>,
    ) -> SemaResult<(State, LateErrors)> {
        let mut walk = Walk::new(self, init, fields, around);
        walk.visit_initializers(declaration, class, false)?;
        let state = walk.state.clone();
        Ok((state, walk.finish()))
    }

    fn own_fields(self, class: ClassId) -> impl Iterator<Item = &'a FieldInfo> + use<'a> {
        let members = self.members;
        members.fields.at(members.of(class).fields.clone())
    }

    /// The static or the instance blank `final` fields of `class`, in the order of their
    /// declarations.
    fn blank_fields(self, class: ClassId, is_static: bool) -> Vec<FieldId> {
        self.own_fields(class)
            .filter(|it| it.finality == Finality::BlankFinal && it.is_static == is_static)
            .map(|it| it.id)
            .collect()
    }
}

/// The variables that are definitely assigned and those that are definitely unassigned.
#[derive(Clone, Default)]
struct State {
    assigned: VariableSet,
    unassigned: VariableSet,
}

impl State {
    /// Keep what holds in both states, because the code continues from either.
    fn join(&mut self, other: &Self) {
        self.assigned.intersect_with(&other.assigned);
        self.unassigned.intersect_with(&other.unassigned);
    }

    fn joined(mut self, other: Option<&Self>) -> Self {
        if let Some(other) = other {
            self.join(other);
        }
        self
    }

    /// The state after a `finally` block that runs from this state. `after` is the state after
    /// the block if it runs from the start of the statement.
    fn followed_by(mut self, after: &Self) -> Self {
        self.assigned.insert_all(&after.assigned);
        self.unassigned.intersect_with(&after.unassigned);
        self
    }
}

/// The states after a condition.
struct Branches {
    when_true: State,
    when_false: State,
}

impl Branches {
    /// The state after the condition, whatever its value is.
    fn joined(self) -> State {
        self.when_true.joined(Some(&self.when_false))
    }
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

/// What requires that a local is `final` or effectively final.
#[derive(Clone, Copy)]
enum FinalUse {
    Resource,
    Class,
}

/// A variable whose assignments the walk follows.
#[derive(Clone, Copy)]
enum Variable {
    Local(LocalId),
    BlankField(FieldId),
}

/// The jumps that reach a statement which is the target of jumps.
#[derive(Default)]
struct Target {
    after_breaks: Option<State>,
    after_continues: Option<State>,
}

impl Target {
    fn add(&mut self, is_continue: bool, state: State) {
        let known = if is_continue {
            &mut self.after_continues
        } else {
            &mut self.after_breaks
        };
        *known = Some(state.joined(known.as_ref()));
    }
}

/// The block of a `try` statement.
struct TryBlock {
    /// The number of targets around the statement.
    target_count: usize,
    /// The variables that are unassigned wherever the visited part of the block can be left.
    unassigned: VariableSet,
    /// Absent if `catch` clauses follow the block.
    finally: Option<Exits>,
}

/// The ways out of a block with a `finally` clause.
struct Exits {
    /// The state before the jumps to each target.
    jumps: BTreeMap<Jump, State>,
    /// The `return` statements before which not every blank `final` field is assigned.
    returns: Vec<(Span, State)>,
}

/// The code that declares a local or anonymous class.
struct Around<'a> {
    body: &'a MethodInfo,
    /// The index of each local of `body` in `assigned`.
    indexes: &'a [VariableIndex],
    /// The variables that are definitely assigned before the class.
    assigned: &'a VariableSet,
    /// The locals of `body` that the class uses.
    uses: RefCell<Vec<(LocalId, Span)>>,
    around: Option<&'a Around<'a>>,
}

/// What the walk of an expression still has to do.
enum Step {
    Visit(ExprId),
    /// The elements of an array initializer.
    Elements(ArrayInitId),
    /// The operands of this target are evaluated, and so is the value.
    Assign(ExprId),
    /// The body of the anonymous class at this position of the program.
    Class(usize),
}

struct Walk<'a, 'r> {
    program: AnalyzedProgram<'a>,
    body: &'a MethodInfo,
    around: Option<&'r Around<'r>>,
    /// The state after the instance initializers, for a constructor.
    initialized: Option<&'r State>,
    /// The blank `final` fields that the body can assign. They have the first indexes.
    fields: Vec<FieldId>,
    /// The index of each local of the body, which is valid in its scope.
    indexes: Vec<VariableIndex>,
    /// The number of fields and of locals in scope.
    variable_count: usize,
    assignments: Vec<Assignments>,
    final_uses: Vec<(LocalId, Span, FinalUse)>,
    /// Those of the classes that the body declares.
    late: LateErrors,
    /// The statements around the current position that can be the target of jumps.
    targets: Vec<Target>,
    try_blocks: Vec<TryBlock>,
    /// The variables that each loop visited so far can assign before it repeats, among those that
    /// were unassigned before it.
    repeated: FxHashMap<Span, VariableSet>,
    /// Whether the code was visited before, as if no loop around it assigned a variable again.
    is_repeat: bool,
    steps: Vec<Step>,
    state: State,
    /// Whether the arguments of the superclass constructor call assign a blank `final` field.
    assigns_in_arguments: bool,
}

impl<'a, 'r> Walk<'a, 'r> {
    fn new(
        program: AnalyzedProgram<'a>,
        body: &'a MethodInfo,
        fields: Vec<FieldId>,
        around: Option<&'r Around<'r>>,
    ) -> Self {
        let unassigned = VariableSet::first(fields.len());
        Self {
            program,
            body,
            around,
            initialized: None,
            variable_count: fields.len(),
            fields,
            indexes: vec![VariableIndex::default(); body.locals.len()],
            assignments: vec![Assignments::WhereUnassigned; body.locals.len()],
            final_uses: Vec::new(),
            late: LateErrors::default(),
            targets: Vec::new(),
            try_blocks: Vec::new(),
            repeated: FxHashMap::default(),
            is_repeat: false,
            steps: Vec::new(),
            state: State {
                assigned: VariableSet::default(),
                unassigned,
            },
            assigns_in_arguments: false,
        }
    }

    /// The walk of a constructor. `initialized` is the state after the instance initializers.
    fn constructor(
        program: AnalyzedProgram<'a>,
        body: &'a MethodInfo,
        initialized: &'r State,
        fields: Vec<FieldId>,
        around: Option<&'r Around<'r>>,
    ) -> Self {
        Self {
            initialized: Some(initialized),
            ..Self::new(program, body, fields, around)
        }
    }

    fn check_method(mut self, method: &'a MethodDecl) -> SemaResult<LateErrors> {
        let MethodBody::Block { stmts, .. } = &method.body else {
            return Ok(LateErrors::default());
        };
        self.declare_parameters(method.params.len());
        self.visit_stmts(stmts)?;
        Ok(self.finish())
    }

    fn check_constructor(mut self, constructor: &'a ConstructorDecl) -> SemaResult<LateErrors> {
        self.declare_parameters(constructor.params.len());
        if constructor.call.is_none() {
            self.follow_super_call();
        }
        self.visit_stmts(&constructor.body)?;
        self.require_fields_assigned(Some(constructor.name_span))?;
        let assigns_in_arguments = self.assigns_in_arguments;
        let mut late = self.finish();
        let unsupported = match constructor.call {
            Some(1..) => "constructor call after another statement is unsupported",
            Some(0) if assigns_in_arguments => {
                "assigning a final field in the arguments of a constructor call is unsupported"
            }
            Some(0) | None => return Ok(late),
        };
        let call = &constructor.body[constructor.call.unwrap_or(0)];
        late.add(LateErrors {
            unsupported: Some(Diagnostic::unsupported_semantic(call.span, unsupported)),
            ..LateErrors::default()
        });
        Ok(late)
    }

    /// Visit the field initializers and initializer blocks of one kind in textual order.
    fn visit_initializers(
        &mut self,
        declaration: &'a Class,
        class: ClassId,
        is_static: bool,
    ) -> SemaResult<()> {
        let program = self.program;
        let mut fields = program.own_fields(class);
        for member in &declaration.members {
            match member {
                ClassMember::Field(field) => {
                    for (declarator, field) in field.declarators.iter().zip(&mut fields) {
                        if let Some(init) = declarator.init
                            && field.is_static == is_static
                        {
                            self.visit_init(init)?;
                        }
                    }
                }
                ClassMember::StaticInit(block) if is_static => self.visit_block(&block.body)?,
                ClassMember::InstanceInit(block) if !is_static => self.visit_block(&block.body)?,
                ClassMember::StaticInit(_)
                | ClassMember::InstanceInit(_)
                | ClassMember::Constructor(_)
                | ClassMember::Method(_) => {}
            }
        }
        Ok(())
    }

    /// Continue after `this(...)`, which assigns every blank `final` instance field.
    fn follow_alternate_call(&mut self, span: Span) -> SemaResult<()> {
        for position in 0..self.fields.len() {
            let index = VariableIndex(position);
            if !self.state.unassigned.contains(index) {
                let field = Variable::BlankField(self.fields[position]);
                return Err(self.already_assigned(field, span).into());
            }
            self.mark_assigned(index);
        }
        Ok(())
    }

    /// Continue after the superclass constructor call and the instance initializers.
    fn follow_super_call(&mut self) {
        let initialized = self.initialized.expect("only a constructor has the call");
        for index in (0..self.fields.len()).map(VariableIndex) {
            if initialized.assigned.contains(index) {
                self.state.assigned.insert(index);
            }
            if !initialized.unassigned.contains(index) {
                self.state.unassigned.remove(index);
            }
        }
    }

    /// Declare the parameters, which are the first locals and are assigned on entry.
    fn declare_parameters(&mut self, count: usize) {
        for &local in &self.body.locals[..count] {
            self.declare(local);
            self.initialize(local);
        }
    }

    /// Whether the body declares `local`, and not the code around its class.
    fn declares(&self, local: LocalId) -> bool {
        let position = self.program.facts.locals.position(local, self.body);
        position.is_some()
    }

    /// The number of the locals before `local`, which the body declares.
    fn position(&self, local: LocalId) -> usize {
        let position = self.program.facts.locals.position(local, self.body);
        position.expect("the body declares the local")
    }

    fn declare(&mut self, local: LocalId) {
        let position = self.position(local);
        let index = VariableIndex(self.variable_count);
        self.variable_count += 1;
        self.indexes[position] = index;
        self.state.unassigned.insert(index);
    }

    /// Declare the local with the identity `declaration`, and return it.
    fn declare_local(&mut self, declaration: LocalDeclId) -> LocalId {
        let local = self.program.facts.declared_locals[declaration.0 as usize];
        let local = local.expect("the declaration is analyzed");
        self.declare(local);
        local
    }

    /// Assign the value of a parameter or of the initializer to `local`.
    fn initialize(&mut self, local: LocalId) {
        let position = self.position(local);
        let index = self.indexes[position];
        let assignments = &mut self.assignments[position];
        // The initializer can contain an assignment.
        *assignments = match assignments {
            Assignments::Repeated => Assignments::Repeated,
            _ if !self.state.unassigned.contains(index) => Assignments::Repeated,
            _ => Assignments::Initializer,
        };
        self.mark_assigned(index);
    }

    /// Leave a scope before which there were `variable_count` variables.
    fn leave_scope(&mut self, variable_count: usize) {
        self.variable_count = variable_count;
        self.state.assigned.truncate(variable_count);
        self.state.unassigned.truncate(variable_count);
    }

    /// The state where no code runs: every variable is assigned and unassigned.
    fn unreachable(&self) -> State {
        let all = VariableSet::first(self.variable_count);
        State {
            assigned: all.clone(),
            unassigned: all,
        }
    }

    fn index_of(&self, variable: Variable) -> VariableIndex {
        match variable {
            Variable::Local(local) => self.indexes[self.position(local)],
            Variable::BlankField(field) => {
                let position = self.fields.binary_search(&field);
                VariableIndex(position.expect("the body can assign the field"))
            }
        }
    }

    fn name_of(&self, variable: Variable) -> &'a str {
        match variable {
            Variable::Local(local) => &self.program.facts.locals[local].name,
            Variable::BlankField(field) => &self.program.members.fields[field].name,
        }
    }

    fn require_assigned(&self, variable: Variable, span: Span) -> SemaResult<()> {
        if self.state.assigned.contains(self.index_of(variable)) {
            return Ok(());
        }
        let kind = match variable {
            Variable::Local(_) => "local",
            Variable::BlankField(_) => "variable",
        };
        let name = self.name_of(variable);
        let message = format!("{kind} `{name}` might not have been initialized");
        Err(Diagnostic::semantic(span, message).into())
    }

    /// Require that each blank `final` field is assigned where a body ends. Without a `span`,
    /// report the field.
    fn require_fields_assigned(&self, span: Option<Span>) -> SemaResult<()> {
        for &field in &self.fields {
            let declaration = self.program.members.fields[field].declaration;
            self.require_assigned(Variable::BlankField(field), span.unwrap_or(declaration))?;
        }
        Ok(())
    }

    fn assign(&mut self, variable: Variable, span: Span) -> SemaResult<()> {
        let index = self.index_of(variable);
        let is_unassigned = self.state.unassigned.contains(index);
        match variable {
            Variable::Local(local)
                if self.program.facts.locals[local].finality == Finality::Mutable =>
            {
                let position = self.position(local);
                let assignments = &mut self.assignments[position];
                if !is_unassigned || *assignments == Assignments::Initializer {
                    *assignments = Assignments::Repeated;
                }
            }
            _ if !is_unassigned => return Err(self.already_assigned(variable, span).into()),
            _ => {}
        }
        self.mark_assigned(index);
        Ok(())
    }

    fn already_assigned(&self, variable: Variable, span: Span) -> Diagnostic {
        // The first visit found no assignment before this one, so a loop repeats it.
        let problem = if self.is_repeat {
            "might be assigned in loop"
        } else {
            "might already have been assigned"
        };
        let name = self.name_of(variable);
        Diagnostic::semantic(span, format!("variable `{name}` {problem}"))
    }

    fn mark_assigned(&mut self, index: VariableIndex) {
        // An exception can follow the assignment, unless it never runs: every variable from
        // before the dead code is assigned there.
        if !self.state.assigned.contains(index) {
            for block in &mut self.try_blocks {
                block.unassigned.remove(index);
            }
        }
        self.state.assigned.insert(index);
        self.state.unassigned.remove(index);
    }

    /// Check the body of the local or anonymous class at `position` of the program, which is
    /// declared here.
    fn visit_class(&mut self, position: usize) -> SemaResult<()> {
        // A repeated visit has the same assigned variables, and the class can assign none.
        if self.is_repeat {
            return Ok(());
        }
        let around = Around {
            body: self.body,
            indexes: &self.indexes,
            assigned: &self.state.assigned,
            uses: RefCell::default(),
            around: self.around,
        };
        let class = self.program.members.classes.at(position);
        let late = self.program.check_class(class, Some(&around))?;
        let uses = around.uses.into_inner().into_iter();
        let uses = uses.map(|(local, span)| (local, span, FinalUse::Class));
        self.final_uses.extend(uses);
        self.late.add(late);
        Ok(())
    }

    /// Read a variable of the code around the class.
    fn read_outer(&self, local: LocalId, span: Span) -> SemaResult<()> {
        let locals = &self.program.facts.locals;
        let mut around = self.around;
        while let Some(code) = around {
            if let Some(position) = locals.position(local, code.body) {
                if !code.assigned.contains(code.indexes[position]) {
                    let name = &locals[local].name;
                    let message =
                        format!("local `{name}` might not have been initialized before the class");
                    return Err(Diagnostic::semantic(span, message).into());
                }
                code.uses.borrow_mut().push((local, span));
                return Ok(());
            }
            around = code.around;
        }
        unreachable!("code around the class declares the variable")
    }

    /// End the body, where each assignment is known.
    fn finish(self) -> LateErrors {
        let uses = self.final_uses.iter();
        let uses = uses.filter(|it| self.assignments[self.position(it.0)] == Assignments::Repeated);
        let not_final = uses.min_by_key(|it| it.1.start).map(|&(local, span, usage)| {
            let name = &self.program.facts.locals[local].name;
            let message = match usage {
                FinalUse::Resource => {
                    format!("the resource `{name}` is neither `final` nor effectively final")
                }
                FinalUse::Class => format!(
                    "the local `{name}`, which a class in its scope uses, is neither `final` nor effectively final"
                ),
            };
            Diagnostic::semantic(span, message)
        });
        let mut late = LateErrors {
            not_final,
            unsupported: None,
        };
        late.add(self.late);
        late
    }
}
