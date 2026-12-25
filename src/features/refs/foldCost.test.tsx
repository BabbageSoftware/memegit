/**
 * What a fold costs the panel (B239): the remote branches are grouped by remote once per
 * references read, not once more for the folds kept; and a fold rebuilds the lines of the
 * sections that fold (Local, Remote) only, not those of Tags, Stashes and Worktrees. And
 * where the pull requests live is worked out once per references read, not per render (B240).
 */
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({ refsList: vi.fn() }));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  return { commands, events: { stepsChanged: quiet, repoChanged: quiet } };
});
const count = vi.hoisted(() => ({ remoteOf: 0, worktreeTarget: 0, pullsHome: 0 }));
vi.mock("./pullsHome", async (original) => {
  const real = await original<typeof import("./pullsHome")>();
  return { pullsHome: (r: Parameters<typeof real.pullsHome>[0]) => (count.pullsHome++, real.pullsHome(r)) };
});
vi.mock("./remoteOf", async (original) => {
  const real = await original<typeof import("./remoteOf")>();
  return { remoteOf: (n: string, r: readonly string[]) => (count.remoteOf++, real.remoteOf(n, r)) };
});
vi.mock("../worktrees/worktrees", async (original) => {
  const real = await original<typeof import("../worktrees/worktrees")>();
  return { ...real, worktreeTarget: (w: Parameters<typeof real.worktreeTarget>[0]) => (count.worktreeTarget++, real.worktreeTarget(w)) };
});

import { forgetFolds } from "./folds";
import { RefsPanel, type RefsHandle } from "./RefsPanel";

const oid = (c: string) => c.repeat(40);
const local = (name: string, isHead = false): Refs_Serialize["locals"][number] => ({
  name,
  oid: oid("a"),
  upstream: null,
  upstream_configured: false,
  upstream_remote: null,
  upstream_branch: null,
  ahead: 0,
  behind: 0,
  is_head: isHead,
  worktree: null,
});
const REMOTES = 50;
const refs: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [local("main", true), local("feat/a"), local("feat/b")],
  remotes: Array.from({ length: REMOTES }, (_, i) => ({ name: `origin/b${i}`, oid: oid("b") })),
  tags: Array.from({ length: 20 }, (_, i) => ({ name: `v${i}`, oid: oid("c") })),
  stashes: [],
  remote_names: ["origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [0, 1, 2].map((i) => ({ name: `w${i}`, path: `/r/w${i}`, branch: null, head: oid("d"), is_main: i === 0, is_current: i === 0, locked: false, missing: false })),
} as Refs_Serialize;

beforeEach(() => {
  commands.refsList.mockResolvedValue(refs);
  count.remoteOf = 0;
  count.worktreeTarget = 0;
  count.pullsHome = 0;
});
afterEach(() => {
  cleanup();
  forgetFolds(5, new Set());
});

test("with a fold kept, a references read groups the remote branches once; a fold groups them not at all and leaves the other sections' lines alone", async () => {
  const handle = { current: null as RefsHandle | null };
  render(<RefsPanel ref={handle} repoId={5} onJump={() => {}} onAddRemote={() => {}} onMenu={() => {}} />);
  await screen.findByRole("group", { name: /^Local/ });
  // A fold kept: the folder `feat`.
  fireEvent.click(screen.getByRole("button", { name: /^feat, folder, / }));
  count.remoteOf = 0;
  count.worktreeTarget = 0;
  // Another fold, then opened again: two clicks.
  fireEvent.click(screen.getByRole("button", { name: /^feat, folder, / }));
  fireEvent.click(screen.getByRole("button", { name: /^feat, folder, / }));
  expect(count.remoteOf).toBe(0);
  expect(count.worktreeTarget).toBe(0);
  // A references read with the fold kept: one grouping (one remoteOf per remote branch).
  commands.refsList.mockResolvedValue({ ...refs });
  handle.current!.refresh();
  await screen.findByRole("group", { name: /^Local/ });
  await new Promise((r) => setTimeout(r, 0));
  await new Promise((r) => setTimeout(r, 0));
  expect(count.remoteOf).toBe(REMOTES);
  // The lines still follow the folds: the remote's own fold hides its branches.
  count.worktreeTarget = 0;
  expect(within(screen.getByRole("group", { name: /^Remote/ })).getByText("b0")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Branches of origin" }));
  expect(within(screen.getByRole("group", { name: /^Remote/ })).queryByText("b0")).toBeNull();
  expect(count.worktreeTarget).toBe(0);
});

test("where the pull requests live is worked out once per references read, not on each scroll step or fold (B240)", async () => {
  const bench = { repoId: 5, refs: () => null, watch: () => ({ signal: new AbortController().signal, stop: () => {} }), openDialog: vi.fn() };
  render(<RefsPanel repoId={5} onJump={() => {}} onAddRemote={() => {}} pulls={{ bench, name: "repo" }} />);
  await screen.findByRole("group", { name: /^Local/ });
  const after = count.pullsHome;
  expect(after).toBeGreaterThan(0);
  const nav = screen.getByRole("navigation", { name: "References" });
  for (let i = 1; i <= 10; i++) {
    nav.scrollTop = i * 26;
    fireEvent.scroll(nav);
  }
  fireEvent.click(screen.getByRole("button", { name: /^feat, folder, / }));
  expect(count.pullsHome).toBe(after);
});
