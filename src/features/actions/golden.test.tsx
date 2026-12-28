/**
 * Every menu's and bar's items as they are drawn (label, disabled, title, danger), fixed
 * before the action list replaced where they come from, so the list changes none of them.
 */
import { headOidFromRefs } from "../../test/headOid";
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Refs_Serialize, Status } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  status: vi.fn(),
  refsList: vi.fn(),
  // HEAD's id, as the references above say it (`useWorkingRow` asks for it when the tree goes clean).
  headOid: vi.fn(),
  graphLen: vi.fn(),
  graphRows: vi.fn(),
  graphIndexOf: vi.fn(),
  repoGone: vi.fn(),
  graphSearch: vi.fn(),
  diffWorktreeFile: vi.fn(),
  opCancel: vi.fn(),
  // The conflict banner's line of automatic resolution reads its list: empty.
  conflictAutoResolved: vi.fn(() => Promise.resolve([])),
  // A menu asks for the forecast of the item with the focus.
  forecast: vi.fn(() => Promise.resolve("Unknown")),
  // The workspace reads the priority branches: none.
  priorityBranches: vi.fn(() => Promise.resolve([])),
}));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  return { commands, events: { stepsChanged: { listen: () => Promise.resolve(() => {}) }, graphProgress: quiet, repoChanged: quiet, repoGone: quiet } };
});
vi.mock("../../measure/measure", () => ({
  markFirstGraphRows: vi.fn(),
  scrollIfMeasuring: vi.fn(),
  onScrollMeasured: () => () => {},
  runDiffScript: vi.fn(),
  stageIfMeasuring: vi.fn(),
  stagedListPainted: vi.fn(),
}));

import { ChangesPanel } from "../changes/ChangesPanel";
import { ConflictBanner } from "../conflicts/ConflictBanner";
import { CommitMenu } from "../graph/CommitMenu";
import type { Run } from "../graph/run";
import { RunMenu } from "../graph/RunMenu";
import { cancelWrite, runWrite } from "../layout/writeGate";
import { resetViews } from "../layout/viewState";
import type { CommitTarget, Workbench } from "../refs/actions";
import { RefMenu, type RefTarget } from "../refs/RefMenu";
import { Toolbar } from "../remotes/Toolbar";
import { RunningIndicator } from "../status/RunningIndicator";
import { TabBar } from "../tabs/TabBar";

type Item = { text: string | null; disabled: boolean; title: string | null; danger: boolean };

/** Each menu item or button in `root`, as drawn. */
function items(root: HTMLElement): Item[] {
  return [...root.querySelectorAll<HTMLButtonElement>("[role=menuitem], button")].map((b) => ({
    text: b.textContent,
    disabled: b.disabled,
    title: b.getAttribute("title"),
    danger: b.className.includes("text-danger"),
  }));
}

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));
const oid = (c: string) => c.repeat(40);

const withUpstream: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    { name: "feat", oid: oid("b"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
    { name: "main", oid: oid("a"), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", ahead: 0, behind: 0, is_head: true, worktree: null },
  ],
  remotes: [
    { name: "origin/main", oid: oid("a") },
    { name: "origin/topic", oid: oid("e") },
  ],
  tags: [{ name: "v1", oid: oid("f") }],
  stashes: [{ index: 0, message: "WIP on main: tidy", oid: oid("c") }],
  remote_names: ["origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
};
const noUpstream: Refs_Serialize = {
  ...withUpstream,
  locals: withUpstream.locals.map((b) => ({ ...b, upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null })),
};
const unborn: Refs_Serialize = { head: { Unborn: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, unborn_upstream: null, worktrees: [] };
/** An unborn branch in a repository with remotes (a clone of an empty repository, then a second remote). */
const unbornWithRemotes: Refs_Serialize = { ...unborn, remote_names: ["fork", "origin"], active_remote: "origin" };

let refsNow: Refs_Serialize = withUpstream;
const bench: Workbench = {
  repoId: 1,
  refs: () => refsNow,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
};

const TARGETS: Record<string, RefTarget> = {
  local: { kind: "Local", name: "feat", oid: oid("b"), isHead: false },
  head: { kind: "Local", name: "main", oid: oid("a"), isHead: true },
  remote: { kind: "Remote", name: "origin/topic", oid: oid("e") },
  tag: { kind: "Tag", name: "v1", oid: oid("f") },
  stash: { kind: "Stash", index: 0, oid: oid("c"), message: "WIP on main: tidy" },
  // A remote's own line: the active one, and another.
  activeRemote: { kind: "RemoteRepo", name: "origin" },
  otherRemote: { kind: "RemoteRepo", name: "fork" },
  // A worktree's line: the main one, a linked one, and the one this tab shows.
  mainWorktree: { kind: "Worktree", path: "/r/app", name: "app", branch: "main", isMain: true, isCurrent: false, locked: false, missing: false },
  linkedWorktree: { kind: "Worktree", path: "/r/app-feat", name: "app-feat", branch: "feat", isMain: false, isCurrent: false, locked: false, missing: false },
  hereWorktree: { kind: "Worktree", path: "/r/app-here", name: "app-here", branch: "here", isMain: false, isCurrent: true, locked: false, missing: false },
};

let release: (() => void) | null = null;
/** A write holds repository 1's gate until the test ends. */
async function hold(label = "Merging feat") {
  const held = new Promise<void>((r) => (release = r));
  runWrite(1, label, () => held);
  await settle();
}

commands.headOid.mockImplementation(headOidFromRefs(commands.refsList));

beforeEach(() => {
  vi.clearAllMocks();
  refsNow = withUpstream;
  commands.opCancel.mockReturnValue(new Promise(() => {}));
});
afterEach(async () => {
  cleanup();
  release?.();
  release = null;
  await settle();
  resetViews();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** Every reference kind's menu, as `items` gives each. */
function refMenus(): Record<string, Item[]> {
  const out: Record<string, Item[]> = {};
  for (const [key, target] of Object.entries(TARGETS)) {
    render(<RefMenu bench={bench} target={target} x={0} y={0} onClose={() => {}} />);
    out[key] = items(screen.getByRole("menu"));
    cleanup();
  }
  return out;
}

test("reference menus, idle", () => {
  expect(refMenus()).toMatchInlineSnapshot(`
    {
      "activeRemote": [
        {
          "danger": false,
          "disabled": true,
          "text": "Make origin the active remote",
          "title": "origin is the active remote",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Fetch origin",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rename origin…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Change address…",
          "title": null,
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Remove origin…",
          "title": null,
        },
      ],
      "head": [
        {
          "danger": false,
          "disabled": false,
          "text": "Pull main",
          "title": "Pull origin/main into main (fast-forward if possible)",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Push main",
          "title": "Push main to origin/main",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Set upstream…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Remove upstream",
          "title": null,
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Create pull request…",
          "title": "This branch's remote is not a GitHub repository.",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "New branch from main…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rename main…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Make main a priority branch",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Priority branches…",
          "title": null,
        },
      ],
      "hereWorktree": [
        {
          "danger": true,
          "disabled": true,
          "text": "Remove worktree…",
          "title": "This tab shows this worktree. Remove it from another tab.",
        },
      ],
      "linkedWorktree": [
        {
          "danger": false,
          "disabled": false,
          "text": "Open in a tab",
          "title": null,
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Remove worktree…",
          "title": null,
        },
      ],
      "local": [
        {
          "danger": false,
          "disabled": false,
          "text": "Switch to feat",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Merge feat into main",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rebase main onto feat",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rebase interactively onto feat…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Reset main to feat…",
          "title": "Moves the branch; asks what happens to your work",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Pull feat",
          "title": "feat has no upstream. Set one from its menu.",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Push feat…",
          "title": "Push feat… (choose where)",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Set upstream…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "New branch from feat…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Open feat in a new worktree…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rename feat…",
          "title": null,
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Delete feat",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Make feat a priority branch",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Priority branches…",
          "title": null,
        },
      ],
      "mainWorktree": [
        {
          "danger": false,
          "disabled": false,
          "text": "Open in a tab",
          "title": null,
        },
      ],
      "otherRemote": [
        {
          "danger": false,
          "disabled": false,
          "text": "Make fork the active remote",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Fetch fork",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rename fork…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Change address…",
          "title": null,
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Remove fork…",
          "title": null,
        },
      ],
      "remote": [
        {
          "danger": false,
          "disabled": false,
          "text": "Switch to origin/topic",
          "title": "Switches to the local branch for it, creating one that tracks it if there is none",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Merge origin/topic into main",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rebase main onto origin/topic",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rebase interactively onto origin/topic…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Reset main to origin/topic…",
          "title": "Moves the branch; asks what happens to your work",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "New branch from origin/topic…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Create pull request from main into topic…",
          "title": "This branch's remote is not a GitHub repository.",
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Delete origin/topic…",
          "title": null,
        },
      ],
      "stash": [
        {
          "danger": false,
          "disabled": false,
          "text": "Apply stash 0",
          "title": "Restores its changes and keeps the stash",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Pop stash 0",
          "title": "Restores its changes and drops the stash, unless they conflict",
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Drop stash 0…",
          "title": null,
        },
      ],
      "tag": [
        {
          "danger": false,
          "disabled": false,
          "text": "Merge v1 into main",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rebase main onto v1",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rebase interactively onto v1…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Reset main to v1…",
          "title": "Moves the branch; asks what happens to your work",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "New branch from v1…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Check out v1",
          "title": "Detaches HEAD at the tag's commit",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Push tag v1",
          "title": null,
        },
      ],
    }
  `);
});

test("reference menus, while a write runs", async () => {
  await hold();
  expect(refMenus()).toMatchInlineSnapshot(`
    {
      "activeRemote": [
        {
          "danger": false,
          "disabled": true,
          "text": "Make origin the active remote",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Fetch origin",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Rename origin…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Change address…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": true,
          "disabled": true,
          "text": "Remove origin…",
          "title": "Wait for “Merging feat” to finish",
        },
      ],
      "head": [
        {
          "danger": false,
          "disabled": true,
          "text": "Pull main",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Push main",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Set upstream…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Remove upstream",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Create pull request…",
          "title": "This branch's remote is not a GitHub repository.",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "New branch from main…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Rename main…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Make main a priority branch",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Priority branches…",
          "title": null,
        },
      ],
      "hereWorktree": [
        {
          "danger": true,
          "disabled": true,
          "text": "Remove worktree…",
          "title": "This tab shows this worktree. Remove it from another tab.",
        },
      ],
      "linkedWorktree": [
        {
          "danger": false,
          "disabled": false,
          "text": "Open in a tab",
          "title": null,
        },
        {
          "danger": true,
          "disabled": true,
          "text": "Remove worktree…",
          "title": "Wait for “Merging feat” to finish",
        },
      ],
      "local": [
        {
          "danger": false,
          "disabled": true,
          "text": "Switch to feat",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Merge feat into main",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Rebase main onto feat",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Rebase interactively onto feat…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Reset main to feat…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Pull feat",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Push feat…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Set upstream…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "New branch from feat…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Open feat in a new worktree…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Rename feat…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": true,
          "disabled": true,
          "text": "Delete feat",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Make feat a priority branch",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Priority branches…",
          "title": null,
        },
      ],
      "mainWorktree": [
        {
          "danger": false,
          "disabled": false,
          "text": "Open in a tab",
          "title": null,
        },
      ],
      "otherRemote": [
        {
          "danger": false,
          "disabled": true,
          "text": "Make fork the active remote",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Fetch fork",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Rename fork…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Change address…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": true,
          "disabled": true,
          "text": "Remove fork…",
          "title": "Wait for “Merging feat” to finish",
        },
      ],
      "remote": [
        {
          "danger": false,
          "disabled": true,
          "text": "Switch to origin/topic",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Merge origin/topic into main",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Rebase main onto origin/topic",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Rebase interactively onto origin/topic…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Reset main to origin/topic…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "New branch from origin/topic…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Create pull request from main into topic…",
          "title": "This branch's remote is not a GitHub repository.",
        },
        {
          "danger": true,
          "disabled": true,
          "text": "Delete origin/topic…",
          "title": "Wait for “Merging feat” to finish",
        },
      ],
      "stash": [
        {
          "danger": false,
          "disabled": true,
          "text": "Apply stash 0",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Pop stash 0",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": true,
          "disabled": true,
          "text": "Drop stash 0…",
          "title": "Wait for “Merging feat” to finish",
        },
      ],
      "tag": [
        {
          "danger": false,
          "disabled": true,
          "text": "Merge v1 into main",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Rebase main onto v1",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Rebase interactively onto v1…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Reset main to v1…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "New branch from v1…",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Check out v1",
          "title": "Wait for “Merging feat” to finish",
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Push tag v1",
          "title": "Wait for “Merging feat” to finish",
        },
      ],
    }
  `);
});

test("reference menus, on an unborn branch", () => {
  refsNow = unbornWithRemotes;
  expect(refMenus()).toMatchInlineSnapshot(`
    {
      "activeRemote": [
        {
          "danger": false,
          "disabled": true,
          "text": "Make origin the active remote",
          "title": "origin is the active remote",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Fetch origin",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rename origin…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Change address…",
          "title": null,
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Remove origin…",
          "title": null,
        },
      ],
      "head": [
        {
          "danger": false,
          "disabled": true,
          "text": "Pull main",
          "title": "main has no upstream. Set one from its menu.",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Push main",
          "title": "Push main",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Set upstream…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Create pull request…",
          "title": "Check out a branch first.",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "New branch from main…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rename main…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Make main a priority branch",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Priority branches…",
          "title": null,
        },
      ],
      "hereWorktree": [
        {
          "danger": true,
          "disabled": true,
          "text": "Remove worktree…",
          "title": "This tab shows this worktree. Remove it from another tab.",
        },
      ],
      "linkedWorktree": [
        {
          "danger": false,
          "disabled": false,
          "text": "Open in a tab",
          "title": null,
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Remove worktree…",
          "title": null,
        },
      ],
      "local": [
        {
          "danger": false,
          "disabled": false,
          "text": "Switch to feat",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Pull feat",
          "title": "Pull into feat (fast-forward only)",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Push feat",
          "title": "Push feat",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Set upstream…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "New branch from feat…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Open feat in a new worktree…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rename feat…",
          "title": null,
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Delete feat",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Make feat a priority branch",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Priority branches…",
          "title": null,
        },
      ],
      "mainWorktree": [
        {
          "danger": false,
          "disabled": false,
          "text": "Open in a tab",
          "title": null,
        },
      ],
      "otherRemote": [
        {
          "danger": false,
          "disabled": false,
          "text": "Make fork the active remote",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Fetch fork",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Rename fork…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Change address…",
          "title": null,
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Remove fork…",
          "title": null,
        },
      ],
      "remote": [
        {
          "danger": false,
          "disabled": false,
          "text": "Switch to origin/topic",
          "title": "Switches to the local branch for it, creating one that tracks it if there is none",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "New branch from origin/topic…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": true,
          "text": "Create pull request from main into topic…",
          "title": "Check out a branch first.",
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Delete origin/topic…",
          "title": null,
        },
      ],
      "stash": [
        {
          "danger": false,
          "disabled": false,
          "text": "Apply stash 0",
          "title": "Restores its changes and keeps the stash",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Pop stash 0",
          "title": "Restores its changes and drops the stash, unless they conflict",
        },
        {
          "danger": true,
          "disabled": false,
          "text": "Drop stash 0…",
          "title": null,
        },
      ],
      "tag": [
        {
          "danger": false,
          "disabled": false,
          "text": "New branch from v1…",
          "title": null,
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Check out v1",
          "title": "Detaches HEAD at the tag's commit",
        },
        {
          "danger": false,
          "disabled": false,
          "text": "Push tag v1",
          "title": null,
        },
      ],
    }
  `);
});

const COMMIT: CommitTarget = { oid: oid("d"), summary: "Fix it", isMerge: false };
function commitMenu(commit: CommitTarget): Item[] {
  render(<CommitMenu bench={bench} commit={commit} x={0} y={0} onClose={() => {}} />);
  return items(screen.getByRole("menu"));
}

test("commit menu, a commit", () => {
  expect(commitMenu(COMMIT)).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": false,
        "text": "Cherry-pick ddddddd",
        "title": "Applies ddddddd's changes on top of main",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Revert ddddddd",
        "title": "Commits the opposite of ddddddd's changes on main",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Reset main here…",
        "title": "Moves the branch; asks what happens to your work",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Reset main here: soft",
        "title": "Moves the branch; your changes stay, staged",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Reset main here: mixed",
        "title": "Moves the branch; your changes stay, unstaged",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Rebase interactively from here…",
        "title": "Reorders, rewords, squashes or drops this commit and every later one of main",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "New branch here…",
        "title": null,
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Check out ddddddd",
        "title": "Detaches HEAD at this commit",
      },
    ]
  `);
});

test("commit menu, a merge commit", () => {
  expect(commitMenu({ ...COMMIT, isMerge: true })).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": true,
        "text": "Cherry-pick ddddddd",
        "title": "GitPerseus cannot do this with a merge commit: it needs a choice of parent",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Revert ddddddd",
        "title": "GitPerseus cannot do this with a merge commit: it needs a choice of parent",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Reset main here…",
        "title": "Moves the branch; asks what happens to your work",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Reset main here: soft",
        "title": "Moves the branch; your changes stay, staged",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Reset main here: mixed",
        "title": "Moves the branch; your changes stay, unstaged",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Rebase interactively from here…",
        "title": "These commits include a merge. GitPerseus does not rebase merges interactively.",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "New branch here…",
        "title": null,
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Check out ddddddd",
        "title": "Detaches HEAD at this commit",
      },
    ]
  `);
});

test("commit menu, on an unborn branch", () => {
  refsNow = unborn;
  expect(commitMenu(COMMIT)).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": true,
        "text": "Cherry-pick ddddddd",
        "title": "There is no commit on the current branch yet",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Revert ddddddd",
        "title": "There is no commit on the current branch yet",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Reset main here…",
        "title": "There is no commit on the current branch yet",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Reset main here: soft",
        "title": "There is no commit on the current branch yet",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Reset main here: mixed",
        "title": "There is no commit on the current branch yet",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Rebase interactively from here…",
        "title": "There is no commit on the current branch yet",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "New branch here…",
        "title": null,
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Check out ddddddd",
        "title": "Detaches HEAD at this commit",
      },
    ]
  `);
});

test("commit menu, while a write runs", async () => {
  await hold();
  expect(commitMenu({ ...COMMIT, isMerge: true })).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": true,
        "text": "Cherry-pick ddddddd",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Revert ddddddd",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Reset main here…",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Reset main here: soft",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Reset main here: mixed",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Rebase interactively from here…",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "New branch here…",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Check out ddddddd",
        "title": "Wait for “Merging feat” to finish",
      },
    ]
  `);
});

const runCommit = (c: string, row: number, is_merge = false) => ({ oid: oid(c), row, summary: `summary ${c}`, author: "ana", time: 0, is_merge });
/** Three commits below main's tip, newest first. */
const RUN: Run = { anchor: oid("7"), commits: [runCommit("7", 1), runCommit("8", 2), runCommit("9", 3)], capped: false };
function runMenu(run: Run): Item[] {
  render(<RunMenu bench={bench} run={run} x={0} y={0} onClose={() => {}} />);
  return items(screen.getByRole("menu", { name: "3 commits" }));
}

test("run menu, three commits", () => {
  expect(runMenu(RUN)).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": false,
        "text": "Cherry-pick 3 commits",
        "title": "Applies these 3 commits on top of main, oldest first",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Squash 3 commits…",
        "title": "Joins these 3 commits into one. Opens the interactive rebase to edit the message.",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Drop 3 commits…",
        "title": "Removes these 3 commits from main. Opens the interactive rebase to confirm.",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Rebase interactively from here…",
        "title": "Reorders, rewords, squashes or drops the oldest of these commits and every later one of main",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Copy 3 commit ids",
        "title": null,
      },
    ]
  `);
});

test("run menu, a merge in it", () => {
  expect(runMenu({ ...RUN, commits: [runCommit("7", 1), runCommit("8", 2, true), runCommit("9", 3)] })).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": true,
        "text": "Cherry-pick 3 commits",
        "title": "These commits include a merge.",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Squash 3 commits…",
        "title": "These commits include a merge. GitPerseus does not rebase merges interactively.",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Drop 3 commits…",
        "title": "These commits include a merge. GitPerseus does not rebase merges interactively.",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Rebase interactively from here…",
        "title": "These commits include a merge. GitPerseus does not rebase merges interactively.",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Copy 3 commit ids",
        "title": null,
      },
    ]
  `);
});

test("run menu, the branch's newest commits", () => {
  // main's tip is the run's newest commit.
  expect(runMenu({ ...RUN, anchor: oid("a"), commits: [runCommit("a", 0), runCommit("8", 1), runCommit("9", 2)] })).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": false,
        "text": "Cherry-pick 3 commits",
        "title": "Applies these 3 commits on top of main, oldest first",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Squash 3 commits…",
        "title": "Joins these 3 commits into one. Opens the interactive rebase to edit the message.",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Drop 3 commits…",
        "title": "These are the newest commits of main. Reset main to the commit below them instead.",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Rebase interactively from here…",
        "title": "Reorders, rewords, squashes or drops the oldest of these commits and every later one of main",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Copy 3 commit ids",
        "title": null,
      },
    ]
  `);
});

test("run menu, busy", async () => {
  await hold();
  expect(runMenu(RUN)).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": true,
        "text": "Cherry-pick 3 commits",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Squash 3 commits…",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Drop 3 commits…",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Rebase interactively from here…",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Copy 3 commit ids",
        "title": null,
      },
    ]
  `);
});

function toolbar(refs: Refs_Serialize): Item[] {
  refsNow = refs;
  render(<Toolbar bench={bench} refs={refs} name="alpha" head={refs.head} />);
  return items(screen.getByRole("toolbar"));
}

test("toolbar, the head branch has an upstream", () => {
  expect(toolbar(withUpstream)).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": false,
        "text": "Undo",
        "title": "Undo…",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Fetch",
        "title": "Fetch every remote and remove remote branches that are gone from it",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Pull",
        "title": "Pull origin/main into main (fast-forward if possible)",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "",
        "title": "Pull options",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Push",
        "title": "Push main to origin/main",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Branch",
        "title": "Create a branch at main",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Git flow",
        "title": "Git flow",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Stash",
        "title": "Save every change, untracked files included, and leave a clean working tree",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Pop",
        "title": "Pop the newest stash",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Terminal",
        "title": "Show the terminal",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Sign in",
        "title": "Connect to GitHub",
      },
    ]
  `);
});

test("toolbar, the head branch has no upstream", () => {
  expect(toolbar(noUpstream)).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": false,
        "text": "Undo",
        "title": "Undo…",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Fetch",
        "title": "Fetch every remote and remove remote branches that are gone from it",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Pull",
        "title": "main has no upstream. Set one from its menu.",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "",
        "title": "Pull options",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Push",
        "title": "Push main… (choose where)",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Branch",
        "title": "Create a branch at main",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Git flow",
        "title": "Git flow",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Stash",
        "title": "Save every change, untracked files included, and leave a clean working tree",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Pop",
        "title": "Pop the newest stash",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Terminal",
        "title": "Show the terminal",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Sign in",
        "title": "Connect to GitHub",
      },
    ]
  `);
});

test("toolbar, no commit yet", () => {
  expect(toolbar(unborn)).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": false,
        "text": "Undo",
        "title": "Undo…",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Fetch",
        "title": "Add a remote first: the plus beside REMOTE",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Pull",
        "title": "Add a remote first: the plus beside REMOTE",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "",
        "title": "Pull options",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Push",
        "title": "Add a remote first: the plus beside REMOTE",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Branch",
        "title": "There is no commit to branch from yet",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Git flow",
        "title": "Git flow",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Stash",
        "title": "Save every change, untracked files included, and leave a clean working tree",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Pop",
        "title": "No stash to pop",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Terminal",
        "title": "Show the terminal",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Sign in",
        "title": "Connect to GitHub",
      },
    ]
  `);
});

test("toolbar, while a write runs", async () => {
  await hold("Pushing alpha");
  expect(toolbar(withUpstream)).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": true,
        "text": "Undo",
        "title": "Wait for “Pushing alpha” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Fetch",
        "title": "Wait for “Pushing alpha” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Pull",
        "title": "Wait for “Pushing alpha” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "",
        "title": "Wait for “Pushing alpha” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Push",
        "title": "Wait for “Pushing alpha” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Branch",
        "title": "Wait for “Pushing alpha” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Git flow",
        "title": "Wait for “Pushing alpha” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Stash",
        "title": "Wait for “Pushing alpha” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Pop",
        "title": "Wait for “Pushing alpha” to finish",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Terminal",
        "title": "Show the terminal",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Sign in",
        "title": "Connect to GitHub",
      },
    ]
  `);
});

const status = (s: Partial<Status>): Status => ({ staged: [], unstaged: [], conflicted: [], in_progress: null, ...s });

async function banner(s: Status): Promise<Item[]> {
  commands.status.mockResolvedValue(s);
  render(<ConflictBanner repoId={1} />);
  await settle();
  return items(screen.getByRole("region", { name: "Operation in progress" }));
}

test("conflict banner, a merge with two conflicted files", async () => {
  expect(await banner(status({ in_progress: "Merge", conflicted: ["a.txt", "b.txt"] }))).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": true,
        "text": "Continue",
        "title": "Resolve 2 conflicted files first",
      },
      {
        "danger": true,
        "disabled": false,
        "text": "Abort",
        "title": null,
      },
    ]
  `);
});

test("conflict banner, a rebase with nothing conflicted", async () => {
  expect(await banner(status({ in_progress: "Rebase" }))).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": false,
        "text": "Continue",
        "title": null,
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Skip",
        "title": null,
      },
      {
        "danger": true,
        "disabled": false,
        "text": "Abort",
        "title": null,
      },
    ]
  `);
});

test("conflict banner, a cherry-pick while a write runs", async () => {
  await hold("Fetching alpha");
  expect(await banner(status({ in_progress: "CherryPick", conflicted: ["a.txt"] }))).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": true,
        "text": "Continue",
        "title": "Wait for “Fetching alpha” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Skip",
        "title": "Wait for “Fetching alpha” to finish",
      },
      {
        "danger": true,
        "disabled": true,
        "text": "Abort",
        "title": "Wait for “Fetching alpha” to finish",
      },
    ]
  `);
});

const CHANGES = status({
  unstaged: [{ path: "u.txt", old_path: null, kind: "Modified" }],
  staged: [{ path: "s.txt", old_path: null, kind: "Added" }],
});

async function changes(): Promise<Item[]> {
  commands.status.mockResolvedValue(CHANGES);
  const { container } = render(<ChangesPanel repoId={1} />);
  await settle();
  return items(container);
}

test("working changes, idle", async () => {
  expect(await changes()).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": false,
        "text": "Stage all",
        "title": null,
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Mu.txt",
        "title": "u.txt",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "↺",
        "title": "Discard u.txt",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "+",
        "title": "Stage u.txt",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Unstage all",
        "title": null,
      },
      {
        "danger": false,
        "disabled": false,
        "text": "As.txt",
        "title": "s.txt",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "−",
        "title": "Unstage s.txt",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Commit",
        "title": "Write a message first",
      },
    ]
  `);
});

test("working changes, while a write runs", async () => {
  await hold();
  expect(await changes()).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": true,
        "text": "Stage all",
        "title": null,
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Mu.txt",
        "title": "u.txt",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "↺",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "+",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Unstage all",
        "title": null,
      },
      {
        "danger": false,
        "disabled": false,
        "text": "As.txt",
        "title": "s.txt",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "−",
        "title": "Wait for “Merging feat” to finish",
      },
      {
        "danger": false,
        "disabled": true,
        "text": "Commit",
        "title": "Wait for “Merging feat” to finish",
      },
    ]
  `);
});

test("tab bar with settings", () => {
  const { container } = render(
    <TabBar
      tabs={[
        { id: 1, name: "alpha", path: "/r/alpha", head: { Branch: "main" } },
        { id: 2, name: "beta", path: "/r/beta", head: null },
      ]}
      activeId={1}
      onActivate={() => {}}
      onClose={() => {}}
      onOpen={() => {}}
      onInit={() => {}}
      onClone={() => {}}
      onSettings={() => {}}
    />,
  );
  expect(items(container)).toMatchInlineSnapshot(`
    [
      {
        "danger": false,
        "disabled": false,
        "text": "alpha",
        "title": "/r/alpha",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "×",
        "title": "Close alpha",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "beta",
        "title": "/r/beta",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "×",
        "title": "Close beta",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Open…",
        "title": null,
      },
      {
        "danger": false,
        "disabled": false,
        "text": "New…",
        "title": null,
      },
      {
        "danger": false,
        "disabled": false,
        "text": "Clone…",
        "title": null,
      },
      {
        "danger": false,
        "disabled": false,
        "text": "",
        "title": "Notifications",
      },
      {
        "danger": false,
        "disabled": false,
        "text": "",
        "title": "Settings",
      },
    ]
  `);
});

test("the status bar's running indicator, running and cancelling", async () => {
  render(<RunningIndicator repoId={1} />);
  await settle();
  await hold("Rebasing onto main");
  const band = () => screen.getByRole("group", { name: "Running operations" });
  const running = items(band());
  act(() => cancelWrite(1));
  expect({ running, cancelling: items(band()) }).toMatchInlineSnapshot(`
    {
      "cancelling": [
        {
          "danger": false,
          "disabled": true,
          "text": "Cancelling…",
          "title": null,
        },
      ],
      "running": [
        {
          "danger": false,
          "disabled": false,
          "text": "Cancel",
          "title": null,
        },
      ],
    }
  `);
});
