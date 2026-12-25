/**
 * Tests of the workspace's side of the working row (`useWorkingRow.ts`): the moments that move
 * the selection to HEAD's commit, with no references read, held under a menu or a tab left,
 * and the window after a drop.
 */
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Refs_Serialize, Status } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({ refsList: vi.fn(), headOid: vi.fn() }));
vi.mock("../../ipc/bindings", () => ({ commands }));

// The status, delivered by the test.
const feeds = vi.hoisted(() => ({
  status: new Set<(s: Status) => void>(),
}));
vi.mock("../changes/statusStore", () => ({
  subscribeStatus: (_id: number, l: { status: (s: Status) => void }) => {
    feeds.status.add(l.status);
    return () => feeds.status.delete(l.status);
  },
}));
vi.mock("../drag/drag", () => ({ useDragOffers: () => false }));

import { tellCommitted } from "./committed";
import { DROP_STATUS_MS, forgetOpenedForTests, useWorkingRow, type DropPick } from "./useWorkingRow";

const CLEAN: Status = { staged: [], unstaged: [], conflicted: [], in_progress: null };
const DIRTY: Status = { ...CLEAN, unstaged: [{ path: "a", old_path: null, kind: "Modified" }] };
const HEAD = "a".repeat(40);
const refsAt = (oid: string): Refs_Serialize =>
  ({
    head: { Branch: "main" },
    locals: [{ name: "main", oid, upstream: null, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true }],
    remotes: [],
    tags: [],
    stashes: [],
    remote_names: [],
    active_remote: null,
    worktrees: [],
  }) as unknown as Refs_Serialize;

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));
const sendStatus = (s: Status) => act(() => feeds.status.forEach((l) => l(s)));

type Props = { selectedOid: string | null; menuOpen: boolean; refs: Refs_Serialize | null };

/** The hook as the workspace uses it: `select` sets the selection it is given. */
function mount(initial: Partial<Props> = {}, dropPick: { current: DropPick | null } = { current: null }, onError: (e: unknown) => void = () => {}) {
  const props: Props = { selectedOid: null, menuOpen: false, refs: null, ...initial };
  const select = vi.fn((oid: string | null) => {
    props.selectedOid = oid;
    view.rerender({ ...props });
  });
  const view = renderHook((p: Props) => useWorkingRow({ repoId: 7, active: true, ...p, select, dropPick, onError }), { initialProps: { ...props } });
  const set = (over: Partial<Props>) => {
    Object.assign(props, over);
    view.rerender({ ...props });
  };
  return { view, select, set, props };
}

beforeEach(() => {
  forgetOpenedForTests();
  feeds.status.clear();
  commands.refsList.mockReset();
  commands.refsList.mockResolvedValue(refsAt(HEAD));
  commands.headOid.mockReset();
  commands.headOid.mockResolvedValue(HEAD);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test("becoming clean asks only for HEAD's id: no references are read (B247)", async () => {
  const { select } = mount({ refs: refsAt(HEAD) });
  await sendStatus(DIRTY);
  await sendStatus(CLEAN);
  await settle();
  expect(commands.refsList).not.toHaveBeenCalled();
  expect(commands.headOid).toHaveBeenCalledExactlyOnceWith(7);
  expect(select).toHaveBeenCalledWith(HEAD);
});

test("becoming clean: a failed look at HEAD is told; a branch with no commits selects nothing (B247)", async () => {
  const failure = { kind: "Io", message: "Could not read HEAD." };
  commands.headOid.mockRejectedValueOnce(failure);
  const onError = vi.fn();
  const failed = mount({ refs: refsAt(HEAD) }, { current: null }, onError);
  await sendStatus(DIRTY);
  await sendStatus(CLEAN);
  await settle();
  expect(onError).toHaveBeenCalledExactlyOnceWith(failure);
  expect(failed.select).not.toHaveBeenCalled();
  cleanup();
  feeds.status.clear();
  commands.headOid.mockResolvedValueOnce(null);
  const unborn = mount({ refs: refsAt(HEAD) });
  await sendStatus(DIRTY);
  await sendStatus(CLEAN);
  await settle();
  expect(unborn.select).not.toHaveBeenCalled();
});

test("a moment that comes while a menu is open moves the selection only once the menu has closed", async () => {
  const { select, set } = mount({ menuOpen: false, refs: refsAt(HEAD) });
  await sendStatus(DIRTY);
  set({ menuOpen: true });
  await sendStatus(CLEAN);
  await settle();
  expect(select).not.toHaveBeenCalled();
  set({ menuOpen: false });
  await settle();
  expect(select).toHaveBeenCalledWith(HEAD);
});

test("a read of HEAD that answers while a menu is open waits for the menu to close", async () => {
  let answer!: (oid: string | null) => void;
  commands.headOid.mockReturnValueOnce(new Promise((r) => (answer = r)));
  const { select, set } = mount({ refs: refsAt(HEAD) });
  await sendStatus(DIRTY);
  await sendStatus(CLEAN);
  set({ menuOpen: true });
  await act(async () => answer(HEAD));
  await settle();
  expect(select).not.toHaveBeenCalled();
  set({ menuOpen: false });
  await settle();
  expect(select).toHaveBeenCalledWith(HEAD);
});

test("a moment held under a menu when the tab is left shows when the tab is shown again", async () => {
  const first = mount({ refs: refsAt(HEAD) });
  await sendStatus(DIRTY);
  first.set({ menuOpen: true });
  await sendStatus(CLEAN);
  first.view.unmount();
  const again = mount();
  await sendStatus(CLEAN);
  again.set({ refs: refsAt(HEAD) });
  await settle();
  expect(again.select).toHaveBeenCalledWith(HEAD);
});

test("a tab left after the first status and before the first references read gets its first move when shown again", async () => {
  const first = mount();
  await sendStatus(CLEAN);
  first.view.unmount();
  const again = mount();
  await sendStatus(CLEAN);
  again.set({ refs: refsAt(HEAD) });
  await settle();
  expect(again.select).toHaveBeenCalledWith(HEAD);
});

test("a selection the graph drops before the first status: the first status, clean and idle, selects HEAD's commit", async () => {
  // The repository was opened before (another mount took its first status), and the tab comes back with a saved selection.
  const before = mount({ refs: refsAt(HEAD), selectedOid: "b".repeat(40) });
  await sendStatus(CLEAN);
  before.view.unmount();
  const { view, select, set } = mount({ refs: refsAt(HEAD), selectedOid: "b".repeat(40) });
  expect(view.result.current.afterDrop(HEAD)).toBeNull();
  set({ selectedOid: null });
  await sendStatus(CLEAN);
  await settle();
  expect(select).toHaveBeenCalledWith(HEAD);
});

test("a read of HEAD that never answers does not stop later moments for good", async () => {
  vi.spyOn(Date, "now").mockReturnValue(1_000_000);
  commands.headOid.mockReturnValueOnce(new Promise(() => {}));
  const { select } = mount({ refs: refsAt(HEAD) });
  await sendStatus(DIRTY);
  await sendStatus(CLEAN);
  expect(commands.headOid).toHaveBeenCalledTimes(1);
  // Soon after, a second moment waits for the read under way.
  await sendStatus(DIRTY);
  await sendStatus(CLEAN);
  expect(commands.headOid).toHaveBeenCalledTimes(1);
  // Long after, the read is taken as lost and HEAD is read again.
  vi.mocked(Date.now).mockReturnValue(1_000_000 + 60_000);
  await sendStatus(DIRTY);
  await sendStatus(CLEAN);
  await settle();
  expect(commands.headOid).toHaveBeenCalledTimes(2);
  expect(select).toHaveBeenCalledWith(HEAD);
});

test("a commit from the box selects HEAD's commit from the commit's answer: no references are read (B247)", async () => {
  const NEW = "c".repeat(40);
  const { select, set } = mount({ refs: refsAt(HEAD) });
  await sendStatus(CLEAN);
  await settle();
  // The working row chosen again: nothing selected, clean (an amend with nothing staged).
  set({ selectedOid: null });
  select.mockClear();
  commands.refsList.mockClear();
  await act(async () => tellCommitted(7, NEW));
  expect(select).toHaveBeenCalledWith(NEW);
  expect(commands.refsList).not.toHaveBeenCalled();
});

test("a commit that lands while a menu is open moves the selection when it closes, still with no read (B247)", async () => {
  const NEW = "c".repeat(40);
  const { select, set } = mount({ refs: refsAt(HEAD) });
  await sendStatus(CLEAN);
  await settle();
  set({ selectedOid: null });
  select.mockClear();
  commands.refsList.mockClear();
  set({ menuOpen: true });
  await act(async () => tellCommitted(7, NEW));
  expect(select).not.toHaveBeenCalled();
  set({ menuOpen: false });
  await settle();
  expect(select).toHaveBeenCalledWith(NEW);
  expect(commands.refsList).not.toHaveBeenCalled();
});

test("the window after a drop is measured on the wall clock", async () => {
  const pick = { current: { oid: HEAD, at: Date.now() - DROP_STATUS_MS - 1 } as DropPick };
  const { select } = mount({ refs: refsAt(HEAD), selectedOid: HEAD }, pick);
  await sendStatus(DIRTY);
  expect(select).not.toHaveBeenCalledWith(null);
});
