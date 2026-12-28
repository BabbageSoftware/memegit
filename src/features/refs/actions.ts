/**
 * What the reference menu, the commit menu and the toolbar do to a repository. Each
 * action is one write through the repository's write gate; a failure is shown as a
 * notice, and the status is read again afterwards whatever happened, so the conflict
 * banner and the working changes show what Git left (the core's change event refreshes
 * the references and the graph). Nothing is predicted: a deleted branch leaves the list
 * when the references are read again, not before.
 *
 * An action is given everything it acts on when its menu opened, never a position in a
 * list. A confirmation it asks for is withdrawn when its subject changes or goes (the
 * branch deleted or moved, the stash list changed, HEAD moved) or the workspace closes,
 * through `Workbench.watch`.
 */
import { commands, type CoreError, type FlowKind, type HeadState, type OpOutcome, type PrPrepare_Serialize, type RebaseFrom, type Refs_Serialize, type RepoId, type ResetMode } from "../../ipc/bindings";
import { confirm } from "../confirm/confirm";
import { askCover } from "../confirm/cover";
import type { CoverRequest } from "../steps/store";
import { gatedWrite } from "../layout/gatedWrite";
import { oneLine } from "../oplog/text";
import { isUnborn } from "../status/head";
import type { WriteResult } from "../layout/writeGate";
import { idsOf, type Run } from "../graph/run";
import type { RebasePreset } from "../rebase/plan";

/** A subject being watched: `signal` aborts when it changes or the workspace closes. */
export type Watch = { signal: AbortSignal; stop(): void };

/** A dialog an action opens, shown by the workspace. */
export type DialogRequest =
  /** A new branch at `start` (a full reference name or commit id), shown as `startLabel`. */
  | { kind: "CreateBranch"; start: string; startLabel: string }
  /** Renaming local branch `name`, which pointed at `oid` when asked. */
  | { kind: "RenameBranch"; name: string; oid: string }
  /** Stashing the working changes, with a message (the stash dialog). */
  | { kind: "Stash" }
  /** Adding a remote. */
  | { kind: "AddRemote" }
  /** A new worktree; with `branch`, that existing local branch checked out in it. */
  | { kind: "NewWorktree"; branch?: string }
  /**
   * Removing the linked worktree at `path` and (by default) its branch: asked from the
   * worktree's side (`Remove worktree…`) or from its branch's (`Delete NAME`).
   */
  | { kind: "RemoveWorktree"; path: string; from: "Worktree" | "Branch"; branch?: string }
  /** Renaming remote `name`. */
  | { kind: "RenameRemote"; name: string }
  /** Changing the address of remote `name`. */
  | { kind: "RemoteAddress"; name: string }
  /** Removing remote `name`. */
  | { kind: "RemoveRemote"; name: string }
  /** Choosing and ordering the priority branches. */
  | { kind: "PriorityBranches" }
  /** Setting up git flow, or its settings once set up. */
  | { kind: "FlowSetup" }
  /** Starting a feature, release or hotfix branch. */
  | { kind: "FlowStart"; flow: FlowKind }
  /** Finishing the feature, release or hotfix branch `branch`. */
  | { kind: "FlowFinish"; branch: string }
  /**
   * Rebasing the current branch's commits interactively: from a commit, or onto a reference
   * shown as `ontoName`; with `preset`, the listed lines start squashed or dropped.
   */
  | { kind: "RebaseInteractive"; from: RebaseFrom; ontoName: string | null; preset?: RebasePreset }
  /**
   * Creating a pull request from the current branch, with what the core read when the
   * entry was chosen; `target`, the branch the entry named, preset in Into.
   */
  | { kind: "CreatePull"; prepare: PrPrepare_Serialize; target: string | null }
  /** `Publish to GitHub…`: creating this repository on GitHub and adding it as a remote. */
  | { kind: "PublishGithub" }
  /** `Fork on GitHub…`: forking remote `remote`'s GitHub repository and adding the fork. */
  | { kind: "ForkGithub"; remote: string }
  /**
   * Where to push local branch `local`, which has no upstream on a remote: `branch` as the
   * push takes it (null: the current branch), the run labelled `label`.
   */
  | { kind: "Push"; branch: string | null; local: string; label: string }
  /** Setting the upstream of local branch `branch`. */
  | { kind: "SetUpstream"; branch: string }
  /** Deleting branch `name` on remote `remote`, at commit `oid` when asked. */
  | { kind: "DeleteRemoteBranch"; remote: string; name: string; oid: string }
  /**
   * `Reset BRANCH to NAME?`: the current branch `branch`, at commit `at` when asked, reset to
   * commit `oid` (the reference's commit when its menu was built), shown as `name` (the
   * reference's name, or the short id for a commit); asks what happens to the work it would lose.
   */
  | { kind: "ResetTo"; oid: string; name: string; branch: string; at: string };

/** What actions need from the workspace they run in. */
export type Workbench = {
  /** The repository the actions act on. */
  repoId: RepoId;
  /** The references as last read; null before the first read. */
  refs(): Refs_Serialize | null;
  /** Watches a subject: `still` is asked on every references read. */
  watch(still: (refs: Refs_Serialize) => boolean): Watch;
  /** Shows `request`'s dialog in the workspace. */
  openDialog(request: DialogRequest): void;
};

/** A commit as the commit menu captured it. */
export type CommitTarget = { oid: string; summary: string; isMerge: boolean };

/** A commit id's first seven characters, as labels and sentences show it. */
export const short = (oid: string) => oid.slice(0, 7);

/** The name of what HEAD is on: its branch, or "HEAD" when detached. */
export function headName(head: HeadState | null | undefined): string {
  if (!head) return "HEAD";
  if ("Branch" in head && head.Branch !== undefined) return head.Branch;
  if (isUnborn(head)) return head.Unborn;
  return "HEAD";
}

/** The commit HEAD points at; null when unborn or not known. */
export function headOid(refs: Refs_Serialize | null): string | null {
  if (!refs) return null;
  const head = refs.head;
  if ("Detached" in head && head.Detached !== undefined) return head.Detached;
  if ("Branch" in head && head.Branch !== undefined) return refs.locals.find((b) => b.name === head.Branch)?.oid ?? null;
  return null;
}

/**
 * Runs `call` as the repository's one write, labelled `label` while it runs. A failure
 * is shown unless `handled` takes it; the status is read again in every case.
 */
export function write<T>(
  bench: Workbench,
  label: string,
  call: (opId: string) => Promise<T>,
  handled?: (e: CoreError) => boolean,
): Promise<WriteResult<T> | null> {
  return gatedWrite(bench.repoId, label, call, { handled });
}

/** The confirmations whose cover is being asked, by repository and title: the ask's number and when. */
const asking = new Map<string, { n: number; at: number }>();
/** Counts the confirmations asked: each ask's number in `asking`. */
let asked = 0;
/** How long a question may be out before the same one asks again (checked when asked; no timer). */
const ASK_AGAIN_MS = 5000;

/**
 * Asks `options` while `still` holds; true only when confirmed for the same subject.
 * Whether the write can be undone is asked of the core first, with `cover`: what the
 * write will be given.
 */
function confirmWhile(
  bench: Workbench,
  still: (refs: Refs_Serialize) => boolean,
  cover: CoverRequest,
  options: { title: string; body: string | ((undoable: boolean) => string); action: string },
) {
  // The same question asked again while its cover is out asks nothing more, unless it
  // has been out for ASK_AGAIN_MS: then it is asked again, and the older answer opens nothing.
  const key = `${bench.repoId}\n${options.title}`;
  const out = asking.get(key);
  if (out && Date.now() - out.at < ASK_AGAIN_MS) return Promise.resolve(false);
  const n = ++asked;
  asking.set(key, { n, at: Date.now() });
  const watch = bench.watch(still);
  return askCover(bench.repoId, cover)
    .then((undo) => {
      if (asking.get(key)?.n !== n) return false;
      asking.delete(key);
      const body = typeof options.body === "string" ? options.body : options.body(undo.kind === "undoable");
      return confirm({ ...options, body, danger: true, undo, signal: watch.signal, repoId: bench.repoId });
    })
    .then((yes) => {
      watch.stop();
      return yes && !watch.signal.aborted;
    });
}

/** A history write (merge, rebase, cherry-pick, revert, stash): one write whose outcome the core reports, run as `write` runs it. */
const op = (bench: Workbench, label: string, call: (opId: string) => Promise<OpOutcome>) => write(bench, label, call);

/** Switches to local branch `name`, as one write labelled with its name. */
export const switchTo = (bench: Workbench, name: string) =>
  write(bench, `Switching to ${name}`, (opId) => commands.branchSwitch(bench.repoId, name, opId));

/** Makes remote `name` the active remote: the default where a branch has no upstream. */
export const setActiveRemote = (bench: Workbench, name: string) =>
  write(bench, `Making ${name} the active remote`, (opId) => commands.remoteSetActive(bench.repoId, name, opId));

/** The labels the history writes run under, for anything that must name one. */
export const writeLabels = {
  merge: (name: string) => `Merging ${name}`,
  rebase: (name: string) => `Rebasing onto ${name}`,
  cherryPick: (c: CommitTarget) => `Cherry-picking ${short(c.oid)}`,
  revert: (c: CommitTarget) => `Reverting ${short(c.oid)}`,
  cherryPickRun: (run: Run) => `Cherry-picking ${run.commits.length} commits`,
};

/** Merges the reference `fullName` (shown as `name`) into HEAD. */
export const mergeInto = (bench: Workbench, fullName: string, name: string) =>
  op(bench, writeLabels.merge(name), (opId) => commands.merge(bench.repoId, fullName, opId));

/** Rebases HEAD's branch onto the reference or commit `onto` (shown as `name`). */
export const rebaseOnto = (bench: Workbench, onto: string, name: string) =>
  op(bench, writeLabels.rebase(name), (opId) => commands.rebase(bench.repoId, onto, opId));

/** Cherry-picks commit `c` onto HEAD. */
export const cherryPick = (bench: Workbench, c: CommitTarget) =>
  op(bench, writeLabels.cherryPick(c), (opId) => commands.cherryPick(bench.repoId, c.oid, opId));

/** Cherry-picks the run's commits onto HEAD: sent newest first, applied oldest first by the core. */
export const cherryPickRun = (bench: Workbench, run: Run) =>
  op(bench, writeLabels.cherryPickRun(run), (opId) => commands.cherryPickRun(bench.repoId, idsOf(run), opId));

/** Reverts commit `c` with a new commit on HEAD. */
export const revert = (bench: Workbench, c: CommitTarget) =>
  op(bench, writeLabels.revert(c), (opId) => commands.revert(bench.repoId, c.oid, opId));

/** Detaches HEAD at commit `oid`, labelled with `name` (its short id by default). */
export const checkout = (bench: Workbench, oid: string, name = short(oid)) =>
  write(bench, `Checking out ${name}`, (opId) => commands.checkoutDetached(bench.repoId, oid, opId));

/**
 * Deletes local branch `name`. When Git refuses because it is not merged, explains why
 * and offers to force the deletion, confirmed, while the branch still points at `oid`.
 */
export function deleteBranch(bench: Workbench, name: string, oid: string) {
  let unmerged: CoreError | null = null;
  return write(
    bench,
    `Deleting ${name}`,
    (opId) => commands.branchDelete(bench.repoId, name, false, opId),
    (e) => {
      if (e.kind !== "NotMerged") return false;
      unmerged = e;
      return true;
    },
  ).then((r) => {
    const refusal: CoreError | null = unmerged;
    if (!r || r.ok || !refusal) return;
    return confirmWhile(bench, (refs) => refs.locals.some((b) => b.name === name && b.oid === oid), "References", {
      title: `Force delete ${oneLine(name)}?`,
      body:
        `${refusal.message}\n\n` +
        `Force deleting removes ${oneLine(name)} anyway. Its commits that are on no other branch will no longer be on any branch.`,
      action: "Force delete",
    }).then((yes) => {
      if (yes) return write(bench, `Deleting ${name}`, (opId) => commands.branchDelete(bench.repoId, name, true, opId));
    });
  });
}

/**
 * What a hard reset of `branch` to the commit shown as `id` loses, as its question says it:
 * `removed` while the write can be undone, `lost` when it cannot. Names go through `oneLine`.
 */
export function hardResetLoss(branch: string, id: string, undoable: boolean): string {
  const b = oneLine(branch);
  return (
    `All uncommitted changes in the working tree and the index are ${undoable ? "removed" : "lost"}: every staged change, and every ` +
    `unstaged change to a tracked file. Untracked files are kept, except those in the way of files ` +
    `in ${id}: Git overwrites or removes them. Commits on ${b} that ${id} does not contain are no longer on it.`
  );
}

/**
 * Opens `Reset BRANCH to NAME?` for commit `oid`, shown as `name`, with the current branch and
 * its commit as the references last read them; nothing when HEAD is on no branch with a commit.
 */
export function openReset(bench: Workbench, oid: string, name: string) {
  const refs = bench.refs();
  const head = refs?.head;
  const at = headOid(refs);
  if (!head || !("Branch" in head) || head.Branch === undefined || at === null) return;
  bench.openDialog({ kind: "ResetTo", oid, name, branch: head.Branch, at });
}

/**
 * Moves HEAD's branch to commit `c`; a hard reset is confirmed first. The menus offer the
 * soft and mixed resets here; their hard reset is asked in the reset dialog (`openReset`).
 */
export function reset(bench: Workbench, c: CommitTarget, mode: ResetMode) {
  const refs = bench.refs();
  const branch = oneLine(headName(refs?.head));
  const run = () => write(bench, `Resetting ${branch} to ${short(c.oid)}`, (opId) => commands.reset(bench.repoId, c.oid, mode, opId));
  if (mode !== "Hard") return run();
  const head = JSON.stringify(refs?.head ?? null);
  const at = headOid(refs);
  return confirmWhile(bench, (now) => JSON.stringify(now.head) === head && headOid(now) === at, { ResetHard: { oid: c.oid } }, {
    title: `Reset ${branch} to ${short(c.oid)} and discard all uncommitted changes?`,
    // Under the line that names the undo key ("You can undo this with …") nothing is called lost.
    body: (undoable) => `${branch} moves to commit ${short(c.oid)} “${oneLine(c.summary)}”.\n\n` + hardResetLoss(branch, short(c.oid), undoable),
    action: "Reset hard",
  }).then((yes) => {
    if (yes) return run();
  });
}

/** Applies stash entry `index`, kept; the core refuses when the entry there is no longer commit `oid`. */
export const stashApply = (bench: Workbench, index: number, oid: string) =>
  op(bench, `Applying stash ${index}`, (opId) => commands.stashApply(bench.repoId, index, oid, opId));

/** Applies stash entry `index` and drops it (kept when its changes conflict); the core refuses when the entry there is no longer commit `oid`. */
export const stashPop = (bench: Workbench, index: number, oid: string) =>
  op(bench, `Popping stash ${index}`, (opId) => commands.stashPop(bench.repoId, index, oid, opId));

/** Drops stash entry `index`, confirmed, while the entry there is still `oid`. */
export function stashDrop(bench: Workbench, index: number, oid: string, message: string) {
  return confirmWhile(bench, (refs) => refs.stashes[index]?.oid === oid, "References", {
    title: `Drop stash ${index}?`,
    body: (undoable) =>
      `The stash “${oneLine(message)}” is deleted without being applied. The changes saved in it are ${undoable ? "removed" : "lost"}.`,
    action: "Drop",
  }).then((yes) => {
    if (yes) return write(bench, `Dropping stash ${index}`, (opId) => commands.stashDrop(bench.repoId, index, oid, opId));
  });
}
