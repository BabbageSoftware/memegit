/**
 * The pull requests' code (`pulls/PullsSection.tsx`) is not in the launch bundle: the panel
 * loads it the first time the references name a home on GitHub (B251).
 */
import { act, cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { PrList_Serialize, Refs_Serialize } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const load = vi.hoisted(() => ({ count: 0 }));
vi.mock("../pulls/PullsSection", async (original) => {
  load.count++;
  return await original();
});

import { commands, resetBindings } from "../../test/bindings";
import { resetListsForTests } from "../pulls/listStore";
import { resetPullsForTests } from "../pulls/store";
import type { Workbench } from "./actions";
import { RefsPanel } from "./RefsPanel";

const ID = 2;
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
const LISTED: PrList_Serialize = {
  Listed: {
    repo_key: "o/r",
    items: [{ number: 128, title: "Fix the radius of chips", author: "dino", draft: false, state: "Ready", head: "feature/x", head_in_fork: false, head_oid: oid("b"), base: "main", blocked_by: null }],
    more: false,
    methods: ["Merge"],
    parent: null,
  },
};
const bench: Workbench = { repoId: ID, refs: () => null, watch: () => ({ signal: new AbortController().signal, stop: () => {} }), openDialog: vi.fn() };
const host = { bench, name: "repo" };
const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

beforeEach(() => {
  resetBindings();
  resetListsForTests();
  resetPullsForTests();
  commands.prList.mockResolvedValue(LISTED);
});
afterEach(cleanup);

test("not loaded at launch, nor for a panel without the section, nor for a repository not on GitHub", async () => {
  expect(load.count).toBe(0);
  commands.refsList.mockResolvedValue(refsOf("git@github.com:o/r.git"));
  render(<RefsPanel repoId={ID} onJump={() => {}} onAddRemote={() => {}} />);
  await screen.findByRole("group", { name: /^Local/ });
  await settle();
  cleanup();
  commands.refsList.mockResolvedValue(refsOf("git@gitlab.com:o/r.git"));
  render(<RefsPanel repoId={ID} onJump={() => {}} onAddRemote={() => {}} pulls={host} />);
  await screen.findByRole("group", { name: /^Local/ });
  await settle();
  expect(load.count).toBe(0);
  expect(screen.queryByRole("group", { name: /^Pull requests/ })).toBeNull();
});

test("the first home on GitHub loads it, once; the section then shows with its lines", async () => {
  commands.refsList.mockResolvedValue(refsOf("git@github.com:o/r.git"));
  render(<RefsPanel repoId={ID} onJump={() => {}} onAddRemote={() => {}} pulls={host} />);
  const section = await screen.findByRole("group", { name: /^Pull requests/ });
  expect(await within(section).findByText("Fix the radius of chips")).toBeTruthy();
  expect(load.count).toBe(1);
  cleanup();
  render(<RefsPanel repoId={ID} onJump={() => {}} onAddRemote={() => {}} pulls={host} />);
  // Loaded already: shown with the first references read, no wait for the code.
  await screen.findByRole("group", { name: /^Local/ });
  expect(screen.getByRole("group", { name: /^Pull requests/ })).toBeTruthy();
  expect(load.count).toBe(1);
});
