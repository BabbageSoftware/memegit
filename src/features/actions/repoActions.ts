/**
 * The repository's own actions: the toolbar's (fetch, pull, push, new branch, stash, pop),
 * fetching every remote, the working changes' (stage all, unstage all, commit, amend), the
 * stopped operation's (continue, skip, abort) and the running write's cancel.
 *
 * Fetch, Pull and Push work with the active remote (`Refs.active_remote`); their tips name
 * it, and the branch, once the references are read. Before that, or with no remote, the
 * tips are those of before the active remote.
 *
 * Every local branch also has `Pull NAME` and `Push NAME` (`branchRemoteActions`), described
 * by the same functions with the branch given: the toolbar is the case "the current branch".
 */
import { commands, type BranchInfo_Serialize as BranchInfo, type RepoId, type Refs_Serialize, type Status } from "../../ipc/bindings";
import { moveEarly, refreshStatus, type FileWrite } from "../changes/statusStore";
import { abort, conflictedFiles, cont, skip, SKIPPABLE } from "../conflicts/finish";
import { OP_NAME } from "../conflicts/labels";
import { oneLine } from "../oplog/text";
import { gatedWrite } from "../layout/gatedWrite";
import type { WriteResult } from "../layout/writeGate";
import { headName, headOid, short, stashPop, type Workbench } from "../refs/actions";
import { fetchAllRepo, fetchRepo, pullBranchRepo, pullRepo } from "../remotes/ops";
import { pushWithForceOffer } from "../remotes/push";
import { previewText } from "../palette/previews";
import type { PreviewKey } from "./previewKey";
import type { Action } from "./types";

/**
 * Where Pull and Push go for local branch `branch` (null: the current branch), as the core
 * decides, once the references are read with an active remote and, for the current branch,
 * HEAD on a branch; null otherwise (the tips are then those of before the active remote). The upstream is on the active remote exactly
 * when its configured remote (`upstream_remote`) is the active remote and its configured
 * branch (`upstream_branch`) is known; any other branch (no upstream, a local one, one on
 * another remote, or one only half configured) goes to the branch of its own name on the
 * active remote. Its tracking name (`upstream`) is never used to decide. A branch with no
 * commits yet is not in `locals`: its upstream is `unborn_upstream`, and it follows the same
 * rule (without one, its own name on the active remote).
 */
function destination(
  refs: Refs_Serialize | null,
  branch: string | null = null,
): { remote: string; name: string; branch: BranchInfo | null; upstreamBranch: string | null } | null {
  const remote = refs?.active_remote ?? null;
  const head = refs?.head;
  if (!refs || remote === null || !head) return null;
  const unborn = "Unborn" in head && head.Unborn !== undefined ? head.Unborn : null;
  if (unborn !== null && (branch === null || branch === unborn)) {
    const up = refs.unborn_upstream;
    return { remote, name: unborn, branch: null, upstreamBranch: up && up.remote === remote ? up.branch : null };
  }
  const name = branch ?? ("Branch" in head && head.Branch !== undefined ? head.Branch : null);
  if (name === null) return null;
  const info = refs.locals.find((b) => b.name === name) ?? null;
  const onActive = info !== null && info.upstream_remote === remote && info.upstream_branch !== null;
  return { remote, name, branch: info, upstreamBranch: onActive ? info.upstream_branch : null };
}

/**
 * The branch (null: the current one) and where it goes, as Push describes it (with an
 * active remote, named); names shown as repository text. Whether the push sets the upstream
 * follows the core's decision (`upstream_configured`), so a configured upstream whose
 * reference was pruned is not described as one to make.
 */
function pushTitle(refs: Refs_Serialize | null, branch: string | null = null): string {
  const head = refs?.head;
  if (branch === null && (!head || !("Branch" in head) || head.Branch === undefined)) return "Push the current branch";
  const to = destination(refs, branch);
  // No active remote: with none configured the button is disabled and shows why; with only
  // remotes that cannot be used, the core refuses the push with these words.
  if (!to) return NO_REMOTE_TO_PUSH;
  const name = oneLine(to.name);
  const remote = oneLine(to.remote);
  if (!to.branch?.upstream_configured) return `Push ${name} to ${remote} and make the remote branch its upstream`;
  if (to.upstreamBranch !== null) return `Push ${name} to ${remote}/${oneLine(to.upstreamBranch)}`;
  // Any other upstream is left as it is; it is named by its tracking branch where there is one.
  const stays = to.branch.upstream ? `; its upstream stays ${oneLine(to.branch.upstream)}` : "";
  return `Push ${name} to ${remote}/${name}${stays}`;
}

/** The core's refusal of a push when there is no remote it can push to. */
const NO_REMOTE_TO_PUSH = "There is no remote to push to. Add a remote first.";

/**
 * What Pull pulls into `branch` (null: the current branch), as the core decides: the
 * upstream's branch when the upstream is on the active remote (`main` tracking
 * `origin/trunk` pulls `trunk`, with `git pull`), else the branch of its own name from the
 * active remote (`fromActive`: `git pull -- <active> refs/heads/<branch>`). Null where
 * `destination` is.
 */
function pullFrom(refs: Refs_Serialize | null, branch: string | null = null): { remote: string; branch: string; fromActive: boolean } | null {
  const to = destination(refs, branch);
  if (!to) return null;
  return to.upstreamBranch !== null
    ? { remote: to.remote, branch: to.upstreamBranch, fromActive: false }
    : { remote: to.remote, branch: to.name, fromActive: true };
}

/**
 * The Pull tip for local branch `branch`; null: the current branch, the toolbar's Pull (as
 * Git's settings say, merge or rebase), whose words the current branch's `Pull NAME` shows
 * too. Any other branch is pulled by a fast-forward only.
 */
function pullTitle(refs: Refs_Serialize | null, branch: string | null = null): string {
  const pull = pullFrom(refs, branch);
  if (branch === null) {
    return pull
      ? `Pull ${oneLine(pull.branch)} from ${oneLine(pull.remote)} into the current branch, as your Git settings say (merge or rebase)`
      : "Pull the upstream branch into the current branch, as your Git settings say (merge or rebase)";
  }
  const name = oneLine(branch);
  return pull ? `Pull ${oneLine(pull.branch)} from ${oneLine(pull.remote)} into ${name} (fast-forward only)` : `Pull into ${name} (fast-forward only)`;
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

/** What Push of `branch` (null: the current one) runs, filled in, where `destination` knows it for a branch with commits; null otherwise. */
function pushCommand(refs: Refs_Serialize | null, key: PreviewKey, branch: string | null = null): string | null {
  const head = refs?.head;
  const to = destination(refs, branch);
  if (!to || !head) return null;
  if (branch === null ? !("Branch" in head) || head.Branch === undefined : to.branch === null) return null;
  return filled(key, to.remote, `refs/heads/${to.name}:refs/heads/${to.upstreamBranch ?? to.name}`);
}

/** What Pull runs, filled in: `git pull` as configured, or the branch of its own name from the active remote. */
function pullCommand(pull: ReturnType<typeof pullFrom>): string | null {
  if (!pull) return null;
  return pull.fromActive ? filled("PullFrom", pull.remote, `refs/heads/${pull.branch}`) : previewText("Pull");
}

/** Push's variant for `branch` (null: the head branch): one that sets the upstream when it has none configured, as the core decides. */
function pushPreview(refs: Refs_Serialize | null, branch: string | null = null): PreviewKey {
  const head = refs?.head;
  const name = branch ?? (head && "Branch" in head && head.Branch !== undefined ? head.Branch : null);
  if (name === null) return "Push";
  return refs?.locals.find((b) => b.name === name)?.upstream_configured ? "Push" : "PushSetUpstream";
}

/** Why Fetch, Pull and Push are disabled when the repository has no remote. */
const NO_REMOTE = "Add a remote first: the plus beside REMOTE";

/** What Fetch did before the active remote, and what Fetch all remotes does. */
const FETCH_EVERY = "Fetch every remote and remove remote branches that are gone from it";

/**
 * Why an action that needs a remote is disabled: a running write; with the references read
 * and no remote configured, nothing can be fetched, pulled or pushed; before the first read
 * nothing is known, and the core says why if it refuses.
 */
export const remoteDisabled = (refs: Refs_Serialize | null, busy: string | null) =>
  busy ?? (refs && refs.remote_names.length === 0 ? NO_REMOTE : null);

/** Fetch, Pull, Push, New branch…, Stash changes… and Pop (the newest stash), in the toolbar's order. */
export function toolbarActions(bench: Workbench, refs: Refs_Serialize | null, name: string, busy: string | null): Action[] {
  const at = headOid(refs);
  const needsRemote = remoteDisabled(refs, busy);
  const active = refs?.active_remote ?? null;
  const pull = pullFrom(refs);
  const push = pushPreview(refs);
  // Stashes come newest first.
  const newest = refs?.stashes[0];
  return [
    {
      kind: "run",
      id: "remote.fetch",
      label: "Fetch",
      title: active !== null ? `Fetch ${oneLine(active)} and remove remote branches that are gone from it` : FETCH_EVERY,
      disabled: needsRemote,
      preview: "Fetch",
      // The active remote is all Fetch needs, on any HEAD.
      command: active !== null ? filled("Fetch", active, null) : null,
      run: () => fetchRepo(bench.repoId, name),
    },
    {
      kind: "run",
      id: "remote.pull",
      label: "Pull",
      title: pullTitle(refs),
      disabled: needsRemote,
      preview: pull?.fromActive ? "PullFrom" : "Pull",
      command: pullCommand(pull),
      run: () => pullRepo(bench.repoId, name),
    },
    {
      kind: "run",
      id: "remote.push",
      label: "Push",
      title: pushTitle(refs),
      disabled: needsRemote,
      preview: push,
      command: pushCommand(refs, push),
      run: () => pushWithForceOffer(bench, name),
    },
    {
      kind: "run",
      id: "branch.new",
      label: "New branch…",
      short: "Branch",
      title: `Create a branch at ${oneLine(headName(refs?.head))}`,
      disabled: busy ?? (at ? null : "There is no commit to branch from yet"),
      preview: "BranchCreateSwitch",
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
 * `Pull NAME` and `Push NAME` for local branch `branch`, current or not: the reference
 * menu's (left panel, graph label) and, through it, the palette's. Where each goes is the
 * toolbar's own description with the branch given. Pull runs the core's `pull_branch`,
 * which pulls the current branch as the toolbar's Pull does and any other by a fast-forward
 * only; Push pushes that branch, with the same offer to force it.
 */
export function branchRemoteActions(bench: Workbench, branch: string, busy: string | null): [Action, Action] {
  const refs = bench.refs();
  const disabled = remoteDisabled(refs, busy);
  const head = refs?.head;
  const current = head !== undefined && headName(head) === branch && !("Detached" in head && head.Detached !== undefined);
  const pull = pullFrom(refs, branch);
  const push = pushPreview(refs, branch);
  return [
    {
      kind: "run",
      id: "ref.pull",
      label: `Pull ${branch}`,
      title: pullTitle(refs, current ? null : branch),
      disabled,
      preview: current ? (pull?.fromActive ? "PullFrom" : "Pull") : "PullBranchFetch",
      command: current ? pullCommand(pull) : pull && filled("PullBranchFetch", pull.remote, `refs/heads/${pull.branch}`),
      run: () => pullBranchRepo(bench.repoId, branch),
    },
    {
      kind: "run",
      id: "ref.push",
      label: `Push ${branch}`,
      title: pushTitle(refs, branch),
      disabled,
      preview: push,
      command: pushCommand(refs, push, branch),
      run: () => pushWithForceOffer(bench, branch, branch),
    },
  ];
}

/** Fetch all remotes: the palette's, for what Fetch did before the active remote. */
export function fetchAllAction(bench: Workbench, refs: Refs_Serialize | null, name: string, busy: string | null): Action {
  return {
    kind: "run",
    id: "remote.fetchAll",
    label: "Fetch all remotes",
    title: FETCH_EVERY,
    disabled: remoteDisabled(refs, busy),
    preview: "FetchAll",
    run: () => fetchAllRepo(bench.repoId, name),
  };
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
  return gatedWrite(repoId, label, (opId) => send(repoId, paths, opId), { refresh: false }).then((r) => {
    if (r === null || (panel && !panel.alive())) return r;
    if (r.ok) moveEarly(repoId, fileWrite, paths);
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
  return [
    {
      kind: "run",
      id: "op.continue",
      label: `Continue the ${name}`,
      short: "Continue",
      disabled: busy ?? (conflicted > 0 ? `Resolve ${conflictedFiles(conflicted)} first` : null),
      preview: `${op}Continue`,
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
