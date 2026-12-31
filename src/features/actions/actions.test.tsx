/**
 * The action definitions as the surfaces read them: the reference, commit and run menus'
 * entries, the palette's list and pickers, the toolbar's and the Pull menu's tips, previews
 * and filled-in commands, the scope and view actions, the busy reason a running write puts on
 * every write, repository text in titles, and the published app and workspace contexts.
 */
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { GraphScope, OpKind, Refs_Serialize, Status } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  status: vi.fn(),
  merge: vi.fn(),
  branchSwitch: vi.fn(),
  // A menu asks for the forecast of the item with the focus.
  forecast: vi.fn(() => Promise.resolve("Unknown")),
  // The core's own templates of the remote commands (`preview.rs`), as it gives them.
  previewTemplates: vi.fn(() =>
    Promise.resolve(
      (
        [
          ["Fetch", "fetch --prune --progress -- <remote>"],
          ["Pull", "pull --progress"],
          ["PullFrom", "pull --progress -- <remote> <refspec>"],
          ["Push", "push --progress --porcelain --no-follow-tags -- <remote> <refspec>"],
          ["PushSetUpstream", "push --progress --porcelain --no-follow-tags --set-upstream -- <remote> <refspec>"],
        ] as const
      )
        .map(([key, rest]) => ({ key: key as string, template: `git -c protocol.ext.allow=never -c protocol.fd.allow=never ${rest}` }))
        .concat([
          { key: "RebaseContinueAmend", template: "git commit --amend --only --allow-empty -F <file>" },
          { key: "RebaseContinue", template: "git rebase --continue" },
        ]),
    ),
  ),
}));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  return { commands, events: { stepsChanged: { listen: () => Promise.resolve(() => {}) }, repoChanged: quiet, repoGone: quiet } };
});

import { askChanges, onChangesRequest } from "../changes/requests";
import type { GraphHandle, GraphInfo } from "../graph/GraphCanvas";
import { NO_EMAIL } from "../graph/limitText";
import { runWrite } from "../layout/writeGate";
import { headName, type CommitTarget, type Workbench } from "../refs/actions";
import { RefMenu, type RefTarget } from "../refs/RefMenu";
import { commitMenuEntries } from "./commitActions";
import { useProvideWorkspace, workspaceContext, type AppContext, type WorkspaceContext } from "./context";
import { paletteActions } from "./paletteActions";
import { closeInbox, inboxOpen } from "../notify/Inbox";
import { refMenuEntries, refPickers, switchOnDoubleClick } from "./refActions";
import { viewActions } from "./appActions";
import { finishActions, toolbarActions } from "./repoActions";
import { loadPreviews, resetPreviewsForTests } from "../palette/previews";
import { fastForwardChoices, readFastForward } from "../settings/fastForward";
import { busyText, toMenuItem, type Action, type Entry, type PaletteEntry, type RefPicker } from "./types";

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));
const oid = (c: string) => c.repeat(40);

const REFS: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    { name: "feat", oid: oid("b"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
    { name: "main", oid: oid("a"), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", ahead: 0, behind: 0, is_head: true, worktree: null },
    { name: "x", oid: oid("e"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
  ],
  remotes: [
    { name: "origin/main", oid: oid("a") },
    { name: "origin/x", oid: oid("e") },
    { name: "origin/y", oid: oid("e") },
  ],
  tags: [{ name: "v1", oid: oid("f") }],
  stashes: [{ index: 0, message: "WIP on main: tidy", oid: oid("c") }],
  remote_names: ["origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
};

const bench: Workbench = {
  repoId: 1,
  refs: () => REFS,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
};

const CHANGED: Status = {
  staged: [{ path: "s.txt", old_path: null, kind: "Modified" }],
  unstaged: [{ path: "u.txt", old_path: null, kind: "Modified" }],
  conflicted: [],
  in_progress: null,
};

function workspace(over: Partial<WorkspaceContext> = {}): WorkspaceContext {
  return {
    bench,
    name: "alpha",
    status: () => CHANGED,
    selected: () => null,
    graph: () => null,
    showFileDiff: vi.fn(),
    focusCommitBox: vi.fn(),
    toggleAmend: vi.fn(),
    focusCommitSearch: vi.fn(),
    backToWorkingChanges: vi.fn(),
    cancelRunning: vi.fn(),
    ...over,
  };
}

const app: AppContext = {
  tabs: [{ id: 1, name: "alpha", path: "/r/alpha", head: { Branch: "main" } }],
  activeId: 1,
  recent: [],
  openRepo: vi.fn(),
  initRepo: vi.fn(),
  cloneRepo: vi.fn(),
  openSettings: vi.fn(),
  activateTab: vi.fn(),
  closeTab: vi.fn(),
  openRecent: vi.fn(),
};

const TARGETS: RefTarget[] = [
  { kind: "Local", name: "feat", oid: oid("b"), isHead: false },
  { kind: "Local", name: "main", oid: oid("a"), isHead: true },
  { kind: "Remote", name: "origin/y", oid: oid("e") },
  { kind: "Tag", name: "v1", oid: oid("f") },
  { kind: "Stash", index: 0, oid: oid("c"), message: "WIP on main: tidy" },
];

const actionsOf = (entries: Entry[]) => entries.filter((e): e is Action => e !== "separator");
const labels = (entries: PaletteEntry[]) => entries.map((e) => e.label);
const byLabel = (entries: PaletteEntry[], label: string) => entries.find((e) => e.label === label);

let release: (() => void) | null = null;

beforeEach(() => {
  vi.clearAllMocks();
  commands.status.mockResolvedValue(CHANGED);
});
afterEach(async () => {
  cleanup();
  release?.();
  release = null;
  await settle();
});

test("the reference menu shows exactly refMenuEntries", () => {
  for (const target of TARGETS) {
    render(<RefMenu bench={bench} target={target} x={0} y={0} onClose={() => {}} />);
    const shown = screen.getAllByRole("menuitem").map((m) => m.textContent);
    expect(shown).toEqual(actionsOf(refMenuEntries(bench, target, null)).map((a) => a.label));
    cleanup();
  }
});

test("refMenuEntries names the variant of its target", () => {
  const switchOf = (name: string) =>
    actionsOf(refMenuEntries(bench, { kind: "Remote", name, oid: oid("e") }, null)).find((a) => a.label === `Switch to ${name}`)!;
  expect(switchOf("origin/x").preview).toBe("SwitchLocal");
  expect(switchOf("origin/y").preview).toBe("SwitchTrack");
  const commit: CommitTarget = { oid: oid("d"), summary: "Fix it", isMerge: false };
  // The asking reset always ends in the hard reset.
  const ask = actionsOf(commitMenuEntries(bench, commit, null)).find((a) => a.id === "commit.reset.ask")!;
  expect(ask.preview).toBe("ResetHard");
  expect(ask.label).toBe("Reset main here…");
  expect(ask.title).toBe("Moves the branch; asks what happens to your work");
  expect(actionsOf(commitMenuEntries(bench, commit, null)).some((a) => a.id === "commit.reset.hard")).toBe(false);
});

test("a remote named with a slash: the switch's local branch is the part after the longest remote name, as the core takes it", async () => {
  // Remotes `team` and `team/alice`: `team/alice/x` is `team/alice`'s branch `x`, not `team`'s `alice/x`.
  const refs: Refs_Serialize = {
    ...REFS,
    head: { Branch: "x" },
    remotes: [
      { name: "team/alice/x", oid: oid("e") },
      { name: "team/alice/y", oid: oid("e") },
    ],
    remote_names: ["team", "team/alice"],
    active_remote: "team",
  };
  const slashBench: Workbench = { ...bench, refs: () => refs };
  const switchOf = (name: string) =>
    actionsOf(refMenuEntries(slashBench, { kind: "Remote", name, oid: oid("e") }, null)).find((a) => a.id === "ref.switch")!;
  expect(switchOf("team/alice/x").preview).toBe("SwitchLocal");
  expect(switchOf("team/alice/y").preview).toBe("SwitchTrack");
  // A double-click on the current branch's remote branch does nothing.
  commands.branchSwitch.mockResolvedValue("Done");
  switchOnDoubleClick(slashBench, { kind: "Remote", name: "team/alice/x", oid: oid("e") });
  await settle();
  expect(commands.branchSwitch).not.toHaveBeenCalled();
});

test("pickers accept what the menus act on and run the menu's item", async () => {
  commands.merge.mockResolvedValue("Done");
  const merge = refPickers(workspace(), null).find((p) => p.label === "Merge into main…")!;
  expect(merge.stepTitle).toBe("Merge into main: choose a branch");
  expect(merge.accepts(TARGETS[0])).toBe(true);
  expect(merge.accepts({ kind: "Remote", name: "origin/main", oid: oid("a") })).toBe(true);
  expect(merge.accepts(TARGETS[3])).toBe(true);
  expect(merge.accepts(TARGETS[1])).toBe(false);
  const item = merge.forTarget(TARGETS[0]);
  expect(item.label).toBe("Merge feat into main");
  item.run();
  await settle();
  expect(commands.merge).toHaveBeenCalledWith(1, "refs/heads/feat", expect.any(String));
});

test("paletteActions lists the fixed order first", () => {
  expect(labels(paletteActions(app, workspace())).slice(0, 6)).toEqual([
    "Fetch",
    "Pull",
    "Push",
    "Commit…",
    "New branch…",
    "Stash changes…",
  ]);
});

test("the palette closes the active tab with the words of its ×", () => {
  const close = byLabel(paletteActions(app, workspace()), "Close alpha") as Action;
  expect([close.id, close.disabled, close.preview]).toEqual(["repo.close", null, null]);
  close.run();
  expect(app.closeTab).toHaveBeenCalledWith(1);
});

test("HEAD's name is its branch's, an unborn one's too; HEAD when detached or not known", () => {
  expect([headName({ Branch: "main" }), headName({ Unborn: "trunk" }), headName({ Detached: oid("a") }), headName(null), headName(undefined)]).toEqual([
    "main",
    "trunk",
    "HEAD",
    "HEAD",
    "HEAD",
  ]);
});

test("with no workspace only the app actions are listed", () => {
  expect(labels(paletteActions(app, null))).toEqual(["Open a repository…", "New repository…", "Clone a repository…", "Settings", "Show notifications"]);
});

test("Show notifications opens the inbox, with or without a workspace", () => {
  for (const ws of [null, workspace()]) {
    act(() => closeInbox());
    const entry = byLabel(paletteActions(app, ws), "Show notifications") as Action;
    expect(entry.id).toBe("notifications.show");
    expect(entry.disabled).toBeNull();
    expect(entry.preview).toBeNull();
    act(() => entry.run());
    expect(inboxOpen()).toBe(true);
  }
  act(() => closeInbox());
});

test("commit actions are listed only with a selected commit", () => {
  expect(labels(paletteActions(app, workspace())).some((l) => l.startsWith("Cherry-pick"))).toBe(false);
  const selected = () => ({ oid: oid("a"), summary: "Start", isMerge: false });
  expect(labels(paletteActions(app, workspace({ selected })))).toContain("Cherry-pick aaaaaaa");
});

test("a busy repository disables every write with the menus' reason", async () => {
  runWrite(1, "Pushing alpha", () => new Promise<void>((r) => (release = r)));
  const entries = paletteActions(app, workspace());
  const reason = "Wait for “Pushing alpha” to finish";
  expect(byLabel(entries, "Fetch")!.disabled).toBe(reason);
  expect(byLabel(entries, "Merge into main…")!.disabled).toBe(reason);
  expect(byLabel(entries, "Stage all")!.disabled).toBe(reason);
  expect(byLabel(entries, "Commit…")!.disabled).toBeNull();
  for (const label of ["Show terminal", "Show operation log", "Search commits"]) {
    expect(byLabel(entries, label)!.disabled).toBeNull();
  }
});

test("askChanges is held until a panel takes it", () => {
  askChanges(7, { kind: "showFile", side: "Staged", path: "a.txt" });
  const focus = vi.fn();
  const stopFocus = onChangesRequest(7, ["focusMessage"], focus);
  expect(focus).not.toHaveBeenCalled();
  const show = vi.fn();
  const stop = onChangesRequest(7, ["showFile"], show);
  expect(show).toHaveBeenCalledTimes(1);
  expect(show).toHaveBeenCalledWith({ kind: "showFile", side: "Staged", path: "a.txt" });
  stop();
  const again = vi.fn();
  onChangesRequest(7, ["showFile"], again)();
  expect(again).not.toHaveBeenCalled();
  stopFocus();
});

function Provides({ ctx }: { ctx: WorkspaceContext }) {
  useProvideWorkspace(ctx);
  return null;
}

test("the provided workspace is withdrawn only by its own unmount", () => {
  const a = workspace({ name: "a" });
  const b = workspace({ name: "b" });
  const first = render(<Provides ctx={a} />);
  expect(workspaceContext()).toBe(a);
  const second = render(<Provides ctx={b} />);
  expect(workspaceContext()).toBe(b);
  first.unmount();
  expect(workspaceContext()).toBe(b);
  second.unmount();
  expect(workspaceContext()).toBeNull();
});

/** `main`'s upstream is configured, but its tracking reference was pruned. */
const pruned: Refs_Serialize = {
  ...REFS,
  locals: REFS.locals.map((b) => (b.name === "main" ? { ...b, upstream: null, upstream_configured: true } : b)),
};

/** Each action's id and the preview key it names, in order. */
const keysOf = (entries: (Entry | PaletteEntry)[]) => entries.filter((e): e is Action | PaletteEntry => e !== "separator").map((a) => [a.id, a.preview]);

test("every action names the preview key of what it runs", () => {
  // The merge's preview once the fast-forward setting is known: off.
  readFastForward(false, fastForwardChoices());
  const ws = workspace({ selected: () => ({ oid: oid("d"), summary: "Fix it", isMerge: false }) });
  const VIEW = [
    ["view.terminal", null],
    ["view.oplog", null],
    ["view.collapse", null],
    ["view.search", null],
    ["view.scope.all", null],
    ["view.scope.branch", null],
    ["view.scope.mine", null],
    ["view.back", null],
  ];
  expect(keysOf(paletteActions(app, ws))).toEqual([
    ["remote.fetch", "Fetch"],
    // Pull's first run: the fetch of the upstream's remote.
    ["remote.pull", "Fetch"],
    ["remote.push", "Push"],
    ["changes.commit", "Commit"],
    ["branch.new", "BranchCreateSwitchNoTrack"],
    ["stash.save", "StashSave"],
    ["changes.amend", "CommitAmend"],
    ["changes.stageAll", "Stage"],
    ["changes.unstageAll", "Unstage"],
    ["undo.newest", null],
    ["remote.add", "RemoteAdd"],
    // Changed on purpose (remotes design): Fetch is every remote, so the palette's own
    // "Fetch all remotes" is gone; the current branch's upstream can be set and removed.
    ["branch.setUpstream", "UpstreamSet"],
    ["branch.unsetUpstream", "UpstreamUnset"],
    // Runs no Git command until its push, which has its own.
    ["github.createPullRequest", null],
    ["github.publish", null],
    ["worktree.add", "WorktreeAdd"],
    ["branch.priority", null],
    ["flow.setup", "FlowConfig"],
    ["remote.setActive", "RemoteSetActive"],
    ["remote.rename", "RemoteRename"],
    ["remote.setAddress", "RemoteSetAddress"],
    ["remote.remove", "RemoteRemove"],
    ["ref.switch", "SwitchLocal"],
    ["ref.merge", "Merge"],
    ["ref.rebase", "Rebase"],
    ["ref.rebaseInteractive", "RebaseInteractive"],
    ["ref.resetTo", "ResetHard"],
    ["ref.pull", "PullBranchFetch"],
    ["ref.push", "Push"],
    ["ref.branch", "BranchCreateSwitchNoTrack"],
    ["ref.rename", "BranchRename"],
    ["ref.delete", "BranchDelete"],
    ["ref.checkout", "CheckoutDetached"],
    ["tag.push", "PushTag"],
    ["stash.apply", "StashApply"],
    ["stash.pop", "StashPop"],
    ["stash.drop", "StashDrop"],
    ["rebase.interactive", "RebaseInteractive"],
    ["commit.cherryPick", "CherryPick"],
    ["commit.revert", "Revert"],
    ["commit.reset.ask", "ResetHard"],
    ["commit.reset.soft", "ResetSoft"],
    ["commit.reset.mixed", "ResetMixed"],
    ["commit.rebaseInteractive", "RebaseInteractive"],
    ["commit.branch", "BranchCreateSwitchNoTrack"],
    ["commit.checkout", "CheckoutDetached"],
    ["repo.open", null],
    ["repo.new", null],
    ["repo.clone", "Clone"],
    ["app.settings", null],
    ["notifications.show", null],
    ["repo.close", null],
    ...VIEW,
  ]);

  // With a run selected, the run's entries stand where the selected commit's stood.
  const runCommit = (c: string, row: number) => ({ oid: oid(c), row, summary: `summary ${c}`, author: "ana", time: 0, is_merge: false });
  const run = () => ({ anchor: oid("d"), commits: [runCommit("d", 1), runCommit("c", 2)], capped: false });
  const withRun = keysOf(paletteActions(app, workspace({ selected: ws.selected, run })));
  const plain = keysOf(paletteActions(app, ws));
  const first = plain.findIndex(([id]) => id === "commit.cherryPick");
  const commitKeys = plain.filter(([id]) => String(id).startsWith("commit."));
  expect(withRun).toEqual([
    ...plain.slice(0, first),
    ["run.cherryPick", "CherryPickRun"],
    ["run.squash", "RebaseInteractive"],
    ["run.drop", "RebaseInteractive"],
    ["run.rebaseInteractive", "RebaseInteractive"],
    ["run.copyIds", null],
    ...plain.slice(first + commitKeys.length),
  ]);
  // Without a run (none, or the context has no run), the list is as above.
  expect(keysOf(paletteActions(app, workspace({ selected: ws.selected, run: () => null })))).toEqual(plain);

  // Push sets the upstream when the head branch has none configured.
  const noUpstream: Refs_Serialize = { ...REFS, locals: REFS.locals.map((b) => ({ ...b, upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null })) };
  const pushOf = (refs: Refs_Serialize) => paletteActions(app, workspace({ bench: { ...bench, refs: () => refs } })).find((a) => a.id === "remote.push")!.preview;
  expect(pushOf(REFS)).toBe("Push");
  expect(pushOf(noUpstream)).toBe("PushSetUpstream");
  // Configured, but its tracking reference is gone (pruned): the core pushes without
  // setting the upstream, so the row names plain Push.
  expect(pushOf(pruned)).toBe("Push");

  // Git flow: set up until it is, then its settings, the three starts and the finish picker, after the priority branches.
  const flowAfterPriority = (refs: Refs_Serialize) => {
    const list = paletteActions(app, workspace({ bench: { ...bench, refs: () => refs } }));
    const at = list.findIndex((a) => a.id === "branch.priority");
    return list.slice(at + 1).filter((a) => a.id.startsWith("flow.")).map((a) => [a.id, a.label, a.preview]);
  };
  expect(flowAfterPriority(REFS)).toEqual([["flow.setup", "Git flow: set up…", "FlowConfig"]]);
  const FLOW = { production: "main", development: "develop", feature: "feature/", release: "release/", hotfix: "hotfix/", version_tag: "", state: "Ready" as const };
  // Each opens a dialog and shows the key of the write it runs; a finish is several writes, each shown as its own step.
  expect(flowAfterPriority({ ...REFS, flow: FLOW })).toEqual([
    ["flow.setup", "Git flow: settings…", "FlowConfig"],
    ["flow.start.feature", "Git flow: start a feature…", "BranchCreateSwitchNoTrack"],
    ["flow.start.release", "Git flow: start a release…", "BranchCreateSwitchNoTrack"],
    ["flow.start.hotfix", "Git flow: start a hotfix…", "BranchCreateSwitchNoTrack"],
    ["flow.finish", "Git flow: finish a branch…", null],
  ]);
  expect(flowAfterPriority({ ...REFS, flow: { ...FLOW, state: { MissingBranch: "develop" } } })).toEqual([["flow.setup", "Git flow: settings…", "FlowConfig"]]);

  // An unborn HEAD: Unstage all is the unborn variant, and nothing merges or rebases.
  const unborn: Refs_Serialize = { head: { Unborn: "main" }, locals: [], remotes: REFS.remotes, tags: REFS.tags, stashes: [], remote_names: [], active_remote: null, unborn_upstream: null, worktrees: [] };
  const unbornBench = { ...bench, refs: () => unborn };
  const unbornKeys = keysOf(paletteActions(app, workspace({ bench: unbornBench })));
  expect(unbornKeys).toContainEqual(["changes.unstageAll", "UnstageUnborn"]);
  expect(unbornKeys.map(([id]) => id)).not.toContain("ref.merge");
  expect(unbornKeys.map(([id]) => id)).not.toContain("rebase.interactive");
  expect(unbornKeys.map(([id]) => id)).not.toContain("ref.rebaseInteractive");
  expect(keysOf(refMenuEntries(unbornBench, { kind: "Remote", name: "origin/y", oid: oid("e") }, null))).toEqual([
    ["ref.switch", "SwitchTrack"],
    ["ref.branch", "BranchCreateSwitchNoTrack"],
  ]);

  // Each reference kind's menu.
  const menu = (t: RefTarget) => keysOf(refMenuEntries(bench, t, null));
  expect(menu(TARGETS[0])).toEqual([
    ["ref.switch", "SwitchLocal"],
    ["ref.merge", "Merge"],
    ["ref.rebase", "Rebase"],
    ["ref.rebaseInteractive", "RebaseInteractive"],
    ["ref.resetTo", "ResetHard"],
    ["ref.pull", "PullBranchFetch"],
    ["ref.push", "PushSetUpstream"],
    ["branch.setUpstream", "UpstreamSet"],
    ["ref.branch", "BranchCreateSwitchNoTrack"],
    ["ref.newWorktree", "WorktreeAdd"],
    ["ref.rename", "BranchRename"],
    ["ref.delete", "BranchDelete"],
    ["branch.priority.add", null],
    ["branch.priority", null],
  ]);
  expect(menu(TARGETS[1])).toEqual([
    ["ref.pull", "Fetch"],
    ["ref.push", "Push"],
    ["branch.setUpstream", "UpstreamSet"],
    ["branch.unsetUpstream", "UpstreamUnset"],
    ["github.createPullRequest", null],
    ["ref.branch", "BranchCreateSwitchNoTrack"],
    ["ref.rename", "BranchRename"],
    ["branch.priority.add", null],
    ["branch.priority", null],
  ]);
  for (const [name, key] of [
    ["origin/y", "SwitchTrack"],
    ["origin/x", "SwitchLocal"],
  ]) {
    expect(menu({ kind: "Remote", name, oid: oid("e") })).toEqual([
      ["ref.switch", key],
      ["ref.merge", "Merge"],
      ["ref.rebase", "Rebase"],
      ["ref.rebaseInteractive", "RebaseInteractive"],
      ["ref.resetTo", "ResetHard"],
      ["ref.branch", "BranchCreateSwitchNoTrack"],
      // A branch of the active remote: Create pull request from main into it.
      ["github.createPullRequest", null],
      ["ref.deleteRemote", "DeleteRemoteBranch"],
    ]);
  }
  expect(menu(TARGETS[3])).toEqual([
    ["ref.merge", "Merge"],
    ["ref.rebase", "Rebase"],
    ["ref.rebaseInteractive", "RebaseInteractive"],
    ["ref.resetTo", "ResetHard"],
    ["ref.branch", "BranchCreateSwitchNoTrack"],
    ["ref.checkout", "CheckoutDetached"],
    ["tag.push", "PushTag"],
  ]);
  expect(menu(TARGETS[4])).toEqual([
    ["stash.apply", "StashApply"],
    ["stash.pop", "StashPop"],
    ["stash.drop", "StashDrop"],
  ]);
  const worktree = { kind: "Worktree", path: "/r/a-b", name: "a-b", branch: "b", isMain: false, isCurrent: false, locked: false, missing: false } as const;
  expect(menu(worktree)).toEqual([
    ["worktree.open", null],
    ["worktree.remove", "WorktreeRemove"],
  ]);

  // Each kind of stopped operation.
  const stopped = (op: OpKind) => keysOf(paletteActions(app, workspace({ status: () => ({ ...CHANGED, in_progress: op }) }))).filter(([id]) => String(id).startsWith("op."));
  expect(stopped("Merge")).toEqual([
    ["op.continue", "MergeContinue"],
    ["op.abort", "MergeAbort"],
  ]);
  for (const op of ["Rebase", "CherryPick", "Revert"] as const) {
    expect(stopped(op)).toEqual([
      ["op.continue", `${op}Continue`],
      ["op.skip", `${op}Skip`],
      ["op.abort", `${op}Abort`],
    ]);
  }
  // A rebase stopped where a hook or signing refused the typed message: Continue amends the
  // message first, and its preview says so.
  const refused = (message_refused: boolean) =>
    keysOf(
      paletteActions(
        app,
        workspace({ status: () => ({ ...CHANGED, in_progress: "Rebase", rebase_step: { number: 1, total: 2, drops_joined: false, message_refused } }) }),
      ),
    ).filter(([id]) => id === "op.continue");
  expect(refused(true)).toEqual([["op.continue", "RebaseContinueAmend"]]);
  expect(refused(false)).toEqual([["op.continue", "RebaseContinue"]]);
});

test("titles and busy reasons that hold repository text show it with its marks", () => {
  const evil = "evil\u202Eabc";
  const refs: Refs_Serialize = {
    ...REFS,
    head: { Branch: evil },
    locals: [{ name: evil, oid: oid("a"), upstream: `origin/${evil}`, upstream_configured: true, upstream_remote: "origin", upstream_branch: evil, ahead: 0, behind: 0, is_head: true, worktree: null }],
  };
  const evilBench = { ...bench, refs: () => refs };
  const titles = [
    ...toolbarActions(evilBench, refs, "alpha", null).map((a) => a.title),
    ...actionsOf(commitMenuEntries(evilBench, { oid: oid("d"), summary: "Fix it", isMerge: false }, null)).map((a) => a.title),
    toolbarActions(evilBench, { ...refs, locals: [] }, "alpha", null)[2].title,
    busyText(`Pushing ${evil}`),
  ];
  expect(titles.filter((t) => t?.includes("evil")).length).toBeGreaterThanOrEqual(5);
  for (const t of titles) expect(t ?? "").not.toContain("\u202E");
  expect(titles).toContain("Push evil[U+202E]abc to origin/evil[U+202E]abc");
  expect(titles).toContain("Wait for “Pushing evil[U+202E]abc” to finish");
});

test("a pruned upstream: Push neither sets the upstream nor says it will, as the core decides", () => {
  const [, , push] = toolbarActions({ ...bench, refs: () => pruned }, pruned, "alpha", null);
  expect(push.preview).toBe("Push");
  // The configured upstream is where it goes.
  expect(push.title).toBe("Push main to origin/main");
  const [, , none] = toolbarActions(bench, { ...REFS, locals: REFS.locals.map((b) => ({ ...b, upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null })) }, "alpha", null);
  expect(none.preview).toBe("PushSetUpstream");
  // Changed on purpose (remotes design): with no upstream, Push asks where.
  expect(none.title).toBe("Push main… (choose where)");
});

// The graph's scope.

const SCOPE_IDS = ["view.scope.all", "view.scope.branch", "view.scope.mine"];
const scopeActions = (ws: WorkspaceContext) => viewActions(ws).filter((a) => SCOPE_IDS.includes(a.id));
const shown = (scope: GraphScope, email: string | null = "me@example.com"): GraphInfo => ({ scope, limit: 1000, email });
const disabledOf = (ws: WorkspaceContext) => Object.fromEntries(scopeActions(ws).map((a) => [a.id, a.disabled]));

test("the three scope actions follow Search commits, run no Git command, and say what they show", () => {
  const ws = workspace({ graphInfo: () => shown("All") });
  const ids = viewActions(ws).map((a) => a.id);
  expect(ids.slice(ids.indexOf("view.search"), ids.indexOf("view.search") + 4)).toEqual(["view.search", ...SCOPE_IDS]);
  for (const a of scopeActions(ws)) {
    expect(a.preview).toBeNull();
    expect(a.command).toBeUndefined();
  }
  expect(scopeActions(ws).map((a) => a.label)).toEqual(["Graph: show all commits", "Graph: show current branch", "Graph: show my commits"]);
});

test("the scope shown is disabled as already shown; the others set their scope on the graph", () => {
  const setScope = vi.fn();
  const handle = { setScope } as unknown as GraphHandle;
  const cases: [GraphScope, string][] = [
    ["All", "view.scope.all"],
    ["CurrentBranch", "view.scope.branch"],
    ["Mine", "view.scope.mine"],
  ];
  for (const [scope, id] of cases) {
    const ws = workspace({ graph: () => handle, graphInfo: () => shown(scope) });
    expect(disabledOf(ws)).toEqual(Object.fromEntries(SCOPE_IDS.map((i) => [i, i === id ? "Already shown." : null])));
    for (const [other, otherId] of cases) {
      if (otherId === id) continue;
      setScope.mockClear();
      scopeActions(ws).find((a) => a.id === otherId)!.run();
      expect(setScope).toHaveBeenCalledExactlyOnceWith(other);
    }
  }
});

test("show my commits needs user.email, unless Mine is already shown", () => {
  expect(disabledOf(workspace({ graphInfo: () => shown("All", null) }))).toEqual({
    "view.scope.all": "Already shown.",
    "view.scope.branch": null,
    "view.scope.mine": NO_EMAIL,
  });
  expect(disabledOf(workspace({ graphInfo: () => shown("CurrentBranch", null) }))["view.scope.mine"]).toBe(NO_EMAIL);
  expect(disabledOf(workspace({ graphInfo: () => shown("Mine", null) }))["view.scope.mine"]).toBe("Already shown.");
});

test("before the graph has reported, every scope action waits for the history", () => {
  const loading = Object.fromEntries(SCOPE_IDS.map((i) => [i, "The history is still loading."]));
  expect(disabledOf(workspace())).toEqual(loading);
  expect(disabledOf(workspace({ graphInfo: () => null }))).toEqual(loading);
});

// The active remote.

describe("the active remote", () => {
  /** `main` tracks origin/main; `fork` and `origin` are configured. */
  const withActive = (active: string | null, over: Partial<Refs_Serialize> = {}): Refs_Serialize => ({
    ...REFS,
    remote_names: ["fork", "origin"],
    active_remote: active,
    ...over,
  });
  // Changed on purpose (remotes design): push and pull follow the branch's upstream, never
  // the active remote; Fetch fetches every remote; Pull says the saved pull.
  const PULL = (from: string, into: string) => `Pull ${from} into ${into} (fast-forward if possible)`;
  const FETCH = "Fetch every remote and remove remote branches that are gone from it";

  test("the toolbar's tips and previews name what the core pushes and pulls, from the branch's upstream", () => {
    type Upstream = Pick<Refs_Serialize["locals"][number], "upstream" | "upstream_configured" | "upstream_remote" | "upstream_branch">;
    const up = (upstream: string | null, remote: string | null, branch: string | null, configured = true): Upstream => ({
      upstream,
      upstream_configured: configured,
      upstream_remote: remote,
      upstream_branch: branch,
    });
    /** `main`'s upstream set to `u`, with `active` the active remote. */
    const with_ = (active: string, u: Upstream, remote_names = ["fork", "origin"]) =>
      withActive(active, { remote_names, locals: REFS.locals.map((b) => (b.is_head ? { ...b, ...u } : b)) });
    const ASK = "Push main… (choose where)";
    const NONE = "main has no upstream. Set one from its menu.";
    // [case, refs, Push tip, Push preview, Pull tip (or its disabled reason), Pull preview]
    const cases: [string, Refs_Serialize, string, string, string, string][] = [
      ["no upstream, origin", with_("origin", up(null, null, null, false)), ASK, "PushSetUpstream", NONE, "Fetch"],
      ["no upstream, fork", with_("fork", up(null, null, null, false)), ASK, "PushSetUpstream", NONE, "Fetch"],
      ["origin/main, origin", with_("origin", up("origin/main", "origin", "main")), "Push main to origin/main", "Push", PULL("origin/main", "main"), "Fetch"],
      // The active remote decides nothing.
      ["origin/main, fork", with_("fork", up("origin/main", "origin", "main")), "Push main to origin/main", "Push", PULL("origin/main", "main"), "Fetch"],
      // Changed on purpose (push where): an upstream under another name is not pushed to
      // unasked; Push asks where and makes the branch chosen the upstream. Pull still follows it.
      ["origin/trunk, fork", with_("fork", up("origin/trunk", "origin", "trunk")), ASK, "PushSetUpstream", PULL("origin/trunk", "main"), "Fetch"],
      // Its tracking reference pruned: still that upstream.
      ["pruned main, fork", with_("fork", up(null, "origin", "main")), "Push main to origin/main", "Push", PULL("origin/main", "main"), "Fetch"],
      ["pruned trunk, fork", with_("fork", up(null, "origin", "trunk")), ASK, "PushSetUpstream", PULL("origin/trunk", "main"), "Fetch"],
      // Half configured, or on a remote that was removed: no upstream.
      ["remote only", with_("origin", up(null, "origin", null)), ASK, "PushSetUpstream", NONE, "Fetch"],
      ["removed remote", with_("origin", up(null, null, "main")), ASK, "PushSetUpstream", NONE, "Fetch"],
      // A local branch: Push asks every time and keeps it; Pull merges it without a fetch.
      ["local upstream dev", with_("fork", up("dev", ".", "dev")), ASK, "Push", PULL("dev", "main"), "MergeFastForward"],
      ["(b) local fork/trunk", with_("fork", up("fork/trunk", ".", "fork/trunk")), ASK, "Push", PULL("fork/trunk", "main"), "MergeFastForward"],
      // (c) Remotes origin and origin/x; main tracks origin's x/main.
      ["(c) origin x/main", with_("origin", up("origin/x/main", "origin", "x/main"), ["origin", "origin/x"]), ASK, "PushSetUpstream", PULL("origin/x/main", "main"), "Fetch"],
      ["(c) origin/x main", with_("origin", up("origin/x/main", "origin/x", "main"), ["origin", "origin/x"]), "Push main to origin/x/main", "Push", PULL("origin/x/main", "main"), "Fetch"],
    ];
    for (const [name, refs, push, pushKey, pull, pullKey] of cases) {
      const [fetch, pullTip, pushTip] = toolbarActions({ ...bench, refs: () => refs }, refs, "alpha", null);
      expect([fetch.title, fetch.preview], name).toEqual([FETCH, "Fetch"]);
      expect([pushTip.title, pushTip.preview], name).toEqual([push, pushKey]);
      expect([pullTip.disabled ?? pullTip.title, pullTip.preview], name).toEqual([pull, pullKey]);
    }
  });

  test("on an unborn branch, Pull and Push follow its upstream", () => {
    const unborn = (active: string, up: Refs_Serialize["unborn_upstream"]) =>
      withActive(active, { head: { Unborn: "main" }, locals: [], unborn_upstream: up });
    const [fetch, pull, push] = toolbarActions(bench, unborn("origin", null), "alpha", null);
    expect(fetch.title).toBe(FETCH);
    expect(pull.disabled).toBe("main has no upstream. Set one from its menu.");
    // No commits yet: no dialog opens (the core refuses at once), so the tip promises none.
    expect(push.title).toBe("Push main");
    const [, onOrigin, pushOrigin] = toolbarActions(bench, unborn("fork", { remote: "origin", branch: "other" }), "alpha", null);
    expect([onOrigin.disabled, onOrigin.title]).toEqual([null, PULL("origin/other", "main")]);
    // An upstream under another name asks where; with no commits yet no dialog opens.
    expect(pushOrigin.title).toBe("Push main");
    expect(toolbarActions(bench, unborn("fork", { remote: "origin", branch: "main" }), "alpha", null)[2].title).toBe("Push main to origin/main");
    // A remote that is not configured: no upstream.
    expect(toolbarActions(bench, unborn("origin", { remote: null, branch: "other" }), "alpha", null)[1].disabled).toBe("main has no upstream. Set one from its menu.");
  });

  test("before the references are read, or with HEAD detached, the core decides; with no remote all three are disabled", () => {
    const tips = (refs: Refs_Serialize | null) =>
      toolbarActions({ ...bench, refs: () => refs }, refs, "alpha", null)
        .slice(0, 3)
        .map((a) => [a.title, a.disabled, a.preview]);
    const unknown = [
      [FETCH, null, "Fetch"],
      ["Pull the upstream branch into the current branch (fast-forward if possible)", null, "Fetch"],
      ["Push the current branch", null, "Push"],
    ];
    expect(tips(null)).toEqual(unknown);
    expect(tips(withActive("origin", { head: { Detached: oid("a") } }))).toEqual(unknown);
    const NO = "Add a remote first: the plus beside REMOTE";
    const [fetch, pull, push] = toolbarActions(bench, withActive(null, { remote_names: [] }), "alpha", null);
    expect([fetch.disabled, pull.disabled, push.disabled]).toEqual([NO, NO, NO]);
    expect(toMenuItem(push)).toMatchObject({ disabled: true, title: NO });
  });

  test("Continue at a rebase stop whose typed message was refused shows the amend, then the continue (B187)", async () => {
    loadPreviews(() => {});
    await settle();
    const step = (message_refused: boolean) => ({ number: 1, total: 2, drops_joined: false, message_refused });
    const continueOf = (message_refused: boolean) =>
      finishActions(1, { staged: [], unstaged: [], conflicted: [], in_progress: "Rebase", rebase_step: step(message_refused) }, null).find(
        (a) => a.id === "op.continue",
      )!;
    const refused = continueOf(true);
    expect(refused.command).toBe("git commit --amend --only --allow-empty -F <file> && git rebase --continue");
    const plain = continueOf(false);
    expect(plain.preview).toBe("RebaseContinue");
    expect(plain.command ?? null).toBeNull();
  });

  test("the palette's commands for Fetch, Pull and Push are the core's templates filled with what it runs", async () => {
    loadPreviews(() => {});
    await settle();
    const commandsOf = (refs: Refs_Serialize | null) =>
      toolbarActions({ ...bench, refs: () => refs }, refs, "alpha", null)
        .slice(0, 3)
        .map((a) => a.command);
    const up = (upstream: string | null, remote: string | null, branch: string | null, configured = true) => ({
      upstream,
      upstream_configured: configured,
      upstream_remote: remote,
      upstream_branch: branch,
    });
    const with_ = (active: string, u: ReturnType<typeof up>, over: Partial<Refs_Serialize> = {}) =>
      withActive(active, { ...over, locals: REFS.locals.map((b) => (b.is_head ? { ...b, ...u } : b)) });
    const GIT = "git -c protocol.ext.allow=never -c protocol.fd.allow=never";
    const fetch = (r: string) => `${GIT} fetch --prune --progress -- ${r}`;
    const push = (r: string, to: string) => `${GIT} push --progress --porcelain --no-follow-tags -- ${r} refs/heads/main:refs/heads/${to}`;
    const cases: [string, Refs_Serialize | null, (string | null)[]][] = [
      // Fetch is every remote: one command only with one remote. Push asks where: no command yet.
      ["no upstream, two remotes", with_("fork", up(null, null, null, false)), [null, null, null]],
      ["origin/main, one remote", with_("origin", up("origin/main", "origin", "main"), { remote_names: ["origin"] }), [fetch("origin"), fetch("origin"), push("origin", "main")]],
      ["origin/main, two remotes", with_("fork", up("origin/main", "origin", "main")), [null, fetch("origin"), push("origin", "main")]],
      // Under another name, Push asks where: no command yet.
      ["origin/trunk, two remotes", with_("fork", up("origin/trunk", "origin", "trunk")), [null, fetch("origin"), null]],
      ["detached", withActive("origin", { head: { Detached: oid("a") } }), [null, null, null]],
      ["no remote", withActive(null, { remote_names: [] }), [null, null, null]],
      ["before the read", null, [null, null, null]],
    ];
    for (const [name, refs, expected] of cases) expect(commandsOf(refs), name).toEqual(expected);
    resetPreviewsForTests();
  });

  test("names in the tips are shown with their marks", () => {
    const evil = "fo\u202Erk";
    const refs = withActive("origin", { remote_names: [evil, "origin"], locals: REFS.locals.map((b) => (b.is_head ? { ...b, upstream: `${evil}/main`, upstream_remote: evil } : b)) });
    const titles = toolbarActions({ ...bench, refs: () => refs }, refs, "alpha", null).slice(0, 3).map((a) => a.title!);
    for (const t of titles) expect(t).not.toContain("\u202E");
    expect(titles[1]).toBe("Pull fo[U+202E]rk/main into main (fast-forward if possible)");
    expect(titles[2]).toBe("Push main to fo[U+202E]rk/main");
  });

  test("Set the active remote… picks a remote and runs the menu's entry", async () => {
    const two = withActive("origin");
    const ws = workspace({ bench: { ...bench, refs: () => two } });
    const entries = paletteActions(app, ws);
    // Changed on purpose (remotes design): Fetch fetches every remote; no palette entry of its own.
    expect(byLabel(entries, "Fetch all remotes")).toBeUndefined();
    const pick = byLabel(entries, "Set the active remote…")!;
    expect(pick.kind).toBe("pick");
    if (pick.kind !== "pick") return;
    expect(pick.id).toBe("remote.setActive");
    expect(pick.stepTitle).toBe("Set the active remote: choose a remote");
    expect(pick.over).toBe("remotes");
    expect(pick.accepts({ kind: "RemoteRepo", name: "fork" })).toBe(true);
    for (const t of TARGETS) expect(pick.accepts(t)).toBe(false);
    // Only the remote pickers take a remote, and they list the remotes.
    const REMOTE_PICKERS = ["remote.setActive", "remote.rename", "remote.setAddress", "remote.remove"];
    for (const p of refPickers(ws, null)) expect(p.accepts({ kind: "RemoteRepo", name: "fork" }), p.id).toBe(REMOTE_PICKERS.includes(p.id));
    for (const p of refPickers(ws, null)) expect(p.over, p.id).toBe(REMOTE_PICKERS.includes(p.id) ? "remotes" : undefined);
    const of = (label: string) => byLabel(entries, label) as RefPicker;
    expect(of("Rename a remote…").stepTitle).toBe("Rename a remote: choose a remote");
    expect(of("Rename a remote…").forTarget({ kind: "RemoteRepo", name: "fork" }).label).toBe("Rename fork…");
    expect(of("Change a remote's address…").stepTitle).toBe("Change a remote's address: choose a remote");
    expect(of("Change a remote's address…").forTarget({ kind: "RemoteRepo", name: "fork" }).label).toBe("Change address…");
    expect(of("Remove a remote…").stepTitle).toBe("Remove a remote: choose a remote");
    expect(of("Remove a remote…").danger).toBe(true);
    expect(of("Remove a remote…").forTarget({ kind: "RemoteRepo", name: "origin" }).label).toBe("Remove origin…");
    expect(pick.forTarget({ kind: "RemoteRepo", name: "fork" }).label).toBe("Make fork the active remote");
    expect(pick.forTarget({ kind: "RemoteRepo", name: "origin" }).disabled).toBe("origin is the active remote");
  });

  test("with no remote, both say to add one first; a running write still wins", async () => {
    const bare = withActive(null, { remote_names: [], remotes: [] });
    const ws = workspace({ bench: { ...bench, refs: () => bare } });
    const NO_REMOTE = "Add a remote first: the plus beside REMOTE";
    expect(byLabel(paletteActions(app, ws), "Fetch")!.disabled).toBe(NO_REMOTE);
    expect(byLabel(paletteActions(app, ws), "Set the active remote…")!.disabled).toBe(NO_REMOTE);
    for (const label of ["Rename a remote…", "Change a remote's address…", "Remove a remote…"]) expect(byLabel(paletteActions(app, ws), label)!.disabled, label).toBe(NO_REMOTE);
    runWrite(1, "Pushing alpha", () => new Promise<void>((r) => (release = r)));
    expect(byLabel(paletteActions(app, ws), "Fetch")!.disabled).toBe("Wait for “Pushing alpha” to finish");
    expect(byLabel(paletteActions(app, ws), "Set the active remote…")!.disabled).toBe("Wait for “Pushing alpha” to finish");
  });
});

// The open file's history and blame.

test("with a file open, the palette offers its history and blame; with none, neither", () => {
  const openFileHistory = vi.fn();
  const toggleBlame = vi.fn();
  const none = workspace({ openFile: () => null, openFileHistory, toggleBlame });
  expect(viewActions(none).filter((a) => a.id === "view.fileHistory" || a.id === "view.blame")).toEqual([]);

  const ws = workspace({ openFile: () => ({ path: "src/a b.ts", from: oid("d") }), openFileHistory, toggleBlame });
  const history = viewActions(ws).find((a) => a.id === "view.fileHistory")!;
  const blame = viewActions(ws).find((a) => a.id === "view.blame")!;
  expect(history.label).toBe("File history: src/a b.ts");
  expect(blame.label).toBe("Blame: src/a b.ts");
  expect(history.disabled).toBeNull();
  if (history.kind === "run") history.run();
  expect(openFileHistory).toHaveBeenCalledWith("src/a b.ts", oid("d"));
  if (blame.kind === "run") blame.run();
  expect(toggleBlame).toHaveBeenCalled();
});
