/**
 * Tests of the ghost of a menu's focused entry (`useGhostOfFocus` in `refs/RefMenu.tsx`, through
 * `RefMenu`): asked again when the references change the entry under the focus.
 */
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  forecast: vi.fn(() => Promise.resolve({ Adds: { parents: ["a".repeat(40), "b".repeat(40)], joins: 1 } })),
}));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    repoChanged: { listen: () => Promise.resolve(() => {}) },
    repoGone: { listen: () => Promise.resolve(() => {}) },
  },
}));

import type { Workbench } from "../refs/actions";
import { RefMenu, type RefTarget } from "../refs/RefMenu";
import { currentGhost } from "./ghostStore";

const oid = (c: string) => c.repeat(40);
const local = (name: string, c: string, head: boolean) => ({
  name,
  oid: oid(c),
  upstream: null,
  upstream_configured: false,
  upstream_remote: null,
  upstream_branch: null,
  ahead: 0,
  behind: 0,
  is_head: head,
  worktree: null,
});
const refsOn = (head: string): Refs_Serialize => ({
  head: { Branch: head },
  locals: [local("feature", "b", false), local("main", "a", head === "main"), local("dev", "c", head === "dev")],
  remotes: [],
  tags: [],
  stashes: [],
  remote_names: [],
  active_remote: null,
  unborn_upstream: null,
  worktrees: [],
});
const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

afterEach(cleanup);

test("an outside switch with a menu open: the focused entry's ghost is asked again with the new branch (B112)", async () => {
  let refs = refsOn("main");
  const bench: Workbench = { repoId: 3, refs: () => refs, watch: () => ({ signal: new AbortController().signal, stop() {} }), openDialog: vi.fn() };
  const target: RefTarget = { kind: "Local", name: "feature", oid: oid("b"), isHead: false };
  const view = render(<RefMenu bench={bench} target={target} x={0} y={0} onClose={() => {}} />);
  await settle();
  act(() => screen.getByRole("menuitem", { name: /^Merge feature into main/ }).focus());
  await settle();
  expect(currentGhost(3)?.ask.branch).toBe("main");
  // `git switch dev` in a terminal; the references read renders the menu again.
  refs = refsOn("dev");
  view.rerender(<RefMenu bench={bench} target={target} x={0} y={0} onClose={() => {}} />);
  await settle();
  expect(screen.getByRole("menuitem", { name: /^Merge feature into dev/ })).toBeTruthy();
  expect(currentGhost(3)?.ask.branch).toBe("dev");
});
