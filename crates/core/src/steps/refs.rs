//! References: what reference kinds record (the branch HEAD is on, the branches and the
//! stash the arguments name), the checks on them, and their undo planners.
//!
//! A stub until Task 3: records nothing, and no reference step can be undone yet.

use crate::steps::CannotUndo;
use crate::steps::engine::{PlanCtx, Planned, Refusal};
use crate::steps::record::{HeadRecord, Recorded};
use crate::steps::spec::StepSpec;
use crate::{Repo, Result};

/// What a reference kind recorded.
#[derive(Default, Debug)]
pub(crate) struct RefsRecord {}

/// Records what `spec`'s kind can change among the references, with HEAD at `head`.
pub(crate) fn record(
    _spec: &StepSpec,
    _head: &HeadRecord,
    _repo: &Repo,
) -> Result<Recorded<RefsRecord>> {
    Ok(Recorded {
        record: RefsRecord::default(),
        cannot: None,
        holds_gc: false,
    })
}

/// Whether the references recorded differ.
pub(crate) fn changed(_before: &RefsRecord, _after: &RefsRecord) -> bool {
    false
}

/// The undo of a reference step.
pub(crate) fn plan(_ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    Err(Refusal::Cannot(CannotUndo::NotSupported))
}
