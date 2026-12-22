import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  status: vi.fn(),
  branchSwitch: vi.fn(),
  branchDelete: vi.fn(),
  merge: vi.fn(),
  rebase: vi.fn(),
  cherryPick: vi.fn(),
  revert: vi.fn(),
  reset: vi.fn(),
  checkoutDetached: vi.fn(),
  stashApply: vi.fn(),
  stashPop: vi.fn(),
  stashDrop: vi.fn(),
}));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    repoChanged: { listen: () => Promise.resolve(() => {}) },
    repoGone: { listen: () => Promise.resolve(() => {}) },
  },
}));

import { passArming } from "../../test/clock";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import { CommitMenu } from "../graph/CommitMenu";
import { clearNotices, Notices } from "../oplog/Notice";
import type { Workbench } from "./actions";
import { RefMenu, type RefTarget } from "./RefMenu";

const oid = (c: string) => c.repeat(40);
const refs: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    { name: "feat", oid: oid("b"), upstream: null, upstream_configured: false, ahead: 0, behind: 0, is_head: false },
    { name: "main", oid: oid("a"), upstream: null, upstream_configured: false, ahead: 0, behind: 0, is_head: true },
  ],
  remotes: [{ name: "origin/main", oid: oid("a") }],
  tags: [],
  stashes: [{ index: 0, message: "WIP on main: tidy", oid: oid("c") }],
};

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

let current: Refs_Serialize = refs;
let watches: { still: (r: Refs_Serialize) => boolean; ctrl: AbortController }[] = [];
const bench: Workbench = {
  repoId: 1,
  refs: () => current,
  watch(still) {
    const ctrl = new AbortController();
    watches.push({ still, ctrl });
    return { signal: ctrl.signal, stop: () => {} };
  },
  openDialog: vi.fn(),
};

/** The references change, as a refresh would report them. */
async function refsBecome(next: Refs_Serialize) {
  current = next;
  for (const w of watches) if (!w.still(next)) w.ctrl.abort();
  await settle();
}

beforeEach(() => {
  vi.clearAllMocks();
  clearNotices();
  current = refs;
  watches = [];
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: [], in_progress: null });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function showRefMenu(target: RefTarget) {
  const onClose = vi.fn();
  render(
    <>
      <Notices />
      <RefMenu bench={bench} target={target} x={10} y={10} onClose={onClose} />
      <ConfirmDialog />
    </>,
  );
  return onClose;
}

const names = () => screen.getAllByRole("menuitem").map((m) => m.textContent);

test("ref menu offers switch, merge, rebase, rename, delete for a local branch", () => {
  showRefMenu({ kind: "Local", name: "feat", oid: oid("b"), isHead: false });
  expect(screen.getByRole("menu")).toBeTruthy();
  expect(names()).toEqual(
    expect.arrayContaining(["Switch to feat", "Merge feat into main", "Rebase main onto feat", "Rename feat…", "Delete feat"]),
  );
  // The first item has focus, and the arrow keys move through the items.
  expect(document.activeElement?.textContent).toBe("Switch to feat");
  fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
  expect(document.activeElement?.textContent).toBe("Merge feat into main");
});

test("ref menu actions send full reference names where a revision is meant", async () => {
  commands.merge.mockResolvedValue("Done");
  const onClose = showRefMenu({ kind: "Local", name: "feat", oid: oid("b"), isHead: false });
  fireEvent.click(screen.getByRole("menuitem", { name: "Merge feat into main" }));
  await settle();
  expect(onClose).toHaveBeenCalled();
  expect(commands.merge).toHaveBeenCalledWith(1, "refs/heads/feat", expect.any(String));
});

test("commit menu offers cherry-pick, revert, reset (three modes), new branch here, checkout", () => {
  render(<CommitMenu bench={bench} commit={{ oid: oid("d"), summary: "Fix it", isMerge: false }} x={0} y={0} onClose={() => {}} />);
  const items = names();
  expect(items).toEqual(
    expect.arrayContaining([
      "Cherry-pick ddddddd",
      "Revert ddddddd",
      "Reset main here: soft",
      "Reset main here: mixed",
      "Reset main here: hard…",
      "New branch here…",
      "Check out ddddddd",
    ]),
  );
});

test("hard reset, stash drop and force delete each ask for confirmation", async () => {
  // Hard reset: the dialog names the commit and what is lost.
  commands.reset.mockResolvedValue(null);
  render(
    <>
      <CommitMenu bench={bench} commit={{ oid: oid("d"), summary: "Fix it", isMerge: false }} x={0} y={0} onClose={() => {}} />
      <ConfirmDialog />
    </>,
  );
  fireEvent.click(screen.getByRole("menuitem", { name: "Reset main here: hard…" }));
  await settle();
  // Whether it can be undone is asked first, for the commit the reset is then given.
  expect(commands.undoCover).toHaveBeenCalledWith(1, { ResetHard: { oid: oid("d") } });
  let dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("ddddddd");
  expect(dialog.textContent).toContain("Fix it");
  expect(dialog.textContent).toMatch(/uncommitted changes in the working tree and the index/);
  // Git's hard reset removes untracked files in the way of the commit's files: said so.
  expect(dialog.textContent).toMatch(/Untracked files are kept, except those in the way of files in ddddddd/);
  expect(commands.reset).not.toHaveBeenCalled();
  passArming();
  fireEvent.click(within(dialog).getByRole("button", { name: "Reset hard" }));
  await settle();
  expect(commands.reset).toHaveBeenCalledWith(1, oid("d"), "Hard", expect.any(String));
  cleanup();

  // Stash drop.
  commands.stashDrop.mockResolvedValue(null);
  showRefMenu({ kind: "Stash", index: 0, oid: oid("c"), message: "WIP on main: tidy" });
  fireEvent.click(screen.getByRole("menuitem", { name: "Drop stash 0…" }));
  await settle();
  dialog = screen.getByRole("alertdialog");
  expect(commands.undoCover).toHaveBeenLastCalledWith(1, "References");
  expect(dialog.textContent).toContain("WIP on main: tidy");
  expect(commands.stashDrop).not.toHaveBeenCalled();
  passArming();
  fireEvent.click(within(dialog).getByRole("button", { name: "Drop" }));
  await settle();
  expect(commands.stashDrop).toHaveBeenCalledWith(1, 0, oid("c"), expect.any(String));
});

test("a stash drop confirmation is withdrawn when the stash list changes", async () => {
  showRefMenu({ kind: "Stash", index: 0, oid: oid("c"), message: "WIP on main: tidy" });
  fireEvent.click(screen.getByRole("menuitem", { name: "Drop stash 0…" }));
  await settle();
  expect(screen.getByRole("alertdialog")).toBeTruthy();
  await refsBecome({ ...refs, stashes: [{ index: 0, message: "newer", oid: oid("e") }, { ...refs.stashes[0], index: 1 }] });
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.stashDrop).not.toHaveBeenCalled();
});

test("deleting an unmerged branch shows the NotMerged explanation and offers a confirmed force delete", async () => {
  commands.branchDelete.mockRejectedValueOnce({
    kind: "NotMerged",
    message: 'The branch "feat" is not fully merged. Deleting it may lose commits.',
    detail: "error: the branch 'feat' is not fully merged",
  });
  commands.branchDelete.mockResolvedValueOnce(null);
  showRefMenu({ kind: "Local", name: "feat", oid: oid("b"), isHead: false });
  fireEvent.click(screen.getByRole("menuitem", { name: "Delete feat" }));
  await settle();
  expect(commands.branchDelete).toHaveBeenCalledWith(1, "feat", false, expect.any(String));
  const dialog = screen.getByRole("alertdialog");
  expect(commands.undoCover).toHaveBeenCalledWith(1, "References");
  expect(dialog.textContent).toContain("is not fully merged");
  expect(commands.branchDelete).toHaveBeenCalledTimes(1);
  passArming();
  fireEvent.click(within(dialog).getByRole("button", { name: "Force delete" }));
  await settle();
  expect(commands.branchDelete).toHaveBeenLastCalledWith(1, "feat", true, expect.any(String));
});

test("Escape closes a menu", () => {
  const onClose = showRefMenu({ kind: "Local", name: "feat", oid: oid("b"), isHead: false });
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  expect(onClose).toHaveBeenCalled();
});

test("a focused menu item shows a visible outline", () => {
  showRefMenu({ kind: "Local", name: "feat", oid: oid("b"), isHead: false });
  const item = screen.getAllByRole("menuitem")[0];
  expect(item.className).toContain("focus-visible:outline-2");
  expect(item.className).not.toContain("outline-none");
});
