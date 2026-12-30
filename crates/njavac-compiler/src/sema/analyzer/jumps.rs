//! The jumps that decide whether their target can complete normally (JLS 25 §14.22).

use std::collections::BTreeSet;

/// A `break` or `continue` to an entry of the control stack.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Jump {
    pub(super) target: usize,
    pub(super) is_continue: bool,
}

/// Reachable jumps whose target statements have not ended yet.
#[derive(Default)]
pub(super) struct Jumps(BTreeSet<Jump>);

/// The kinds of jumps that reach a statement.
#[derive(Clone, Copy)]
pub(super) struct Arrivals {
    /// Whether a reachable `break` exits the statement.
    pub(super) has_break: bool,
    /// Whether a reachable `continue` continues the statement.
    pub(super) has_continue: bool,
}

impl Jumps {
    pub(super) fn add(&mut self, jump: Jump) {
        self.0.insert(jump);
    }

    /// Add the jumps out of the block of a `try` statement whose `finally` block can complete
    /// normally.
    pub(super) fn add_all(&mut self, mut left: Self) {
        self.0.append(&mut left.0);
    }

    /// Take the jumps to `target`, a statement that ends.
    pub(super) fn arrive_at(&mut self, target: usize) -> Arrivals {
        let mut take = |is_continue| {
            self.0.remove(&Jump {
                target,
                is_continue,
            })
        };
        Arrivals {
            has_break: take(false),
            has_continue: take(true),
        }
    }
}
