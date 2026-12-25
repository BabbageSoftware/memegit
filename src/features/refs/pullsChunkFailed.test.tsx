/**
 * The pull requests' code fails to load (B251): it is told, the rest of the panel stays, and
 * the next home tries again. Its own file: a module once loaded stays loaded.
 */
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const load = vi.hoisted(() => ({ fail: true, count: 0, gate: null as Promise<void> | null }));
vi.mock("../pulls/PullsSection", async (original) => {
  load.count++;
  if (load.gate) await load.gate;
  if (load.fail) throw new Error("chunk gone");
  return await original();
});
const notice = vi.hoisted(() => ({ notifyError: vi.fn() }));
vi.mock("../oplog/Notice", async (original) => ({ ...(await original<typeof import("../oplog/Notice")>()), notifyError: notice.notifyError }));

import { commands, resetBindings } from "../../test/bindings";
import type { Workbench } from "./actions";
import { RefsPanel, type RefsHandle } from "./RefsPanel";

const oid = (c: string) => c.repeat(40);
function refsOf(address: string): Refs_Serialize {
  return {
    head: { Branch: "main" },
    locals: [{ name: "main", oid: oid("a"), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", ahead: 0, behind: 0, is_head: true, worktree: null }],
    remotes: [{ name: "origin/main", oid: oid("a") }],
    tags: [],
    stashes: [],
    remote_names: ["origin"],
    active_remote: "origin",
    remote_addresses: [{ name: "origin", address, separate_push: false, holds_secret: false }],
    unborn_upstream: null,
    worktrees: [],
  } as Refs_Serialize;
}
const bench: Workbench = { repoId: 2, refs: () => null, watch: () => ({ signal: new AbortController().signal, stop: () => {} }), openDialog: vi.fn() };
const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));
afterEach(cleanup);

test("a panel remounted during one failing load: one notice, not one per panel", async () => {
  resetBindings();
  commands.prList.mockResolvedValue({ Listed: { repo_key: "o/r", items: [], more: false, methods: ["Merge"], parent: null } });
  commands.refsList.mockResolvedValue(refsOf("git@github.com:o/r.git"));
  const host = { bench, name: "repo" };
  let open!: () => void;
  load.gate = new Promise((r) => (open = r));
  // A panel starts the load, goes (a tab switched), and another comes while it is on its way.
  const first = render(<RefsPanel repoId={2} onJump={() => {}} onAddRemote={() => {}} pulls={host} />);
  await settle();
  first.unmount();
  render(<RefsPanel repoId={2} onJump={() => {}} onAddRemote={() => {}} pulls={host} />);
  await settle();
  expect(load.count).toBe(1);
  await act(async () => open());
  await settle();
  expect(notice.notifyError).toHaveBeenCalledTimes(1);
  cleanup();
  load.gate = null;
  load.count = 0;
  notice.notifyError.mockClear();
});

test("a failed load is told with the app's sentence; the panel stays; a new home tries again and shows the section", async () => {
  resetBindings();
  commands.prList.mockResolvedValue({ Listed: { repo_key: "o/r", items: [], more: false, methods: ["Merge"], parent: null } });
  commands.refsList.mockResolvedValue(refsOf("git@github.com:o/r.git"));
  const handle = { current: null as RefsHandle | null };
  render(<RefsPanel ref={handle} repoId={2} onJump={() => {}} onAddRemote={() => {}} pulls={{ bench, name: "repo" }} />);
  await screen.findByRole("group", { name: /^Local/ });
  await settle();
  expect(notice.notifyError).toHaveBeenCalledTimes(1);
  expect(notice.notifyError).toHaveBeenCalledWith(expect.objectContaining({ kind: "Internal", message: "The pull requests could not be loaded." }));
  expect(screen.queryByRole("group", { name: /^Pull requests/ })).toBeNull();
  expect(screen.getByRole("group", { name: /^Remote/ })).toBeTruthy();
  // The same home asks nothing again: no loop of failures.
  handle.current!.refresh();
  await settle();
  expect(load.count).toBe(1);
  load.fail = false;
  commands.refsList.mockResolvedValue(refsOf("https://github.com/o/r.git"));
  handle.current!.refresh();
  expect(await screen.findByRole("group", { name: /^Pull requests/ })).toBeTruthy();
  expect(load.count).toBe(2);
});
