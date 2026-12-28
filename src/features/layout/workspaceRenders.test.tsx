/**
 * What renders the whole repository view, counted: the workspace calls `backAction` once a
 * render, so its calls count the workspace's renders.
 */
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
vi.mock("../actions/appActions", async (importOriginal) => {
  const real = await importOriginal<typeof import("../actions/appActions")>();
  return { ...real, backAction: vi.fn(real.backAction) };
});

import { commands, emit, resetBindings } from "../../test/bindings";
import { backAction } from "../actions/appActions";
import { workspaceContext } from "../actions/context";
import { paletteActions } from "../actions/paletteActions";
import { cancelOp, fetchRepo, remoteOps, resetOpsForTests } from "../remotes/ops";
import { RunningIndicator } from "../status/RunningIndicator";
import { Workspace } from "./Workspace";

const renders = () => vi.mocked(backAction).mock.calls.length;
const settle = () => act(async () => new Promise<void>((r) => setTimeout(r, 0)));

beforeEach(() => {
  resetBindings();
  resetOpsForTests();
  vi.mocked(backAction).mockClear();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  commands.refsList.mockResolvedValue({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: ["origin"], active_remote: "origin", worktrees: [] });
});
afterEach(() => {
  cleanup();
  resetOpsForTests();
  vi.restoreAllMocks();
});

test("progress of a fetch with the same cancel state does not render the workspace; Cancel still switches it to cancelling", async () => {
  let fail: (e: unknown) => void = () => {};
  commands.fetchAll.mockReturnValue(new Promise((_, reject) => (fail = reject)));
  render(
    <>
      <Workspace repoId={3} onError={() => {}} />
      <RunningIndicator repoId={3} />
    </>,
  );
  await settle();
  const fetching = fetchRepo(3, "perseus");
  await settle();
  const opId = remoteOps()[0].opId;
  // The status bar's running indicator offers Cancel for the fetch.
  const cancel = () => screen.queryByRole("button", { name: "Cancel Fetching perseus" }) as HTMLButtonElement | null;
  expect(cancel()!.disabled).toBe(false);

  const before = renders();
  for (let i = 1; i <= 10; i++) await emit("opProgress", { op_id: opId, phase: "Receiving objects", percent: i * 10 });
  const during = renders() - before;
  expect(remoteOps()[0].percent).toBe(100);
  expect(during).toBe(0);

  // The same progress again publishes nothing.
  const ops = remoteOps();
  await emit("opProgress", { op_id: opId, phase: "Receiving objects", percent: 100 });
  expect(remoteOps()).toBe(ops);

  // Cancel still reaches the indicator.
  commands.opCancel.mockResolvedValue(null);
  act(() => cancelOp(opId));
  await settle();
  expect(cancel()!.disabled).toBe(true);

  // The run ends as cancelled: its Cancel goes (the cancelled line stays a while, without one).
  await act(async () => fail({ kind: "Cancelled", message: "The Git command was cancelled.", detail: null }));
  await fetching;
  await settle();
  expect(cancel()).toBeNull();
});

test("the palette's Cancel of a fetch says Cancelling… when the fetch's own Cancel is asked, as the indicator does", async () => {
  let fail: (e: unknown) => void = () => {};
  commands.fetchAll.mockReturnValue(new Promise((_, reject) => (fail = reject)));
  render(<Workspace repoId={3} onError={() => {}} />);
  await settle();
  const fetching = fetchRepo(3, "perseus");
  await settle();
  const opId = remoteOps()[0].opId;
  const cancel = () => paletteActions(null, workspaceContext()).find((e) => e.id === "write.cancel");
  expect([cancel()?.label, cancel()?.disabled]).toEqual(["Cancel Fetching perseus", null]);
  commands.opCancel.mockResolvedValue(null);
  act(() => cancelOp(opId));
  await settle();
  expect([cancel()?.label, cancel()?.disabled]).toEqual(["Cancel Fetching perseus", "Cancelling…"]);
  await act(async () => fail({ kind: "Cancelled", message: "The Git command was cancelled.", detail: null }));
  await fetching;
  await settle();
  expect(cancel()).toBeUndefined();
});
