/**
 * What the ways into the interactive rebase dialog share: why one is disabled.
 */
import type { HeadState } from "../../ipc/bindings";

/** Why an interactive rebase cannot start on a detached HEAD (the core's `DETACHED`). */
export const DETACHED = "HEAD is not on a branch. Switch to a branch to rebase its commits interactively.";
/** Why it cannot start from a merge commit (the core's own sentence). */
export const HOLDS_MERGE = "These commits include a merge. GitPerseus does not rebase merges interactively.";

/** Whether HEAD is detached. */
export function detached(head: HeadState | null | undefined): boolean {
  return !!head && "Detached" in head && head.Detached !== undefined;
}
