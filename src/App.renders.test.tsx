/**
 * What renders the whole app, counted: the app provides its actions' context once a
 * render (`useProvideApp`), so its calls count the app's renders.
 */
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("./ipc/bindings", async () => (await import("./test/bindings")).bindingsModule);
vi.mock("./features/actions/context", async (importOriginal) => {
  const real = await importOriginal<typeof import("./features/actions/context")>();
  return { ...real, useProvideApp: vi.fn(real.useProvideApp) };
});

import App from "./App";
import { useProvideApp } from "./features/actions/context";
import { resetViews } from "./features/layout/viewState";
import { commands, emit, resetBindings } from "./test/bindings";

const alpha = { id: 1, name: "alpha", path: "/work/alpha", head: { Branch: "main" } };
const renders = () => vi.mocked(useProvideApp).mock.calls.length;

async function settle() {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
}

const refsOn = (branch: string, ahead: number) => ({
  head: { Branch: branch },
  locals: [{ name: branch, oid: "a".repeat(40), upstream: "origin/main", upstream_remote: "origin", upstream_branch: "main", ahead, behind: 0, is_head: true }],
  remotes: [],
  tags: [],
  stashes: [],
  remote_names: ["origin"],
  active_remote: "origin",
  worktrees: [],
});

beforeEach(() => {
  resetBindings();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [alpha], active: 0, recent: [], dropped: [], notices: [], seq: 1 });
});
afterEach(() => {
  cleanup();
  resetViews();
  vi.restoreAllMocks();
});

test("a references read renders the status bar, not the whole app", async () => {
  commands.refsList.mockResolvedValue(refsOn("main", 1));
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
  const bar = screen.getByRole("contentinfo", { name: "Status bar" });
  expect(bar.textContent).toContain("main");
  expect(bar.textContent).toContain("1");

  // HEAD moves elsewhere: the read reaches the status bar and the toolbar's head line.
  commands.refsList.mockResolvedValue(refsOn("topic", 3));
  vi.mocked(useProvideApp).mockClear();
  await emit("repoChanged", { id: alpha.id, scopes: ["Refs"] });
  await settle();
  expect(commands.refsList.mock.calls.length).toBeGreaterThan(1);
  expect(bar.textContent).toContain("topic");
  expect(bar.textContent).toContain("3");
  expect(screen.getByRole("banner").textContent).toContain("topic");
  expect(renders()).toBe(0);
});
