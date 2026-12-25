/**
 * Whether a destructive write will be undoable, asked of the core (`undo_cover`) just
 * before its confirmation is shown, with exactly what the write will then be given (its
 * paths, its commit), and never reused for a later confirmation. The core keeps the
 * promise: if the copy undo needs cannot be kept when the write starts, it refuses the
 * write. When the question fails, the failure is reported and the confirmation says the
 * write cannot be undone.
 */
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import type { CoverRequest } from "../steps/store";
import { coverText } from "../steps/words";
import type { UndoNote } from "./confirm";

/** Asks the core whether the write `request` describes will be undoable; never rejects. The reason is the app's words for the core's reason (`coverText`). */
export function askCover(repoId: RepoId, request: CoverRequest): Promise<UndoNote> {
  return commands.undoCover(repoId, request).then(
    (cover): UndoNote =>
      cover.undoable ? { kind: "undoable" } : { kind: "final", reason: cover.reason ? coverText(cover.reason) : null },
    (e): UndoNote => {
      notifyError(toCoreError(e));
      return { kind: "final", reason: null };
    },
  );
}
