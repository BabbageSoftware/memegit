/**
 * The words the interface uses for the two sides of a conflict. The core's
 * `ConflictSide` is Git's: `Ours` is what was checked out, `Theirs` what is being
 * brought in. During a rebase Git checks out the branch being rebased onto and replays
 * the person's commits on it, so there `Ours` is that branch and `Theirs` their commit.
 */
import type { OpKind } from "../../ipc/bindings";

/** The names the interface shows for Git's `Ours` (`ours`) and `Theirs` (`theirs`). */
export type SideLabels = { ours: string; theirs: string };

/** The names at a merge, cherry-pick or revert, and for a stash applied with conflicts. */
const BRINGING_IN: SideLabels = { ours: "Current branch", theirs: "Incoming change" };
/** The names at a rebase, where Git's `Ours` is the branch being rebased onto and `Theirs` the person's commit. */
const REBASING: SideLabels = { ours: "Branch being rebased onto", theirs: "Your commit" };

/** The side names for operation `op`. */
export function sideLabels(op: OpKind): SideLabels {
  return op === "Rebase" ? REBASING : BRINGING_IN;
}

/**
 * The labels for conflicts left with no operation in progress: those come from applying
 * a stash, where Git's `Ours` is HEAD (the current branch) and `Theirs` the stash being
 * brought in, as in a merge.
 */
export function conflictLabels(op: OpKind | null): SideLabels {
  return op ? sideLabels(op) : BRINGING_IN;
}

/** What the person calls the operation. */
export const OP_NAME: Record<OpKind, string> = {
  Merge: "merge",
  Rebase: "rebase",
  CherryPick: "cherry-pick",
  Revert: "revert",
};
