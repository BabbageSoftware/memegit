import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Refs_Serialize, Status } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({ refsList: vi.fn() }));
vi.mock("../../ipc/bindings", () => ({ commands }));

// The status and the steps, delivered by the test.
const feeds = vi.hoisted(() => ({
  status: new Set<(s: Status) => void>(),
  steps: new Set<(l: { steps: { number: number; kind: string; ok: boolean }[] }) => void>(),
}));
vi.mock("../changes/statusStore", () => ({
  subscribeStatus: (_id: number, l: { status: (s: Status) => void }) => {
    feeds.status.add(l.status);
    return () => feeds.status.delete(l.status);
  },
}));
vi.mock("../steps/store", () => ({
  followSteps: (_id: number, cb: (l: { steps: { number: number; kind: string; ok: boolean }[] }) => void) => {
    feeds.steps.add(cb);
    return () => feeds.steps.delete(cb);
  },
}));
vi.mock("../drag/drag", () => ({ useDragOffers: () => false }));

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
const sendSteps = (steps: { number: number; kind: string; ok: boolean }[]) => act(() => feeds.steps.forEach((l) => l({ steps })));

type Props = { selectedOid: string | null; menuOpen: boolean; refs: Refs_Serialize | null };

/** The hook as the workspace uses it: `select` sets the selection it is given. */
function mount(initial: Partial<Props> = {}, dropPick: { current: DropPick | null } = { current: null }) {
  const props: Props = { selectedOid: null, menuOpen: false, refs: null, ...initial };
  const select = vi.fn((oid: string | null) => {
    props.selectedOid = oid;
    view.rerender({ ...props });
  });
  const view = renderHook((p: Props) => useWorkingRow({ repoId: 7, active: true, ...p, select, dropPick, onError: () => {} }), { initialProps: { ...props } });
  const set = (over: Partial<Props>) => {
    Object.assign(props, over);
    view.rerender({ ...props });
  };
  return { view, select, set, props };
}

beforeEach(() => {
  forgetOpenedForTests();
  feeds.status.clear();
  feeds.steps.clear();
  commands.refsList.mockReset();
  commands.refsList.mockResolvedValue(refsAt(HEAD));
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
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
  let answer!: (r: Refs_Serialize) => void;
  commands.refsList.mockReturnValueOnce(new Promise((r) => (answer = r)));
  const { select, set } = mount({ refs: refsAt(HEAD) });
  await sendStatus(DIRTY);
  await sendStatus(CLEAN);
  set({ menuOpen: true });
  await act(async () => answer(refsAt(HEAD)));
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
  commands.refsList.mockReturnValueOnce(new Promise(() => {}));
  const { select } = mount({ refs: refsAt(HEAD) });
  await sendStatus(DIRTY);
  await sendStatus(CLEAN);
  expect(commands.refsList).toHaveBeenCalledTimes(1);
  // Soon after, a second moment waits for the read under way.
  await sendStatus(DIRTY);
  await sendStatus(CLEAN);
  expect(commands.refsList).toHaveBeenCalledTimes(1);
  // Long after, the read is taken as lost and HEAD is read again.
  vi.mocked(Date.now).mockReturnValue(1_000_000 + 60_000);
  await sendStatus(DIRTY);
  await sendStatus(CLEAN);
  await settle();
  expect(commands.refsList).toHaveBeenCalledTimes(2);
  expect(select).toHaveBeenCalledWith(HEAD);
});

test("a commit followed in the same delivery by another step still counts", async () => {
  // No references read yet, so the first status's own move waits and only the steps move.
  const { select } = mount({ selectedOid: null });
  await sendStatus(CLEAN);
  await sendSteps([]);
  await sendSteps([
    { number: 2, kind: "Push", ok: true },
    { number: 1, kind: "Commit", ok: true },
  ]);
  await settle();
  expect(commands.refsList).toHaveBeenCalledTimes(1);
  expect(select).toHaveBeenCalledWith(HEAD);
});

test("the window after a drop is measured on the wall clock", async () => {
  const pick = { current: { oid: HEAD, at: Date.now() - DROP_STATUS_MS - 1 } as DropPick };
  const { select } = mount({ refs: refsAt(HEAD), selectedOid: HEAD }, pick);
  await sendStatus(DIRTY);
  expect(select).not.toHaveBeenCalledWith(null);
});
