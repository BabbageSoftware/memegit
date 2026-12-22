//! The index and file content: index copies, raw content copies, the checks on them, the
//! planners of the index and content kinds, and what `undo_cover` sizes.
//!
//! A stub until Task 4: records nothing, and no index or content step can be undone yet.

use crate::steps::engine::{PlanCtx, Planned, Refusal};
use crate::steps::record::{Recorded, UndoStore};
use crate::steps::spec::StepSpec;
use crate::steps::{CannotUndo, Cover, CoverRequest};
use crate::{Repo, Result};

/// What an index or content kind recorded.
#[derive(Default, Debug)]
pub(crate) struct FilesRecord {}

/// Records, before the write of step `number`, what `spec`'s kind can change in the index
/// and the working tree.
pub(crate) fn record_before(
    _spec: &StepSpec,
    _number: u32,
    _repo: &Repo,
    _store: &UndoStore,
) -> Result<Recorded<FilesRecord>> {
    Ok(Recorded {
        record: FilesRecord::default(),
        cannot: None,
        holds_gc: false,
    })
}

/// Records, after the write of step `number`, what the check at undo compares with.
pub(crate) fn record_after(
    _spec: &StepSpec,
    _number: u32,
    _before: &FilesRecord,
    _repo: &Repo,
    _store: &UndoStore,
) -> Result<FilesRecord> {
    Ok(FilesRecord::default())
}

/// Whether the index or files recorded differ.
pub(crate) fn changed(_before: &FilesRecord, _after: &FilesRecord) -> bool {
    false
}

/// Whether a discard or hard reset asked about will be undoable (`limit`: the most
/// content one step copies).
pub(crate) fn cover(_request: &CoverRequest, _repo: &Repo, _limit: u64) -> Result<Cover> {
    Ok(Cover {
        undoable: true,
        reason: None,
    })
}

/// The undo of an index or content step.
pub(crate) fn plan(_ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    Err(Refusal::Cannot(CannotUndo::NotSupported))
}
