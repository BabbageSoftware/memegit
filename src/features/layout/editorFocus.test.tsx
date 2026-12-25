/**
 * Focus when the conflict editor's code is not in yet: a conflicted file opened while the
 * focus is in the graph (which the centre then covers) puts the focus in the editor once its
 * code arrives, as it would have had the code been there; focus the person moved meanwhile
 * stays where they put it. In a file of its own, so that code is not in when it starts.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
vi.mock("../../measure/measure", () => ({
  markFirstGraphRows: vi.fn(),
  scrollIfMeasuring: vi.fn(),
  onScrollMeasured: () => () => {},
  runDiffScript: vi.fn(),
  stageIfMeasuring: vi.fn(),
  stagedListPainted: vi.fn(),
}));
// The editors' chunk (CodeMirror) is not this test's: it never arrives.
vi.mock("../diff/editorChunk", () => ({
  loadedEditor: () => null,
  loadEditor: () => new Promise(() => {}),
  LazyWorkbench: () => null,
  LazyDiffEditor: () => null,
}));
// The conflict editor's code, arriving only once `chunk.gate` resolves: its chunk waits for
// the gate, and so does each mount (suspending, as a mount before the chunk is in does), so
// every test meets the wait.
const chunk = vi.hoisted(() => ({ gate: Promise.resolve() }));
vi.mock("../conflicts/ConflictEditor", async (importOriginal) => {
  await chunk.gate;
  const real = await importOriginal<typeof import("../conflicts/ConflictEditor")>();
  const { createElement, use } = await import("react");
  return {
    ...real,
    ConflictEditor: (props: Parameters<typeof real.ConflictEditor>[0]) => {
      use(chunk.gate);
      return createElement(real.ConflictEditor, props);
    },
  };
});

import { commands, resetBindings } from "../../test/bindings";
import { Workspace } from "./Workspace";
import { resetViews } from "./viewState";
import { resetBottomPanel } from "./panelState";

const settle = async () => {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

beforeEach(() => {
  resetBindings();
  vi.stubGlobal("requestAnimationFrame", () => 0);
  vi.stubGlobal("cancelAnimationFrame", () => {});
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(800);
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  commands.refsList.mockResolvedValue({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  commands.status.mockResolvedValue({ staged: [], unstaged: [{ path: "w.txt", old_path: null, kind: "Modified" }], conflicted: ["c.txt"], in_progress: "Merge" });
  commands.fileRead.mockResolvedValue("<<<<<<< HEAD\na\n=======\nb\n>>>>>>> feat\n");
  commands.conflictAutoResolved.mockResolvedValue([]);
});
afterEach(() => {
  cleanup();
  resetViews();
  resetBottomPanel();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const graph = () => screen.getByLabelText("Commit graph");

/** Holds the editor's code back until the function returned is called. */
function hold(): () => void {
  let arrive!: () => void;
  chunk.gate = new Promise<void>((r) => (arrive = r));
  return () => arrive();
}

/** The workspace with a conflicted file, opened from the graph while the editor's code waits. */
async function openFromGraph() {
  const arrive = hold();
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByTitle("Resolve c.txt");
  graph().focus();
  // A click that does not move the focus, as in the app's web view.
  fireEvent.click(screen.getByTitle("Resolve c.txt"));
  await settle();
  expect(screen.queryByRole("region", { name: "Resolve c.txt" })).toBeNull();
  return arrive;
}

test("a conflicted file opened from the graph before the editor's code is in: the focus goes into the editor when it arrives", async () => {
  const arrive = await openFromGraph();
  await act(async () => arrive());
  const editor = await screen.findByRole("region", { name: "Resolve c.txt" });
  await settle();
  expect(document.activeElement).toBe(editor);
});

test("focus the person moved while the editor waits stays where they put it", async () => {
  const arrive = await openFromGraph();
  const row = within(screen.getByRole("list", { name: "Unstaged changes" })).getByText("w.txt").closest("button")!;
  row.focus();
  await act(async () => arrive());
  await screen.findByRole("region", { name: "Resolve c.txt" });
  await settle();
  expect(document.activeElement).toBe(row);
});
