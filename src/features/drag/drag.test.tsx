/**
 * Tests of dragging (`drag.ts`, `DragChip.tsx`, `DropMenu.tsx`) and of the pair's actions a
 * drop offers: the press and its threshold, targets and ghosts, every way a drag ends, the
 * click after it, references read during it, surfaces and the drop menu.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useMemo, useRef, useState, type RefObject } from "react";
import { afterEach, beforeEach, describe, expect, test, vi, type Mock } from "vitest";
import type { GraphRow, Refs_Serialize } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  refsList: vi.fn(),
  graphLen: vi.fn(),
  graphRows: vi.fn(),
  graphIndexOf: vi.fn(),
  status: vi.fn(),
  merge: vi.fn(),
  rebase: vi.fn(),
  forecast: vi.fn(),
}));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    repoChanged: { listen: () => Promise.resolve(() => {}) },
    repoGone: { listen: () => Promise.resolve(() => {}) },
    graphProgress: { listen: () => Promise.resolve(() => {}) },
  },
}));
vi.mock("../../measure/measure", () => ({ markFirstGraphRows: vi.fn(), scrollIfMeasuring: vi.fn() }));

import { commitMenuEntries } from "../actions/commitActions";
import { pairEntries } from "../actions/pairActions";
import { refMenuEntries } from "../actions/refActions";
import type { Action } from "../actions/types";
import { GraphCanvas } from "../graph/GraphCanvas";
import { ROW_HEIGHT } from "../graph/draw";
import type { CommitTarget, Workbench } from "../refs/actions";
import type { RefTarget } from "../refs/RefMenu";
import { RefsPanel, type RefsHandle } from "../refs/RefsPanel";
import { WorkingRow } from "../working/WorkingRow";
import { currentGhost } from "../ghost/ghostStore";
import { addDropSurface, currentDrag, dragName, dragRefsRead, dropAt, setDropTarget, useDrag, useDropTarget, watchPress, type DropAt, type DragSource } from "./drag";
import { DragChip } from "./DragChip";
import { DropMenu } from "./DropMenu";

const oid = (c: string) => c.repeat(40);
const refs: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    { name: "feature", oid: oid("b"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
    { name: "main", oid: oid("a"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true, worktree: null },
  ],
  remotes: [{ name: "origin/main", oid: oid("a") }],
  tags: [],
  stashes: [],
  remote_names: [],
  active_remote: null,
  unborn_upstream: null,
  worktrees: [],
};
const unborn: Refs_Serialize = { ...refs, head: { Unborn: "main" } };

function benchOf(r: Refs_Serialize | null): Workbench {
  return { repoId: 1, refs: () => r, watch: () => ({ signal: new AbortController().signal, stop() {} }), openDialog: vi.fn() };
}
const featureRef: RefTarget = { kind: "Local", name: "feature", oid: oid("b"), isHead: false };
const feature: DragSource = { kind: "Ref", target: featureRef };
const commit: CommitTarget = { oid: oid("d"), summary: "Fix it", isMerge: false };
const runCommit = (c: string, row: number) => ({ oid: oid(c), row, summary: `summary ${c}`, author: "ana", time: 0, is_merge: false });
const run: DragSource = { kind: "Run", run: { anchor: oid("e"), commits: [runCommit("e", 1), runCommit("f", 2), runCommit("9", 3)], capped: false } };

const ids = (actions: Action[]) => actions.map((a) => a.id);
const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

describe("dragName", () => {
  test("a branch is its name; a commit its first 7 characters; a run says how many commits", () => {
    expect(dragName(feature)).toBe("feature");
    expect(dragName({ kind: "Commit", commit })).toBe("ddddddd");
    expect(dragName(run)).toBe("3 commits");
  });
});

describe("pairEntries", () => {
  test("a reference: merge, then rebase", () => {
    expect(ids(pairEntries(benchOf(refs), feature, null))).toEqual(["ref.merge", "ref.rebase"]);
  });
  test("a commit: cherry-pick, revert, then the three resets", () => {
    expect(ids(pairEntries(benchOf(refs), { kind: "Commit", commit }, null))).toEqual([
      "commit.cherryPick",
      "commit.revert",
      "commit.reset.soft",
      "commit.reset.mixed",
      "commit.reset.hard",
    ]);
  });
  test("a run: its cherry-pick onto the current branch; switch, then cherry-pick onto another", () => {
    expect(ids(pairEntries(benchOf(refs), run, null))).toEqual(["run.cherryPick"]);
    expect(ids(pairEntries(benchOf(refs), run, null, { name: "feature" }))).toEqual(["pair.switch.cherryPickRun"]);
  });
  test("a run's drop menu is named N commits and B", () => {
    render(<DropMenu bench={benchOf(refs)} source={run} at={{ kind: "Branch", name: "feature", current: false }} x={0} y={0} onClose={() => {}} />);
    const menu = screen.getByRole("menu", { name: "3 commits and feature" });
    expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Switch to feature, then cherry-pick 3 commits"]);
    cleanup();
  });
  test("a reference while the current branch has no commit: nothing", () => {
    expect(pairEntries(benchOf(unborn), feature, null)).toEqual([]);
  });
  test("while a write runs every entry is disabled with the busy text", () => {
    for (const source of [feature, { kind: "Commit", commit } as DragSource]) {
      const all = pairEntries(benchOf(refs), source, "Wait for it");
      expect(all.length).toBeGreaterThan(0);
      expect(all.every((a) => a.disabled === "Wait for it")).toBe(true);
    }
  });
  test("labels are the reference and commit menus' own", () => {
    const bench = benchOf(refs);
    const menu = (entries: ReturnType<typeof refMenuEntries>) =>
      new Map(entries.filter((e): e is Action => e !== "separator").map((a) => [a.id, a.label]));
    const refMenu = menu(refMenuEntries(bench, featureRef, null));
    for (const a of pairEntries(bench, feature, null)) expect(a.label).toBe(refMenu.get(a.id));
    const commitMenu = menu(commitMenuEntries(bench, commit, null));
    for (const a of pairEntries(bench, { kind: "Commit", commit }, null)) expect(a.label).toBe(commitMenu.get(a.id));
  });
});

// ---- Dragging, with the branch list, the working row and the graph as the workspace wires them.

const VIEWPORT = 600;
/** Where the working row is on screen. */
const ROW_TOP = 100;
const graphRow = (i: number): GraphRow => ({
  oid: String(i).padStart(40, "0"),
  lane: 0,
  color: 0,
  edges: [],
  is_merge: false,
  summary: `summary ${i}`,
  author: "a",
  time: 0,
  refs: [],
});

let frames: FrameRequestCallback[] = [];
async function frame() {
  await act(async () => {
    const run = frames;
    frames = [];
    for (const cb of run) cb(performance.now());
    await new Promise((r) => setTimeout(r, 0));
  });
}

type Spies = { onJump: Mock<(oid: string) => void>; onChoose: Mock<() => void>; onSelect: Mock<(oid: string | null) => void> };

function Harness({ spies, handle }: { spies: Spies; handle: RefObject<RefsHandle | null> }) {
  const refsNow = useRef<Refs_Serialize | null>(null);
  const bench = useMemo<Workbench>(
    () => ({ repoId: 1, refs: () => refsNow.current, watch: () => ({ signal: new AbortController().signal, stop() {} }), openDialog: vi.fn() }),
    [],
  );
  const row = useRef<HTMLButtonElement>(null);
  const [drop, setDrop] = useState<{ source: DragSource; at: DropAt; x: number; y: number } | null>(null);
  useDropTarget(1, bench, row, (source, at, x, y) => setDrop({ source, at, x, y }));
  return (
    <>
      <RefsPanel onAddRemote={() => {}} ref={handle} repoId={1} onJump={spies.onJump} onRefs={(r) => {
          // As the workspace's references read does.
          refsNow.current = r;
          dragRefsRead(1, r);
        }} />
      <WorkingRow ref={row} repoId={1} selected={false} onChoose={spies.onChoose} onDown={() => {}} />
      <GraphCanvas repoId={1} selectedOid={null} onSelect={spies.onSelect} refs={bench.refs} />
      <DragChip repoId={1} />
      {drop && <DropMenu bench={bench} source={drop.source} at={drop.at} x={drop.x} y={drop.y} onClose={() => setDrop(null)} />}
    </>
  );
}

describe("dragging onto the working row", () => {
  let spies: Spies;
  const handle = { current: null as RefsHandle | null };

  beforeEach(async () => {
    vi.clearAllMocks();
    frames = [];
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
    vi.stubGlobal("cancelAnimationFrame", () => {});
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(VIEWPORT);
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(800);
    // A context that draws nothing, so the graph loads the rows in view and a click selects.
    const ctx = new Proxy({}, { get: (_t, name) => (name === "measureText" ? (t: string) => ({ width: t.length * 7 }) : () => {}), set: () => true });
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
    commands.refsList.mockResolvedValue(refs);
    commands.graphLen.mockResolvedValue({ generation: 0, known: 1000, complete: true, truncated: false, scope: "All", limit: 100_000, email: null });
    commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
      Promise.resolve({ generation: 0, rows: Array.from({ length: Math.min(end, 1000) - start }, (_, i) => graphRow(start + i)) }),
    );
    commands.graphIndexOf.mockResolvedValue({ generation: 0, index: null, past_limit: false, outside_scope: false });
    commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: [], in_progress: null });
    commands.forecast.mockResolvedValue({ Adds: { parents: [oid("a"), oid("b")], joins: 2 } });
    spies = { onJump: vi.fn(), onChoose: vi.fn(), onSelect: vi.fn() };
    render(<Harness spies={spies} handle={handle} />);
    await screen.findByText("feature");
    await frame();
    await frame();
    // The working row is on screen at ROW_TOP, the width of the pane.
    workingRow().getBoundingClientRect = () => new DOMRect(0, ROW_TOP, 800, ROW_HEIGHT);
  });
  afterEach(() => {
    // Ends any drag, and the click swallowing after it.
    fireEvent.blur(window);
    fireEvent.pointerDown(document.body);
    cleanup();
    vi.useRealTimers();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  const workingRow = () => screen.getByRole("button", { name: /^Working changes/ });
  const line = () => screen.getByRole("button", { name: /^feature/ });
  const nav = () => screen.getByRole("navigation", { name: "References" });
  const scroller = () => screen.getByLabelText("Commit graph");
  const ON_ROW = { clientX: 40, clientY: ROW_TOP + 10 };
  const OFF_ROW = { clientX: 40, clientY: 400 };

  /** Presses the `feature` line and moves the pointer to `to`. */
  async function dragFeature(to: { clientX: number; clientY: number }) {
    fireEvent.pointerDown(line(), { button: 0, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(line(), { clientX: 30, clientY: 30, pointerId: 1, buttons: 1 });
    fireEvent.pointerMove(nav(), { ...to, pointerId: 1, buttons: 1 });
    await settle();
  }

  test("a drop of a branch on the row opens a menu of the pair's actions, the first focused, and runs nothing", async () => {
    await dragFeature(ON_ROW);
    fireEvent.pointerUp(nav(), { ...ON_ROW, pointerId: 1 });
    await settle();
    const menu = screen.getByRole("menu", { name: "feature and main" });
    expect(within(menu).getAllByRole("menuitem").map((m) => m.textContent)).toEqual(["Merge feature into main", "Rebase main onto feature"]);
    expect(document.activeElement?.textContent).toBe("Merge feature into main");
    expect(commands.merge).not.toHaveBeenCalled();
    expect(commands.rebase).not.toHaveBeenCalled();
  });

  test("over the row the first action's ghost shows; off the row the row invites the drop", async () => {
    await dragFeature(ON_ROW);
    expect(commands.forecast).toHaveBeenCalledWith(1, "Merge", "refs/heads/feature");
    expect(workingRow().textContent).toContain("Merge: a new merge commit would join feature into main, bringing in 2 commits.");
    expect(workingRow().textContent).not.toContain("Drop");
    fireEvent.pointerMove(nav(), { ...OFF_ROW, pointerId: 1, buttons: 1 });
    await settle();
    expect(workingRow().textContent).not.toContain("Merge:");
    expect(workingRow().textContent).toContain("Drop feature here to choose what to do with main");
  });

  test("the chip names what is dragged and follows the pointer", async () => {
    await dragFeature(OFF_ROW);
    const chip = document.querySelector<HTMLElement>("[data-drag-chip]")!;
    expect(chip.textContent).toBe("feature");
    const at = chip.style.transform;
    fireEvent.pointerMove(nav(), { clientX: 60, clientY: 420, pointerId: 1, buttons: 1 });
    expect(chip.style.transform).not.toBe(at);
    fireEvent.pointerUp(nav(), { clientX: 60, clientY: 420, pointerId: 1 });
    await settle();
    expect(document.querySelector("[data-drag-chip]")).toBeNull();
  });

  test("a drag that ends off the row opens nothing and clears the ghost", async () => {
    await dragFeature(ON_ROW);
    fireEvent.pointerMove(nav(), { ...OFF_ROW, pointerId: 1, buttons: 1 });
    fireEvent.pointerUp(nav(), { ...OFF_ROW, pointerId: 1 });
    await settle();
    expect(screen.queryByRole("menu")).toBeNull();
    expect(workingRow().textContent).not.toContain("Merge:");
    expect(workingRow().textContent).not.toContain("Drop");
  });

  test("Escape during a drag ends it: a later pointer-up on the row opens nothing", async () => {
    await dragFeature(ON_ROW);
    fireEvent.keyDown(window, { key: "Escape" });
    await settle();
    expect(workingRow().textContent).not.toContain("Merge:");
    fireEvent.pointerUp(nav(), { ...ON_ROW, pointerId: 1 });
    await settle();
    expect(screen.queryByRole("menu")).toBeNull();
  });

  test("the window losing focus during a drag ends it: a later pointer-up on the row opens nothing", async () => {
    await dragFeature(ON_ROW);
    fireEvent.blur(window);
    await settle();
    expect(workingRow().textContent).not.toContain("Merge:");
    fireEvent.pointerUp(nav(), { ...ON_ROW, pointerId: 1 });
    await settle();
    expect(screen.queryByRole("menu")).toBeNull();
  });

  test("a move with no button down ends a drag whose pointer-up never came, with no effect", async () => {
    await dragFeature(ON_ROW);
    expect(workingRow().textContent).toContain("Merge:");
    expect(document.body.style.userSelect).toBe("none");
    fireEvent.pointerMove(nav(), { ...ON_ROW, pointerId: 1, buttons: 0 });
    await settle();
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.querySelector("[data-drag-chip]")).toBeNull();
    expect(workingRow().textContent).not.toContain("Merge:");
    expect(workingRow().getAttribute("data-drop")).toBeNull();
    expect(document.body.style.userSelect).toBe("");
    // Its listeners are gone: a later move with the button down and a release on the row do nothing.
    fireEvent.pointerMove(nav(), { clientX: 60, clientY: ROW_TOP + 5, pointerId: 1, buttons: 1 });
    fireEvent.pointerUp(nav(), { ...ON_ROW, pointerId: 1 });
    await settle();
    expect(document.querySelector("[data-drag-chip]")).toBeNull();
    expect(screen.queryByRole("menu")).toBeNull();
  });

  test("a move with no button down ends a press that was not yet a drag", async () => {
    fireEvent.pointerDown(line(), { button: 0, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(line(), { clientX: 11, clientY: 10, pointerId: 1, buttons: 0 });
    // The pointer-up never came; a later move past the threshold starts nothing.
    fireEvent.pointerMove(nav(), { ...ON_ROW, pointerId: 1, buttons: 1 });
    await settle();
    expect(document.querySelector("[data-drag-chip]")).toBeNull();
    expect(workingRow().getAttribute("data-drop")).toBeNull();
  });

  /** Drags `feature` off the row, ends the drag by `how` with the button held, and waits 1,000 ms. */
  async function endHeld(how: "Escape" | "blur") {
    await dragFeature(OFF_ROW);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    if (how === "Escape") fireEvent.keyDown(window, { key: "Escape" });
    else fireEvent.blur(window);
    vi.advanceTimersByTime(1000);
    expect(document.querySelector("[data-drag-chip]")).toBeNull();
  }

  test("a drag ended by Escape with the button held: the click of the late release over the graph selects nothing", async () => {
    await endHeld("Escape");
    fireEvent.pointerUp(scroller(), { clientX: 40, clientY: 2 * ROW_HEIGHT + 5, pointerId: 1 });
    fireEvent.click(scroller(), { clientY: 2 * ROW_HEIGHT + 5 });
    expect(spies.onSelect).not.toHaveBeenCalled();
    // That click ended the swallowing: the next one selects.
    fireEvent.click(scroller(), { clientY: 2 * ROW_HEIGHT + 5 });
    expect(spies.onSelect).toHaveBeenCalledTimes(1);
  });

  test("a drag ended by Escape with the button held: the click of the late release on a line jumps nowhere", async () => {
    await endHeld("Escape");
    fireEvent.pointerUp(line(), { clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.click(line());
    expect(spies.onJump).not.toHaveBeenCalled();
    fireEvent.click(line());
    expect(spies.onJump).toHaveBeenCalledTimes(1);
  });

  test("a late release with no click: 300 ms after it a click works", async () => {
    await endHeld("Escape");
    fireEvent.pointerUp(line(), { clientX: 10, clientY: 10, pointerId: 1 });
    vi.advanceTimersByTime(300);
    fireEvent.click(line());
    expect(spies.onJump).toHaveBeenCalledTimes(1);
  });

  test("a drag ended by the window losing focus with the button held: the click of the late release is swallowed", async () => {
    await endHeld("blur");
    fireEvent.pointerUp(workingRow(), { ...ON_ROW, pointerId: 1 });
    fireEvent.click(workingRow());
    expect(spies.onChoose).not.toHaveBeenCalled();
    expect(screen.queryByRole("menu")).toBeNull();
    fireEvent.click(workingRow());
    expect(spies.onChoose).toHaveBeenCalledTimes(1);
  });

  test("a drag ended with the button held whose release never comes: the next press clears the wait", async () => {
    await endHeld("blur");
    fireEvent.pointerDown(line(), { button: 0, clientX: 10, clientY: 10, pointerId: 2 });
    fireEvent.pointerUp(line(), { clientX: 10, clientY: 10, pointerId: 2 });
    fireEvent.click(line());
    expect(spies.onJump).toHaveBeenCalledTimes(1);
  });

  test("the click after a drag reaches nothing, wherever it lands", async () => {
    for (const target of [workingRow, line, scroller]) {
      await dragFeature(OFF_ROW);
      fireEvent.pointerUp(nav(), { ...OFF_ROW, pointerId: 1 });
      fireEvent.click(target(), { clientY: 2 * ROW_HEIGHT + 5 });
    }
    expect(spies.onChoose).not.toHaveBeenCalled();
    expect(spies.onJump).not.toHaveBeenCalled();
    expect(spies.onSelect).not.toHaveBeenCalled();
  });

  test("after a drop, the first real click on a menu item runs it", async () => {
    commands.merge.mockResolvedValue("Done");
    await dragFeature(ON_ROW);
    fireEvent.pointerUp(nav(), { ...ON_ROW, pointerId: 1 });
    await settle();
    // WebKit sent no click after the drop: the next press ends the swallowing.
    const item = screen.getByRole("menuitem", { name: "Merge feature into main" });
    fireEvent.pointerDown(item);
    fireEvent.click(item);
    await settle();
    expect(commands.merge).toHaveBeenCalledWith(1, "refs/heads/feature", expect.any(String));
  });

  test("with no click after a drag, a click 300 ms later reaches the working row", async () => {
    await dragFeature(OFF_ROW);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    fireEvent.pointerUp(nav(), { ...OFF_ROW, pointerId: 1 });
    vi.advanceTimersByTime(300);
    fireEvent.click(workingRow());
    expect(spies.onChoose).toHaveBeenCalledTimes(1);
  });

  test("a secondary button, a modifier key or 3 px of movement start no drag; the 3 px press still jumps", async () => {
    const chip = () => document.querySelector("[data-drag-chip]");
    fireEvent.pointerDown(line(), { button: 2, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(nav(), { ...OFF_ROW, pointerId: 1, buttons: 1 });
    await settle();
    expect(chip()).toBeNull();
    fireEvent.pointerUp(nav(), { ...OFF_ROW, pointerId: 1 });

    fireEvent.pointerDown(line(), { button: 0, metaKey: true, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(nav(), { ...OFF_ROW, pointerId: 1, buttons: 1 });
    await settle();
    expect(chip()).toBeNull();
    fireEvent.pointerUp(nav(), { ...OFF_ROW, pointerId: 1 });

    fireEvent.pointerDown(line(), { button: 0, clientX: 10, clientY: 10, pointerId: 1 });
    fireEvent.pointerMove(line(), { clientX: 13, clientY: 10, pointerId: 1, buttons: 1 });
    await settle();
    expect(chip()).toBeNull();
    expect(workingRow().textContent).not.toContain("Drop");
    fireEvent.pointerUp(line(), { clientX: 13, clientY: 10, pointerId: 1 });
    fireEvent.click(line());
    expect(spies.onJump).toHaveBeenCalledWith(oid("b"));
  });

  test("a dragged branch that a references read no longer lists ends the drag: a release on the row opens nothing", async () => {
    await dragFeature(ON_ROW);
    commands.refsList.mockResolvedValue({ ...refs, locals: refs.locals.filter((b) => b.name !== "feature") });
    await act(async () => handle.current!.refresh());
    await settle();
    expect(document.querySelector("[data-drag-chip]")).toBeNull();
    expect(workingRow().textContent).not.toContain("Merge:");
    fireEvent.pointerUp(nav(), { ...ON_ROW, pointerId: 1 });
    await settle();
    expect(screen.queryByRole("menu")).toBeNull();
  });

  test("a references read during a drag that leaves the pair no action: the row no longer takes the drop", async () => {
    await dragFeature(OFF_ROW);
    expect(workingRow().textContent).toContain("Drop feature here");
    commands.refsList.mockResolvedValue(unborn);
    await act(async () => handle.current!.refresh());
    await settle();
    expect(workingRow().textContent).not.toContain("Drop feature here");
    fireEvent.pointerMove(nav(), { ...ON_ROW, pointerId: 1, buttons: 1 });
    fireEvent.pointerUp(nav(), { ...ON_ROW, pointerId: 1 });
    await settle();
    expect(screen.queryByRole("menu")).toBeNull();
  });

  test("a drop from the branch list: when the drop menu closes, the focus is back on the line pressed", async () => {
    (document.activeElement as HTMLElement | null)?.blur();
    await dragFeature(ON_ROW);
    fireEvent.pointerUp(nav(), { ...ON_ROW, pointerId: 1 });
    await settle();
    fireEvent.keyDown(screen.getByRole("menu", { name: "feature and main" }), { key: "Escape" });
    await settle();
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(line());
  });

  test("a right-click during a drag ends it: a later release on the row opens no drop menu", async () => {
    await dragFeature(ON_ROW);
    fireEvent.contextMenu(nav(), { ...ON_ROW, button: 2 });
    await settle();
    expect(document.querySelector("[data-drag-chip]")).toBeNull();
    fireEvent.pointerUp(nav(), { ...ON_ROW, pointerId: 1 });
    await settle();
    expect(screen.queryByRole("menu", { name: "feature and main" })).toBeNull();
  });

  test("the source survives a references read that reorders the list during the drag", async () => {
    await dragFeature(OFF_ROW);
    commands.refsList.mockResolvedValue({
      ...refs,
      locals: [{ name: "aardvark", oid: oid("e"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null }, ...refs.locals],
    });
    await act(async () => handle.current!.refresh());
    await settle();
    fireEvent.pointerMove(nav(), { ...ON_ROW, pointerId: 1, buttons: 1 });
    fireEvent.pointerUp(nav(), { ...ON_ROW, pointerId: 1 });
    await settle();
    expect(screen.getByRole("menu", { name: "feature and main" })).toBeTruthy();
  });
});

// ---- Dropping on a branch: surfaces that name targets, asked in order.

describe("the working row as a surface", () => {
  test("it answers only inside its visible box: not above, below, left or right of it; not while inert", () => {
    const wrapper = document.createElement("div");
    const row = document.createElement("div");
    wrapper.append(row);
    document.body.append(wrapper);
    row.getBoundingClientRect = () => new DOMRect(20, ROW_TOP, 760, ROW_HEIGHT);
    const stop = setDropTarget(7, { bench: benchOf(refs), row: () => row, drop: vi.fn() });
    expect(dropAt(7, 40, ROW_TOP + 10)).toEqual({ kind: "Working" });
    for (const [x, y] of [
      [40, ROW_TOP - 1],
      [40, ROW_TOP + ROW_HEIGHT],
      [19, ROW_TOP + 10],
      [780, ROW_TOP + 10],
    ]) {
      expect(dropAt(7, x, y), `at ${x}, ${y}`).toBeNull();
    }
    // Under an open diff the row is inside the inert cover.
    wrapper.setAttribute("inert", "");
    expect(dropAt(7, 40, ROW_TOP + 10)).toBeNull();
    stop();
    wrapper.remove();
  });
});

describe("dropping on a branch", () => {
  const three: Refs_Serialize = {
    ...refs,
    locals: [...refs.locals, { name: "release", oid: oid("c"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null }],
  };
  /** Bands of the window, 20 px tall, each answered by the first surface. */
  const RELEASE = 210;
  const MAIN = 230;
  const SELF = 250;
  const GONE = 270;
  const NOTHING = 400;
  const branch = (name: string, current = false): DropAt => ({ kind: "Branch", name, current });
  let stops: (() => void)[];
  let dropped: Mock<(source: DragSource, at: DropAt, x: number, y: number) => void>;
  let from: HTMLElement;
  let source: DragSource;
  let changes: number;

  function Watcher() {
    const drag = useDrag(1);
    const last = useRef(drag);
    if (last.current !== drag) {
      last.current = drag;
      changes++;
    }
    return <DragChip repoId={1} />;
  }

  beforeEach(() => {
    vi.clearAllMocks();
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
    commands.forecast.mockResolvedValue("Unknown");
    const row = document.createElement("div");
    row.getBoundingClientRect = () => new DOMRect(0, ROW_TOP, 800, ROW_HEIGHT);
    document.body.append(row);
    dropped = vi.fn();
    stops = [
      setDropTarget(1, { bench: benchOf(three), row: () => row, drop: dropped }),
      addDropSurface(1, {
        hit: (_x, y) =>
          y >= 200 && y < 220
            ? branch("release")
            : y >= 220 && y < 240
              ? branch("main", true)
              : y >= 240 && y < 260
                ? branch("feature")
                : y >= 260 && y < 280
                  ? branch("gone")
                  : null,
      }),
      // A second surface: asked only where the first answers nothing.
      addDropSurface(1, { hit: (_x, y) => (y >= 200 && y < 300 ? branch("main", true) : null) }),
      () => row.remove(),
    ];
    source = feature;
    from = document.createElement("div");
    from.addEventListener("pointerdown", (e) => watchPress(1, e, from, () => source));
    document.body.append(from);
    changes = 0;
    render(<Watcher />);
  });
  afterEach(() => {
    fireEvent.blur(window);
    fireEvent.pointerDown(document.body);
    for (const stop of stops) stop();
    from.remove();
    cleanup();
    vi.restoreAllMocks();
  });

  const over = () => (currentDrag()?.over ?? null) as DropAt | null;
  async function start() {
    fireEvent.pointerDown(from, { button: 0, clientX: 10, clientY: 500, pointerId: 1 });
    fireEvent.pointerMove(from, { clientX: 10, clientY: 520, pointerId: 1, buttons: 1 });
    await settle();
  }
  async function move(y: number) {
    fireEvent.pointerMove(from, { clientX: 40, clientY: y, pointerId: 1, buttons: 1 });
    await settle();
  }
  const chip = () => document.querySelector<HTMLElement>("[data-drag-chip]")?.textContent;

  test("before the first references read nothing is dragged: B would read HEAD (B113)", async () => {
    stops.push(setDropTarget(1, { bench: benchOf(null), row: () => null, drop: dropped }));
    await start();
    expect(currentDrag()).toBeNull();
    expect(chip()).toBeUndefined();
  });

  test("over a branch the drag is over it; the same target again changes nothing; the first surface wins", async () => {
    await start();
    expect(over()).toBeNull();
    const before = changes;
    await move(RELEASE);
    expect(over()).toEqual(branch("release"));
    expect(changes).toBe(before + 1);
    await move(RELEASE + 5);
    await move(RELEASE + 9);
    expect(changes).toBe(before + 1);
    expect(chip()).toBe("feature → release");
    await move(NOTHING);
    expect(over()).toBeNull();
    expect(chip()).toBe("feature");
    // Where only the second surface answers.
    await move(290);
    expect(over()).toEqual(branch("main", true));
  });

  test("the dragged branch itself, and a target that offers nothing, are not targets", async () => {
    await start();
    await move(SELF);
    expect(over()).toBeNull();
    await move(GONE);
    expect(over()).toBeNull();
    expect(chip()).toBe("feature");
    fireEvent.pointerUp(from, { clientX: 40, clientY: GONE, pointerId: 1 });
    expect(dropped).not.toHaveBeenCalled();
  });

  test("a release over a branch drops there, with the target", async () => {
    await start();
    await move(RELEASE);
    fireEvent.pointerUp(from, { clientX: 40, clientY: RELEASE, pointerId: 1 });
    expect(dropped).toHaveBeenCalledWith(feature, branch("release"), 40, RELEASE);
  });

  test("a release over the working row drops there as before", async () => {
    await start();
    await move(ROW_TOP + 5);
    expect(over()).toEqual({ kind: "Working" });
    fireEvent.pointerUp(from, { clientX: 40, clientY: ROW_TOP + 5, pointerId: 1 });
    expect(dropped).toHaveBeenCalledWith(feature, { kind: "Working" }, 40, ROW_TOP + 5);
  });

  test("over the current branch's name the ghost shows as over the working row; over another branch it is cleared", async () => {
    await start();
    await move(MAIN);
    expect(over()).toEqual(branch("main", true));
    expect(commands.forecast).toHaveBeenCalledWith(1, "Merge", "refs/heads/feature");
    expect(currentGhost(1)).not.toBeNull();
    await move(RELEASE);
    expect(currentGhost(1)).toBeNull();
    await move(ROW_TOP + 5);
    expect(currentGhost(1)).not.toBeNull();
    await move(RELEASE);
    expect(currentGhost(1)).toBeNull();
  });

  test("the current branch dragged: nothing over the working row or its own name; another branch takes it", async () => {
    source = { kind: "Ref", target: { kind: "Local", name: "main", oid: oid("a"), isHead: true } };
    await start();
    await move(ROW_TOP + 5);
    expect(over()).toBeNull();
    await move(MAIN);
    expect(over()).toBeNull();
    await move(RELEASE);
    expect(over()).toEqual(branch("release"));
    expect(chip()).toBe("main → release");
  });

  test("on each move the surfaces are asked before the chip is placed", async () => {
    const seen: string[] = [];
    stops.push(
      addDropSurface(1, {
        hit: () => {
          seen.push(document.querySelector<HTMLElement>("[data-drag-chip]")?.style.transform ?? "");
          return null;
        },
      }),
    );
    await start();
    seen.length = 0;
    await move(600);
    await move(610);
    // When asked, the chip was still where the move before had put it.
    expect(seen).toEqual(["translate(22px, 532px)", "translate(52px, 612px)"]);
    expect(document.querySelector<HTMLElement>("[data-drag-chip]")!.style.transform).toBe("translate(52px, 622px)");
  });

  test("a run: the chip says how many commits; another branch takes it, and a release there drops it", async () => {
    source = run;
    await start();
    expect(chip()).toBe("3 commits");
    await move(RELEASE);
    expect(over()).toEqual(branch("release"));
    expect(chip()).toBe("3 commits → release");
    fireEvent.pointerUp(from, { clientX: 40, clientY: RELEASE, pointerId: 1 });
    await settle();
    expect(dropped).toHaveBeenCalledWith(run, branch("release"), 40, RELEASE);
  });

  test("a commit over another branch: the chip names the commit and the branch", async () => {
    source = { kind: "Commit", commit };
    await start();
    await move(RELEASE);
    expect(over()).toEqual(branch("release"));
    expect(chip()).toBe("ddddddd → release");
  });
});
