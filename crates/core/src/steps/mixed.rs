//! The kinds that need both references and files: reset mixed and hard, apply and pop
//! stash.
//!
//! A stub until Task 5: none of these can be undone yet.

use crate::steps::CannotUndo;
use crate::steps::engine::{PlanCtx, Planned, Refusal};

/// The undo of a reset (mixed, hard), apply or pop step.
pub(crate) fn plan(_ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    Err(Refusal::Cannot(CannotUndo::NotSupported))
}
