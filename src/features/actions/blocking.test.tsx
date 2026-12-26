/**
 * While a write runs in a repository, no other write of it can be started from the
 * interface, by any route, and the person sees why: a control is disabled with the write
 * gate's reason (`busyText`); a route with no control (a shortcut, a double click) does
 * nothing but say why once, as information. Nothing is sent and nothing is queued; when the
 * write ends, every route works again. One test per kind of route.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  ...(await import("../../test/steps")).stepsStandIns(),
  status: vi.fn(),
  refsList: vi.fn(),
  merge: vi.fn(),
  branchSwitch: vi.fn(),
  branchCreate: vi.fn(),
  fetchAll: vi.fn(),
  opCancel: vi.fn(() => Promise.resolve(null)),
  forecast: vi.fn(() => Promise.resolve("Unknown")),
  fetchStatus: vi.fn((_id: number): Promise<unknown> => Promise.resolve({ failing: false, last_fetched_ms: null })),
  windowVisible: vi.fn(() => Promise.resolve(null)),
  priorityBranches: vi.fn(() => Promise.resolve([])),
}));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  return {
    commands,
    events: {
      stepsChanged: quiet,
      repoChanged: quiet,
      repoGone: quiet,
      opProgress: quiet,
      clonePasswordIgnored: quiet,
      fetchStatusChanged: quiet,
      autoFetchFailed: quiet,
    },
  };
});

import { DropMenu } from "../drag/DropMenu";
import { runWrite } from "../layout/writeGate";
import { notifications } from "../notify/store";
import { clearNotices } from "../oplog/Notice";
import type { Workbench } from "../refs/actions";
import { BranchDialog } from "../refs/BranchDialog";
import { RefMenu, type RefTarget } from "../refs/RefMenu";
import { Toolbar } from "../remotes/Toolbar";
import { installUndoShortcut } from "../undo/shortcut";
import { UndoRequests } from "../undo/undoRequests";
import { workspaceContext, type WorkspaceContext } from "./context";
import { paletteActions } from "./paletteActions";
import { switchOnDoubleClick } from "./refActions";
import type { Action } from "./types";

const oid = (c: string) => c.repeat(40);
const refs: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    { name: "feat", oid: oid("b"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
    { name: "main", oid: oid("a"), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", ahead: 0, behind: 0, is_head: true, worktree: null },
  ],
  remotes: [{ name: "origin/main", oid: oid("a") }],
  tags: [],
  stashes: [],
  remote_names: ["origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
};
const feat: RefTarget = { kind: "Local", name: "feat", oid: oid("b"), isHead: false };
const bench: Workbench = {
  repoId: 1,
  refs: () => refs,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
};

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));
const REASON = "Wait for “Rebasing onto main” to finish";

let release: (() => void) | null = null;
/** A write holds repository 1's gate until `end` (or the test's end). */
async function hold() {
  const held = new Promise<null>((r) => (release = () => r(null)));
  act(() => void runWrite(1, "Rebasing onto main", () => held));
  await settle();
}
/** The held write ends. */
async function end() {
  release?.();
  release = null;
  await settle();
}

/** The notices raised: kind and message. */
const said = () => notifications().map((n) => ({ kind: n.kind, message: n.message, count: n.count }));

beforeEach(() => {
  vi.clearAllMocks();
  clearNotices();
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: [], in_progress: null });
  commands.refsList.mockResolvedValue(refs);
  commands.merge.mockResolvedValue("Done");
  commands.branchSwitch.mockResolvedValue(null);
  commands.branchCreate.mockResolvedValue(null);
  commands.fetchAll.mockResolvedValue(null);
});
afterEach(async () => {
  cleanup();
  await end();
});

test("a toolbar button: disabled with the reason, sends nothing; works again once the write ends", async () => {
  render(<Toolbar bench={bench} refs={refs} name="alpha" head={refs.head} />);
  await hold();
  const fetch = screen.getByRole("button", { name: "Fetch" }) as HTMLButtonElement;
  expect(fetch.disabled).toBe(true);
  expect(fetch.title).toBe(REASON);
  fireEvent.click(fetch);
  await settle();
  expect(commands.fetchAll).not.toHaveBeenCalled();
  await end();
  expect(fetch.disabled).toBe(false);
  fireEvent.click(fetch);
  await settle();
  expect(commands.fetchAll).toHaveBeenCalledTimes(1);
});

test("a context menu item: greyed and inert with the reason; works again once the write ends", async () => {
  await hold();
  render(<RefMenu bench={bench} target={feat} x={0} y={0} onClose={() => {}} />);
  const merge = screen.getByRole("menuitem", { name: "Merge feat into main" }) as HTMLButtonElement;
  expect(merge.disabled).toBe(true);
  expect(merge.title).toBe(REASON);
  fireEvent.click(merge);
  await settle();
  expect(commands.merge).not.toHaveBeenCalled();
  cleanup();
  await end();
  render(<RefMenu bench={bench} target={feat} x={0} y={0} onClose={() => {}} />);
  expect((screen.getByRole("menuitem", { name: "Merge feat into main" }) as HTMLButtonElement).disabled).toBe(false);
});

test("a palette action: disabled with the reason; Cancel of the running write is never blocked", async () => {
  const ctx = { bench, name: "alpha", status: () => null, selected: () => null, selectedOid: () => null, run: () => null, graph: () => null, graphInfo: () => null, showFileDiff: () => {}, focusCommitBox: () => {}, toggleAmend: () => {}, focusCommitSearch: () => {}, backToWorkingChanges: () => {}, cancelRunning: vi.fn() } as unknown as WorkspaceContext;
  expect(workspaceContext()).toBeNull();
  await hold();
  const entries = paletteActions(null, ctx);
  const fetch = entries.find((e) => e.id === "remote.fetch") as Action;
  expect(fetch.disabled).toBe(REASON);
  const cancel = entries.find((e) => e.id === "write.cancel") as Action;
  expect(cancel.disabled).toBeNull();
  await end();
  expect((paletteActions(null, ctx).find((e) => e.id === "remote.fetch") as Action).disabled).toBeNull();
});

test("Cmd+Z: opens nothing and asks nothing while a write runs, and says why once, as information; works again once it ends", async () => {
  render(<UndoRequests activeId={1} View={() => <div role="dialog" aria-label="Undo" />} />);
  const stop = installUndoShortcut(() => 1);
  try {
    await hold();
    fireEvent.keyDown(document.body, { key: "z", metaKey: true });
    await settle();
    expect(commands.undoPlan).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog", { name: "Undo" })).toBeNull();
    expect(said()).toEqual([{ kind: "info", message: `${REASON}.`, count: 1 }]);
    await end();
    fireEvent.keyDown(document.body, { key: "z", metaKey: true });
    await settle();
    expect(commands.undoPlan).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("dialog", { name: "Undo" })).toBeTruthy();
  } finally {
    stop();
  }
});

test("a double click that would switch: sends nothing and asks nothing, says why once, as information; works again once the write ends", async () => {
  await hold();
  act(() => void switchOnDoubleClick(bench, feat));
  await settle();
  expect(commands.branchSwitch).not.toHaveBeenCalled();
  expect(said()).toEqual([{ kind: "info", message: `${REASON}.`, count: 1 }]);
  expect(screen.queryByRole("alertdialog")).toBeNull();
  await end();
  act(() => void switchOnDoubleClick(bench, feat));
  await settle();
  expect(commands.branchSwitch).toHaveBeenCalledExactlyOnceWith(1, "feat", expect.any(String));
});

test("a drop: the menu it opens has every write greyed and inert with the reason; nothing is sent", async () => {
  await hold();
  render(<DropMenu bench={bench} source={{ kind: "Ref", target: feat }} at={{ kind: "Working" }} x={0} y={0} onClose={() => {}} />);
  const menu = screen.getByRole("menu", { name: "feat and main" });
  const items = within(menu).getAllByRole("menuitem") as HTMLButtonElement[];
  expect(items.length).toBeGreaterThan(0);
  for (const item of items) {
    expect(item.disabled).toBe(true);
    expect(item.title).toBe(REASON);
    fireEvent.click(item);
  }
  await settle();
  expect(commands.merge).not.toHaveBeenCalled();
  expect(commands.branchSwitch).not.toHaveBeenCalled();
});

test("a dialog open when a write starts: its field stays usable, its confirm and Enter are blocked with the reason shown, and it works once the write ends with what was typed", async () => {
  render(<BranchDialog bench={bench} request={{ kind: "CreateBranch", start: oid("b"), startLabel: "feat" }} onClose={() => {}} />);
  const field = screen.getByRole("textbox", { name: "Branch name" }) as HTMLInputElement;
  fireEvent.change(field, { target: { value: "topic" } });
  await hold();
  const create = screen.getByRole("button", { name: "Create branch" }) as HTMLButtonElement;
  expect(create.disabled).toBe(true);
  expect(screen.getByRole("dialog").textContent).toContain(`${REASON}.`);
  // The field is still usable.
  fireEvent.change(field, { target: { value: "topic-2" } });
  expect(field.value).toBe("topic-2");
  fireEvent.submit(field.form!);
  fireEvent.click(create);
  await settle();
  expect(commands.branchCreate).not.toHaveBeenCalled();
  await end();
  expect(create.disabled).toBe(false);
  expect(field.value).toBe("topic-2");
  fireEvent.submit(field.form!);
  await settle();
  expect(commands.branchCreate).toHaveBeenCalledExactlyOnceWith(1, "topic-2", oid("b"), true, expect.any(String));
});

test("a refused write (a route that reached the gate) says why as information, never as an error card", async () => {
  const { write } = await import("../refs/actions");
  await hold();
  let r: unknown;
  await act(async () => void (r = await write(bench, "Merging feat", (opId) => commands.merge(1, "refs/heads/feat", opId))));
  expect(r).toBeNull();
  expect(commands.merge).not.toHaveBeenCalled();
  expect(said()).toEqual([{ kind: "info", message: `${REASON}.`, count: 1 }]);
});
