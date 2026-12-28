/**
 * Tests of the reference and commit menus (`RefMenu.tsx`, `graph/CommitMenu.tsx`) and the
 * actions they run: the entries offered, confirmations, ghosts of the focused entry,
 * double-clicks that switch, the active remote and the priority branches, against stand-in
 * core commands.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  status: vi.fn(),
  branchSwitch: vi.fn(),
  remoteBranchSwitch: vi.fn(),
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
  remoteSetActive: vi.fn(),
  forecast: vi.fn(),
  priorityBranches: vi.fn(),
  priorityBranchesSet: vi.fn(),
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
import { commitMenuEntries } from "../actions/commitActions";
import { runMenuEntries } from "../actions/runActions";
import { refMenuEntries, switchOnDoubleClick } from "../actions/refActions";
import type { Action } from "../actions/types";
import { currentGhost } from "../ghost/ghostStore";
import { CommitMenu } from "../graph/CommitMenu";
import { writeInFlight } from "../layout/writeGate";
import { clearNotices, Notices } from "../oplog/Notice";
import { NO_PLACE, expansionsMade, forgetPriority, loadPriority } from "../priority/priority";
import { write, type Workbench } from "./actions";
import { RefMenu, type RefTarget } from "./RefMenu";

const oid = (c: string) => c.repeat(40);
const refs: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    { name: "feat", oid: oid("b"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
    { name: "main", oid: oid("a"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true, worktree: null },
  ],
  remotes: [{ name: "origin/main", oid: oid("a") }],
  tags: [],
  stashes: [{ index: 0, message: "WIP on main: tidy", oid: oid("c") }],
  remote_names: [],
  active_remote: null,
  unborn_upstream: null,
  worktrees: [],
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
  commands.forecast.mockResolvedValue("Unknown");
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

test("commit menu offers cherry-pick, revert, the asking reset then soft and mixed, new branch here, checkout", () => {
  render(<CommitMenu bench={bench} commit={{ oid: oid("d"), summary: "Fix it", isMerge: false }} x={0} y={0} onClose={() => {}} />);
  const items = names();
  expect(items).toEqual(
    expect.arrayContaining([
      "Cherry-pick ddddddd",
      "Revert ddddddd",
      "Reset main here…",
      "Reset main here: soft",
      "Reset main here: mixed",
      "New branch here…",
      "Check out ddddddd",
    ]),
  );
  // The asking reset replaces the hard one, before soft and mixed.
  expect(items).not.toContain("Reset main here: hard…");
  const at = items.indexOf("Reset main here…");
  expect(items.slice(at, at + 3)).toEqual(["Reset main here…", "Reset main here: soft", "Reset main here: mixed"]);
});

test("Reset BRANCH here… opens the reset dialog for the commit, captured by id; stash drop and force delete each ask for confirmation", async () => {
  render(<CommitMenu bench={bench} commit={{ oid: oid("d"), summary: "Fix it", isMerge: false }} x={0} y={0} onClose={() => {}} />);
  fireEvent.click(screen.getByRole("menuitem", { name: "Reset main here…" }));
  await settle();
  expect(bench.openDialog).toHaveBeenCalledWith({ kind: "ResetTo", oid: oid("d"), name: "ddddddd", branch: "main", at: oid("a") });
  expect(commands.reset).not.toHaveBeenCalled();
  cleanup();

  // Stash drop.
  commands.stashDrop.mockResolvedValue(null);
  showRefMenu({ kind: "Stash", index: 0, oid: oid("c"), message: "WIP on main: tidy" });
  fireEvent.click(screen.getByRole("menuitem", { name: "Drop stash 0…" }));
  await settle();
  const dialog = screen.getByRole("alertdialog");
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

test("Reset BRANCH to NAME… is offered for another branch, a remote branch and a tag; disabled where the branch already is; never on a detached HEAD", async () => {
  const resetOf = (t: RefTarget) => {
    showRefMenu(t);
    const item = screen.queryByRole("menuitem", { name: new RegExp(`^Reset main to `) }) as HTMLButtonElement | null;
    return item;
  };
  // origin/main is where main is: offered, disabled, with its reason.
  let item = resetOf({ kind: "Remote", name: "origin/main", oid: oid("a") })!;
  expect(item.textContent).toBe("Reset main to origin/main…");
  expect(item.disabled).toBe(true);
  expect(item.title).toBe("main is already at origin/main");
  cleanup();
  // Elsewhere: offered; it opens the dialog with the commit captured when the menu was built.
  item = resetOf({ kind: "Tag", name: "v1", oid: oid("e") })!;
  expect(item.disabled).toBe(false);
  expect(item.title).toBe("Moves the branch; asks what happens to your work");
  fireEvent.click(item);
  await settle();
  expect(bench.openDialog).toHaveBeenCalledWith({ kind: "ResetTo", oid: oid("e"), name: "v1", branch: "main", at: oid("a") });
  cleanup();
  // The current branch's own menu has none.
  expect(resetOf({ kind: "Local", name: "main", oid: oid("a"), isHead: true })).toBeNull();
  cleanup();
  // A detached HEAD: no branch to reset, so no entry; the commit menu's says why.
  current = { ...refs, head: { Detached: oid("a") } } as Refs_Serialize;
  expect(resetOf({ kind: "Tag", name: "v1", oid: oid("e") })).toBeNull();
  cleanup();
  render(<CommitMenu bench={bench} commit={{ oid: oid("d"), summary: "Fix it", isMerge: false }} x={0} y={0} onClose={() => {}} />);
  const ask = screen.getByRole("menuitem", { name: /^Reset .* here…$/ }) as HTMLButtonElement;
  expect(ask.disabled).toBe(true);
  expect(ask.title).toBe("HEAD is not on a branch. Switch to a branch to reset it.");
});

test("a tag's whole menu: bring it in, branch from it, check it out, and push it behind a separator", () => {
  showRefMenu({ kind: "Tag", name: "v1", oid: oid("e") });
  const menu = screen.getByRole("menu");
  const shown = [...menu.querySelectorAll("[role=menuitem], [role=separator]")].map((el) => (el.getAttribute("role") === "separator" ? "—" : el.textContent));
  expect(shown).toEqual(["Merge v1 into main", "Rebase main onto v1", "Rebase interactively onto v1…", "Reset main to v1…", "—", "New branch from v1…", "Check out v1", "—", "Push tag v1"]);
});

const actions = (entries: (Action | "separator")[]) => entries.filter((e): e is Action => e !== "separator");

test("merge, rebase and reset to a reference carry the forecast to ask for; no other reference entry does", () => {
  const targets: RefTarget[] = [
    { kind: "Local", name: "feat", oid: oid("b"), isHead: false },
    { kind: "Remote", name: "origin/main", oid: oid("a") },
    { kind: "Tag", name: "v1", oid: oid("e") },
  ];
  for (const target of targets) {
    const name = target.kind === "Stash" ? "" : target.name;
    const full = { Local: "refs/heads/", Remote: "refs/remotes/", Tag: "refs/tags/", Stash: "", RemoteRepo: "", Worktree: "" }[target.kind] + name;
    const entries = actions(refMenuEntries(bench, target, null));
    expect(entries.find((a) => a.id === "ref.merge")?.ghost).toEqual({ kind: "Merge", rev: full, name, branch: "main" });
    expect(entries.find((a) => a.id === "ref.rebase")?.ghost).toEqual({ kind: "Rebase", rev: full, name, branch: "main" });
    // The reset is asked by the commit captured when the menu was built.
    expect(entries.find((a) => a.id === "ref.resetTo")?.ghost).toEqual({ kind: "Reset", rev: "oid" in target ? target.oid : "", name, branch: "main" });
    expect(entries.filter((a) => a.ghost).map((a) => a.id)).toEqual(["ref.merge", "ref.rebase", "ref.resetTo"]);
  }
  const stash = actions(refMenuEntries(bench, { kind: "Stash", index: 0, oid: oid("c"), message: "WIP" }, null));
  expect(stash.some((a) => a.ghost)).toBe(false);
});

test("the commit menu's cherry-pick, revert and resets carry the forecast to ask for; no other entry does", () => {
  const entries = actions(commitMenuEntries(bench, { oid: oid("d"), summary: "Fix it", isMerge: false }, null));
  const asked = (kind: string) => ({ kind, rev: oid("d"), name: "ddddddd", branch: "main" });
  expect(entries.filter((a) => a.ghost).map((a) => [a.id, a.ghost])).toEqual([
    ["commit.cherryPick", asked("CherryPick")],
    ["commit.revert", asked("Revert")],
    ["commit.reset.ask", asked("Reset")],
    ["commit.reset.soft", asked("Reset")],
    ["commit.reset.mixed", asked("Reset")],
  ]);
});

test("no entry of the run's menu carries a ghost", () => {
  const commit = (c: string) => ({ oid: oid(c), row: 0, summary: c, author: "ana", time: 0, is_merge: false });
  const run = { anchor: oid("7"), commits: [commit("7"), commit("8"), commit("9")], capped: false };
  const entries = actions(runMenuEntries(bench, run, null));
  expect(entries.map((a) => a.id)).toEqual(["run.cherryPick", "run.squash", "run.drop", "run.rebaseInteractive", "run.copyIds"]);
  expect(entries.filter((a) => a.ghost !== undefined)).toEqual([]);
});

test("in the commit menu the item with the focus asks for its forecast; closing the menu clears the ghost", async () => {
  const { unmount } = render(<CommitMenu bench={bench} commit={{ oid: oid("d"), summary: "Fix it", isMerge: false }} x={0} y={0} onClose={() => {}} />);
  await settle();
  // The first item has the focus when the menu opens.
  expect(document.activeElement?.textContent).toBe("Cherry-pick ddddddd");
  expect(commands.forecast).toHaveBeenLastCalledWith(1, "CherryPick", oid("d"));
  expect(currentGhost(1)?.ask.kind).toBe("CherryPick");
  fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
  expect(document.activeElement?.textContent).toBe("Revert ddddddd");
  expect(commands.forecast).toHaveBeenLastCalledWith(1, "Revert", oid("d"));
  await settle();
  expect(currentGhost(1)?.ask.kind).toBe("Revert");
  // An item that is not in the table clears it.
  screen.getByRole("menuitem", { name: "New branch here…" }).focus();
  expect(currentGhost(1)).toBeNull();
  screen.getByRole("menuitem", { name: "Reset main here: soft" }).focus();
  await settle();
  expect(currentGhost(1)?.ask.kind).toBe("Reset");
  unmount();
  expect(currentGhost(1)).toBeNull();
});

test("an answer that arrives after the menu closed shows no ghost", async () => {
  let answer: (f: string) => void = () => {};
  commands.forecast.mockImplementation(() => new Promise((r) => (answer = r)));
  const { unmount } = render(<CommitMenu bench={bench} commit={{ oid: oid("d"), summary: "Fix it", isMerge: false }} x={0} y={0} onClose={() => {}} />);
  expect(commands.forecast).toHaveBeenCalledTimes(1);
  unmount();
  answer("Moot");
  await settle();
  expect(currentGhost(1)).toBeNull();
});

test("the pointer gives an enabled item the focus, and never a disabled one", async () => {
  render(<CommitMenu bench={bench} commit={{ oid: oid("d"), summary: "Merge it", isMerge: true }} x={0} y={0} onClose={() => {}} />);
  await settle();
  // Cherry-pick and revert are disabled for a merge commit: the first enabled item has the focus.
  expect(document.activeElement?.textContent).toBe("Reset main here…");
  const revert = screen.getByRole("menuitem", { name: "Revert ddddddd" }) as HTMLButtonElement;
  expect(revert.disabled).toBe(true);
  fireEvent.pointerEnter(revert);
  expect(document.activeElement?.textContent).toBe("Reset main here…");
  expect(currentGhost(1)?.ask.kind).toBe("Reset");
  fireEvent.pointerEnter(screen.getByRole("menuitem", { name: "Check out ddddddd" }));
  expect(document.activeElement?.textContent).toBe("Check out ddddddd");
  expect(currentGhost(1)).toBeNull();
});

test("a double-click on a branch runs its menu's switch: a local branch, and a remote one by its own name, as a remote branch", async () => {
  commands.branchSwitch.mockResolvedValue("Done");
  commands.remoteBranchSwitch.mockResolvedValue(null);
  expect(switchOnDoubleClick(bench, { kind: "Local", name: "feat", oid: oid("b"), isHead: false })).toBe(true);
  await settle();
  expect(commands.branchSwitch).toHaveBeenLastCalledWith(1, "feat", expect.any(String));
  switchOnDoubleClick(bench, { kind: "Remote", name: "origin/feat", oid: oid("b") });
  await settle();
  // Never the local branch switch: a local branch literally named `origin/feat` is not it.
  expect(commands.remoteBranchSwitch).toHaveBeenLastCalledWith(1, "origin/feat", expect.any(String));
  expect(commands.branchSwitch).toHaveBeenCalledTimes(1);
});

test("a double-click on the current branch's remote branch does nothing; its menu still offers the switch", async () => {
  const origin: RefTarget = { kind: "Remote", name: "origin/main", oid: oid("a") };
  expect(switchOnDoubleClick(bench, origin)).toBe(false);
  await settle();
  expect(commands.branchSwitch).not.toHaveBeenCalled();
  expect(refMenuEntries(bench, origin, null).some((e) => e !== "separator" && e.id === "ref.switch")).toBe(true);
});

test("a double-click on a branch checked out in a worktree whose folder is gone runs nothing, and says so", async () => {
  const before = current;
  current = {
    ...refs,
    locals: refs.locals.map((b) => (b.name === "feat" ? { ...b, worktree: "/r/app-feat" } : b)),
    worktrees: [{ path: "/r/app-feat", name: "app-feat", branch: "feat", head: oid("b"), is_main: false, is_current: false, locked: false, missing: true }],
  };
  try {
    expect(switchOnDoubleClick(bench, { kind: "Local", name: "feat", oid: oid("b"), isHead: false })).toBe(false);
    await settle();
    expect(commands.branchSwitch).not.toHaveBeenCalled();
  } finally {
    current = before;
  }
});

test("a double-click on the current branch, a tag or a stash does nothing", async () => {
  expect(switchOnDoubleClick(bench, { kind: "Local", name: "main", oid: oid("a"), isHead: true })).toBe(false);
  expect(switchOnDoubleClick(bench, { kind: "Tag", name: "v1", oid: oid("a") })).toBe(false);
  switchOnDoubleClick(bench, { kind: "Stash", index: 0, oid: oid("c"), message: "WIP on main: tidy" });
  await settle();
  for (const c of Object.values(commands)) if (c !== commands.status) expect(c).not.toHaveBeenCalled();
  expect(bench.openDialog).not.toHaveBeenCalled();
});

test("a double-click on a branch while another write runs says, as information, which one to wait for, and sends nothing", async () => {
  render(<Notices />);
  let finish!: () => void;
  const first = write(bench, "Fetching origin", () => new Promise<null>((r) => (finish = () => r(null))));
  switchOnDoubleClick(bench, { kind: "Local", name: "feat", oid: oid("b"), isHead: false });
  await settle();
  expect(commands.branchSwitch).not.toHaveBeenCalled();
  expect(screen.getByText("Wait for “Fetching origin” to finish.")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  finish();
  await first;
});

describe("a remote's line", () => {
  const two: Refs_Serialize = { ...refs, remote_names: ["fork", "origin"], active_remote: "origin" };
  const fork: RefTarget = { kind: "RemoteRepo", name: "fork" };
  const origin: RefTarget = { kind: "RemoteRepo", name: "origin" };

  test("its menu makes it the active remote through the write, under its label", async () => {
    current = two;
    let finish!: () => void;
    commands.remoteSetActive.mockReturnValue(new Promise((r) => (finish = () => r(null))));
    const onClose = showRefMenu(fork);
    expect(screen.getByRole("menu", { name: "fork" })).toBeTruthy();
    // `Fetch fork` follows (remotes design).
    expect(names()).toEqual(["Make fork the active remote", "Fetch fork", "Rename fork…", "Change address…", "Remove fork…"]);
    const item = screen.getByRole("menuitem", { name: "Make fork the active remote" }) as HTMLButtonElement;
    expect(item.disabled).toBe(false);
    fireEvent.click(item);
    await settle();
    expect(onClose).toHaveBeenCalled();
    expect(commands.remoteSetActive).toHaveBeenCalledExactlyOnceWith(1, "fork", expect.any(String));
    expect(writeInFlight(1)).toBe("Making fork the active remote");
    finish();
    await settle();
    expect(writeInFlight(1)).toBeNull();
  });

  test("Rename, Change address and Remove open their dialogs for that remote; Remove is the danger entry", () => {
    current = two;
    for (const [label, request] of [
      ["Rename fork…", { kind: "RenameRemote", name: "fork" }],
      ["Change address…", { kind: "RemoteAddress", name: "fork" }],
      ["Remove fork…", { kind: "RemoveRemote", name: "fork" }],
    ] as const) {
      vi.mocked(bench.openDialog).mockClear();
      const onClose = showRefMenu(fork);
      fireEvent.click(screen.getByRole("menuitem", { name: label }));
      expect(onClose).toHaveBeenCalled();
      expect(bench.openDialog).toHaveBeenCalledExactlyOnceWith(request);
      cleanup();
    }
    const danger = refMenuEntries(bench, fork, null).filter((e): e is Action => e !== "separator" && !!e.danger);
    expect(danger.map((e) => e.id)).toEqual(["remote.remove"]);
    // While a write runs, each says which.
    for (const e of refMenuEntries(bench, fork, "Wait for “Pushing” to finish")) if (e !== "separator") expect(e.disabled, e.id).toBe("Wait for “Pushing” to finish");
  });

  test("a remote's name is shown on one line in its entries", () => {
    const odd = "fo\nrk";
    current = { ...two, remote_names: [odd, "origin"] };
    const labels = refMenuEntries(bench, { kind: "RemoteRepo", name: odd }, null).map((e) => (e === "separator" ? e : e.label));
    for (const l of labels) expect(l).not.toContain("\n");
  });

  test("on the active remote the entry is disabled and says why", () => {
    current = two;
    showRefMenu(origin);
    const item = screen.getByRole("menuitem", { name: "Make origin the active remote" }) as HTMLButtonElement;
    expect(item.disabled).toBe(true);
    expect(item.getAttribute("title")).toBe("origin is the active remote");
  });

  test("the core's refusal is shown as the usual notice", async () => {
    current = two;
    // As the core sends it: `refused(format!("There is no remote named {name:?}."))` is
    // `CoreError::new(GitFailed, …)`, no detail, and no log entry (refused before Git runs),
    // so `log_entry` is left out of the JSON.
    commands.remoteSetActive.mockRejectedValue({ kind: "GitFailed", message: 'There is no remote named "fork".', detail: null });
    showRefMenu(fork);
    fireEvent.click(screen.getByRole("menuitem", { name: "Make fork the active remote" }));
    await settle();
    // What a person sees: the sentence alone, with no detail and no link to a log entry.
    const alert = screen.getByRole("alert");
    expect(alert.querySelector("p")!.textContent).toBe('There is no remote named "fork".');
    expect(alert.querySelector("pre")).toBeNull();
    expect(within(alert).queryByRole("button", { name: /log/i })).toBeNull();
    expect(within(alert).getAllByRole("button").map((b) => b.getAttribute("aria-label") ?? b.textContent)).toEqual(["Dismiss"]);
  });

  test("a double-click makes it the active remote; on the active one it does nothing", async () => {
    current = two;
    commands.remoteSetActive.mockResolvedValue(null);
    switchOnDoubleClick(bench, origin);
    await settle();
    expect(commands.remoteSetActive).not.toHaveBeenCalled();
    switchOnDoubleClick(bench, fork);
    await settle();
    expect(commands.remoteSetActive).toHaveBeenCalledExactlyOnceWith(1, "fork", expect.any(String));
    expect(commands.branchSwitch).not.toHaveBeenCalled();
  });
});

describe("priority branches", () => {
  /** feat checked out in a linked worktree. */
  const elsewhere: Refs_Serialize = {
    ...refs,
    locals: refs.locals.map((b) => (b.name === "feat" ? { ...b, worktree: "/r/app-feat" } : b)),
    worktrees: [
      { path: "/r/app", name: "app", branch: "main", head: oid("a"), is_main: true, is_current: true, locked: false, missing: false },
      { path: "/r/app-feat", name: "app-feat", branch: "feat", head: oid("b"), is_main: false, is_current: false, locked: false, missing: false },
    ],
  };
  const FEAT: RefTarget = { kind: "Local", name: "feat", oid: oid("b"), isHead: false };
  const MAIN: RefTarget = { kind: "Local", name: "main", oid: oid("a"), isHead: true };
  /** The last three entries of `target`'s menu: separator, add or remove, the dialog. */
  const tail = (target: RefTarget, busy: string | null = null) =>
    refMenuEntries(bench, target, busy)
      .slice(-3)
      .map((e) => (e === "separator" ? e : { id: e.id, label: e.label, disabled: e.disabled, preview: e.preview }));

  async function hold(names: string[]) {
    commands.priorityBranches.mockResolvedValue(names);
    await act(async () => loadPriority(1));
  }
  beforeEach(() => {
    commands.priorityBranchesSet.mockImplementation(async (_id: number, names: string[]) => names);
  });
  afterEach(() => forgetPriority(1));

  test("a local branch offers Make NAME a priority branch, or Remove when it is one", async () => {
    await hold(["main"]);
    const dialog = { id: "branch.priority", label: "Priority branches…", disabled: null, preview: null };
    // Any other branch, a branch checked out in another worktree, the current branch.
    for (const [r, target] of [
      [refs, FEAT],
      [elsewhere, FEAT],
    ] as const) {
      current = r;
      expect(tail(target)).toEqual(["separator", { id: "branch.priority.add", label: "Make feat a priority branch", disabled: null, preview: null }, dialog]);
    }
    current = refs;
    expect(tail(MAIN)).toEqual(["separator", { id: "branch.priority.remove", label: "Remove main from the priority branches", disabled: null, preview: null }, dialog]);
    await hold(["feat"]);
    for (const r of [refs, elsewhere]) {
      current = r;
      expect(tail(FEAT)[1]).toEqual({ id: "branch.priority.remove", label: "Remove feat from the priority branches", disabled: null, preview: null });
    }
    current = refs;
    expect(tail(MAIN)[1]).toEqual({ id: "branch.priority.add", label: "Make main a priority branch", disabled: null, preview: null });
    // No other reference's menu has them.
    for (const target of [
      { kind: "Remote", name: "origin/main", oid: oid("a") },
      { kind: "Stash", index: 0, oid: oid("c"), message: "WIP on main: tidy" },
    ] as RefTarget[]) {
      expect(refMenuEntries(bench, target, null).some((e) => e !== "separator" && e.id.startsWith("branch.priority"))).toBe(false);
    }
  });

  test("the entries save the list and open the dialog", async () => {
    await hold(["main"]);
    showRefMenu(FEAT);
    fireEvent.click(screen.getByRole("menuitem", { name: "Make feat a priority branch" }));
    await settle();
    expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(1, ["main", "feat"]);
    cleanup();
    showRefMenu(MAIN);
    fireEvent.click(screen.getByRole("menuitem", { name: "Remove main from the priority branches" }));
    await settle();
    expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(1, ["feat"]);
    cleanup();
    showRefMenu(MAIN);
    fireEvent.click(screen.getByRole("menuitem", { name: "Priority branches…" }));
    expect(bench.openDialog).toHaveBeenLastCalledWith({ kind: "PriorityBranches" });
  });

  test("Make NAME a priority branch is disabled at 16 with its reason", async () => {
    await hold(Array.from({ length: 16 }, (_, i) => `b${i}`));
    expect(tail(FEAT)[1]).toEqual({ id: "branch.priority.add", label: "Make feat a priority branch", disabled: "The priority list is full (16 branches).", preview: null });
    showRefMenu(FEAT);
    const item = screen.getByRole("menuitem", { name: "Make feat a priority branch" });
    expect(item.getAttribute("title")).toBe("The priority list is full (16 branches).");
    // Removing is never refused, nor is the dialog.
    await hold([...Array.from({ length: 15 }, (_, i) => `b${i}`), "feat"]);
    expect(tail(FEAT)[1]).toEqual({ id: "branch.priority.remove", label: "Remove feat from the priority branches", disabled: null, preview: null });
  });

  test("a branch on the list only through a pattern says so, disabled, and offers no Make", async () => {
    await hold(["f*"]);
    const by = { id: "branch.priority.pattern", label: "feat is a priority branch by the pattern f*", disabled: "Change or remove the pattern under Priority branches…", preview: null };
    expect(tail(FEAT)).toEqual(["separator", by, { id: "branch.priority", label: "Priority branches…", disabled: null, preview: null }]);
    expect(tail(MAIN)[1]).toEqual({ id: "branch.priority.add", label: "Make main a priority branch", disabled: null, preview: null });
    showRefMenu(FEAT);
    const item = screen.getByRole("menuitem", { name: "feat is a priority branch by the pattern f*" });
    expect(item.getAttribute("aria-disabled") ?? String((item as HTMLButtonElement).disabled)).toBe("true");
    expect(screen.queryByRole("menuitem", { name: "Make feat a priority branch" })).toBeNull();
    cleanup();
    // The earlier of two patterns places it; a name on the list wins over every pattern.
    await hold(["nothing/*", "*a*", "f*"]);
    expect(tail(FEAT)[1]).toMatchObject({ label: "feat is a priority branch by the pattern *a*" });
    await hold(["f*", "feat"]);
    expect(tail(FEAT)[1]).toEqual({ id: "branch.priority.remove", label: "Remove feat from the priority branches", disabled: null, preview: null });
  });

  test("with 16 branches placed, Make NAME is disabled: it would get no place", async () => {
    const r16 = Array.from({ length: 16 }, (_, i) => ({ ...refs.locals[0], name: `a/${String(i).padStart(2, "0")}` }));
    // a/00 … a/15 fill the places; a/16 matches but is cut; feat and main match nothing.
    current = { ...refs, locals: [...r16, { ...refs.locals[0], name: "a/16" }, ...refs.locals] };
    await hold(["a/*"]);
    const make = (name: string) => ({ id: "branch.priority.add", label: `Make ${name} a priority branch`, disabled: NO_PLACE, preview: null });
    expect(tail(FEAT)[1]).toEqual(make("feat"));
    expect(tail({ kind: "Local", name: "a/16", oid: oid("b"), isHead: false })[1]).toEqual(make("a/16"));
    expect(tail({ kind: "Local", name: "a/03", oid: oid("b"), isHead: false })[1]).toMatchObject({ label: "a/03 is a priority branch by the pattern a/*" });
    // A name on the list past the cut can still be removed.
    await hold(["a/*", "main"]);
    expect(tail(MAIN)[1]).toEqual({ id: "branch.priority.remove", label: "Remove main from the priority branches", disabled: null, preview: null });
    current = refs;
  });

  test("many menus over one references read expand the list once", async () => {
    await hold(["f*", "nothing/*"]);
    const before = expansionsMade();
    for (let i = 0; i < 50; i++) for (const target of [FEAT, MAIN]) refMenuEntries(bench, target, null);
    expect(expansionsMade()).toBe(before + 1);
  });

  test("the priority entries are not disabled while a write runs", async () => {
    await hold(["main"]);
    const busy = "Wait for “Merging feat” to finish";
    for (const target of [FEAT, MAIN]) {
      const [, toggle, dialog] = tail(target, busy);
      expect(toggle).toMatchObject({ disabled: null });
      expect(dialog).toMatchObject({ disabled: null });
    }
    current = elsewhere;
    expect(tail(FEAT, busy).slice(1)).toMatchObject([{ disabled: null }, { disabled: null }]);
  });
});
