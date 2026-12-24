import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { GraphScope, OpKind, Refs_Serialize, Status } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  status: vi.fn(),
  merge: vi.fn(),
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
      ).map(([key, rest]) => ({ key, template: `git -c protocol.ext.allow=never -c protocol.fd.allow=never ${rest}` })),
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
import type { CommitTarget, Workbench } from "../refs/actions";
import { RefMenu, type RefTarget } from "../refs/RefMenu";
import { commitMenuEntries } from "./commitActions";
import { useProvideWorkspace, workspaceContext, type AppContext, type WorkspaceContext } from "./context";
import { paletteActions } from "./paletteActions";
import { closeInbox, inboxOpen } from "../notify/Inbox";
import { refMenuEntries, refPickers } from "./refActions";
import { viewActions } from "./appActions";
import { toolbarActions } from "./repoActions";
import { loadPreviews, resetPreviewsForTests } from "../palette/previews";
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
  const hard = actionsOf(commitMenuEntries(bench, commit, null)).find((a) => a.id === "commit.reset.hard")!;
  expect(hard.preview).toBe("ResetHard");
  expect(hard.label).toBe("Reset main here: hard…");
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

// Final fix wave.

/** Each action's id and the preview key it names, in order. */
/** `main`'s upstream is configured, but its tracking reference was pruned. */
const pruned: Refs_Serialize = {
  ...REFS,
  locals: REFS.locals.map((b) => (b.name === "main" ? { ...b, upstream: null, upstream_configured: true } : b)),
};

const keysOf = (entries: (Entry | PaletteEntry)[]) => entries.filter((e): e is Action | PaletteEntry => e !== "separator").map((a) => [a.id, a.preview]);

test("every action names the preview key of what it runs", () => {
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
    ["branch.new", "BranchCreateSwitch"],
    ["stash.save", "StashSave"],
    ["changes.amend", "CommitAmend"],
    ["changes.stageAll", "Stage"],
    ["changes.unstageAll", "Unstage"],
    ["undo.newest", null],
    ["remote.add", "RemoteAdd"],
    // One fetch per remote.
    ["remote.fetchAll", "Fetch"],
    // Runs no Git command until its push, which has its own.
    ["github.createPullRequest", null],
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
    ["ref.pull", "PullBranchFetch"],
    ["ref.push", "Push"],
    ["ref.branch", "BranchCreateSwitch"],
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
    ["commit.reset.soft", "ResetSoft"],
    ["commit.reset.mixed", "ResetMixed"],
    ["commit.reset.hard", "ResetHard"],
    ["commit.rebaseInteractive", "RebaseInteractive"],
    ["commit.branch", "BranchCreateSwitch"],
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
    ["flow.start.feature", "Git flow: start a feature…", "BranchCreateSwitch"],
    ["flow.start.release", "Git flow: start a release…", "BranchCreateSwitch"],
    ["flow.start.hotfix", "Git flow: start a hotfix…", "BranchCreateSwitch"],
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
    ["ref.branch", "BranchCreateSwitch"],
  ]);

  // Each reference kind's menu.
  const menu = (t: RefTarget) => keysOf(refMenuEntries(bench, t, null));
  expect(menu(TARGETS[0])).toEqual([
    ["ref.switch", "SwitchLocal"],
    ["ref.merge", "Merge"],
    ["ref.rebase", "Rebase"],
    ["ref.rebaseInteractive", "RebaseInteractive"],
    ["ref.pull", "PullBranchFetch"],
    ["ref.push", "PushSetUpstream"],
    ["ref.branch", "BranchCreateSwitch"],
    ["ref.newWorktree", "WorktreeAdd"],
    ["ref.rename", "BranchRename"],
    ["ref.delete", "BranchDelete"],
    ["branch.priority.add", null],
    ["branch.priority", null],
  ]);
  expect(menu(TARGETS[1])).toEqual([
    ["ref.pull", "Fetch"],
    ["ref.push", "Push"],
    ["github.createPullRequest", null],
    ["ref.branch", "BranchCreateSwitch"],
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
      ["ref.branch", "BranchCreateSwitch"],
      // A branch of the active remote: Create pull request from main into it.
      ["github.createPullRequest", null],
    ]);
  }
  expect(menu(TARGETS[3])).toEqual([
    ["ref.merge", "Merge"],
    ["ref.rebase", "Rebase"],
    ["ref.rebaseInteractive", "RebaseInteractive"],
    ["ref.branch", "BranchCreateSwitch"],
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
});

test("titles and busy reasons that hold repository text show it with its marks", () => {
  const evil = "evil\u202Eabc";
  const refs: Refs_Serialize = {
    ...REFS,
    head: { Branch: evil },
    locals: [{ name: evil, oid: oid("a"), upstream: "origin/\u202Ex", upstream_configured: true, upstream_remote: "origin", upstream_branch: "\u202Ex", ahead: 0, behind: 0, is_head: true, worktree: null }],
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
  expect(titles).toContain("Push evil[U+202E]abc to origin/[U+202E]x");
  expect(titles).toContain("Wait for “Pushing evil[U+202E]abc” to finish");
});

test("a pruned upstream: Push neither sets the upstream nor says it will, as the core decides", () => {
  const [, , push] = toolbarActions({ ...bench, refs: () => pruned }, pruned, "alpha", null);
  expect(push.preview).toBe("Push");
  // With `origin` configured it is the active remote: the words are the active remote's
  // (before: "Push main to its configured upstream", a state with no remote configured).
  expect(push.title).toBe("Push main to origin/main");
  const [, , none] = toolbarActions(bench, { ...REFS, locals: REFS.locals.map((b) => ({ ...b, upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null })) }, "alpha", null);
  expect(none.preview).toBe("PushSetUpstream");
  expect(none.title).toBe("Push main to origin and make the remote branch its upstream");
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
  const tips = (refs: Refs_Serialize | null) =>
    toolbarActions({ ...bench, refs: () => refs }, refs, "alpha", null)
      .slice(0, 3)
      .map((a) => [a.title, a.preview]);
  const PULL = (branch: string, remote: string) => `Pull ${branch} from ${remote} into the current branch, as your Git settings say (merge or rebase)`;
  const FETCH = (remote: string) => `Fetch ${remote} and remove remote branches that are gone from it`;

  test("the toolbar's tips and previews name what the core pushes and pulls, from the branch's configured upstream", () => {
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
    // [case, refs, Push tip, Push preview, Pull tip, Pull preview]: what the core runs, as the review's table says.
    const cases: [string, Refs_Serialize, string, string, string, string][] = [
      ["no upstream, origin", with_("origin", up(null, null, null, false)), "Push main to origin and make the remote branch its upstream", "PushSetUpstream", PULL("main", "origin"), "Fetch"],
      ["no upstream, fork", with_("fork", up(null, null, null, false)), "Push main to fork and make the remote branch its upstream", "PushSetUpstream", PULL("main", "fork"), "Fetch"],
      ["origin/main, origin", with_("origin", up("origin/main", "origin", "main")), "Push main to origin/main", "Push", PULL("main", "origin"), "Fetch"],
      ["origin/main, fork", with_("fork", up("origin/main", "origin", "main")), "Push main to fork/main; its upstream stays origin/main", "Push", PULL("main", "fork"), "Fetch"],
      // On the active remote under another name.
      ["origin/trunk, origin", with_("origin", up("origin/trunk", "origin", "trunk")), "Push main to origin/trunk", "Push", PULL("trunk", "origin"), "Fetch"],
      ["origin/trunk, fork", with_("fork", up("origin/trunk", "origin", "trunk")), "Push main to fork/main; its upstream stays origin/trunk", "Push", PULL("main", "fork"), "Fetch"],
      // (a) Configured on the active remote as trunk, its tracking reference pruned: git pull pulls trunk.
      ["(a) pruned trunk, origin", with_("origin", up(null, "origin", "trunk")), "Push main to origin/trunk", "Push", PULL("trunk", "origin"), "Fetch"],
      // Pruned on another remote: pull -- fork refs/heads/main (Minor 1).
      ["pruned on origin, fork", with_("fork", up(null, "origin", "main")), "Push main to fork/main", "Push", PULL("main", "fork"), "Fetch"],
      // Half configured (a remote, no merge): the core finds no upstream; push and pull name the branch on the active remote (Minor 1).
      ["remote only, origin", with_("origin", up(null, "origin", null)), "Push main to origin/main", "Push", PULL("main", "origin"), "Fetch"],
      // A remote that was removed: not named.
      ["removed remote, origin", with_("origin", up(null, null, "main")), "Push main to origin/main", "Push", PULL("main", "origin"), "Fetch"],
      ["local upstream dev, fork", with_("fork", up("dev", ".", "dev")), "Push main to fork/main; its upstream stays dev", "Push", PULL("main", "fork"), "Fetch"],
      // (b) A local upstream to a local branch named fork/trunk: the core pushes and pulls fork main.
      ["(b) local fork/trunk, fork", with_("fork", up("fork/trunk", ".", "fork/trunk")), "Push main to fork/main; its upstream stays fork/trunk", "Push", PULL("main", "fork"), "Fetch"],
      // (c) Remotes origin and origin/x; main tracks origin's x/main: the core pushes and pulls origin x/main.
      ["(c) origin x/main, origin", with_("origin", up("origin/x/main", "origin", "x/main"), ["origin", "origin/x"]), "Push main to origin/x/main", "Push", PULL("x/main", "origin"), "Fetch"],
    ];
    for (const [name, refs, push, pushKey, pull, pullKey] of cases) {
      const [fetch, pullTip, pushTip] = tips(refs);
      expect(fetch, name).toEqual([FETCH(refs.active_remote!), "Fetch"]);
      expect(pushTip, name).toEqual([push, pushKey]);
      expect(pullTip, name).toEqual([pull, pullKey]);
    }
  });

  test("on an unborn branch, Pull's tip and preview follow its upstream as the core decides; Push's are as before", () => {
    const unborn = (active: string, up: Refs_Serialize["unborn_upstream"]) =>
      withActive(active, { head: { Unborn: "main" }, locals: [], unborn_upstream: up });
    // No upstream: its own name from the active remote, as any other branch. Changed on
    // purpose (final review, Minor 1, ruled): before, the core refused and the tip was
    // "Pull the upstream branch into the current branch, …" with the preview "Pull".
    const [fetch, pull, push] = tips(unborn("origin", null));
    expect(fetch).toEqual([FETCH("origin"), "Fetch"]);
    expect(pull).toEqual([PULL("main", "origin"), "Fetch"]);
    expect(push[0]).toBe("Push the current branch");
    // Its upstream on the active remote: `git pull`, of that branch.
    expect(tips(unborn("origin", { remote: "origin", branch: "other" }))[1]).toEqual([PULL("other", "origin"), "Fetch"]);
    // On another remote, or on a removed one: its own name from the active remote (fix round 3).
    expect(tips(unborn("fork", { remote: "origin", branch: "other" }))[1]).toEqual([PULL("main", "fork"), "Fetch"]);
    expect(tips(unborn("origin", { remote: null, branch: "other" }))[1]).toEqual([PULL("main", "origin"), "Fetch"]);
  });

  test("before the references are read, or with no active remote, the tips are as before", () => {
    const before = [
      ["Fetch every remote and remove remote branches that are gone from it", "Fetch"],
      ["Pull the upstream branch into the current branch, as your Git settings say (merge or rebase)", "Fetch"],
    ];
    expect(tips(null).slice(0, 2)).toEqual(before);
    expect(tips(null)[2]).toEqual(["Push the current branch", "Push"]);
    expect(tips(withActive(null, { remote_names: [] })).slice(0, 2)).toEqual(before);
    // No remote: Push is disabled and its tip is why (the final review's Minor 8: the tip
    // "Push main to its configured upstream" was shown nowhere and is gone).
    const [, , push] = toolbarActions(bench, withActive(null, { remote_names: [] }), "alpha", null);
    expect(push.disabled).toBe("Add a remote first: the plus beside REMOTE");
    expect(toMenuItem(push)).toMatchObject({ disabled: true, title: "Add a remote first: the plus beside REMOTE" });
    // Only remotes that cannot be used: the core refuses, and the tip says so.
    expect(tips(withActive(null, { remote_names: ["-x"] }))[2]).toEqual(["There is no remote to push to. Add a remote first.", "Push"]);
    // Detached: no branch to name in Pull's tip; Fetch still names the remote.
    const detached = tips(withActive("origin", { head: { Detached: oid("a") } }));
    expect(detached[0]).toEqual([FETCH("origin"), "Fetch"]);
    expect(detached[1]).toEqual(before[1]);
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
    const with_ = (active: string, u: ReturnType<typeof up>) => withActive(active, { locals: REFS.locals.map((b) => (b.is_head ? { ...b, ...u } : b)) });
    // What the core logs for the same state (`crates/core/tests/active_remote.rs`).
    const GIT = "git -c protocol.ext.allow=never -c protocol.fd.allow=never";
    const fetch = (r: string) => `${GIT} fetch --prune --progress -- ${r}`;
    // Pull's first run: the fetch of the remote it pulls from.
    const pullFrom = (r: string, _b: string) => fetch(r);
    const push = (r: string, to: string) => `${GIT} push --progress --porcelain --no-follow-tags -- ${r} refs/heads/main:refs/heads/${to}`;
    const cases: [string, Refs_Serialize | null, (string | null)[]][] = [
      ["no upstream, fork", with_("fork", up(null, null, null, false)), [fetch("fork"), pullFrom("fork", "main"), `${GIT} push --progress --porcelain --no-follow-tags --set-upstream -- fork refs/heads/main:refs/heads/main`]],
      ["origin/main, origin", with_("origin", up("origin/main", "origin", "main")), [fetch("origin"), fetch("origin"), push("origin", "main")]],
      ["origin/main, fork", with_("fork", up("origin/main", "origin", "main")), [fetch("fork"), pullFrom("fork", "main"), push("fork", "main")]],
      ["origin/trunk, origin", with_("origin", up("origin/trunk", "origin", "trunk")), [fetch("origin"), fetch("origin"), push("origin", "trunk")]],
      // A branch with no commits: Pull takes its own name; the core refuses Push.
      ["unborn, origin", withActive("origin", { head: { Unborn: "main" }, locals: [] }), [fetch("origin"), pullFrom("origin", "main"), null]],
      // Detached: Fetch still knows where it goes; Pull and Push have no branch.
      ["detached, origin", withActive("origin", { head: { Detached: oid("a") } }), [fetch("origin"), null, null]],
      ["no remote", withActive(null, { remote_names: [] }), [null, null, null]],
      ["before the read", null, [null, null, null]],
    ];
    for (const [name, refs, expected] of cases) expect(commandsOf(refs), name).toEqual(expected);
    resetPreviewsForTests();
  });

  test("names in the tips are shown with their marks", () => {
    const evil = "fo\u202Erk";
    const refs = withActive(evil, { remote_names: [evil, "origin"] });
    const titles = tips(refs).map(([t]) => t);
    for (const t of titles) expect(t).not.toContain("\u202E");
    expect(titles[0]).toBe("Fetch fo[U+202E]rk and remove remote branches that are gone from it");
  });

  test("Fetch all remotes runs fetch_all; Set the active remote… picks a remote and runs the menu's entry", async () => {
    const two = withActive("origin");
    const ws = workspace({ bench: { ...bench, refs: () => two } });
    const entries = paletteActions(app, ws);
    const all = byLabel(entries, "Fetch all remotes") as Action;
    expect(all.id).toBe("remote.fetchAll");
    expect(all.disabled).toBeNull();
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
    expect(byLabel(paletteActions(app, ws), "Fetch all remotes")!.disabled).toBe(NO_REMOTE);
    expect(byLabel(paletteActions(app, ws), "Set the active remote…")!.disabled).toBe(NO_REMOTE);
    for (const label of ["Rename a remote…", "Change a remote's address…", "Remove a remote…"]) expect(byLabel(paletteActions(app, ws), label)!.disabled, label).toBe(NO_REMOTE);
    runWrite(1, "Pushing alpha", () => new Promise<void>((r) => (release = r)));
    expect(byLabel(paletteActions(app, ws), "Fetch all remotes")!.disabled).toBe("Wait for “Pushing alpha” to finish");
    expect(byLabel(paletteActions(app, ws), "Set the active remote…")!.disabled).toBe("Wait for “Pushing alpha” to finish");
  });
});
