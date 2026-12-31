/**
 * The repository's own actions: the toolbar's (fetch, pull, push, new branch, stash, pop),
 * the Pull button's menu (fetch all, the three pulls), a branch's upstream (set, remove),
 * the working changes' (stage all, unstage all, commit, amend), the stopped operation's
 * (continue, skip, abort) and the running write's cancel.
 *
 * Push and pull follow each branch's upstream (`remotes/upstream.ts`), never the active
 * remote: their tips name where they go once the references are read. Fetch fetches every
 * remote. Pull runs the saved pull (`settings/pullMode.ts`), or one chosen from its menu.
 *
 * Every local branch also has `Pull NAME` and `Push NAME` (`branchRemoteActions`), described
 * by the same functions with the branch given: the toolbar is the case "the current branch".
 * Building these entries asks the core nothing: every tip and command is built from what
 * the interface holds (the references, the status, the saved pull, the command templates).
 * What their `run` starts does: the writes go through the write gate (`gatedWrite`, `write`,
 * or `remotes/ops.ts`), Skip and Abort after a confirmation (`conflicts/finish.ts`); New
 * branch…, Stash changes…, Set upstream…, Add a remote… and New worktree… open their dialog,
 * and Push opens its dialog when it asks where.
 */
import { commands, type PullMode, type RepoId, type Refs_Serialize, type Status } from "../../ipc/bindings";
import { moveEarly, refreshStatus, statusReads, type FileWrite } from "../changes/statusStore";
import { abort, conflictedFiles, cont, skip, SKIPPABLE } from "../conflicts/finish";
import { OP_NAME } from "../conflicts/labels";
import { oneLine } from "../oplog/text";
import { gatedWrite } from "../layout/gatedWrite";
import type { RunningWrite, WriteResult } from "../layout/writeGate";
import { headName, headOid, short, stashPop, write, type Workbench } from "../refs/actions";
import { fetchRepo, pullBranchRepo, pullRepo } from "../remotes/ops";
import { asksWhere, pushOrAsk, pushPlan } from "../remotes/push";
import { tracked, type Tracked } from "../remotes/upstream";
import { previewText } from "../palette/previews";
import { PULL_MODES, pullMode, pullWords } from "../settings/pullMode";
import type { PreviewKey } from "./previewKey";
import type { Action } from "./types";

/**
 * Push's tip for local branch `branch` (null: the current one): where it goes, or that it
 * asks; names shown as repository text.
 */
function pushTitle(refs: Refs_Serialize | null, branch: string | null = null): string {
  const plan = pushPlan(refs, branch);
  if (plan.kind === "Upstream") return `Push ${oneLine(plan.local)} to ${oneLine(plan.remote)}/${oneLine(plan.branch)}`;
  if (plan.kind === "Ask") return asksWhere(refs, branch) ? `Push ${oneLine(plan.local)}… (choose where)` : `Push ${oneLine(plan.local)}`;
  return branch === null ? "Push the current branch" : `Push ${oneLine(branch)}`;
}

/** Why Pull of local branch `name` cannot run: it has no upstream. */
const noUpstream = (name: string) => `${oneLine(name)} has no upstream. Set one from its menu.`;

/**
 * Pull's tip for local branch `t`, pulled as `mode` says: what it pulls into what. With `t`
 * not known (before the references are read, HEAD detached, a branch not listed): into
 * `branch`, or (null) the current branch.
 */
function pullTitle(t: Tracked | null, mode: PullMode | "FfOnlyElsewhere", branch: string | null = null): string {
  const words = mode === "FfOnlyElsewhere" ? "fast-forward only" : pullWords(mode);
  if (t === null) return branch === null ? `Pull the upstream branch into the current branch (${words})` : `Pull into ${oneLine(branch)} (${words})`;
  const into = oneLine(t.name);
  const up = t.upstream;
  if (up === null) return `Pull into ${into} (${words})`;
  const from = up.kind === "Remote" ? `${oneLine(up.remote)}/${oneLine(up.branch)}` : oneLine(up.branch);
  return `Pull ${from} into ${into} (${words})`;
}

/** The merge or rebase a pull of the current branch runs as `mode` says. */
const JOIN: Record<PullMode, PreviewKey> = { FfIfPossible: "MergeFastForward", FfOnly: "MergeFastForwardOnly", Rebase: "Rebase" };

/** Pull's preview for the current branch `t`: its fetch first when the upstream is on a remote, else the merge or rebase alone. */
function pullPreview(t: Tracked | null, mode: PullMode): PreviewKey {
  return t?.upstream?.kind === "Local" ? JOIN[mode] : "Fetch";
}

/**
 * The command a remote action runs, filled in: the core's own template for `key` with its
 * `<remote>` and `<refspec>` replaced by the values the core will use (the interface adds
 * no argument of its own). Null before the templates are in.
 */
function filled(key: PreviewKey, remote: string, refspec: string | null): string | null {
  const template = previewText(key);
  if (template === null) return null;
  // Replaced by function, so a `$` in a name is taken as it is.
  const withRemote = template.replace("<remote>", () => remote);
  return refspec === null ? withRemote : withRemote.replace("<refspec>", () => refspec);
}

/** Continue at a rebase stop whose typed message was refused: the amend, then the continue, as the core runs them; null before the templates are in. */
function amendThenContinue(): string | null {
  const amend = previewText("RebaseContinueAmend");
  const cont = previewText("RebaseContinue");
  return amend === null || cont === null ? null : `${amend} && ${cont}`;
}

/** What Push of `branch` (null: the current one) runs, filled in, for a branch with commits and an upstream on a remote under its own name; null otherwise. */
function pushCommand(refs: Refs_Serialize | null, branch: string | null = null): string | null {
  const plan = pushPlan(refs, branch);
  if (plan.kind !== "Upstream" || tracked(refs, branch)?.info == null) return null;
  return filled("Push", plan.remote, `refs/heads/${plan.local}:refs/heads/${plan.branch}`);
}

/** What Pull of the current branch runs first, filled in: the fetch of its upstream's remote. */
function pullCommand(t: Tracked | null): string | null {
  return t?.upstream?.kind === "Remote" ? filled("Fetch", t.upstream.remote, null) : null;
}

/** Push's variant for `branch` (null: the current branch): one that sets the upstream when the dialog will (no upstream, or one on a remote under another name). */
function pushPreview(refs: Refs_Serialize | null, branch: string | null = null): PreviewKey {
  const plan = pushPlan(refs, branch);
  return plan.kind === "Ask" && !plan.keeps ? "PushSetUpstream" : "Push";
}

/** Why Fetch, Pull and Push are disabled when the repository has no remote. */
const NO_REMOTE = "Add a remote first: the plus beside REMOTE";

/** What Fetch and `Fetch all` do. */
const FETCH_EVERY = "Fetch every remote and remove remote branches that are gone from it";

/**
 * Why an action that needs a remote is disabled: a running write; with the references read
 * and no remote configured, nothing can be fetched, pulled or pushed; before the first read
 * nothing is known, and the core says why if it refuses.
 */
export const remoteDisabled = (refs: Refs_Serialize | null, busy: string | null) =>
  busy ?? (refs && refs.remote_names.length === 0 ? NO_REMOTE : null);

/**
 * Why a pull of `t` is disabled: a running write, no remote, or no upstream. A local
 * upstream (`.`) fetches nothing, so it needs no remote.
 */
const pullDisabled = (refs: Refs_Serialize | null, t: Tracked | null, busy: string | null) =>
  t?.upstream?.kind === "Local" ? busy
  : (remoteDisabled(refs, busy) ?? (t !== null && t.upstream === null ? noUpstream(t.name) : null));

/** Fetch, with the command it runs where there is one remote. */
function fetchAction(bench: Workbench, refs: Refs_Serialize | null, name: string, busy: string | null, id: string, label: string): Action {
  const only = refs?.remote_names.length === 1 ? refs.remote_names[0] : null;
  return {
    kind: "run",
    id,
    label,
    title: FETCH_EVERY,
    disabled: remoteDisabled(refs, busy),
    preview: "Fetch",
    command: only !== null ? filled("Fetch", only, null) : null,
    run: () => fetchRepo(bench.repoId, name),
  };
}

/** A pull of the current branch as `mode` says, labelled `label`; `mode` null: the saved one. */
function pullAction(bench: Workbench, refs: Refs_Serialize | null, name: string, busy: string | null, id: string, label: string, mode: PullMode | null): Action {
  const t = tracked(refs);
  const shown = mode ?? pullMode();
  return {
    kind: "run",
    id,
    label,
    title: pullTitle(t, shown),
    disabled: pullDisabled(refs, t, busy),
    preview: pullPreview(t, shown),
    command: pullCommand(t),
    run: () => pullRepo(bench.repoId, name, mode),
  };
}

/** Fetch, Pull, Push, New branch…, Stash changes… and Pop (the newest stash), in the toolbar's order. */
export function toolbarActions(bench: Workbench, refs: Refs_Serialize | null, name: string, busy: string | null): Action[] {
  const at = headOid(refs);
  // Stashes come newest first.
  const newest = refs?.stashes[0];
  return [
    fetchAction(bench, refs, name, busy, "remote.fetch", "Fetch"),
    pullAction(bench, refs, name, busy, "remote.pull", "Pull", null),
    {
      kind: "run",
      id: "remote.push",
      label: "Push",
      title: pushTitle(refs),
      disabled: remoteDisabled(refs, busy),
      preview: pushPreview(refs),
      command: pushCommand(refs),
      run: () => pushOrAsk(bench, name),
    },
    {
      kind: "run",
      id: "branch.new",
      label: "New branch…",
      short: "Branch",
      title: `Create a branch at ${oneLine(headName(refs?.head))}`,
      disabled: busy ?? (at ? null : "There is no commit to branch from yet"),
      preview: "BranchCreateSwitchNoTrack",
      run: () => at && bench.openDialog({ kind: "CreateBranch", start: at, startLabel: `${headName(refs?.head)} (${short(at)})` }),
    },
    {
      kind: "run",
      id: "stash.save",
      label: "Stash changes…",
      short: "Stash",
      title: "Save every change, untracked files included, and leave a clean working tree",
      disabled: busy,
      preview: "StashSave",
      run: () => bench.openDialog({ kind: "Stash" }),
    },
    {
      kind: "run",
      id: "stash.pop",
      label: "Pop the newest stash",
      short: "Pop",
      title: "Pop the newest stash",
      disabled: busy ?? (newest ? null : "No stash to pop"),
      preview: "StashPop",
      run: () => newest && stashPop(bench, newest.index, newest.oid),
    },
  ];
}

/**
 * The Pull button's menu: `Fetch all`, then the three pulls, the saved one's label ending
 * ` (default)`. A pull chosen here runs once, as it says; the saved one stays as it is.
 */
export function pullMenuEntries(bench: Workbench, refs: Refs_Serialize | null, name: string, busy: string | null, saved: PullMode = pullMode()): Action[] {
  return [
    fetchAction(bench, refs, name, busy, "remote.fetchAll", "Fetch all"),
    ...PULL_MODES.map((m) => pullAction(bench, refs, name, busy, `remote.pull.${m.mode}`, m.mode === saved ? `${m.label} (default)` : m.label, m.mode)),
  ];
}

/**
 * `Pull NAME` and `Push NAME` for local branch `branch`, current or not: the reference
 * menu's (left panel, graph label) and, through it, the palette's. Where each goes is the
 * toolbar's own description with the branch given. Pull runs the core's `pull_branch`,
 * which pulls the current branch as the toolbar's Pull does (the saved pull) and any other
 * by a fast-forward only; Push pushes that branch to its upstream on a remote, or asks
 * where, with the same offer to force it.
 */
export function branchRemoteActions(bench: Workbench, branch: string, busy: string | null): [Action, Action] {
  const refs = bench.refs();
  const disabled = remoteDisabled(refs, busy);
  const head = refs?.head;
  const current = head !== undefined && headName(head) === branch && !("Detached" in head && head.Detached !== undefined);
  const t = tracked(refs, branch);
  const up = t?.upstream ?? null;
  const elsewhere: PreviewKey = up?.kind === "Local" ? "PullBranchMove" : "PullBranchFetch";
  return [
    {
      kind: "run",
      id: "ref.pull",
      label: `Pull ${branch}`,
      title: pullTitle(t, current ? pullMode() : "FfOnlyElsewhere", current ? null : branch),
      disabled: pullDisabled(refs, t, busy),
      preview: current ? pullPreview(t, pullMode()) : elsewhere,
      command: current ? pullCommand(t) : up?.kind === "Remote" ? filled("PullBranchFetch", up.remote, `refs/heads/${up.branch}`) : null,
      run: () => pullBranchRepo(bench.repoId, branch),
    },
    {
      kind: "run",
      id: "ref.push",
      // Opening the `Push NAME` dialog (no upstream on a remote under its own name): the label says it asks.
      label: asksWhere(refs, branch) ? `Push ${branch}…` : `Push ${branch}`,
      title: pushTitle(refs, branch),
      disabled,
      preview: pushPreview(refs, branch),
      command: pushCommand(refs, branch),
      run: () => pushOrAsk(bench, branch, branch),
    },
  ];
}

/**
 * `Set upstream…` (opens its dialog) and, when one is configured (on a remote, a local
 * branch, or a value the core does not accept), `Remove upstream` for local branch `branch`.
 */
export function upstreamActions(bench: Workbench, branch: string, busy: string | null): Action[] {
  const refs = bench.refs();
  const info = refs?.locals.find((b) => b.name === branch);
  const set: Action = {
    kind: "run",
    id: "branch.setUpstream",
    label: "Set upstream…",
    disabled: remoteDisabled(refs, busy),
    preview: "UpstreamSet",
    run: () => bench.openDialog({ kind: "SetUpstream", branch }),
  };
  if (!info?.upstream_configured) return [set];
  const remove: Action = {
    kind: "run",
    id: "branch.unsetUpstream",
    label: "Remove upstream",
    disabled: busy,
    preview: "UpstreamUnset",
    // Sent with the write's operation id: the running indicator's Cancel reaches it.
    run: () => void write(bench, `Removing the upstream of ${branch}`, (opId) => commands.unsetUpstream(bench.repoId, branch, opId)),
  };
  return [set, remove];
}

/** The palette's `Set upstream…` and `Remove upstream`, for the current branch once it has commits; none otherwise. */
export function currentUpstreamActions(bench: Workbench, busy: string | null): Action[] {
  const head = bench.refs()?.head;
  const name = head && "Branch" in head && head.Branch !== undefined ? head.Branch : null;
  if (name === null || !bench.refs()?.locals.some((b) => b.name === name)) return [];
  return upstreamActions(bench, name, busy);
}

/**
 * Add a remote…: opens the dialog that adds one. Not disabled while a write runs, as the
 * plus beside REMOTE is not: the dialog says which write it waits for.
 */
export function addRemoteAction(bench: Workbench): Action {
  return {
    kind: "run",
    id: "remote.add",
    label: "Add a remote…",
    disabled: null,
    preview: "RemoteAdd",
    run: () => bench.openDialog({ kind: "AddRemote" }),
  };
}

/**
 * New worktree…: opens the dialog that adds one. Not disabled while a write runs, as the
 * plus beside WORKTREES is not: the dialog says which write it waits for.
 */
export function newWorktreeAction(bench: Workbench): Action {
  return {
    kind: "run",
    id: "worktree.add",
    label: "New worktree…",
    disabled: null,
    preview: "WorktreeAdd",
    run: () => bench.openDialog({ kind: "NewWorktree" }),
  };
}

/** The working changes panel that started a whole-file write, if one did. */
export type PanelHooks = {
  /** Whether the panel is still there: a panel gone meanwhile moves and reads nothing. */
  alive: () => boolean;
  /** Re-reads the panel's chosen diff. */
  after: () => void;
};

/**
 * Stages or unstages whole files `paths`, as `repoId`'s one write: when it succeeds
 * their rows move at once (`moveEarly`); then the status is read again whatever the
 * outcome, and the panel's chosen diff with it.
 */
export function writeWholeFiles(
  repoId: RepoId,
  label: string,
  fileWrite: FileWrite,
  paths: string[],
  panel?: PanelHooks,
): Promise<WriteResult<unknown> | null> {
  const send = fileWrite === "stage" ? commands.stage : commands.unstage;
  // Reads started from here on may already show the write: their status is not moved early.
  const since = statusReads(repoId);
  return gatedWrite(repoId, label, (opId) => send(repoId, paths, opId), { refresh: false }).then((r) => {
    if (r === null || (panel && !panel.alive())) return r;
    if (r.ok) moveEarly(repoId, fileWrite, paths, since);
    refreshStatus(repoId);
    panel?.after();
    return r;
  });
}

/** Stage all, when something is unstaged. */
export function stageAllAction(repoId: RepoId, status: Status, busy: string | null, panel?: PanelHooks): Action | null {
  if (status.unstaged.length === 0) return null;
  return {
    kind: "run",
    id: "changes.stageAll",
    label: "Stage all",
    disabled: busy,
    preview: "Stage",
    run: () => {
      writeWholeFiles(
        repoId,
        "Staging all files",
        "stage",
        status.unstaged.map((f) => f.path),
        panel,
      );
    },
  };
}

/** Unstage all, when something is staged; a rename is unstaged whole. */
export function unstageAllAction(
  repoId: RepoId,
  status: Status,
  busy: string | null,
  options: { unborn?: boolean; panel?: PanelHooks } = {},
): Action | null {
  if (status.staged.length === 0) return null;
  const paths = status.staged.flatMap((f) => (f.old_path ? [f.old_path, f.path] : [f.path]));
  return {
    kind: "run",
    id: "changes.unstageAll",
    label: "Unstage all",
    disabled: busy,
    preview: options.unborn ? "UnstageUnborn" : "Unstage",
    run: () => {
      writeWholeFiles(repoId, "Unstaging all files", "unstage", paths, options.panel);
    },
  };
}

/** Moves focus to the commit message. */
export function commitAction(focusCommitBox: () => void): Action {
  return { kind: "run", id: "changes.commit", label: "Commit…", disabled: null, preview: "Commit", run: focusCommitBox };
}

/** Turns Amend on (never off) and moves focus to the commit message. */
export function amendAction(toggleAmend: () => void): Action {
  return { kind: "run", id: "changes.amend", label: "Amend last commit…", disabled: null, preview: "CommitAmend", run: toggleAmend };
}

/** Continue, Skip (where Git can) and Abort of the stopped operation; none when nothing is stopped. */
export function finishActions(repoId: RepoId, status: Status | null, busy: string | null): Action[] {
  const op = status?.in_progress ?? null;
  if (!status || !op) return [];
  const name = OP_NAME[op];
  const conflicted = status.conflicted.length;
  const amendFirst = op === "Rebase" && status.rebase_step?.message_refused === true;
  return [
    {
      kind: "run",
      id: "op.continue",
      label: `Continue the ${name}`,
      short: "Continue",
      disabled: busy ?? (conflicted > 0 ? `Resolve ${conflictedFiles(conflicted)} first` : null),
      // At a rebase stop where a hook or signing refused the typed message, the core amends
      // the message first (`RebaseContinueAmend`), then runs `git rebase --continue`.
      // The key names the amend alone; `command` shows both, in the order they run.
      preview: amendFirst ? "RebaseContinueAmend" : `${op}Continue`,
      ...(amendFirst ? { command: amendThenContinue() } : {}),
      run: () => cont(repoId, op),
    },
    ...(SKIPPABLE.has(op)
      ? [
          {
            kind: "run" as const,
            id: "op.skip",
            label: `Skip this commit of the ${name}…`,
            short: "Skip",
            disabled: busy,
            preview: `${op as "Rebase" | "CherryPick" | "Revert"}Skip` as const,
            run: () => skip(repoId, op),
          },
        ]
      : []),
    {
      kind: "run",
      id: "op.abort",
      label: `Abort the ${name}…`,
      short: "Abort",
      disabled: busy,
      danger: true,
      preview: `${op}Abort`,
      run: () => abort(repoId, op),
    },
  ];
}

/**
 * Whether the running write `write` counts as being cancelled: its own Cancel was asked, or
 * the Cancel of `op`, the remote operation (fetch, pull, push) it runs as, which the running
 * indicator also cancels. `op` counts only when it is that write's (the same op id). Each caller
 * finds `op` its own way.
 */
export function writeCancelling(write: RunningWrite, op: { opId: string; cancelling: boolean } | null | undefined): boolean {
  return write.cancelling || (op?.opId === write.opId && op.cancelling);
}

/** Cancel of the running write `running`; disabled once asked. */
export function cancelAction(running: string, cancelling: boolean, cancel: () => void): Action {
  return {
    kind: "run",
    id: "write.cancel",
    label: `Cancel ${running}`,
    short: "Cancel",
    disabled: cancelling ? "Cancelling…" : null,
    preview: null,
    run: cancel,
  };
}
