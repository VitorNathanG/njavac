//! What the analysis tells about the statements of a program.

use super::{ClosedResource, Jump, ResolvedInvocation, SwitchPlan, UseConversion};
use crate::ast::{ExprId, LocalDeclId, StatementId};
use crate::fxhash::{FxHashMap, FxHashSet};
use crate::source_type::ClassType;

#[derive(Default)]
pub(crate) struct StatementFacts {
    /// By the selector.
    pub(super) switch_plans: FxHashMap<ExprId, SwitchPlan>,
    /// The classes that each `catch` clause catches, by its parameter.
    pub(super) caught_classes: FxHashMap<LocalDeclId, Vec<ClassType>>,
    pub(super) closed_resources: FxHashMap<LocalDeclId, ClosedResource>,
    /// How the elements of the array of an enhanced `for` become values of its variable, if
    /// they change.
    pub(super) element_conversions: FxHashMap<LocalDeclId, UseConversion>,
    /// The constructor that each `assert` statement calls, by its condition.
    pub(super) assertion_errors: FxHashMap<ExprId, ResolvedInvocation>,
    /// The jumps of the `break` and `continue` statements.
    pub(super) jumps: FxHashMap<StatementId, Jump>,
    /// The `try` statements whose `finally` block cannot complete normally.
    pub(super) abrupt_finally: FxHashSet<StatementId>,
}

impl StatementFacts {
    /// The classes that the `catch` clause with `parameter` catches.
    pub(crate) fn caught_classes(&self, parameter: LocalDeclId) -> &[ClassType] {
        &self.caught_classes[&parameter]
    }

    pub(crate) fn element_conversion(&self, variable: LocalDeclId) -> Option<UseConversion> {
        self.element_conversions.get(&variable).copied()
    }

    pub(crate) fn closed_resource(&self, resource: LocalDeclId) -> &ClosedResource {
        &self.closed_resources[&resource]
    }

    pub(crate) fn assertion_error(&self, condition: ExprId) -> &ResolvedInvocation {
        &self.assertion_errors[&condition]
    }

    pub(crate) fn switch_plan(&self, selector: ExprId) -> &SwitchPlan {
        self.switch_plans
            .get(&selector)
            .unwrap_or_else(|| panic!("sema did not record the switch plan of {selector:?}"))
    }
}
