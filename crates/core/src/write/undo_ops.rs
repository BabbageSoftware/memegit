//! Undoing the step Cmd+Z means: itself a step, of kind `Undo`, whose commands are the
//! undo's actions.

use crate::Result;
use crate::steps::engine;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::steps::{StepKind, UndoDone, UndoState};
use crate::write::RepoWriter;

impl RepoWriter {
    /// Undoes step `step`, which must still be what Cmd+Z means (or finishes its undo,
    /// when it is partly undone). Every check runs again inside the turn; when any fails,
    /// nothing changes and the error says what moved.
    pub async fn undo_run(&self, step: u32) -> Result<UndoDone> {
        let finish = self
            .steps
            .timeline()
            .get(step)
            .is_some_and(|s| s.undo == UndoState::PartlyUndone);
        let spec = StepSpec {
            kind: StepKind::Undo,
            args: StepArgs::Undo { step, finish },
        };
        self.step(spec, async |turn| engine::run(self, turn, step).await)
            .await
    }
}
