// One repository's workspace with the core mocked: the references, the graph and its runs,
// menus and dialogs and their withdrawal on a references read, the write gate's running write
// in the status bar's running indicator and its Cancel, drag and drop onto the working row and branches, the diff cover over the
// History section and its focus, the bottom panel, and a repository whose folder goes.
import { headOidFromRefs } from "../../test/headOid";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, test, vi } from "vitest";
import type { GraphRow } from "../../ipc/bindings";
import type { Action } from "../actions/types";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  refsList: vi.fn(),
  // HEAD's id, as the references above say it (`useWorkingRow` asks for it when the tree goes clean).
  headOid: vi.fn(),
  graphLen: vi.fn(),
  graphRows: vi.fn(),
  graphIndexOf: vi.fn(),
  graphRun: vi.fn(),
  repoGone: vi.fn(),
  // The conflict banner's line of automatic resolution reads its list: empty.
  conflictAutoResolved: vi.fn(() => Promise.resolve([])),
  commitDetails: vi.fn(),
  diffCommitFile: vi.fn(),
  status: vi.fn(),
  merge: vi.fn(),
  branchSwitch: vi.fn(),
  stage: vi.fn(),
  graphSearch: vi.fn(),
  diffWorktreeFile: vi.fn(),
  commit: vi.fn(),
  opCancel: vi.fn(),
  forecast: vi.fn(),
  fileRead: vi.fn(),
  mergeToolName: vi.fn(() => Promise.resolve(null)),
  githubRemoteCheck: vi.fn(),
  // Not connected to GitHub: no `Choose from GitHub…` in the address dialogs.
  githubStatus: vi.fn(() => Promise.resolve(null)),
  remoteAdd: vi.fn(),
  remoteSetActive: vi.fn(),
  remoteLook: vi.fn(),
  priorityBranches: vi.fn(),
  priorityBranchesSet: vi.fn(),
  githubReposStart: vi.fn(),
  githubReposRead: vi.fn(),
  githubReposCancel: vi.fn(),
  fileHistory: vi.fn(),
  readCancel: vi.fn(() => Promise.resolve()),
}));
type Listener = (e: { payload: unknown }) => void;
const { listeners, event } = vi.hoisted(() => {
  const listeners = { map: new Map<string, Listener[]>() };
  const event = (name: string) => ({
    listen: (cb: Listener) => {
      listeners.map.set(name, [...(listeners.map.get(name) ?? []), cb]);
      return Promise.resolve(() => listeners.map.set(name, (listeners.map.get(name) ?? []).filter((l) => l !== cb)));
    },
  });
  return { listeners, event };
});
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: { stepsChanged: event("steps"), graphProgress: event("progress"), repoChanged: event("changed"), repoGone: event("gone") },
}));
vi.mock("../../measure/measure", () => ({
  markFirstGraphRows: vi.fn(),
  scrollIfMeasuring: vi.fn(),
  onScrollMeasured: () => () => {},
  runDiffScript: vi.fn(),
  stageIfMeasuring: vi.fn(),
  stagedListPainted: vi.fn(),
}));
// The workspace calls `backAction` once a render: its calls count the workspace's renders.
vi.mock("../actions/appActions", async (importOriginal) => {
  const real = await importOriginal<typeof import("../actions/appActions")>();
  return { ...real, backAction: vi.fn(real.backAction) };
});
vi.mock("../diff/DiffEditor", () => ({
  default: ({ text }: { text: string }) => <pre data-testid="diff-editor">{text}</pre>,
  TextEditor: () => <div data-testid="text-editor" />,
}));

import { backAction, viewActions } from "../actions/appActions";
import { paletteActions } from "../actions/paletteActions";
import { workspaceContext } from "../actions/context";
import { ROW_HEIGHT } from "../graph/draw";
import { gatedWrite } from "./gatedWrite";
import { bottomPanelState, resetBottomPanel, setCollapsed } from "./panelState";
import { resetViews, saveView, viewOf } from "./viewState";
import { writeInFlight } from "./writeGate";
import { forgetPriority } from "../priority/priority";
import { Workspace } from "./Workspace";
import { RunningIndicator } from "../status/RunningIndicator";
import { forgetOpenedForTests } from "../working/useWorkingRow";
import { loadEditor } from "../diff/editorChunk";
import { loadDialogs } from "./lazyDialog";
import { resetAccountForTests } from "../github/account";
import { setOsForTests } from "../../platform";

// The editor chunk loads once before the tests: a test's first `diff-editor` then does not
// wait on its import within the default second.
beforeAll(() => loadEditor());
// The dialogs' chunks too, as the app loads them after its first frame.
beforeAll(() => loadDialogs());

const VIEWPORT = 600;
const oidOf = (i: number) => String(i).padStart(40, "0");
function row(i: number): GraphRow {
  return { oid: oidOf(i), lane: 0, color: 0, edges: [], is_merge: false, summary: `summary ${i}`, author: "a", time: 0, refs: [] };
}

let frames: FrameRequestCallback[] = [];
async function frame() {
  await act(async () => {
    const run = frames;
    frames = [];
    for (const cb of run) cb(performance.now());
    await new Promise((r) => setTimeout(r, 0));
  });
}
async function emit(name: string, payload: unknown) {
  await act(async () => {
    for (const l of listeners.map.get(name) ?? []) l({ payload });
  });
}

commands.headOid.mockImplementation(headOidFromRefs(commands.refsList));

beforeEach(() => {
  vi.clearAllMocks();
  // What one test learned of the GitHub account (Add a remote opens on GitHub when it is
  // known to be connected) is not carried into the next.
  resetAccountForTests();
  // The steps store listens once for the whole file: its listener stays.
  const steps = listeners.map.get("steps");
  listeners.map.clear();
  if (steps) listeners.map.set("steps", steps);
  frames = [];
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
  vi.stubGlobal("cancelAnimationFrame", () => {});
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(VIEWPORT);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(800);
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  commands.refsList.mockResolvedValue({
    head: { Branch: "main" },
    locals: [{ name: "feat/x", oid: oidOf(300), upstream: null, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false }],
    remotes: [],
    tags: [
      { name: "v2", oid: oidOf(9_000) },
      { name: "elsewhere", oid: oidOf(500_000) },
    ],
    stashes: [],
    remote_names: [],
    active_remote: null,
    worktrees: [],
  });
  commands.graphLen.mockResolvedValue({ generation: 0, known: 100_000, complete: true });
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve({ generation: 0, rows: Array.from({ length: end - start }, (_, i) => row(start + i)) }),
  );
  commands.graphIndexOf.mockImplementation((_id: number, oid: string) =>
    Promise.resolve({ generation: 0, index: Number(oid) < 100_000 ? Number(oid) : null }),
  );
  // Every row on one line: a run takes every row between its ends.
  commands.graphRun.mockImplementation((_id: number, anchor: string, to: { Row?: string; Older?: string; Newer?: string }) => {
    const a = Number(anchor);
    const t = to.Row !== undefined ? Number(to.Row) : to.Older !== undefined ? Number(to.Older) + 1 : Number(to.Newer) - 1;
    const [lo, hi] = a <= t ? [a, t] : [t, a];
    const commits = Array.from({ length: hi - lo + 1 }, (_, i) => ({ oid: oidOf(lo + i), row: lo + i, summary: `summary ${lo + i}`, author: "a", time: 0, is_merge: false }));
    return Promise.resolve({ generation: 0, commits, capped: false, complete: true });
  });
  commands.repoGone.mockResolvedValue(false);
  commands.priorityBranches.mockResolvedValue([]);
  commands.status.mockResolvedValue({ staged: [], unstaged: [{ path: "w.txt", old_path: null, kind: "Modified" }], conflicted: [], in_progress: null });
  commands.commitDetails.mockImplementation((_id: number, oid: string) =>
    Promise.resolve({
      oid,
      message: `message of ${Number(oid)}`,
      author: { name: "a", email: "a@x" },
      committer: { name: "a", email: "a@x" },
      time: 0,
      parents: [],
      files: [{ path: "f.txt", old_path: null, kind: "Added" }],
    }),
  );
  commands.diffCommitFile.mockImplementation((_id: number, oid: string, path: string) =>
    Promise.resolve({
      path,
      old_path: null,
      kind: "Added",
      body: { Text: [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 1, lines: [{ kind: "Add", old_no: null, new_no: 1, text: `line of ${Number(oid)}`, no_newline: false }] }] },
      truncated: false,
      crlf: false,
      stamp: "s",
    }),
  );
});
afterEach(() => {
  cleanup();
  resetViews();
  resetBottomPanel();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const graph = () => screen.getByLabelText("Commit graph");
const liveText = () => document.getElementById(graph().getAttribute("aria-describedby")!)!.textContent;

test("a reference click scrolls the graph to its commit and selects it", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  fireEvent.click(await screen.findByRole("button", { name: "v2" }));
  await frame();
  await frame();
  expect(commands.graphIndexOf).toHaveBeenCalledWith(5, oidOf(9_000));
  expect(graph().scrollTop).toBe(9_000 * ROW_HEIGHT - VIEWPORT / 2);
  expect(liveText()).toContain("summary 9000");
});

describe("a run of commits", () => {
  const at = (index: number) => index * ROW_HEIGHT + 5;
  beforeEach(() => {
    // A context that draws nothing, so the graph loads the rows in view and a click selects.
    const ctx = new Proxy({}, { get: (_t, name) => (name === "measureText" ? (t: string) => ({ width: t.length * 7 }) : () => {}), set: () => true });
    vi.mocked(HTMLCanvasElement.prototype.getContext).mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
  });
  async function selectRun() {
    render(<Workspace key={5} repoId={5} onError={() => {}} />);
    await frame();
    await frame();
    fireEvent.click(graph(), { clientX: 400, clientY: at(2) });
    await frame();
    fireEvent.click(graph(), { clientX: 400, clientY: at(4), shiftKey: true });
    await act(async () => {});
    await frame();
  }

  test("a run reported by the graph shows the run's details in place of the commit's", async () => {
    // Below the anchor, commits whose ids start differently: the list's order shows.
    commands.graphRun.mockImplementation((_id: number, anchor: string) =>
      Promise.resolve({
        generation: 0,
        commits: [anchor, "3".repeat(40), "4".repeat(40)].map((oid, i) => ({ oid, row: 2 + i, summary: `summary ${2 + i}`, author: "a", time: 0, is_merge: false })),
        capped: false,
        complete: true,
      }),
    );
    await selectRun();
    const details = screen.getByRole("complementary", { name: "Commit details" });
    expect(within(details).getByRole("heading", { name: "3 commits selected" })).toBeTruthy();
    expect(within(details).getAllByRole("listitem").map((l) => l.textContent?.slice(0, 7))).toEqual(["0000000", "3333333", "4444444"]);
    expect(within(details).getByText("summary 2")).toBeTruthy();
    expect(within(details).queryByText("message of 2")).toBeNull();
    expect(commands.graphRun).toHaveBeenCalledWith(5, oidOf(2), { Row: oidOf(4) });
  });

  test("the run's menu opens for the run and closes", async () => {
    await selectRun();
    fireEvent.contextMenu(graph(), { clientX: 400, clientY: at(3) });
    await frame();
    const menu = screen.getByRole("menu", { name: "3 commits" });
    expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual([
      "Cherry-pick 3 commits",
      "Squash 3 commits…",
      "Drop 3 commits…",
      "Rebase interactively from here…",
      "Copy 3 commit ids",
    ]);
    fireEvent.keyDown(menu, { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    // The run stays selected.
    expect(workspaceContext()!.run!()!.commits).toHaveLength(3);
  });

  test("ws.run() gives the run", async () => {
    await selectRun();
    const run = workspaceContext()!.run!()!;
    expect(run.anchor).toBe(oidOf(2));
    expect(run.commits.map((c) => c.oid)).toEqual([oidOf(2), oidOf(3), oidOf(4)]);
  });

  test("selecting another commit drops the run", async () => {
    await selectRun();
    fireEvent.click(graph(), { clientX: 400, clientY: at(7) });
    await frame();
    expect(screen.queryByRole("heading", { name: /commits selected/ })).toBeNull();
    expect(await screen.findByText("message of 7")).toBeTruthy();
    expect(workspaceContext()!.run!()).toBeNull();
  });

  test("a tab shown again has the anchor selected and no run", async () => {
    await selectRun();
    expect(viewOf(5).selectedOid).toBe(oidOf(2));
    cleanup();
    render(<Workspace key={5} repoId={5} onError={() => {}} />);
    await frame();
    await frame();
    expect(await screen.findByText("message of 2")).toBeTruthy();
    expect(screen.queryByRole("heading", { name: /commits selected/ })).toBeNull();
    expect(workspaceContext()!.run!()).toBeNull();
  });
});

test("a reference change refetches the references", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("feat/x");
  await emit("changed", { id: 5, scopes: ["Worktree"] });
  expect(commands.refsList).toHaveBeenCalledTimes(1);
  await emit("changed", { id: 6, scopes: ["Refs"] });
  expect(commands.refsList).toHaveBeenCalledTimes(1);
  await emit("changed", { id: 5, scopes: ["Refs"] });
  expect(commands.refsList).toHaveBeenCalledTimes(2);
});

test("the panel reads the priority list again on every references read; the order follows", async () => {
  const branch = (name: string, i: number) => ({ name, oid: oidOf(i), upstream: null, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false });
  commands.refsList.mockResolvedValue({ head: { Branch: "a" }, locals: [branch("a", 1), branch("develop", 2), branch("main", 3)], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  commands.priorityBranches.mockResolvedValue(["main"]);
  render(<Workspace repoId={5} onError={() => {}} />);
  const names = () => [...screen.getByRole("group", { name: /^Local/ }).querySelectorAll("span.truncate")].map((s) => s.textContent);
  await vi.waitFor(() => expect(names()).toEqual(["main", "a", "develop"]));
  expect(commands.priorityBranches).toHaveBeenCalledWith(5);
  // Saved in another tab: the app sends a references change, and the list is read again.
  commands.priorityBranches.mockResolvedValue(["develop"]);
  await emit("changed", { id: 5, scopes: ["Refs"] });
  await vi.waitFor(() => expect(names()).toEqual(["develop", "a", "main"]));
});

test("a workspace mounted again shows its priority order at once, before a new answer", async () => {
  const branch = (name: string, i: number) => ({ name, oid: oidOf(i), upstream: null, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false });
  commands.refsList.mockResolvedValue({ head: { Branch: "a" }, locals: [branch("a", 1), branch("main", 3)], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  commands.priorityBranches.mockResolvedValue(["main"]);
  const names = () => [...screen.getByRole("group", { name: /^Local/ }).querySelectorAll("span.truncate")].map((s) => s.textContent);
  const first = render(<Workspace repoId={5} onError={() => {}} />);
  await vi.waitFor(() => expect(names()).toEqual(["main", "a"]));
  // Switched away and back: the list read now never answers.
  first.unmount();
  commands.priorityBranches.mockReturnValue(new Promise(() => {}));
  render(<Workspace repoId={5} onError={() => {}} />);
  // The first render that has the references.
  await screen.findByRole("group", { name: "Local (2)" });
  expect(names()).toEqual(["main", "a"]);
  forgetPriority(5);
});

test("RepoGone shows the repository as unavailable and stops requests", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("feat/x");
  await frame();
  await frame();
  await emit("gone", { id: 5 });
  expect(screen.getByRole("status").textContent).toBe("This repository is no longer available.");
  expect(screen.queryByLabelText("Commit graph")).toBeNull();
  vi.clearAllMocks();
  await emit("progress", { id: 5, generation: 1, known: 100_000, complete: true });
  await emit("changed", { id: 5, scopes: ["Refs"] });
  await frame();
  await frame();
  await new Promise((r) => setTimeout(r, 1500));
  for (const c of Object.values(commands)) expect(c).not.toHaveBeenCalled();
});

test("a gone repository stays unavailable after its tab is switched away and back", async () => {
  const { rerender } = render(<Workspace key={5} repoId={5} onError={() => {}} />);
  await screen.findByText("feat/x");
  await emit("gone", { id: 5 });
  // The core now says repository 5's folder is gone.
  const goneInCore = (id: number) => Promise.resolve(id === 5);
  commands.repoGone.mockImplementation(goneInCore);
  rerender(<Workspace key={6} repoId={6} onError={() => {}} />);
  await screen.findByText("feat/x");
  vi.clearAllMocks();
  commands.repoGone.mockImplementation(goneInCore);
  rerender(<Workspace key={5} repoId={5} onError={() => {}} />);
  expect((await screen.findByRole("status")).textContent).toBe("This repository is no longer available.");
  await frame();
  await frame();
  expect(commands.repoGone).toHaveBeenCalledTimes(1);
  expect(commands.repoGone).toHaveBeenCalledWith(5);
  for (const [name, c] of Object.entries(commands)) if (name !== "repoGone") expect(c).not.toHaveBeenCalled();
});

test("a reference whose commit is not in the completed graph changes nothing", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  fireEvent.click(await screen.findByRole("button", { name: "v2" }));
  await frame();
  await frame();
  const top = graph().scrollTop;
  expect(liveText()).toContain("summary 9000");
  fireEvent.click(screen.getByRole("button", { name: "elsewhere" }));
  await frame();
  await frame();
  expect(commands.graphIndexOf).toHaveBeenCalledWith(5, oidOf(500_000));
  expect(graph().scrollTop).toBe(top);
  expect(liveText()).toContain("summary 9000");
});

test("with no commit selected the right pane shows the working changes, and returns to them", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  const changes = await screen.findByRole("complementary", { name: "Working changes" });
  expect(await within(changes).findByText("w.txt")).toBeTruthy();
  expect(commands.status).toHaveBeenCalledWith(5);
  await frame();
  fireEvent.click(await screen.findByRole("button", { name: "v2" }));
  await frame();
  await frame();
  expect(screen.queryByRole("complementary", { name: "Working changes" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "← Working changes" }));
  expect(await within(screen.getByRole("complementary", { name: "Working changes" })).findByText("w.txt")).toBeTruthy();
});

test("the selected commit's details show on the right and its file's diff over the History section", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  expect(commands.commitDetails).not.toHaveBeenCalled();
  await frame();
  fireEvent.click(await screen.findByRole("button", { name: "v2" }));
  await frame();
  await frame();
  expect(commands.commitDetails).toHaveBeenCalledWith(5, oidOf(9_000));
  expect(await screen.findByText("message of 9000")).toBeTruthy();
  const details = screen.getByRole("complementary", { name: "Commit details" });
  fireEvent.click(screen.getByRole("button", { name: /f\.txt/ }));
  const editor = await screen.findByTestId("diff-editor");
  expect(editor.textContent).toBe("line of 9000");
  expect(details.contains(editor)).toBe(false);
  expect(screen.getByRole("region", { name: "History" }).contains(editor)).toBe(true);
});

test("RepoGone removes the details and diff and asks for nothing more", async () => {
  let late: (d: unknown) => void = () => {};
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  fireEvent.click(await screen.findByRole("button", { name: "v2" }));
  await frame();
  await frame();
  commands.diffCommitFile.mockImplementationOnce(() => new Promise((r) => (late = r)));
  fireEvent.click(await screen.findByRole("button", { name: /f\.txt/ }));
  await emit("gone", { id: 5 });
  expect(screen.queryByText("message of 9000")).toBeNull();
  vi.clearAllMocks();
  await act(async () => late({ path: "f.txt", old_path: null, kind: "Added", body: "Binary", truncated: false, crlf: false, stamp: "s" }));
  await frame();
  expect(screen.queryByRole("note")).toBeNull();
  for (const c of Object.values(commands)) expect(c).not.toHaveBeenCalled();
});

test("a branch's menu is withdrawn when a references read no longer lists the branch", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  fireEvent.contextMenu(await screen.findByRole("button", { name: "feat/x" }), { clientX: 20, clientY: 30 });
  expect(screen.getByRole("menu", { name: "feat/x" })).toBeTruthy();
  commands.refsList.mockResolvedValue({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  await emit("changed", { id: 5, scopes: ["Refs"] });
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(screen.queryByRole("menu")).toBeNull();
});

test("a double-click on a branch in the left panel switches to it, through its menu's switch", async () => {
  commands.branchSwitch.mockResolvedValue(null);
  render(<Workspace repoId={5} onError={() => {}} />);
  fireEvent.doubleClick(await screen.findByRole("button", { name: "feat/x" }));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(commands.branchSwitch).toHaveBeenCalledTimes(1);
  expect(commands.branchSwitch).toHaveBeenCalledWith(5, "feat/x", expect.any(String));
});

test("a double-click on a branch's pill in the graph switches to it, through its menu's switch", async () => {
  commands.branchSwitch.mockResolvedValue(null);
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve({
      generation: 0,
      rows: Array.from({ length: end - start }, (_, i) => (start + i === 0 ? { ...row(0), refs: [{ name: "feat/x", kind: "Local" }] } : row(start + i))),
    }),
  );
  // A context that draws nothing, so the graph loads the rows in view.
  const ctx = new Proxy({}, { get: (_t, name) => (name === "measureText" ? (t: string) => ({ width: t.length * 7 }) : () => {}), set: () => true });
  vi.mocked(HTMLCanvasElement.prototype.getContext).mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("button", { name: "feat/x" });
  await frame();
  await frame();
  // `feat/x` is drawn from x = 8 on row 0, the graph at the window's origin.
  fireEvent.doubleClick(graph(), { clientX: 20, clientY: 5 });
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(commands.branchSwitch).toHaveBeenCalledTimes(1);
  expect(commands.branchSwitch).toHaveBeenCalledWith(5, "feat/x", expect.any(String));
});

test("a remote's line in the left panel: its menu and a double-click make it the active remote; on the active one, nothing", async () => {
  commands.refsList.mockResolvedValue({
    head: { Branch: "main" },
    locals: [],
    remotes: [{ name: "origin/main", oid: oidOf(1) }],
    tags: [],
    stashes: [],
    remote_names: ["fork", "origin"],
    active_remote: "origin",
    worktrees: [],
  });
  commands.remoteSetActive.mockResolvedValue(null);
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("no branches yet");
  // The active remote: its entry is disabled, and a double-click runs nothing.
  fireEvent.contextMenu(screen.getByText("origin", { exact: true }), { clientX: 20, clientY: 30 });
  const item = within(screen.getByRole("menu", { name: "origin" })).getAllByRole("menuitem")[0] as HTMLButtonElement;
  expect(item.textContent).toBe("Make origin the active remote");
  expect(item.disabled).toBe(true);
  expect(item.title).toBe("origin is the active remote");
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  fireEvent.doubleClick(screen.getByText("origin", { exact: true }));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(commands.remoteSetActive).not.toHaveBeenCalled();
  // Another remote: from its ⋯, then by a double-click.
  fireEvent.click(screen.getByRole("button", { name: "Actions for remote fork" }));
  fireEvent.click(within(screen.getByRole("menu", { name: "fork" })).getByRole("menuitem", { name: "Make fork the active remote" }));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(commands.remoteSetActive).toHaveBeenCalledExactlyOnceWith(5, "fork", expect.any(String));
  fireEvent.doubleClick(screen.getByText("fork", { exact: true }));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(commands.remoteSetActive).toHaveBeenCalledTimes(2);
  expect(commands.branchSwitch).not.toHaveBeenCalled();
});

test("the active chip moves only when the references are read again, never on the write's own answer", async () => {
  const two = { head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: ["fork", "origin"], active_remote: "origin", worktrees: [] };
  commands.refsList.mockResolvedValue(two);
  commands.remoteSetActive.mockResolvedValue(null);
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("button", { name: "Actions for remote fork" });
  /** The remote whose line carries the chip. */
  const chipOn = () => screen.getByText("active", { exact: true }).closest("div.absolute")!.querySelector("span")!.textContent;
  expect(chipOn()).toBe("origin");
  fireEvent.click(screen.getByRole("button", { name: "Actions for remote fork" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Make fork the active remote" }));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(commands.remoteSetActive).toHaveBeenCalledExactlyOnceWith(5, "fork", expect.any(String));
  expect(chipOn()).toBe("origin");
  commands.refsList.mockResolvedValue({ ...two, active_remote: "fork" });
  await emit("changed", { id: 5, scopes: ["Refs"] });
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(chipOn()).toBe("fork");
});

test("a remote's menu is withdrawn when a references read no longer lists the remote", async () => {
  commands.refsList.mockResolvedValue({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: ["fork", "origin"], active_remote: "origin", worktrees: [] });
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("button", { name: "Actions for remote fork" });
  fireEvent.click(screen.getByRole("button", { name: "Actions for remote fork" }));
  expect(screen.getByRole("menu", { name: "fork" })).toBeTruthy();
  commands.refsList.mockResolvedValue({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: ["origin"], active_remote: "origin", worktrees: [] });
  await emit("changed", { id: 5, scopes: ["Refs"] });
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(screen.queryByRole("menu")).toBeNull();
});

test("Push NAME, Set upstream… and Delete REMOTE/NAME… open their dialogs; each goes when its subject goes or moves", async () => {
  const mine = (name: string, is_head = false) => ({ name, oid: oidOf(1), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, upstream_kind: null, ahead: 0, behind: 0, is_head, worktree: null });
  const refs = (locals: string[], x = oidOf(2)) => ({
    head: { Branch: "main" },
    locals: locals.map((n) => mine(n, n === "main")),
    remotes: [{ name: "origin/x", oid: x }],
    tags: [],
    stashes: [],
    remote_names: ["origin"],
    active_remote: "origin",
    worktrees: [],
  });
  const read = async (r: unknown) => {
    commands.refsList.mockResolvedValue(r);
    await emit("changed", { id: 5, scopes: ["Refs"] });
    await act(async () => new Promise((r) => setTimeout(r, 0)));
  };
  commands.refsList.mockResolvedValue(refs(["feat", "main"]));
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("button", { name: "Actions for feat" });
  // The toolbar's Push of a branch with no upstream asks where.
  fireEvent.click([...screen.getByRole("toolbar").querySelectorAll("button")].find((b) => b.textContent === "Push")!);
  expect(await screen.findByRole("dialog", { name: "Push main" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  // Set upstream…, gone with its branch.
  fireEvent.click(screen.getByRole("button", { name: "Actions for feat" }));
  fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Set upstream…" }));
  expect(await screen.findByRole("dialog", { name: "Set the upstream of feat" })).toBeTruthy();
  await read(refs(["main"]));
  expect(screen.queryByRole("dialog")).toBeNull();
  // Delete origin/x…, gone once the branch moved.
  fireEvent.click(screen.getByRole("button", { name: "Actions for origin/x" }));
  fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Delete origin/x…" }));
  expect(await screen.findByRole("alertdialog", { name: "Delete x on origin?" })).toBeTruthy();
  await read(refs(["main"], oidOf(3)));
  expect(screen.queryByRole("alertdialog")).toBeNull();
});

test("a remote's three dialogs open from its menu, and go when a references read no longer lists the remote", async () => {
  const listed = (names: string[]) => ({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: names, active_remote: "origin", worktrees: [] });
  commands.refsList.mockResolvedValue(listed(["fork", "origin"]));
  commands.remoteLook.mockResolvedValue({ branches: 0, tracking: [], active: false, next_active: null, digest: "0:0" });
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("button", { name: "Actions for remote fork" });
  for (const [entry, role, title] of [
    ["Rename fork…", "dialog", "Rename the remote fork"],
    ["Change address…", "dialog", "Change the address of fork"],
    ["Remove fork…", "alertdialog", "Remove the remote fork?"],
  ] as const) {
    commands.refsList.mockResolvedValue(listed(["fork", "origin"]));
    await emit("changed", { id: 5, scopes: ["Refs"] });
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    fireEvent.click(screen.getByRole("button", { name: "Actions for remote fork" }));
    fireEvent.click(within(screen.getByRole("menu", { name: "fork" })).getByRole("menuitem", { name: entry }));
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    expect(screen.getByRole(role, { name: title })).toBeTruthy();
    // Renamed or removed elsewhere: the dialog is about a remote that is gone.
    commands.refsList.mockResolvedValue(listed(["origin"]));
    await emit("changed", { id: 5, scopes: ["Refs"] });
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    expect(screen.queryByRole(role)).toBeNull();
  }
});

test("the Fork dialog goes, as the other remote dialogs do, when a references read no longer lists its remote", async () => {
  const listed = (names: string[]) => ({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: names, active_remote: "origin", worktrees: [] });
  commands.refsList.mockResolvedValue(listed(["fork", "origin"]));
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("button", { name: "Actions for remote fork" });
  act(() => workspaceContext()!.bench.openDialog({ kind: "ForkGithub", remote: "fork" }));
  expect(await screen.findByRole("dialog", { name: "Fork on GitHub" })).toBeTruthy();
  // Renamed or removed elsewhere: the dialog is about a remote that is gone.
  commands.refsList.mockResolvedValue(listed(["origin"]));
  await emit("changed", { id: 5, scopes: ["Refs"] });
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(screen.queryByRole("dialog", { name: "Fork on GitHub" })).toBeNull();
});

test("Change address… withdrawn while the repository picker is open over it: both go, and the listing stops", async () => {
  const listed = (names: string[]) => ({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: names, active_remote: "origin", worktrees: [] });
  commands.refsList.mockResolvedValue(listed(["fork", "origin"]));
  commands.githubStatus.mockResolvedValue({ set_up: true, connected: true, login: "o", key_fingerprint: null, notice: null, can_list: true } as never);
  commands.githubReposStart.mockResolvedValue(9);
  commands.githubReposRead.mockResolvedValue({ listing: 9, repos: [{ owner: "o", name: "r", private: false }], total: 1, state: "Loading" });
  commands.githubReposCancel.mockResolvedValue(null);
  try {
    render(<Workspace repoId={5} onError={() => {}} />);
    await screen.findByRole("button", { name: "Actions for remote fork" });
    fireEvent.click(screen.getByRole("button", { name: "Actions for remote fork" }));
    fireEvent.click(within(screen.getByRole("menu", { name: "fork" })).getByRole("menuitem", { name: "Change address…" }));
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    fireEvent.click(screen.getByRole("button", { name: "Choose from GitHub…" }));
    // The picker loads when first opened.
    expect(await screen.findByRole("dialog", { name: "Choose a repository" })).toBeTruthy();
    // Removed by another program: the references read no longer lists it.
    commands.refsList.mockResolvedValue(listed(["origin"]));
    await emit("changed", { id: 5, scopes: ["Refs"] });
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    expect(screen.queryByRole("dialog", { name: "Change the address of fork" })).toBeNull();
    expect(screen.queryByRole("dialog", { name: "Choose a repository" })).toBeNull();
    expect(commands.githubReposCancel).toHaveBeenCalledWith(9);
  } finally {
    commands.githubStatus.mockImplementation(() => Promise.resolve(null));
  }
});

test("the plus beside REMOTE opens Add a remote with the remotes' names taken; a successful add closes it", async () => {
  commands.refsList.mockResolvedValue({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: ["origin"], active_remote: "origin", worktrees: [] });
  commands.githubRemoteCheck.mockResolvedValue({ owner: "o", repo: "r" });
  commands.remoteAdd.mockResolvedValue(null);
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("no branches yet");
  fireEvent.click(screen.getByRole("button", { name: "Add remote" }));
  // The dialog loads when first opened.
  const dialog = await screen.findByRole("dialog", { name: "Add a remote" });
  // origin is taken: Name starts empty.
  const name = within(dialog).getByRole("textbox", { name: "Name" }) as HTMLInputElement;
  expect(name.value).toBe("");
  fireEvent.change(name, { target: { value: "upstream" } });
  fireEvent.change(within(dialog).getByRole("textbox", { name: "GitHub address" }), { target: { value: "git@github.com:o/r.git" } });
  await act(async () => new Promise((r) => setTimeout(r, 200)));
  fireEvent.click(within(dialog).getByRole("button", { name: "Add remote" }));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(commands.remoteAdd).toHaveBeenCalledWith(5, "upstream", "git@github.com:o/r.git", expect.any(String));
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("while one write runs, the others wait and the status bar's indicator says what is running", async () => {
  let finish!: (v: string) => void;
  commands.merge.mockReturnValue(new Promise((r) => (finish = r)));
  render(
    <>
      <Workspace repoId={6} onError={() => {}} />
      <RunningIndicator repoId={6} />
    </>,
  );
  fireEvent.contextMenu(await screen.findByRole("button", { name: "feat/x" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Merge feat/x into main" }));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(commands.merge).toHaveBeenCalledWith(6, "refs/heads/feat/x", expect.any(String));
  expect(screen.getByRole("group", { name: "Running operations" }).textContent).toContain("Merging feat/x");
  // The working changes and the toolbar wait.
  const stage = await screen.findByRole("button", { name: "Stage w.txt" });
  expect((stage as HTMLButtonElement).disabled).toBe(true);
  // Each disabled control says why.
  const reason = "Wait for “Merging feat/x” to finish";
  expect(stage.title).toBe(reason);
  expect(screen.getByRole("button", { name: "Discard w.txt" }).title).toBe(reason);
  expect(screen.getByRole("button", { name: "Commit" }).title).toBe(reason);
  fireEvent.click(stage);
  expect(commands.stage).not.toHaveBeenCalled();
  expect((screen.getByRole("button", { name: "Stash" }) as HTMLButtonElement).disabled).toBe(true);
  // So does a menu opened meanwhile.
  fireEvent.contextMenu(screen.getByRole("button", { name: "feat/x" }));
  expect((screen.getByRole("menuitem", { name: "Switch to feat/x" }) as HTMLButtonElement).disabled).toBe(true);
  await act(async () => finish("Done"));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(screen.queryByRole("group", { name: "Running operations" })).toBeNull();
  expect((screen.getByRole("button", { name: "Stage w.txt" }) as HTMLButtonElement).disabled).toBe(false);
});

test("switching tabs keeps each tab's selected commit, scroll, pane widths, search and open diff", async () => {
  commands.graphSearch.mockResolvedValue({ generation: 0, rows: [], complete: true });
  const { rerender } = render(<Workspace key={5} repoId={5} onError={() => {}} />);
  await frame();
  fireEvent.click(await screen.findByRole("button", { name: "v2" }));
  await frame();
  await frame();
  const top = graph().scrollTop;
  expect(top).toBeGreaterThan(0);
  fireEvent.click(await screen.findByRole("button", { name: /f\.txt/ }));
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("line of 9000");
  const [refsPane] = screen.getAllByRole("separator");
  fireEvent.keyDown(refsPane, { key: "ArrowRight" });
  const width = refsPane.getAttribute("aria-valuenow");
  fireEvent.change(screen.getByRole("searchbox", { name: "Search commits" }), { target: { value: "fix" } });

  // Tab B: its own, fresh view.
  rerender(<Workspace key={6} repoId={6} onError={() => {}} />);
  await frame();
  await frame();
  expect(screen.getByRole("complementary", { name: "Working changes" })).toBeTruthy();
  expect((screen.getByRole("searchbox", { name: "Search commits" }) as HTMLInputElement).value).toBe("");
  expect(screen.getAllByRole("separator")[0].getAttribute("aria-valuenow")).toBe("220");
  expect(graph().scrollTop).toBe(0);

  // Back to A: as it was left.
  vi.clearAllMocks();
  rerender(<Workspace key={5} repoId={5} onError={() => {}} />);
  await frame();
  await frame();
  await frame();
  expect(await screen.findByText("message of 9000")).toBeTruthy();
  expect(liveText()).toContain("summary 9000");
  expect(graph().scrollTop).toBe(top);
  expect(screen.getAllByRole("separator")[0].getAttribute("aria-valuenow")).toBe(width);
  expect((screen.getByRole("searchbox", { name: "Search commits" }) as HTMLInputElement).value).toBe("fix");
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("line of 9000");
  expect(commands.diffCommitFile).toHaveBeenCalledWith(5, oidOf(9_000), "f.txt");
});

test("switching tabs keeps the working-changes file that was open", async () => {
  commands.diffWorktreeFile.mockResolvedValue({
    path: "w.txt",
    old_path: null,
    kind: "Modified",
    body: { Text: [{ old_start: 1, old_lines: 0, new_start: 1, new_lines: 1, lines: [{ kind: "Add", old_no: null, new_no: 1, text: "worktree line", no_newline: false }] }] },
    truncated: false,
    crlf: false,
    stamp: "s",
  });
  const { rerender } = render(<Workspace key={5} repoId={5} onError={() => {}} />);
  fireEvent.click(await screen.findByText("w.txt"));
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("worktree line");
  rerender(<Workspace key={6} repoId={6} onError={() => {}} />);
  await screen.findByText("w.txt");
  expect(screen.queryByTestId("diff-editor")).toBeNull();
  rerender(<Workspace key={5} repoId={5} onError={() => {}} />);
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("worktree line");
});

test("a failed check of whether the repository is still there is said in place, with Retry", async () => {
  commands.repoGone.mockRejectedValueOnce({ kind: "Io", message: "no answer", detail: null });
  const onError = vi.fn();
  render(<Workspace repoId={5} onError={onError} />);
  const retry = await screen.findByRole("button", { name: "Retry" });
  expect(screen.getByText(/could not check whether this repository is still available/i)).toBeTruthy();
  expect(onError).toHaveBeenCalled();
  fireEvent.click(retry);
  await screen.findByText("feat/x");
  expect(commands.repoGone).toHaveBeenCalledTimes(2);
});

test("a RepoGone sent before the listener is in place is not missed: the check is asked at once and again once it listens (B41)", async () => {
  // The core marks the folder gone, then sends RepoGone; the listener is not in place yet.
  let goneInCore = false;
  commands.repoGone.mockImplementation(() => Promise.resolve(goneInCore));
  let place!: () => void;
  const placed = new Promise<void>((r) => (place = r));
  const real = listeners.map;
  const late = { listen: (cb: Listener) => placed.then(() => event("gone").listen(cb)) };
  const bindings = await import("../../ipc/bindings");
  const before = bindings.events.repoGone;
  (bindings.events as { repoGone: unknown }).repoGone = late;
  try {
    render(<Workspace repoId={5} onError={() => {}} />);
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    // Asked at once: the panes do not wait for the listener.
    expect(commands.repoGone).toHaveBeenCalledTimes(1);
    goneInCore = true;
    await emit("gone", { id: 5 });
    expect(real.get("gone") ?? []).toHaveLength(0);
    await act(async () => place());
    expect((await screen.findByRole("status")).textContent).toBe("This repository is no longer available.");
  } finally {
    (bindings.events as { repoGone: unknown }).repoGone = before;
  }
});

test("the gone state says what to do next", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("feat/x");
  await emit("gone", { id: 5 });
  expect(screen.getByText(/close this tab/i)).toBeTruthy();
});

/** The bar of a state before the panes: the repository's name and the tab's head, no buttons. */
function expectNameBar(container: HTMLElement) {
  expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("alpha");
  expect(container.querySelector("header p")!.textContent).toBe("trunk (no commits yet)");
  expect(container.querySelector("header")!.parentElement!.className).toContain("h-12");
  expect(screen.queryByRole("toolbar")).toBeNull();
}

test("while the check of whether the repository is still there runs, the name and head line show", () => {
  commands.repoGone.mockReturnValue(new Promise(() => {}));
  const { container } = render(<Workspace repoId={5} name="alpha" head={{ Unborn: "trunk" }} onError={() => {}} />);
  expectNameBar(container);
});

test("when the check failed, the name and head line show above Retry", async () => {
  commands.repoGone.mockRejectedValueOnce({ kind: "Io", message: "no answer", detail: null });
  const { container } = render(<Workspace repoId={5} name="alpha" head={{ Unborn: "trunk" }} onError={() => {}} />);
  await screen.findByRole("button", { name: "Retry" });
  expectNameBar(container);
});

test("a gone repository keeps its name and head line", async () => {
  const { container } = render(<Workspace repoId={5} name="alpha" head={{ Unborn: "trunk" }} onError={() => {}} />);
  await screen.findByText("feat/x");
  await emit("gone", { id: 5 });
  expectNameBar(container);
});

test("no line under the toolbar says what runs: the status bar's indicator offers Cancel for a local write; a cancelled commit frees the gate and is not called a failure", async () => {
  const onError = vi.fn();
  const { container } = render(
    <>
      <Workspace repoId={5} onError={onError} />
      <RunningIndicator repoId={5} />
    </>,
  );
  await screen.findByText("feat/x");
  let rejectCommit!: (e: unknown) => void;
  commands.commit.mockReturnValue(new Promise((_, reject) => (rejectCommit = reject)));
  commands.opCancel.mockResolvedValue(null);
  let result!: Promise<unknown>;
  act(() => {
    result = gatedWrite(5, "Committing", (opId) => commands.commit(5, "message", false, opId));
  });
  const opId = commands.commit.mock.calls[0][3];
  expect(opId).toMatch(/^[0-9a-f-]{36}$/);
  // The workspace itself draws no running line and no Cancel.
  expect(within(container).queryByRole("button", { name: "Cancel Committing" })).toBeNull();
  expect(container.querySelector("[role=status]")).toBeNull();
  expect(container.textContent).not.toContain("Committing");
  const indicator = screen.getByRole("group", { name: "Running operations" });
  fireEvent.click(within(indicator).getByRole("button", { name: "Cancel Committing" }));
  expect(commands.opCancel).toHaveBeenCalledWith(opId);
  expect((within(indicator).getByRole("button", { name: "Cancel Committing" }) as HTMLButtonElement).disabled).toBe(true);
  await act(async () => rejectCommit({ kind: "Cancelled", message: "The Git command was cancelled.", detail: null }));
  await act(async () => {});
  expect(await result).toEqual({ ok: false, error: expect.objectContaining({ kind: "Cancelled" }) });
  expect(writeInFlight(5)).toBeNull();
  expect(screen.queryByRole("group", { name: "Running operations" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Cancel Committing" })).toBeNull();
  expect(onError).not.toHaveBeenCalled();
});

test("the palette's Cancel of a local write says Cancelling… once the indicator's Cancel is pressed", async () => {
  render(
    <>
      <Workspace repoId={5} onError={() => {}} />
      <RunningIndicator repoId={5} />
    </>,
  );
  await screen.findByText("feat/x");
  let rejectCommit!: (e: unknown) => void;
  commands.commit.mockReturnValue(new Promise((_, reject) => (rejectCommit = reject)));
  commands.opCancel.mockResolvedValue(null);
  act(() => {
    void gatedWrite(5, "Committing", (opId) => commands.commit(5, "message", false, opId));
  });
  const cancel = () => paletteActions(null, workspaceContext()).find((e) => e.id === "write.cancel");
  expect([cancel()?.label, cancel()?.disabled]).toEqual(["Cancel Committing", null]);
  fireEvent.click(within(screen.getByRole("group", { name: "Running operations" })).getByRole("button", { name: "Cancel Committing" }));
  expect([cancel()?.label, cancel()?.disabled]).toEqual(["Cancel Committing", "Cancelling…"]);
  await act(async () => rejectCommit({ kind: "Cancelled", message: "The Git command was cancelled.", detail: null }));
  await act(async () => {});
  expect(cancel()).toBeUndefined();
});

test("the palette's Cancel calls what the indicator's Cancel calls: the gate's cancel of the running write", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("feat/x");
  let resolve!: (v: null) => void;
  commands.commit.mockReturnValue(new Promise((r) => (resolve = r)));
  commands.opCancel.mockResolvedValue(null);
  act(() => {
    void gatedWrite(5, "Committing", (opId) => commands.commit(5, "message", false, opId));
  });
  const opId = commands.commit.mock.calls[0][3];
  const cancel = paletteActions(null, workspaceContext()).find((e) => e.id === "write.cancel");
  act(() => (cancel as Action).run());
  expect(commands.opCancel).toHaveBeenCalledExactlyOnceWith(opId);
  await act(async () => resolve(null));
});

test("a branch dragged from the list onto the working row opens the drop menu, runs nothing, and goes with the branch", async () => {
  vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
  vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
  vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
  commands.forecast.mockResolvedValue({ Adds: { parents: [oidOf(1), oidOf(300)], joins: 2 } });
  render(<Workspace repoId={5} onError={() => {}} />);
  const line = await screen.findByRole("button", { name: "feat/x" });
  await frame();
  const workingRow = screen.getByRole("button", { name: /^Working changes/ });
  workingRow.getBoundingClientRect = () => new DOMRect(200, 50, 600, ROW_HEIGHT);
  const onRow = { clientX: 300, clientY: 60 };
  fireEvent.pointerDown(line, { button: 0, clientX: 10, clientY: 200, pointerId: 1 });
  fireEvent.pointerMove(line, { clientX: 30, clientY: 200, pointerId: 1, buttons: 1 });
  fireEvent.pointerMove(line, { ...onRow, pointerId: 1, buttons: 1 });
  fireEvent.pointerUp(line, { ...onRow, pointerId: 1 });
  await act(async () => {});
  expect(screen.getByRole("menu", { name: "feat/x and main" })).toBeTruthy();
  expect(workingRow.textContent).toContain("Merge:");
  expect(commands.merge).not.toHaveBeenCalled();

  commands.refsList.mockResolvedValue({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  await emit("changed", { id: 5, scopes: ["Refs"] });
  await act(async () => {});
  expect(screen.queryByRole("menu")).toBeNull();
  expect(workingRow.textContent).not.toContain("Merge:");
  expect(commands.merge).not.toHaveBeenCalled();
  // Ends the click swallowing after the drop.
  fireEvent.pointerDown(document.body);
});

test("a references read during a drag that no longer lists the dragged branch ends the drag: a release on the row opens nothing (B70)", async () => {
  vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
  vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
  vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
  commands.forecast.mockResolvedValue({ Adds: { parents: [oidOf(1), oidOf(300)], joins: 2 } });
  render(<Workspace repoId={5} onError={() => {}} />);
  const line = await screen.findByRole("button", { name: "feat/x" });
  await frame();
  const workingRow = screen.getByRole("button", { name: /^Working changes/ });
  workingRow.getBoundingClientRect = () => new DOMRect(200, 50, 600, ROW_HEIGHT);
  const onRow = { clientX: 300, clientY: 60 };
  fireEvent.pointerDown(line, { button: 0, clientX: 10, clientY: 200, pointerId: 1 });
  fireEvent.pointerMove(line, { clientX: 30, clientY: 200, pointerId: 1, buttons: 1 });
  fireEvent.pointerMove(line, { ...onRow, pointerId: 1, buttons: 1 });
  await act(async () => {});
  expect(document.querySelector("[data-drag-chip]")).not.toBeNull();
  // A pruning fetch elsewhere: the workspace's references read no longer lists feat/x.
  commands.refsList.mockResolvedValue({ head: { Branch: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  await emit("changed", { id: 5, scopes: ["Refs"] });
  await act(async () => {});
  expect(document.querySelector("[data-drag-chip]")).toBeNull();
  fireEvent.pointerUp(line, { ...onRow, pointerId: 1 });
  await act(async () => {});
  expect(screen.queryByRole("menu")).toBeNull();
  fireEvent.pointerDown(document.body);
});

test("with a diff open the working row under it takes no drop: no forecast, no menu", async () => {
  vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
  vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
  vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
  commands.forecast.mockResolvedValue({ Adds: { parents: [oidOf(1), oidOf(300)], joins: 2 } });
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  render(<Workspace repoId={5} onError={() => {}} />);
  const line = await screen.findByRole("button", { name: "feat/x" });
  await frame();
  fireEvent.click(await within(screen.getByRole("list", { name: "Unstaged changes" })).findByText("w.txt"));
  await screen.findByTestId("diff-editor");
  const workingRow = screen.getByRole("button", { name: /^Working changes/ });
  expect(workingRow.closest("[inert]")).not.toBeNull();
  workingRow.getBoundingClientRect = () => new DOMRect(200, 50, 600, ROW_HEIGHT);
  const onRow = { clientX: 300, clientY: 60 };
  fireEvent.pointerDown(line, { button: 0, clientX: 10, clientY: 200, pointerId: 1 });
  fireEvent.pointerMove(line, { clientX: 30, clientY: 200, pointerId: 1, buttons: 1 });
  fireEvent.pointerMove(line, { ...onRow, pointerId: 1, buttons: 1 });
  await act(async () => {});
  expect(commands.forecast).not.toHaveBeenCalled();
  fireEvent.pointerUp(line, { ...onRow, pointerId: 1 });
  await act(async () => {});
  expect(screen.queryByRole("menu")).toBeNull();
  expect(diffRegion()).toBeTruthy();
  // Ends the click swallowing after the drag.
  fireEvent.pointerDown(document.body);
});

describe("dropping on a branch", () => {
  const local =(name: string, i: number, head = false) => ({ name, oid: oidOf(i), upstream: null, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: head });
  beforeEach(() => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
    commands.forecast.mockResolvedValue("Unknown");
    commands.refsList.mockResolvedValue({ head: { Branch: "main" }, locals: [local("a", 1), local("b", 2), local("main", 0, true)], remotes: [], tags: [], remote_names: [], active_remote: null, stashes: [], worktrees: [] });
  });
  afterEach(() => {
    fireEvent.blur(window);
    // Ends the click swallowing after the drop.
    fireEvent.pointerDown(document.body);
  });

  test("a branch dragged from the list onto another branch's line opens their menu; its entry switches, then merges", async () => {
    const order: string[] = [];
    commands.branchSwitch.mockImplementation(() => (order.push("switch"), Promise.resolve(null)));
    commands.merge.mockImplementation(() => (order.push("merge"), Promise.resolve("Done")));
    render(<Workspace repoId={5} onError={() => {}} />);
    const a = await screen.findByRole("button", { name: "a" });
    await frame();
    // The list from y = 100: 0 Local, 1 a, 2 b, 3 main.
    screen.getByRole("navigation", { name: "References" }).getBoundingClientRect = () => new DOMRect(0, 100, 200, 400);
    const onB = { clientX: 50, clientY: 100 + 2 * 26 + 5 };
    fireEvent.pointerDown(a, { button: 0, clientX: 50, clientY: 131, pointerId: 1 });
    fireEvent.pointerMove(a, { clientX: 50, clientY: 141, pointerId: 1, buttons: 1 });
    fireEvent.pointerMove(a, { ...onB, pointerId: 1, buttons: 1 });
    fireEvent.pointerUp(a, { ...onB, pointerId: 1 });
    await act(async () => {});
    const menu = screen.getByRole("menu", { name: "a and b" });
    expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Switch to b, then merge a into it", "Switch to b, then rebase it onto a", "Switch to b, then merge main into it"]);
    expect(commands.branchSwitch).not.toHaveBeenCalled();
    const item = within(menu).getByRole("menuitem", { name: "Switch to b, then merge a into it" });
    fireEvent.pointerDown(item);
    fireEvent.click(item);
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    expect(order).toEqual(["switch", "merge"]);
    expect(commands.branchSwitch).toHaveBeenCalledWith(5, "b", expect.any(String));
    expect(commands.merge).toHaveBeenCalledWith(5, "refs/heads/a", expect.any(String));
  });

  test("a branch dropped on another branch offers merging the current branch into it; that entry switches, then merges it", async () => {
    const order: string[] = [];
    commands.branchSwitch.mockImplementation(() => (order.push("switch"), Promise.resolve(null)));
    commands.merge.mockImplementation(() => (order.push("merge"), Promise.resolve("Done")));
    render(<Workspace repoId={5} onError={() => {}} />);
    const a = await screen.findByRole("button", { name: "a" });
    await frame();
    // The list from y = 100: 0 Local, 1 a, 2 b, 3 main.
    screen.getByRole("navigation", { name: "References" }).getBoundingClientRect = () => new DOMRect(0, 100, 200, 400);
    const onB = { clientX: 50, clientY: 100 + 2 * 26 + 5 };
    fireEvent.pointerDown(a, { button: 0, clientX: 50, clientY: 131, pointerId: 1 });
    fireEvent.pointerMove(a, { clientX: 50, clientY: 141, pointerId: 1, buttons: 1 });
    fireEvent.pointerMove(a, { ...onB, pointerId: 1, buttons: 1 });
    fireEvent.pointerUp(a, { ...onB, pointerId: 1 });
    await act(async () => {});
    const item = within(screen.getByRole("menu", { name: "a and b" })).getByRole("menuitem", { name: "Switch to b, then merge main into it" });
    fireEvent.pointerDown(item);
    fireEvent.click(item);
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    expect(order).toEqual(["switch", "merge"]);
    expect(commands.branchSwitch).toHaveBeenCalledWith(5, "b", expect.any(String));
    expect(commands.merge).toHaveBeenCalledWith(5, "refs/heads/main", expect.any(String));
  });

  test("a branch dropped on the current branch's pill in the graph opens the working row's menu", async () => {
    commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
      Promise.resolve({
        generation: 0,
        rows: Array.from({ length: end - start }, (_, i) =>
          start + i === 0 ? { ...row(0), refs: [{ name: "HEAD", kind: "Head" }, { name: "main", kind: "Local" }] } : row(start + i),
        ),
      }),
    );
    // A context that draws nothing, so the graph loads the rows in view.
    const ctx = new Proxy({}, { get: (_t, name) => (name === "measureText" ? (t: string) => ({ width: t.length * 7 }) : () => {}), set: () => true });
    vi.mocked(HTMLCanvasElement.prototype.getContext).mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
    render(<Workspace repoId={5} onError={() => {}} />);
    const a = await screen.findByRole("button", { name: "a" });
    await frame();
    await frame();
    // The ticked `main` is drawn from x = 8 on row 0, the graph at the window's origin.
    const onMain = { clientX: 20, clientY: 5 };
    fireEvent.pointerDown(a, { button: 0, clientX: 50, clientY: 300, pointerId: 1 });
    fireEvent.pointerMove(a, { clientX: 50, clientY: 310, pointerId: 1, buttons: 1 });
    fireEvent.pointerMove(a, { ...onMain, pointerId: 1, buttons: 1 });
    await act(async () => {});
    expect(commands.forecast).toHaveBeenCalledWith(5, "Merge", "refs/heads/a");
    fireEvent.pointerUp(a, { ...onMain, pointerId: 1 });
    await act(async () => {});
    const menu = screen.getByRole("menu", { name: "a and main" });
    expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Merge a into main", "Rebase main onto a"]);
  });
});

const history = () => screen.getByRole("region", { name: "History" });

test("the heading line names the columns between the search bar and the working row", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  const search = screen.getByRole("searchbox", { name: "Search commits" });
  const divider = screen.getByRole("separator", { name: "Resize branch column" });
  const working = screen.getByRole("button", { name: /^Working changes/ });
  expect(search.compareDocumentPosition(divider) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(divider.compareDocumentPosition(working) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  // Not inside the graph's scroller: rows are found from the scroller's top.
  expect(graph().contains(divider)).toBe(false);
  // The references pane's divider is still the first.
  expect(screen.getAllByRole("separator")[0].getAttribute("aria-label")).toBe("Resize references");
});

test("the branch column's width is set on the History section and kept per tab", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  expect(history().style.getPropertyValue("--mg-refs-col")).toBe("160px");
  fireEvent.keyDown(screen.getByRole("separator", { name: "Resize branch column" }), { key: "ArrowRight" });
  expect(history().style.getPropertyValue("--mg-refs-col")).toBe("176px");
  expect(viewOf(5).refsCol).toBe(176);
  expect(screen.getByRole("separator", { name: "Resize branch column" }).getAttribute("aria-valuenow")).toBe("176");
  // A new mount of the same tab starts where it was left.
  cleanup();
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  expect(history().style.getPropertyValue("--mg-refs-col")).toBe("176px");
  expect(screen.getByRole("separator", { name: "Resize branch column" }).getAttribute("aria-valuenow")).toBe("176");
});

test("the working row's ring follows the branch column at its least and its most", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  const ring = screen.getByRole("button", { name: /^Working changes/ }).querySelector<HTMLElement>('span[aria-hidden="true"]')!;
  const divider = screen.getByRole("separator", { name: "Resize branch column" });
  for (let i = 0; i < 30; i++) fireEvent.keyDown(divider, { key: "ArrowLeft" });
  expect(history().style.getPropertyValue("--mg-refs-col")).toBe("80px");
  expect(ring.style.left).toBe("calc(var(--mg-refs-col, 0px) + 10.5px)");
  for (let i = 0; i < 30; i++) fireEvent.keyDown(divider, { key: "ArrowRight" });
  expect(history().style.getPropertyValue("--mg-refs-col")).toBe("360px");
  expect(ring.style.left).toBe("calc(var(--mg-refs-col, 0px) + 10.5px)");
});

test("the graph column's width reaches the History section as a variable", async () => {
  const ctx = new Proxy({}, { get: (_t, name) => (name === "measureText" ? (s: string) => ({ width: s.length * 7 }) : () => {}), set: () => true });
  vi.mocked(HTMLCanvasElement.prototype.getContext).mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  await frame();
  await frame();
  // One lane: the least, 56 px; 800 px wide: author and date are drawn.
  expect(history().style.getPropertyValue("--mg-graph-col")).toBe("56px");
  expect(history().hasAttribute("data-meta")).toBe(false);
  // A render of the workspace leaves it in place.
  fireEvent.keyDown(screen.getByRole("separator", { name: "Resize branch column" }), { key: "ArrowRight" });
  expect(history().style.getPropertyValue("--mg-graph-col")).toBe("56px");
});

/** A 2D context that records the texts drawn since the last clear. */
function textCanvas(): { texts: string[] } {
  const seen = { texts: [] as string[] };
  const ctx = new Proxy(
    {},
    {
      get: (_t, name) => {
        if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
        if (name === "clearRect") return () => (seen.texts = []);
        if (name === "fillText") return (s: string) => seen.texts.push(s);
        return () => {};
      },
      set: () => true,
    },
  );
  vi.mocked(HTMLCanvasElement.prototype.getContext).mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
  return seen;
}

test("a narrow History section says the graph draws no author and date; a wide one clears it", async () => {
  textCanvas();
  const width = vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(300);
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  await frame();
  await frame();
  expect(history().getAttribute("data-meta")).toBe("off");
  width.mockReturnValue(1000);
  fireEvent.scroll(graph());
  await frame();
  expect(history().hasAttribute("data-meta")).toBe(false);
});

test("a references read that changes the current branch at the same commit redraws the tick", async () => {
  const seen = textCanvas();
  const rowsServed = commands.graphRows.getMockImplementation()!;
  commands.graphRows.mockImplementation(async (id: number, start: number, end: number) => {
    const page = await rowsServed(id, start, end);
    return {
      ...page,
      rows: page.rows.map((r: GraphRow) =>
        r.oid === oidOf(0)
          ? {
              ...r,
              refs: [
                { name: "HEAD", kind: "Head" },
                { name: "feature", kind: "Local" },
                { name: "main", kind: "Local" },
              ],
            }
          : r,
      ),
    };
  });
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("feat/x");
  await frame();
  await frame();
  await frame();
  expect(seen.texts).toContain("✓ main");
  // The same commits; HEAD is now on feature.
  const refs = await commands.refsList.mock.results[0].value;
  commands.refsList.mockResolvedValue({ ...refs, head: { Branch: "feature" } });
  await emit("changed", { id: 5, scopes: ["Refs"] });
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  await frame();
  expect(seen.texts).toContain("✓ feature");
  expect(seen.texts).not.toContain("✓ main");
});

test("the panes' first bars are 30 px on surface and their second bars 26 px on raised, each over a line", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("feat/x");
  await frame();
  const filterBar = screen.getByRole("searchbox", { name: "Filter references" }).parentElement!;
  const searchBar = screen.getByRole("searchbox", { name: "Search commits" }).parentElement!;
  const topLine = (await screen.findByText(/^1 changed file/)).parentElement!;
  for (const [name, bar] of [
    ["filter", filterBar],
    ["search", searchBar],
    ["top line", topLine],
  ] as const) {
    expect(bar.style.height, name).toBe("30px");
    expect(bar.className, name).toMatch(/\bbg-surface\b/);
    expect(bar.className, name).toMatch(/\bborder-b\b/);
    expect(bar.className, name).toMatch(/\bborder-line\b/);
  }
  const headingLine = screen.getByRole("separator", { name: "Resize branch column" }).parentElement!;
  const unstaged = screen.getByRole("heading", { name: /^Unstaged/ }).parentElement!;
  // The heading's bar holds its fold button (and, under Remote, the plus).
  const local = screen.getByRole("button", { name: /^Local/ }).parentElement!;
  for (const [name, bar] of [
    ["heading line", headingLine],
    ["Unstaged", unstaged],
    ["Local", local],
  ] as const) {
    expect(bar.style.height, name).toBe("26px");
    expect(bar.className, name).toMatch(/\bbg-raised\b/);
    expect(bar.className, name).toMatch(/\bborder-line\b/);
  }
});

test("the search field and the filter are one kind of field: raised, 22 px, 12 px text, the same corners and placeholder", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  const filter = screen.getByRole("searchbox", { name: "Filter references" });
  const search = screen.getByRole("searchbox", { name: "Search commits" });
  for (const field of [filter, search]) {
    expect(field.style.height, field.getAttribute("aria-label")!).toBe("22px");
    for (const c of ["bg-raised", "text-xs", "rounded-sm", "placeholder:text-fg-muted", "border-border"]) {
      expect(field.className.split(" "), `${field.getAttribute("aria-label")} ${c}`).toContain(c);
    }
  }
});

test("every text field shows the same focus mark, and a focused divider fills its 5 px with the accent", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("feat/x");
  await frame();
  for (const name of ["Filter references", "Search commits"]) {
    const classes = screen.getByRole("searchbox", { name }).className.split(" ");
    expect(classes, name).toContain("focus-visible:outline-2");
    expect(classes, name).toContain("focus-visible:outline-accent");
    expect(classes, name).not.toContain("outline-none");
  }
  // At rest each divider is a 1 px line (its background clipped to the content box).
  for (const name of ["Resize references", "Resize details", "Resize branch column"]) {
    const classes = screen.getByRole("separator", { name }).className.split(" ");
    expect(classes, name).toContain("bg-line");
    expect(classes, name).toContain("bg-clip-content");
    expect(classes, name).toContain("focus-visible:bg-accent");
    expect(classes, name).toContain("focus-visible:bg-clip-border");
  }
  // The branch column's divider fills its 5 px on hover too.
  const branch = screen.getByRole("separator", { name: "Resize branch column" }).className.split(" ");
  expect(branch).toContain("hover:bg-accent");
  expect(branch).toContain("hover:bg-clip-border");
});

test("the graph's scrollbar width reaches the History section as a variable", async () => {
  textCanvas();
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(815);
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  await frame();
  await frame();
  expect(history().style.getPropertyValue("--mg-scrollbar")).toBe("15px");
});

test("before the first references read, the changes' top line and the graph's tick use the tab's own head", async () => {
  const seen = textCanvas();
  // The references are never read in this test.
  commands.refsList.mockReturnValue(new Promise(() => {}));
  const rowsServed = commands.graphRows.getMockImplementation()!;
  commands.graphRows.mockImplementation(async (id: number, start: number, end: number) => {
    const page = await rowsServed(id, start, end);
    return {
      ...page,
      rows: page.rows.map((r: GraphRow) =>
        r.oid === oidOf(0)
          ? {
              ...r,
              refs: [
                { name: "HEAD", kind: "Head" },
                { name: "main", kind: "Local" },
              ],
            }
          : r,
      ),
    };
  });
  render(<Workspace repoId={5} head={{ Branch: "main" }} onError={() => {}} />);
  await frame();
  await frame();
  await frame();
  const words = await screen.findByText("1 changed file on");
  expect(words.nextElementSibling!.textContent).toBe("main");
  expect(seen.texts).toContain("✓ main");
  expect(seen.texts).not.toContain("HEAD");
});

const WORKTREE_DIFF = {
  path: "w.txt",
  old_path: null,
  kind: "Modified",
  body: { Text: [{ old_start: 1, old_lines: 0, new_start: 1, new_lines: 1, lines: [{ kind: "Add", old_no: null, new_no: 1, text: "worktree line", no_newline: false }] }] },
  truncated: false,
  crlf: false,
  stamp: "s",
};
/** The bottom panel: its strip and what it shows. */
const bottomPanel = () => screen.getByRole("button", { name: "Operation log" }).parentElement!.parentElement!;
/** Whether the graph (and the search bar, heading line and working row with it) is inert. */
const covered = () => graph().closest("[inert]") !== null;
const diffRegion = () => screen.queryByRole("region", { name: "Diff" });

test("a file chosen in the working changes opens over the History section, not in the bottom panel, with the graph inert under it", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  await frame();
  const canvas = history().querySelector("canvas");
  expect(canvas).toBeTruthy();
  expect(covered()).toBe(false);
  fireEvent.click(await within(screen.getByRole("list", { name: "Unstaged changes" })).findByText("w.txt"));
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("worktree line");
  const diff = diffRegion()!;
  expect(history().contains(diff)).toBe(true);
  expect(bottomPanel().contains(diff)).toBe(false);
  expect(covered()).toBe(true);
  for (const name of ["Search commits"]) expect(screen.getByRole("searchbox", { name }).closest("[inert]")).not.toBeNull();
  expect(screen.getByRole("separator", { name: "Resize branch column" }).closest("[inert]")).not.toBeNull();
  expect(diff.closest("[inert]")).toBeNull();
  // The side panels stay usable: the chosen line stays marked and the next file is one press away.
  expect(screen.getByRole("complementary", { name: "Working changes" }).closest("[inert]")).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Close diff" }));
  expect(diffRegion()).toBeNull();
  expect(covered()).toBe(false);
  expect(history().querySelector("canvas")).toBe(canvas);
  // Focus goes to the chosen file's line.
  expect(document.activeElement).toBe(within(screen.getByRole("list", { name: "Unstaged changes" })).getByText("w.txt").closest("button"));
});

test("a file of the selected commit opens over the History section; closing it shows the graph as it was", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await frame();
  fireEvent.click(await screen.findByRole("button", { name: "v2" }));
  await frame();
  await frame();
  expect(await screen.findByText("message of 9000")).toBeTruthy();
  const canvas = history().querySelector("canvas");
  const top = graph().scrollTop;
  expect(top).toBeGreaterThan(0);
  const live = liveText();
  fireEvent.click(screen.getByRole("button", { name: /f\.txt/ }));
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("line of 9000");
  const diff = diffRegion()!;
  expect(history().contains(diff)).toBe(true);
  expect(bottomPanel().contains(diff)).toBe(false);
  expect(screen.getByRole("complementary", { name: "Commit details" }).contains(diff)).toBe(false);
  expect(covered()).toBe(true);

  fireEvent.click(screen.getByRole("button", { name: "Close diff" }));
  await frame();
  expect(diffRegion()).toBeNull();
  expect(covered()).toBe(false);
  expect(history().querySelector("canvas")).toBe(canvas);
  expect(graph().scrollTop).toBe(top);
  expect(liveText()).toBe(live);
  expect(screen.getByText("message of 9000")).toBeTruthy();
  expect(document.activeElement).toBe(document.querySelector('[data-diff-file="f.txt"]'));
});

test("Escape in the diff closes it unless the editor used the key", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  render(<Workspace repoId={5} onError={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("list", { name: "Unstaged changes" })).findByText("w.txt"));
  const editor = await screen.findByTestId("diff-editor");
  // Outside the diff, Escape is not the diff's.
  fireEvent.keyDown(screen.getByRole("list", { name: "Unstaged changes" }), { key: "Escape" });
  expect(diffRegion()).toBeTruthy();
  editor.addEventListener("keydown", (e) => e.preventDefault(), { once: true });
  fireEvent.keyDown(editor, { key: "Escape" });
  expect(diffRegion()).toBeTruthy();
  expect(covered()).toBe(true);
  fireEvent.keyDown(editor, { key: "Escape" });
  expect(diffRegion()).toBeNull();
  expect(covered()).toBe(false);
  expect(document.activeElement).toBe(within(screen.getByRole("list", { name: "Unstaged changes" })).getByText("w.txt").closest("button"));
});

test("with Add a remote open over an open diff, Escape closes the dialog and the diff stays; a second Escape closes the diff", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  render(<Workspace repoId={5} onError={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("list", { name: "Unstaged changes" })).findByText("w.txt"));
  const editor = await screen.findByTestId("diff-editor");
  fireEvent.click(screen.getByRole("button", { name: "Add remote" }));
  const dialog = await screen.findByRole("dialog", { name: "Add a remote" });
  fireEvent.keyDown(within(dialog).getByRole("textbox", { name: "GitHub address" }), { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(diffRegion()).toBeTruthy();
  expect(covered()).toBe(true);
  fireEvent.keyDown(editor, { key: "Escape" });
  expect(diffRegion()).toBeNull();
  expect(covered()).toBe(false);
});

test("Search commits with a diff open closes the diff and puts focus in the search", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  render(<Workspace repoId={5} onError={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("list", { name: "Unstaged changes" })).findByText("w.txt"));
  await screen.findByTestId("diff-editor");
  const search = viewActions(workspaceContext()!).find((a) => a.id === "view.search")!;
  act(() => search.run());
  expect(diffRegion()).toBeNull();
  expect(covered()).toBe(false);
  expect(document.activeElement).toBe(screen.getByRole("searchbox", { name: "Search commits" }));
});

test("the bottom strip's collapse toggle is hidden while the tab has no member chosen", async () => {
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("w.txt");
  const toggle = () => screen.queryByRole("button", { name: /^(Collapse|Expand) the bottom panel$/ });
  expect(toggle()).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Operation log" }));
  await act(async () => {});
  expect(toggle()?.getAttribute("aria-label")).toBe("Collapse the bottom panel");
  fireEvent.click(toggle()!);
  expect(toggle()?.getAttribute("aria-label")).toBe("Expand the bottom panel");
});

test("the bottom panel has the terminal and the operation log, shows only its strip, and choosing a file never opens it", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("w.txt");
  const strip = screen.getByRole("button", { name: "Operation log" }).parentElement!;
  expect(within(strip).getAllByRole("button", { pressed: false }).map((b) => b.textContent)).toEqual(["Terminal", "Operation log"]);
  expect(within(strip).queryByRole("button", { name: "Diff" })).toBeNull();
  // Only the strip: nothing below it.
  expect(bottomPanel().children).toHaveLength(1);

  fireEvent.click(within(screen.getByRole("list", { name: "Unstaged changes" })).getByText("w.txt"));
  await screen.findByTestId("diff-editor");
  expect(bottomPanel().children).toHaveLength(1);
  expect(within(strip).queryAllByRole("button", { pressed: true })).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "Close diff" }));

  act(() => setCollapsed(true));
  fireEvent.click(within(screen.getByRole("list", { name: "Unstaged changes" })).getByText("w.txt"));
  await screen.findByTestId("diff-editor");
  expect(bottomPanelState().collapsed).toBe(true);
  expect(bottomPanel().children).toHaveLength(1);
});

test("the diff's bar is a first bar with the file's path and what it compares, in both panels", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  render(<Workspace repoId={5} onError={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("list", { name: "Unstaged changes" })).findByText("w.txt"));
  await screen.findByTestId("diff-editor");
  const check = (path: string, sentence: string) => {
    const close = screen.getByRole("button", { name: "Close diff" });
    const bar = close.parentElement!;
    expect(bar.style.height).toBe("30px");
    expect(bar.className).toMatch(/\bbg-surface\b/);
    expect(bar.className).toMatch(/\bborder-b\b/);
    expect(bar.className).toMatch(/\bborder-line\b/);
    const [pathEl, sentenceEl] = [...bar.children];
    expect(pathEl.textContent).toBe(path);
    expect(pathEl.getAttribute("title")).toBe(path);
    expect(pathEl.className).toMatch(/\btext-fg\b/);
    expect(pathEl.className).toMatch(/\btruncate\b/);
    expect(sentenceEl.textContent).toBe(sentence);
    expect(sentenceEl.className).toMatch(/\btext-fg-muted\b/);
    expect(bar.lastElementChild).toBe(close);
    expect(close.hasAttribute("data-diff-close")).toBe(true);
    expect(close.className).toMatch(/\bhover:bg-raised\b/);
  };
  check("w.txt", "Not staged: the working tree compared with the index");

  fireEvent.click(await screen.findByRole("button", { name: "v2" }));
  await frame();
  await frame();
  fireEvent.click(await screen.findByRole("button", { name: /f\.txt/ }));
  await screen.findByText("line of 9000");
  check("f.txt", "Compared with an empty tree: this is the first commit");
});

/** The layer over the History section that holds an open diff. */
const cover = () => history().lastElementChild as HTMLElement;
const coverShown = () => !cover().hidden;

/** A promise and its resolve, for answers held back. */
function held<T>() {
  let resolve: (v: T) => void = () => {};
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}
const STATUS = { staged: [], unstaged: [{ path: "w.txt", old_path: null, kind: "Modified" }], conflicted: [], in_progress: null };

test("back on a tab whose changes' file was open, the graph is covered from the first paint", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  const status = held<typeof STATUS>();
  commands.status.mockReturnValue(status.promise);
  saveView(5, { changesFile: { side: "Unstaged", path: "w.txt" } });
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("region", { name: "History" });
  // Nothing is read yet, and the graph is already covered.
  expect(screen.queryByRole("list", { name: "Unstaged changes" })).toBeNull();
  expect(coverShown()).toBe(true);
  expect(covered()).toBe(true);
  // A first bar stands in until the diff is there: the file, Loading diff…, Close diff.
  const bar = within(cover()).getByRole("button", { name: "Close diff" }).parentElement!;
  expect(bar.style.height).toBe("30px");
  expect([...bar.children].map((c) => c.textContent)).toEqual(["w.txt", "Loading diff…", "×"]);
  await act(async () => status.resolve(STATUS));
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("worktree line");
  expect(coverShown()).toBe(true);
  expect(covered()).toBe(true);
  expect(cover().querySelectorAll('[style*="height: 30px"]')).toHaveLength(1);
});

test("back on a tab whose commit's file was open, the graph is covered from the first paint", async () => {
  const read = commands.commitDetails.getMockImplementation()!;
  const details = held<void>();
  commands.commitDetails.mockImplementation(async (id: number, oid: string) => {
    await details.promise;
    return read(id, oid);
  });
  saveView(5, { selectedOid: oidOf(9_000), commitFile: { oid: oidOf(9_000), path: "f.txt" } });
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("region", { name: "History" });
  expect(screen.queryByText("message of 9000")).toBeNull();
  expect(coverShown()).toBe(true);
  expect(covered()).toBe(true);
  await act(async () => details.resolve());
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("line of 9000");
  expect(covered()).toBe(true);
});

test("a remembered file that is no longer there uncovers the graph once the panel has read", async () => {
  const status = held<typeof STATUS>();
  commands.status.mockReturnValue(status.promise);
  saveView(5, { changesFile: { side: "Unstaged", path: "gone.txt" } });
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("region", { name: "History" });
  expect(coverShown()).toBe(true);
  await act(async () => status.resolve(STATUS));
  await screen.findByText("w.txt");
  expect(coverShown()).toBe(false);
  expect(covered()).toBe(false);
  expect(diffRegion()).toBeNull();
});

test("a remembered commit file the commit does not have uncovers the graph once the commit is read", async () => {
  const read = commands.commitDetails.getMockImplementation()!;
  const details = held<void>();
  commands.commitDetails.mockImplementation(async (id: number, oid: string) => {
    await details.promise;
    return read(id, oid);
  });
  saveView(5, { selectedOid: oidOf(9_000), commitFile: { oid: oidOf(9_000), path: "nope.txt" } });
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("region", { name: "History" });
  expect(coverShown()).toBe(true);
  await act(async () => details.resolve());
  expect(await screen.findByText("message of 9000")).toBeTruthy();
  expect(coverShown()).toBe(false);
  expect(covered()).toBe(false);
});

test("a diff that opens while the focus is in the graph takes the focus; one opened from the file list leaves it there", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByText("w.txt");
  await frame();
  graph().focus();
  expect(document.activeElement).toBe(graph());
  act(() => workspaceContext()!.showFileDiff("Unstaged", "w.txt"));
  await screen.findByTestId("diff-editor");
  expect(document.activeElement).toBe(diffRegion());
  // Keys now reach the diff: Escape closes it.
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(diffRegion()).toBeNull();

  const line = within(screen.getByRole("list", { name: "Unstaged changes" })).getByText("w.txt").closest("button")!;
  line.focus();
  fireEvent.click(line);
  await screen.findByTestId("diff-editor");
  expect(document.activeElement).toBe(line);
});

test("a conflicted file opened after a restored diff stays in the centre when the status is read again", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  commands.fileRead.mockResolvedValue("<<<<<<< HEAD\na\n=======\nb\n>>>>>>> feat\n");
  // Each read says something new (the store passes on only a status that changed): one more file.
  let reads = 0;
  commands.status.mockImplementation(() =>
    Promise.resolve({
      ...STATUS,
      unstaged: [...STATUS.unstaged, ...Array.from({ length: reads++ }, (_, i) => ({ path: `n${i}.txt`, old_path: null, kind: "Modified" }))],
      conflicted: ["c.txt"],
      in_progress: "Merge",
    }),
  );
  saveView(5, { changesFile: { side: "Unstaged", path: "w.txt" } });
  render(<Workspace repoId={5} onError={() => {}} />);
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("worktree line");
  fireEvent.click(screen.getByTitle("Resolve c.txt"));
  const editor = await screen.findByRole("region", { name: "Resolve c.txt" });
  expect(history().contains(editor)).toBe(true);
  expect(coverShown()).toBe(true);
  // Another status (a watcher event, a Save, a Take): nothing it says closes the centre.
  await emit("changed", { id: 5, scopes: ["Worktree", "Index"] });
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(await screen.findByText("n0.txt")).toBeTruthy();
  expect(screen.getByRole("region", { name: "Resolve c.txt" })).toBeTruthy();
  expect(coverShown()).toBe(true);
  expect(covered()).toBe(true);

  fireEvent.click(screen.getByRole("button", { name: "Close editor" }));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(coverShown()).toBe(false);
  fireEvent.click(within(screen.getByRole("list", { name: "Unstaged changes" })).getByText("w.txt"));
  await screen.findByTestId("diff-editor");
  expect(coverShown()).toBe(true);
  expect(covered()).toBe(true);
});

test("Search commits while a restore is pending forgets it: the graph stays shown and the search keeps the focus", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  const status = held<typeof STATUS>();
  commands.status.mockReturnValue(status.promise);
  saveView(5, { changesFile: { side: "Unstaged", path: "w.txt" } });
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("region", { name: "History" });
  expect(coverShown()).toBe(true);
  act(() => viewActions(workspaceContext()!).find((a) => a.id === "view.search")!.run());
  const search = screen.getByRole("searchbox", { name: "Search commits" });
  expect(coverShown()).toBe(false);
  expect(document.activeElement).toBe(search);
  expect(viewOf(5).changesFile).toBeNull();
  await act(async () => status.resolve(STATUS));
  await screen.findByText("w.txt");
  await frame();
  expect(coverShown()).toBe(false);
  expect(covered()).toBe(false);
  expect(screen.queryByTestId("diff-editor")).toBeNull();
  expect(document.activeElement).toBe(search);
});

test("the waiting cover's Close diff and Escape drop the restore, and the later status does not cover again", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  for (const how of ["button", "Escape"] as const) {
    const status = held<typeof STATUS>();
    commands.status.mockReturnValue(status.promise);
    saveView(5, { changesFile: { side: "Unstaged", path: "w.txt" } });
    render(<Workspace repoId={5} onError={() => {}} />);
    await screen.findByRole("region", { name: "History" });
    expect(coverShown()).toBe(true);
    if (how === "button") fireEvent.click(within(cover()).getByRole("button", { name: "Close diff" }));
    else fireEvent.keyDown(within(cover()).getByRole("region", { name: "Diff" }), { key: "Escape" });
    expect(coverShown(), how).toBe(false);
    expect(covered(), how).toBe(false);
    await act(async () => status.resolve(STATUS));
    await screen.findByText("w.txt");
    await frame();
    expect(coverShown(), how).toBe(false);
    expect(screen.queryByTestId("diff-editor"), how).toBeNull();
    cleanup();
    resetViews();
  }
});

test("a failed status read uncovers a waiting cover", async () => {
  commands.status.mockRejectedValue({ kind: "Io", message: "no", detail: null });
  saveView(5, { changesFile: { side: "Unstaged", path: "w.txt" } });
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("region", { name: "History" });
  await screen.findByText("Could not read the working changes.");
  expect(coverShown()).toBe(false);
  expect(covered()).toBe(false);
});

test("a failed read of the commit's details uncovers a waiting cover", async () => {
  commands.commitDetails.mockRejectedValue({ kind: "Io", message: "no such commit", detail: null });
  saveView(5, { selectedOid: oidOf(9_000), commitFile: { oid: oidOf(9_000), path: "f.txt" } });
  render(<Workspace repoId={5} onError={() => {}} />);
  await screen.findByRole("region", { name: "History" });
  await screen.findByText("Could not read this commit.");
  expect(coverShown()).toBe(false);
  expect(covered()).toBe(false);
});

describe("right-clicking the workspace", () => {
  /** Row 0 carries `feat/x`, drawn from x = 8; the graph sits at the window's origin. */
  async function showWithPill() {
    commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
      Promise.resolve({
        generation: 0,
        rows: Array.from({ length: end - start }, (_, i) => (start + i === 0 ? { ...row(0), refs: [{ name: "feat/x", kind: "Local" }] } : row(start + i))),
      }),
    );
    textCanvas();
    render(<Workspace repoId={5} onError={() => {}} />);
    await screen.findByRole("button", { name: "feat/x" });
    await frame();
    await frame();
  }
  /** A right-click as WebKit sends it: the press (which closes an open menu), then `contextmenu`. */
  function rightClick(target: Element, x: number, y: number) {
    fireEvent.pointerDown(target, { button: 2, buttons: 2, clientX: x, clientY: y });
    fireEvent.mouseDown(target, { button: 2, buttons: 2, clientX: x, clientY: y });
    fireEvent.contextMenu(target, { button: 2, clientX: x, clientY: y });
    fireEvent.pointerUp(target, { button: 2, clientX: x, clientY: y });
  }

  test("a branch's pill in the graph opens the branch's menu, with the left panel's entries; beside it, the commit's", async () => {
    await showWithPill();
    rightClick(screen.getByRole("button", { name: "feat/x" }), 20, 30);
    const panelItems = within(screen.getByRole("menu", { name: "feat/x" })).getAllByRole("menuitem").map((i) => i.textContent);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    rightClick(graph(), 20, 5);
    const menu = screen.getByRole("menu", { name: "feat/x" });
    expect(within(menu).getAllByRole("menuitem").map((i) => i.textContent)).toEqual(panelItems);
    expect(menu.style.left).toBe("20px");
    fireEvent.keyDown(menu, { key: "Escape" });
    rightClick(graph(), 500, 5);
    expect(screen.getByRole("menu").getAttribute("aria-label")).toBe(`Commit ${oidOf(0).slice(0, 7)}`);
  });

  test("a second right-click with a menu open: the first closes, the new place's opens, never two; a place with none leaves none", async () => {
    await showWithPill();
    rightClick(screen.getByRole("button", { name: "feat/x" }), 20, 30);
    expect(screen.getAllByRole("menu")).toHaveLength(1);
    rightClick(graph(), 500, 5);
    expect(screen.getAllByRole("menu")).toHaveLength(1);
    expect(screen.getByRole("menu").getAttribute("aria-label")).toBe(`Commit ${oidOf(0).slice(0, 7)}`);
    rightClick(graph(), 20, 5);
    expect(screen.getAllByRole("menu")).toHaveLength(1);
    expect(screen.getByRole("menu").getAttribute("aria-label")).toBe("feat/x");
    // A heading has no menu.
    rightClick(screen.getByRole("button", { name: /^Local/ }), 10, 10);
    expect(screen.queryAllByRole("menu")).toHaveLength(0);
  });

  test("a secondary press on a divider resizes nothing", async () => {
    render(<Workspace repoId={5} onError={() => {}} />);
    await screen.findByText("feat/x");
    await frame();
    for (const name of ["Resize references", "Resize details", "Resize branch column"]) {
      const divider = screen.getByRole("separator", { name });
      const before = divider.getAttribute("aria-valuenow");
      for (const press of [{ button: 2, buttons: 2 }, { button: 0, buttons: 1, ctrlKey: true }]) {
        fireEvent.pointerDown(divider, { ...press, clientX: 300, pointerId: 1 });
        fireEvent.pointerMove(divider, { buttons: press.buttons, clientX: 360, pointerId: 1 });
        fireEvent.pointerUp(divider, { clientX: 360, pointerId: 1 });
      }
      expect(screen.getByRole("separator", { name }).getAttribute("aria-valuenow"), name).toBe(before);
    }
  });

  test("on Windows and Linux a Control-press on a divider is a plain press with Control: it resizes", async () => {
    for (const which of ["windows", "linux"] as const) {
      setOsForTests(which);
      render(<Workspace repoId={5} onError={() => {}} />);
      await screen.findByText("feat/x");
      await frame();
      for (const name of ["Resize references", "Resize details", "Resize branch column"]) {
        const divider = screen.getByRole("separator", { name });
        const before = divider.getAttribute("aria-valuenow");
        fireEvent.pointerDown(divider, { button: 0, buttons: 1, ctrlKey: true, clientX: 300, pointerId: 1 });
        fireEvent.pointerMove(divider, { buttons: 1, ctrlKey: true, clientX: 360, pointerId: 1 });
        fireEvent.pointerUp(divider, { clientX: 360, pointerId: 1 });
        expect(screen.getByRole("separator", { name }).getAttribute("aria-valuenow"), name).not.toBe(before);
      }
      cleanup();
    }
  });
});

describe("the working row steps aside (spec, Part 4)", () => {
  const CLEAN = { staged: [], unstaged: [], conflicted: [], in_progress: null };
  const DIRTY = STATUS;
  const OP = { ...CLEAN, in_progress: "Merge" };
  const HEAD = oidOf(0);
  const local = (name: string, i: number, head = false) => ({ name, oid: oidOf(i), upstream: null, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: head });
  const refsAt = (head: object, mainAt = 0) => ({
    head,
    locals: [local("feat/x", 300), local("main", mainAt, true)],
    remotes: [],
    tags: [],
    stashes: [],
    remote_names: [],
    active_remote: null,
    worktrees: [],
  });
  const at = (index: number) => index * ROW_HEIGHT + 5;
  const rowButton = () => screen.queryByRole("button", { name: /^Working changes/ });
  const selected = (id = 7) => viewOf(id).selectedOid;
  /** Sets the status the next read answers, and sends the change that reads it. */
  async function statusNow(s: object, id = 7) {
    commands.status.mockResolvedValue(s);
    await emit("changed", { id, scopes: ["Worktree"] });
    await act(async () => {});
  }
  async function open(id = 7) {
    render(<Workspace repoId={id} onError={() => {}} />);
    await screen.findByRole("region", { name: "History" });
    await frame();
    await frame();
    await act(async () => {});
  }

  beforeEach(() => {
    forgetOpenedForTests();
    // A context that draws nothing, so the graph loads the rows in view and a click selects.
    const ctx = new Proxy({}, { get: (_t, name) => (name === "measureText" ? (t: string) => ({ width: t.length * 7 }) : () => {}), set: () => true });
    vi.mocked(HTMLCanvasElement.prototype.getContext).mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
    commands.refsList.mockResolvedValue(refsAt({ Branch: "main" }));
    commands.status.mockResolvedValue(CLEAN);
  });

  test("not in the document when clean and a commit is selected: the graph's scroller starts where the row was", async () => {
    saveView(7, { selectedOid: oidOf(3) });
    await open();
    expect(rowButton()).toBeNull();
    // The heading line, then the graph: between them only the row's live region, which takes no room.
    const heading = screen.getByRole("separator", { name: "Resize branch column" }).parentElement!;
    const live = heading.nextElementSibling as HTMLElement;
    expect(live.getAttribute("aria-live")).toBe("polite");
    expect(live.className).toBe("sr-only");
    expect(live.nextElementSibling!.contains(graph())).toBe(true);
  });

  test("there with files, with an operation, while nothing is selected", async () => {
    saveView(7, { selectedOid: oidOf(3) });
    commands.status.mockResolvedValue(DIRTY);
    await open();
    expect(rowButton()!.getAttribute("aria-label")).toBe("Working changes: 1 changed");
    await statusNow(OP);
    expect(rowButton()!.getAttribute("aria-label")).toBe("Working changes: Merge in progress");
    await statusNow(CLEAN);
    expect(rowButton()).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "← Working changes" }));
    expect(rowButton()!.getAttribute("aria-label")).toBe("Working changes: no changes");
  });

  test("not there before the first status, even with nothing selected", async () => {
    const status = held<typeof CLEAN>();
    commands.status.mockReturnValue(status.promise);
    await open();
    expect(rowButton()).toBeNull();
    expect(screen.getByRole("complementary", { name: "Working changes" })).toBeTruthy();
  });

  test("a repository opened clean selects HEAD's commit by id, and nothing scrolls", async () => {
    await open();
    expect(selected()).toBe(HEAD);
    expect(rowButton()).toBeNull();
    expect(graph().scrollTop).toBe(0);
    expect(await screen.findByText("message of 0")).toBeTruthy();
  });

  test("a detached HEAD's commit is selected the same way, even one the graph shows no row for", async () => {
    const away = "f".repeat(40);
    commands.refsList.mockResolvedValue(refsAt({ Detached: away }));
    await open();
    expect(selected()).toBe(away);
    expect(screen.getByRole("complementary", { name: "Commit details" })).toBeTruthy();
    expect(graph().scrollTop).toBe(0);
  });

  test("a repository opened with files keeps the working changes; going clean then selects HEAD's commit", async () => {
    commands.status.mockResolvedValue(DIRTY);
    await open();
    expect(selected()).toBeNull();
    expect(rowButton()).not.toBeNull();
    await statusNow(DIRTY);
    expect(selected()).toBeNull();
    await statusNow(CLEAN);
    expect(selected()).toBe(HEAD);
    expect(rowButton()).toBeNull();
  });

  test("the selection stays while an operation is in progress, even with no files", async () => {
    commands.status.mockResolvedValue({ ...DIRTY, in_progress: "Rebase" });
    await open();
    await statusNow(OP);
    expect(selected()).toBeNull();
    expect(rowButton()!.getAttribute("aria-label")).toBe("Working changes: Merge in progress");
  });

  test("an empty repository keeps the working changes and the row", async () => {
    commands.refsList.mockResolvedValue({ ...refsAt({ Unborn: "main" }), locals: [] });
    await open();
    expect(selected()).toBeNull();
    expect(rowButton()!.textContent).toContain("No changes");
    expect(screen.getByRole("complementary", { name: "Working changes" })).toBeTruthy();
  });

  test("an amend from the commit box that leaves the tree clean selects the new HEAD commit", async () => {
    await open();
    fireEvent.click(screen.getByRole("button", { name: "← Working changes" }));
    expect(rowButton()).not.toBeNull();
    commands.commit.mockResolvedValue(oidOf(1));
    const box = screen.getByRole("complementary", { name: "Working changes" });
    fireEvent.click(within(box).getByRole("checkbox", { name: "Amend last commit" }));
    await act(async () => {});
    fireEvent.change(within(box).getByRole("textbox", { name: "Commit summary" }), { target: { value: "reworded" } });
    fireEvent.click(within(box).getByRole("button", { name: "Amend" }));
    await act(async () => {});
    expect(commands.commit).toHaveBeenCalled();
    // The core says so: its timeline gained the amend, and HEAD is on the new commit.
    commands.refsList.mockResolvedValue(refsAt({ Branch: "main" }, 1));
    commands.stepsList.mockResolvedValue({
      steps: [{ number: 1, kind: "Amend", title: "Amend", started_ms: 0, duration_ms: 1, ok: true, main_entry: null, main_command: null, main_exit_code: null, undo: "Ready", waiting: null }],
      target: { Nothing: { older: false } },
    } as never);
    await emit("steps", { id: 7 });
    await act(async () => {});
    await act(async () => {});
    expect(selected()).toBe(oidOf(1));
    expect(rowButton()).toBeNull();
  });

  test("← Working changes, Commit…, Amend last commit… and a file's diff show the row on a clean tree until a commit is selected", async () => {
    commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
    await open();
    expect(rowButton()).toBeNull();
    const ask: (() => void)[] = [
      () => fireEvent.click(screen.getByRole("button", { name: "← Working changes" })),
      () => workspaceContext()!.focusCommitBox(),
      () => workspaceContext()!.toggleAmend(),
      () => workspaceContext()!.showFileDiff("Unstaged", "w.txt"),
    ];
    for (const each of ask) {
      act(each);
      await act(async () => {});
      expect(rowButton()).not.toBeNull();
      expect(selected()).toBeNull();
      // A click on a commit selects it: the row goes.
      act(() => workspaceContext()!.graph()!.focus());
      fireEvent.click(graph(), { clientX: 400, clientY: at(2) });
      await frame();
      if (diffRegion()) fireEvent.keyDown(diffRegion()!, { key: "Escape" });
      if (selected() === null) {
        fireEvent.click(graph(), { clientX: 400, clientY: at(2) });
        await frame();
      }
      expect(selected()).toBe(oidOf(2));
      expect(rowButton()).toBeNull();
    }
  });

  test("a palette ask held for the working changes goes when a commit is selected before it is taken (B59)", async () => {
    const status = held<typeof CLEAN>();
    commands.status.mockReturnValue(status.promise);
    await open();
    // Asked before the commit box is there (the status is still being read): held.
    act(() => workspaceContext()!.focusCommitBox());
    await act(async () => {});
    fireEvent.click(graph(), { clientX: 400, clientY: at(2) });
    await frame();
    expect(selected()).toBe(oidOf(2));
    await act(async () => status.resolve(CLEAN));
    await act(async () => {});
    // Much later, back to the working changes by hand: the old ask does not fire.
    fireEvent.click(screen.getByRole("button", { name: "← Working changes" }));
    await act(async () => {});
    expect(screen.getByRole("textbox", { name: "Commit summary" })).toBeTruthy();
    expect(document.activeElement).not.toBe(screen.getByRole("textbox", { name: "Commit summary" }));
  });

  test("a focused menu entry never shows the row: its sentence is in the heading line, and the live region says it", async () => {
    commands.forecast.mockResolvedValue({ Adds: { parents: [oidOf(0), oidOf(3)], joins: 1 } });
    await open();
    expect(rowButton()).toBeNull();
    fireEvent.contextMenu(graph(), { clientX: 400, clientY: at(3) });
    await frame();
    const menu = screen.getByRole("menu");
    const pick = within(menu).getByRole("menuitem", { name: /^Cherry-pick/ });
    act(() => pick.focus());
    fireEvent.focus(pick);
    await act(async () => {});
    expect(commands.forecast).toHaveBeenCalled();
    expect(rowButton()).toBeNull();
    const heading = screen.getByRole("separator", { name: "Resize branch column" }).parentElement!;
    const line = heading.querySelector<HTMLElement>("[data-preview]")!;
    expect(line.textContent).toMatch(/^Cherry-pick:/);
    expect(line.className).toContain("text-accent");
    expect(line.className).toContain("truncate");
    // The row's live region, in the row's place.
    const live = heading.nextElementSibling!;
    expect(live.getAttribute("aria-live")).toBe("polite");
    expect(live.textContent).toBe(line.textContent);
    fireEvent.keyDown(menu, { key: "Escape" });
    await act(async () => {});
    expect(heading.querySelector("[data-preview]")).toBeNull();
    expect(rowButton()).toBeNull();
    // The live region stays in the document, empty.
    expect(heading.nextElementSibling!.getAttribute("aria-live")).toBe("polite");
    expect(heading.nextElementSibling!.textContent).toBe("");
  });

  test("an open menu holds the row and the selection through status flips; both land once on close", async () => {
    commands.status.mockResolvedValue(DIRTY);
    await open();
    expect(selected()).toBeNull();
    fireEvent.contextMenu(graph(), { clientX: 400, clientY: at(3) });
    await frame();
    expect(screen.getByRole("menu")).toBeTruthy();
    const reads = commands.refsList.mock.calls.length;
    const headReads = commands.headOid.mock.calls.length;
    const seen: (string | null)[] = [];
    for (const s of [CLEAN, DIRTY, CLEAN, DIRTY, CLEAN]) {
      await statusNow(s);
      // Held as it was when the menu opened.
      expect(rowButton()).not.toBeNull();
      seen.push(selected());
    }
    // Nothing moves under the menu, and HEAD is not read while it is open.
    expect(seen).toEqual([null, null, null, null, null]);
    expect(commands.refsList.mock.calls.length - reads).toBe(0);
    expect(commands.headOid.mock.calls.length - headReads).toBe(0);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    await act(async () => {});
    await act(async () => {});
    // One read of HEAD's id (not of every reference), for the clean arrival held under the menu.
    expect(commands.headOid.mock.calls.length - headReads).toBe(1);
    expect(commands.headOid).toHaveBeenLastCalledWith(7);
    expect(commands.refsList.mock.calls.length - reads).toBe(0);
    expect(selected()).toBe(HEAD);
    expect(rowButton()).toBeNull();
  });

  test("a drag that begins while the row is hidden brings it in, and a drop on it is taken", async () => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
    commands.forecast.mockResolvedValue({ Adds: { parents: [oidOf(0), oidOf(300)], joins: 2 } });
    await open();
    expect(rowButton()).toBeNull();
    const line = await screen.findByRole("button", { name: "feat/x" });
    fireEvent.pointerDown(line, { button: 0, clientX: 10, clientY: 200, pointerId: 1 });
    fireEvent.pointerMove(line, { clientX: 30, clientY: 200, pointerId: 1, buttons: 1 });
    await act(async () => {});
    // The row came with the drag; its box is read where the pointer is now.
    const row = rowButton()!;
    expect(row.getAttribute("data-drop")).toBe("ready");
    row.getBoundingClientRect = () => new DOMRect(200, 50, 600, ROW_HEIGHT);
    const onRow = { clientX: 300, clientY: 60 };
    fireEvent.pointerMove(line, { ...onRow, pointerId: 1, buttons: 1 });
    fireEvent.pointerUp(line, { ...onRow, pointerId: 1 });
    await act(async () => {});
    expect(screen.getByRole("menu", { name: "feat/x and main" })).toBeTruthy();
    // Held through the drop menu.
    expect(rowButton()).toBe(row);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    await act(async () => {});
    expect(rowButton()).toBeNull();
    fireEvent.pointerDown(document.body);
  });

  test("a status, a drag target or a step that changes none of the row's facts renders the row, not the workspace", async () => {
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
    commands.forecast.mockResolvedValue({ Adds: { parents: [oidOf(0), oidOf(300)], joins: 2 } });
    const changed = (n: number) => ({ ...CLEAN, unstaged: Array.from({ length: n }, (_, i) => ({ path: `f${i}.txt`, old_path: null, kind: "Modified" })) });
    commands.status.mockResolvedValue(changed(3));
    await open();
    const renders = () => vi.mocked(backAction).mock.calls.length;

    // 3 files, then 4: the row says so; the workspace does not render.
    let before = renders();
    await statusNow(changed(4));
    expect(rowButton()!.getAttribute("aria-label")).toBe("Working changes: 4 changed");
    expect(renders()).toBe(before);

    // A step that is not a successful commit or amend.
    commands.stepsList.mockResolvedValue({
      steps: [{ number: 1, kind: "Stage", title: "Stage", started_ms: 0, duration_ms: 1, ok: true, main_entry: null, main_command: null, main_exit_code: null, undo: "Ready", waiting: null }],
      target: { Nothing: { older: false } },
    } as never);
    await emit("steps", { id: 7 });
    await act(async () => {});
    expect(renders()).toBe(before);

    // A drag that offers the row, moving between targets: once offered, nothing renders here.
    const line = await screen.findByRole("button", { name: "feat/x" });
    fireEvent.pointerDown(line, { button: 0, clientX: 10, clientY: 200, pointerId: 1 });
    fireEvent.pointerMove(line, { clientX: 30, clientY: 200, pointerId: 1, buttons: 1 });
    await act(async () => {});
    const row = rowButton()!;
    expect(row.getAttribute("data-drop")).toBe("ready");
    row.getBoundingClientRect = () => new DOMRect(200, 50, 600, ROW_HEIGHT);
    before = renders();
    for (const at of [{ clientX: 300, clientY: 60 }, { clientX: 30, clientY: 200 }, { clientX: 300, clientY: 60 }]) {
      fireEvent.pointerMove(line, { ...at, pointerId: 1, buttons: 1 });
      await act(async () => {});
    }
    expect(row.getAttribute("data-drop")).toBe("over");
    expect(renders()).toBe(before);
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.blur(window);
    fireEvent.pointerDown(document.body);
  });

  describe("HEAD's commit selected, then HEAD moves (a reset outside the app)", () => {
    const NEW_HEAD = oidOf(1);
    /** The graph answers: generation 1, where the old HEAD commit is no longer; complete. */
    async function graphAnswers() {
      commands.graphLen.mockResolvedValue({ generation: 1, known: 100_000, complete: true });
      commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
        Promise.resolve({ generation: 1, rows: Array.from({ length: end - start }, (_, i) => row(start + i + 1)) }),
      );
      commands.graphIndexOf.mockImplementation((_id: number, oid: string) =>
        Promise.resolve({ generation: 1, index: oid === HEAD ? null : Number(oid) - 1 }),
      );
      await emit("progress", { id: 7, generation: 1, known: 100_000, complete: true, truncated: false, scope: "All", limit: 100_000, email: null });
      await frame();
      await frame();
      await act(async () => {});
    }
    /** The references answer: HEAD is `head`. */
    async function refsAnswer(head = refsAt({ Branch: "main" }, 1)) {
      commands.refsList.mockResolvedValue(head);
      await emit("changed", { id: 7, scopes: ["Refs"] });
      await act(async () => {});
      await act(async () => {});
    }
    const detailsOf = (oid: string) => commands.commitDetails.mock.calls.filter((c) => c[1] === oid).length;

    test("the graph answers first, then the references: the new HEAD commit is selected, once", async () => {
      await open();
      expect(selected()).toBe(HEAD);
      await graphAnswers();
      expect(selected()).toBe(HEAD);
      await refsAnswer();
      expect(selected()).toBe(NEW_HEAD);
      expect(rowButton()).toBeNull();
      expect(await screen.findByText("message of 1")).toBeTruthy();
      expect(detailsOf(NEW_HEAD)).toBe(1);
    });

    test("the references answer first, then the graph: the new HEAD commit is selected, once", async () => {
      await open();
      expect(selected()).toBe(HEAD);
      await refsAnswer();
      expect(selected()).toBe(HEAD);
      await graphAnswers();
      expect(selected()).toBe(NEW_HEAD);
      expect(rowButton()).toBeNull();
      expect(await screen.findByText("message of 1")).toBeTruthy();
      expect(detailsOf(NEW_HEAD)).toBe(1);
    });

    test("with files in the tree, in either order, no commit is selected and the row is shown", async () => {
      for (const graphFirst of [true, false]) {
        cleanup();
        resetViews();
        commands.graphLen.mockResolvedValue({ generation: 0, known: 100_000, complete: true });
        commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
          Promise.resolve({ generation: 0, rows: Array.from({ length: end - start }, (_, i) => row(start + i)) }),
        );
        commands.graphIndexOf.mockImplementation((_id: number, oid: string) => Promise.resolve({ generation: 0, index: Number(oid) }));
        commands.refsList.mockResolvedValue(refsAt({ Branch: "main" }));
        commands.status.mockResolvedValue(DIRTY);
        await open();
        fireEvent.click(graph(), { clientX: 400, clientY: at(0) });
        await frame();
        expect(selected()).toBe(HEAD);
        if (graphFirst) {
          await graphAnswers();
          await refsAnswer();
        } else {
          await refsAnswer();
          await graphAnswers();
        }
        expect(selected()).toBeNull();
        expect(rowButton()!.getAttribute("aria-label")).toBe("Working changes: 1 changed");
      }
    });

    test("another commit dropped while a references read is still out keeps its place until the read: the old HEAD is never selected (B194)", async () => {
      await open();
      // Another commit selected: the 6th row.
      fireEvent.click(graph(), { clientX: 400, clientY: at(5) });
      await frame();
      const picked = oidOf(5);
      expect(selected()).toBe(picked);
      // A rebase moves HEAD: the references change is told, its read is still out...
      const refs = held<object>();
      commands.refsList.mockReturnValue(refs.promise);
      await emit("changed", { id: 7, scopes: ["Refs"] });
      await act(async () => {});
      const headDetails = detailsOf(HEAD);
      // ...when the graph answers without the picked commit nor the old HEAD.
      commands.graphLen.mockResolvedValue({ generation: 1, known: 100_000, complete: true });
      commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
        Promise.resolve({ generation: 1, rows: Array.from({ length: end - start }, (_, i) => row(start + i + 1)) }),
      );
      commands.graphIndexOf.mockImplementation((_id: number, oid: string) =>
        Promise.resolve({ generation: 1, index: oid === HEAD || oid === picked ? null : Number(oid) - 1 }),
      );
      await emit("progress", { id: 7, generation: 1, known: 100_000, complete: true, truncated: false, scope: "All", limit: 100_000, email: null });
      await frame();
      await frame();
      await act(async () => {});
      expect(selected()).toBe(picked);
      expect(detailsOf(HEAD)).toBe(headDetails);
      // The read answers: the new HEAD's commit, chosen once.
      await act(async () => refs.resolve(refsAt({ Branch: "main" }, 1)));
      await act(async () => {});
      await act(async () => {});
      expect(selected()).toBe(NEW_HEAD);
      expect(detailsOf(HEAD)).toBe(headDetails);
      expect(await screen.findByText("message of 1")).toBeTruthy();
      expect(detailsOf(NEW_HEAD)).toBe(1);
    });

    /** Graph, then references, with the status read they start still out; it then answers `after`. */
    async function graphRefsThenStatus(after: object, between?: () => Promise<void>) {
      await open();
      expect(selected()).toBe(HEAD);
      await graphAnswers();
      const status = held<object>();
      commands.status.mockReturnValue(status.promise);
      await refsAnswer();
      await between?.();
      await act(async () => status.resolve(after));
      await act(async () => {});
    }

    test("a reset that leaves files: graph, references, then the status: no commit selected, the working changes shown", async () => {
      await graphRefsThenStatus(DIRTY);
      expect(selected()).toBeNull();
      expect(rowButton()!.getAttribute("aria-label")).toBe("Working changes: 1 changed");
      expect(screen.getByRole("complementary", { name: "Working changes" })).toBeTruthy();
    });

    test("a reset that leaves the tree clean, then a file edited later than the window: the new HEAD commit stays selected, the row comes in", async () => {
      const real = Date.now.bind(Date);
      let later = 0;
      vi.spyOn(Date, "now").mockImplementation(() => real() + later);
      await open();
      await graphAnswers();
      await refsAnswer();
      expect(selected()).toBe(NEW_HEAD);
      expect(rowButton()).toBeNull();
      // The person edits a file well after the reset: their own change, not the reset's.
      later = 5_001;
      await statusNow(DIRTY);
      expect(selected()).toBe(NEW_HEAD);
      expect(rowButton()!.getAttribute("aria-label")).toBe("Working changes: 1 changed");
    });

    test("a reset that leaves the tree clean: graph, references, and a clean status the store does not send again: the new HEAD commit stays selected, once", async () => {
      await graphRefsThenStatus(CLEAN);
      expect(selected()).toBe(NEW_HEAD);
      expect(rowButton()).toBeNull();
      expect(await screen.findByText("message of 1")).toBeTruthy();
      expect(detailsOf(NEW_HEAD)).toBe(1);
    });

    test("a commit the person clicks between the references and the status stays selected whatever the status says", async () => {
      await graphRefsThenStatus(DIRTY, async () => {
        fireEvent.click(graph(), { clientX: 400, clientY: at(2) });
        await frame();
        expect(selected()).toBe(oidOf(3));
      });
      expect(selected()).toBe(oidOf(3));
      expect(rowButton()).not.toBeNull();
    });

    test("HEAD left with no commit (an empty branch): no commit is selected", async () => {
      await open();
      expect(selected()).toBe(HEAD);
      await graphAnswers();
      await refsAnswer({ ...refsAt({ Unborn: "main" }), locals: [] });
      expect(selected()).toBeNull();
      expect(rowButton()!.textContent).toContain("No changes");
    });
  });

  test("Up from the graph's first row focuses the row only when it is shown", async () => {
    await open();
    expect(selected()).toBe(HEAD);
    graph().focus();
    fireEvent.click(graph(), { clientX: 400, clientY: at(0) });
    await frame();
    fireEvent.keyDown(graph(), { key: "ArrowUp" });
    await act(async () => {});
    expect(rowButton()).toBeNull();
    expect(selected()).toBe(HEAD);
    expect(document.activeElement).toBe(graph());

    cleanup();
    commands.status.mockResolvedValue(DIRTY);
    await open(8);
    graph().focus();
    fireEvent.click(graph(), { clientX: 400, clientY: at(0) });
    await frame();
    expect(selected(8)).toBe(HEAD);
    fireEvent.keyDown(graph(), { key: "ArrowUp" });
    await act(async () => {});
    expect(selected(8)).toBeNull();
    expect(document.activeElement).toBe(rowButton());
  });

  test("the commit HEAD points at has Amend last commit… on its menu, other commits do not; choosing it opens the working changes with Amend on", async () => {
    await open();
    fireEvent.contextMenu(graph(), { clientX: 400, clientY: at(1) });
    await frame();
    expect(within(screen.getByRole("menu")).queryByRole("menuitem", { name: "Amend last commit…" })).toBeNull();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    fireEvent.contextMenu(graph(), { clientX: 400, clientY: at(0) });
    await frame();
    const item = within(screen.getByRole("menu")).getByRole("menuitem", { name: "Amend last commit…" });
    fireEvent.pointerDown(item);
    fireEvent.click(item);
    await act(async () => {});
    await act(async () => {});
    expect(screen.queryByRole("menu")).toBeNull();
    expect(selected()).toBeNull();
    expect(rowButton()).not.toBeNull();
    const box = screen.getByRole("complementary", { name: "Working changes" });
    expect((within(box).getByRole("checkbox", { name: "Amend last commit" }) as HTMLInputElement).checked).toBe(true);
    expect(within(box).getByRole("button", { name: "Amend" })).toBeTruthy();
  });

  test("the palette keeps one Amend last commit…, HEAD's commit selected or not", async () => {
    await open();
    expect(selected()).toBe(HEAD);
    await frame();
    // HEAD's commit's own entries are listed, without a second amend.
    expect(paletteActions(null, workspaceContext()).some((e) => e.id === "commit.cherryPick")).toBe(true);
    const amends = () => paletteActions(null, workspaceContext()).filter((e) => e.id === "changes.amend");
    expect(amends()).toHaveLength(1);
    expect(amends()[0]).toMatchObject({ label: "Amend last commit…", preview: "CommitAmend" });
  });
});

test("File history from the palette takes the diff's place with the focus; Show in graph closes it and selects the commit", async () => {
  commands.diffWorktreeFile.mockResolvedValue(WORKTREE_DIFF);
  commands.fileHistory.mockResolvedValue({
    start: oidOf(9_000),
    commits: [{ oid: oidOf(9_000), author: "a", email: "a@x", time: 0, summary: "message of 9000", path: "w.txt", renamed_from: null, change: "Modified" }],
    more: false,
    capped: false,
  });
  render(<Workspace repoId={5} onError={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("list", { name: "Unstaged changes" })).findByText("w.txt"));
  await screen.findByTestId("diff-editor");
  const history = viewActions(workspaceContext()!).find((a) => a.id === "view.fileHistory")!;
  expect(history.label).toBe("File history: w.txt");
  await act(async () => history.kind === "run" && history.run());
  const region = screen.getByRole("region", { name: "File history" });
  expect(document.activeElement).toBe(region);
  expect(covered()).toBe(true);
  expect(commands.fileHistory).toHaveBeenCalledWith(5, "w.txt", null, 0, expect.any(Number));
  await screen.findByRole("button", { name: /message of 9000/ });

  fireEvent.click(within(region).getByRole("button", { name: "Show in graph" }));
  expect(screen.queryByRole("region", { name: "File history" })).toBeNull();
  expect(covered()).toBe(false);
  await frame();
  await frame();
  expect(commands.commitDetails).toHaveBeenCalledWith(5, oidOf(9_000));
});
