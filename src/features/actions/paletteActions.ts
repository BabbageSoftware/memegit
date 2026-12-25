/**
 * Every action the palette lists, in its order: the toolbar's and the commit box's
 * first, then the working changes', the stopped operation's, the running write's
 * cancel, undo of the newest step, adding a remote, the current branch's set and remove upstream, creating a pull request, publishing to GitHub, a new worktree, the
 * priority branches' dialog, git flow's set up and starts, the reference pickers (choosing the active
 * remote first), the commit picker of an interactive rebase, the selected commit's (the selected run's in
 * their place while a run is selected), the repositories' and the view's. With no workspace shown, only opening, creating, cloning, Settings and showing the
 * notifications.
 */
import { flowPalette } from "../flow/flowActions";
import { publishAction } from "../github/githubActions";
import { openCreatePull, pullEntry } from "../pulls/entry";
import { runningWrite } from "../layout/writeGate";
import { remoteOps } from "../remotes/ops";
import { isUnborn } from "../status/head";
import { stepsOf } from "../steps/store";
import { closeTabAction, notificationsAction, tabBarActions, viewActions } from "./appActions";
import { commitMenuEntries, commitPickers } from "./commitActions";
import { runMenuEntries } from "./runActions";
import type { AppContext, WorkspaceContext } from "./context";
import { priorityDialogAction, refPickers } from "./refActions";
import {
  addRemoteAction,
  amendAction,
  cancelAction,
  commitAction,
  currentUpstreamActions,
  finishActions,
  newWorktreeAction,
  stageAllAction,
  toolbarActions,
  unstageAllAction,
  writeCancelling,
} from "./repoActions";
import { busyTitle } from "./busyTitle";
import type { Action, PaletteEntry } from "./types";
import { undoAction } from "./undoAction";

/**
 * The palette's first-step entries for the app's context `app` and the shown workspace's
 * `ws` (either null while not provided), built from what both hold when called. Write entries
 * take the repository's busy reason (`busyTitle`); the running write's own Cancel is listed
 * only while one runs. Read by the palette's sections and its step two.
 */
export function paletteActions(app: AppContext | null, ws: WorkspaceContext | null): PaletteEntry[] {
  const repos = app ? [...tabBarActions(app), notificationsAction()] : [];
  if (!ws) return repos;

  const bench = ws.bench;
  const repoId = bench.repoId;
  const busy = busyTitle(repoId);
  const refs = bench.refs();
  const status = ws.status();
  const head = refs?.head;
  const unborn = isUnborn(head);
  const [fetch, pull, push, newBranch, stash] = toolbarActions(bench, refs, ws.name, busy);

  const write = runningWrite(repoId);
  const remote = write ? remoteOps().find((o) => o.opId === write.opId && o.ended === null) : undefined;
  const cancel = write ? [cancelAction(write.label, writeCancelling(write, remote), ws.cancelRunning)] : [];

  const selected = ws.selected();
  const run = ws.run?.() ?? null;
  const entries = run ? runMenuEntries(bench, run, busy) : selected ? commitMenuEntries(bench, selected, busy) : [];
  const commit = entries.filter((e): e is Action => e !== "separator");

  // Create pull request…: the current branch's; the workspace opens it when it can.
  const pr = pullEntry(bench, null, busy);
  const createPull = pr && { ...pr, run: () => (ws.openCreatePull ? ws.openCreatePull() : openCreatePull(bench)) };

  const close = app && app.activeId !== null ? [closeTabAction(app.activeId, ws.name, app.closeTab)] : [];

  const present = <T,>(xs: (T | null)[]) => xs.filter((x): x is T => x !== null);
  return [
    fetch,
    pull,
    push,
    commitAction(ws.focusCommitBox),
    newBranch,
    stash,
    amendAction(ws.toggleAmend),
    ...(status ? present([stageAllAction(repoId, status, busy), unstageAllAction(repoId, status, busy, { unborn })]) : []),
    ...finishActions(repoId, status, busy),
    ...cancel,
    undoAction(repoId, stepsOf(repoId), busy),
    addRemoteAction(bench),
    ...currentUpstreamActions(bench, busy),
    ...(createPull ? [createPull] : []),
    publishAction(bench, busy),
    newWorktreeAction(bench),
    priorityDialogAction(bench),
    ...flowPalette(bench, busy),
    ...refPickers(ws, busy),
    ...commitPickers(bench, busy),
    ...commit,
    ...repos,
    ...close,
    ...viewActions(ws),
  ];
}
