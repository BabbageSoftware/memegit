/**
 * The repository's own actions: the toolbar's (fetch, pull, push, new branch, stash, pop),
 * the working changes' (stage all, unstage all, commit, amend), the stopped operation's
 * (continue, skip, abort) and the running write's cancel.
 */
import { commands, type RepoId, type Refs_Serialize, type Status } from "../../ipc/bindings";
import { moveEarly, refreshStatus, type FileWrite } from "../changes/statusStore";
import { abort, conflictedFiles, cont, skip, SKIPPABLE } from "../conflicts/finish";
import { OP_NAME } from "../conflicts/labels";
import { oneLine } from "../oplog/text";
import { gatedWrite } from "../layout/gatedWrite";
import type { WriteResult } from "../layout/writeGate";
import { headName, headOid, short, stashPop, type Workbench } from "../refs/actions";
import { fetchRepo, pullRepo } from "../remotes/ops";
import { pushWithForceOffer } from "../remotes/push";
import type { PreviewKey } from "./previewKey";
import type { Action } from "./types";

/**
 * The current branch and its upstream, as the toolbar describes Push; names shown as
 * repository text. Whether the push sets the upstream follows the core's decision
 * (`upstream_configured`), so a configured upstream whose reference was pruned is not
 * described as one to make.
 */
function pushTitle(refs: Refs_Serialize | null): string {
  const head = refs?.head;
  if (!head || !("Branch" in head) || head.Branch === undefined) return "Push the current branch";
  const branch = refs?.locals.find((b) => b.name === head.Branch);
  if (branch?.upstream_configured) {
    return `Push ${oneLine(head.Branch)} to ${branch.upstream ? oneLine(branch.upstream) : "its configured upstream"}`;
  }
  return `Push ${oneLine(head.Branch)} and make the remote branch its upstream`;
}

/** Push's variant: one that sets the upstream when the head branch has none configured, as the core decides. */
function pushPreview(refs: Refs_Serialize | null): PreviewKey {
  const head = refs?.head;
  if (!head || !("Branch" in head) || head.Branch === undefined) return "Push";
  return refs?.locals.find((b) => b.name === head.Branch)?.upstream_configured ? "Push" : "PushSetUpstream";
}

/** Why Fetch, Pull and Push are disabled when the repository has no remote. */
const NO_REMOTE = "Add a remote first: the plus beside REMOTE";

/** Fetch, Pull, Push, New branch…, Stash changes… and Pop (the newest stash), in the toolbar's order. */
export function toolbarActions(bench: Workbench, refs: Refs_Serialize | null, name: string, busy: string | null): Action[] {
  const at = headOid(refs);
  // With the references read and no remote configured, nothing can be fetched, pulled or
  // pushed; before the first read nothing is known, and the core says why if it refuses.
  const remoteDisabled = busy ?? (refs && refs.remote_names.length === 0 ? NO_REMOTE : null);
  // Stashes come newest first.
  const newest = refs?.stashes[0];
  return [
    {
      kind: "run",
      id: "remote.fetch",
      label: "Fetch",
      title: "Fetch every remote and remove remote branches that are gone from it",
      disabled: remoteDisabled,
      preview: "Fetch",
      run: () => fetchRepo(bench.repoId, name),
    },
    {
      kind: "run",
      id: "remote.pull",
      label: "Pull",
      title: "Pull the upstream branch into the current branch, as your Git settings say (merge or rebase)",
      disabled: remoteDisabled,
      preview: "Pull",
      run: () => pullRepo(bench.repoId, name),
    },
    {
      kind: "run",
      id: "remote.push",
      label: "Push",
      title: pushTitle(refs),
      disabled: remoteDisabled,
      preview: pushPreview(refs),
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
