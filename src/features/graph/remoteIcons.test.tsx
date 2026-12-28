/**
 * The graph's side of remote icons: a local branch on the same commit as a counterpart
 * carries its server's mark in its pill and that remote branch's pill folds into it on the
 * row, a remote branch's own pill starts with its server's icon (and every local branch's
 * with the local mark), the marks are worked out once per references read, the hover card
 * says where (this computer first), and the selected row's spoken description says which
 * remotes, `this computer` first.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { BranchInfo_Serialize, GraphLength_Serialize, GraphRow, RefLabel, Refs_Serialize } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  ...(await import("../../test/steps")).stepsStandIns(),
  graphLen: vi.fn(),
  graphRows: vi.fn(),
  graphIndexOf: vi.fn(),
  graphSetScope: vi.fn(),
  forecast: vi.fn(),
}));
vi.mock("../../measure/measure", () => ({ markFirstGraphRows: vi.fn(), scrollIfMeasuring: vi.fn() }));
vi.mock("../oplog/Notice", () => ({ notifyError: vi.fn(), notifyInfo: vi.fn() }));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    repoChanged: { listen: () => Promise.resolve(() => {}) },
    graphProgress: { listen: () => Promise.resolve(() => {}) },
  },
}));
const spy = vi.hoisted(() => ({ calls: 0 }));
vi.mock("./remoteMarks", async (original) => {
  const real = await original<typeof import("./remoteMarks")>();
  return {
    ...real,
    pillMarks: (refs: Refs_Serialize | null) => {
      spy.calls++;
      return real.pillMarks(refs);
    },
  };
});

import { resetViews } from "../layout/viewState";
import { GraphCanvas } from "./GraphCanvas";
import { LOCAL_GLYPH } from "../icons/hostPaths";
import { ROW_HEIGHT } from "./draw";

/** The first characters of the local mark's path, which every local branch's pill starts with. */
const LOCAL = LOCAL_GLYPH.slice(0, 6);

const LONG_ROWS = 50;
function row(index: number, refs: RefLabel[] = []): GraphRow {
  return {
    oid: String(index).padStart(40, "0"),
    lane: 0,
    color: 0,
    edges: [{ from: 0, to: 0, color: 0 }],
    is_merge: false,
    summary: `summary ${index}`,
    author: "ana",
    time: 0,
    refs,
  };
}
const local = (name: string): RefLabel => ({ name, kind: "Local" });

function branch(name: string, upstream: string | null): BranchInfo_Serialize {
  return {
    name,
    oid: "a".repeat(40),
    upstream,
    upstream_configured: upstream !== null,
    upstream_remote: upstream === null ? null : upstream.split("/")[0],
    upstream_branch: null,
    ahead: 0,
    behind: 0,
    is_head: false,
    worktree: null,
  };
}

/** `main` pushed to `origin` on GitHub and on the same commit there, `feature` not pushed. */
function refsOf(pushed = true): Refs_Serialize {
  return {
    head: { Branch: "dev" },
    locals: [branch("main", pushed ? "origin/main" : null), branch("feature", null)],
    remotes: pushed ? [{ name: "origin/main", oid: "a".repeat(40) }] : [],
    tags: [],
    stashes: [],
    remote_names: ["origin"],
    active_remote: "origin",
    unborn_upstream: null,
    worktrees: [],
    remote_addresses: [{ name: "origin", address: "git@github.com:o/app.git", separate_push: false, holds_secret: false }],
  };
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

/** Each mark filled or stroked in the last frames: the first characters of its path. */
let marks: string[] = [];
let rowsAt: (i: number) => GraphRow = (i) => row(i);

beforeEach(() => {
  frames = [];
  marks = [];
  spy.calls = 0;
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => frames.push(cb));
  vi.stubGlobal("cancelAnimationFrame", () => {});
  vi.stubGlobal(
    "Path2D",
    class {
      constructor(public d: string) {}
    },
  );
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(800);
  const ctx = new Proxy(
    {},
    {
      get: (_t, name) => {
        if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
        if (name === "clearRect") return () => (marks = []);
        if (name === "fill" || name === "stroke") return (p?: { d: string }) => p && marks.push(p.d.slice(0, 6));
        return () => {};
      },
      set: () => true,
    },
  );
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
  commands.graphLen.mockResolvedValue({ generation: 0, known: LONG_ROWS, complete: true, truncated: false, scope: "All", limit: 100_000, email: null } satisfies GraphLength_Serialize);
  commands.graphRows.mockImplementation((_id: number, start: number, end: number) =>
    Promise.resolve({ generation: 0, rows: Array.from({ length: Math.max(0, Math.min(end, LONG_ROWS) - start) }, (_, i) => rowsAt(start + i)) }),
  );
  commands.graphIndexOf.mockImplementation((_id: number, oid: string) => Promise.resolve({ generation: 0, index: Number(oid), past_limit: false, outside_scope: false }));
  rowsAt = (i) => (i === 3 ? row(3, [local("main")]) : i === 5 ? row(5, [local("feature")]) : row(i));
});
afterEach(() => {
  resetViews();
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

async function show(refs: () => Refs_Serialize | null, refsWidth = 360) {
  const view = render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refs={refs} refsWidth={refsWidth} />);
  await frame();
  await frame();
  await frame();
  return view;
}

test("a pushed branch's pill carries its server's mark; an unpushed one carries none", async () => {
  await show(() => refsOf(true));
  // Each local pill starts with the local mark; GitHub's mark, once: on `main`'s pill (row 3); `feature` (row 5) has none.
  expect(marks).toEqual([LOCAL, "M12 .2", LOCAL]);
});

test("a push (a new references read) gives the pill its mark in the next frame", async () => {
  let refs = refsOf(false);
  const view = await show(() => refs);
  expect(marks).toEqual([LOCAL, LOCAL]);
  refs = refsOf(true);
  view.rerender(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refs={() => refs} refsWidth={360} />);
  await frame();
  expect(marks).toEqual([LOCAL, "M12 .2", LOCAL]);
});

test("a references read whose marks are equal schedules no frame; one that changes them still draws (B241)", async () => {
  let refs = refsOf(true);
  const view = await show(() => refs);
  const again = () => view.rerender(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refs={() => refs} refsWidth={360} />);
  // A new object, the same marks: as a fetch that moved nothing.
  for (let i = 0; i < 5; i++) {
    refs = { ...refsOf(true), tags: [{ name: `v${i}`, oid: "c".repeat(40) }] };
    again();
    expect(frames.length).toBe(0);
  }
  // The push undone: the mark goes, in the next frame.
  refs = refsOf(false);
  again();
  expect(frames.length).toBe(1);
  await frame();
  expect(marks).toEqual([LOCAL, LOCAL]);
  // Pushed again to another kind of server: a new mark.
  refs = { ...refsOf(true), remote_addresses: [{ name: "origin", address: "git@gitlab.com:o/app.git", separate_push: false, holds_secret: false }] };
  again();
  expect(frames.length).toBe(1);
  await frame();
  // The two local marks, and one server mark between them that is not GitHub's.
  expect(marks).toHaveLength(3);
  expect(marks[1]).not.toBe(LOCAL);
  expect(marks[1]).not.toBe("M12 .2");
});

test("the marks are worked out once per references read, not per frame or render", async () => {
  const refs = refsOf(true);
  const view = await show(() => refs);
  const after = spy.calls;
  expect(after).toBe(1);
  for (let i = 0; i < 5; i++) {
    view.rerender(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refs={() => refs} refsWidth={360} />);
    fireEvent.scroll(screen.getByLabelText("Commit graph"));
    await frame();
  }
  expect(spy.calls).toBe(after);
});

describe("the hover card", () => {
  const scroller = () => screen.getByLabelText("Commit graph");
  const card = () => document.querySelector<HTMLElement>("[data-hover-card]");
  const move = (x: number, y: number) => fireEvent.pointerMove(scroller(), { clientX: x, clientY: y, buttons: 0, pointerId: 1 });
  const wait = (ms: number) => act(() => vi.advanceTimersByTime(ms));

  test("a row with a pushed branch shows a card, though nothing is cut: its pill with the local mark and the server marks, then where: this computer, then one line per remote", async () => {
    const refs: Refs_Serialize = {
      ...refsOf(true),
      remotes: [
        { name: "origin/main", oid: "a".repeat(40) },
        { name: "upstream/main", oid: "a".repeat(40) },
        { name: "disk/main", oid: "a".repeat(40) },
      ],
      remote_names: ["disk", "origin", "upstream"],
      remote_addresses: [
        { name: "disk", address: "/srv/app.git", separate_push: false, holds_secret: false },
        { name: "origin", address: "git@github.com:o/app.git", separate_push: false, holds_secret: false },
        { name: "upstream", address: "https://github.com/up/app.git", separate_push: false, holds_secret: false },
      ],
    };
    await show(() => refs);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    move(20, 3 * ROW_HEIGHT + 10);
    await wait(120);
    const pill = card()!.querySelector<HTMLElement>("[data-label-index]")!;
    expect(pill.textContent).toBe("main");
    // The local mark first, then GitHub's mark and the server glyph: one per kind, the active remote first.
    const icons = [...pill.querySelectorAll("svg")];
    expect(icons.map((s) => s.getAttribute("viewBox"))).toEqual(["0 0 16 16", "0 0 24 24", "0 0 16 16"]);
    expect(icons[0].querySelector("path")!.getAttribute("d")).toBe(LOCAL_GLYPH);
    expect([...card()!.querySelectorAll("[data-where]")].map((l) => l.textContent)).toEqual([
      "On this computer",
      "On origin (github.com)",
      "On disk",
      "On upstream (github.com)",
    ]);
    // The card is tall enough for its pill and the four lines.
    expect(card()!.style.top).toBe(`${3 * ROW_HEIGHT}px`);
  });

  test("a row with nothing cut shows the card only while the pointer is over a pill with marks", async () => {
    rowsAt = (i) => (i === 3 ? row(3, [local("feature"), local("main")]) : row(i));
    await show(() => refsOf(true));
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const y = 3 * ROW_HEIGHT + 10;
    // `feature` is drawn from 8 to 8 + 14 + 49 + 8 (its local mark, its name, the padding); `main`
    // after it, from 83 to 147, with its local mark and GitHub's.
    move(20, y);
    await wait(500);
    expect(card()).toBeNull();
    // Past the last pill, still in the label column.
    move(300, y);
    await wait(500);
    expect(card()).toBeNull();
    // Onto `main`: after 120 ms, not before; moves inside it restart nothing.
    move(90, y);
    await wait(100);
    move(100, y);
    await wait(20);
    expect(card()).not.toBeNull();
  });

  test("leaving the marked pill within the 120 ms cancels its card", async () => {
    rowsAt = (i) => (i === 3 ? row(3, [local("feature"), local("main")]) : row(i));
    await show(() => refsOf(true));
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const y = 3 * ROW_HEIGHT + 10;
    move(90, y);
    await wait(100);
    move(300, y);
    await wait(500);
    expect(card()).toBeNull();
  });

  test("a references read that changes the marks under a resting pointer: the next move on the row looks again", async () => {
    rowsAt = (i) => (i === 3 ? row(3, [local("feature"), local("main")]) : row(i));
    let refs = refsOf(true);
    const view = await show(() => refs);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const y = 3 * ROW_HEIGHT + 10;
    move(20, y);
    // `main` is no longer pushed: its pill carries no mark now.
    refs = refsOf(false);
    view.rerender(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refs={() => refs} refsWidth={360} />);
    move(90, y);
    await wait(500);
    expect(card()).toBeNull();
    // Pushed again, with the pointer resting on `main`: moving on it shows its card.
    refs = refsOf(true);
    view.rerender(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refs={() => refs} refsWidth={360} />);
    move(100, y);
    await wait(120);
    expect(card()).not.toBeNull();
  });

  test("a cut local pill's card shows it whole, the local mark first, and no line of where", async () => {
    rowsAt = (i) => (i === 3 ? row(3, [local("2026-12-21-perseus-look")]) : row(i));
    await show(() => refsOf(true), 100);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    move(20, 3 * ROW_HEIGHT + 10);
    await wait(120);
    const pill = card()!.querySelector<HTMLElement>("[data-label-index]")!;
    expect(pill.textContent).toBe("2026-12-21-perseus-look");
    expect(pill.firstElementChild!.querySelector("svg path")!.getAttribute("d")).toBe(LOCAL_GLYPH);
    expect(card()!.querySelectorAll("[data-where]")).toHaveLength(0);
  });

  test("a row whose only branch is not pushed, with nothing cut, shows none", async () => {
    await show(() => refsOf(true));
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    move(20, 5 * ROW_HEIGHT + 10);
    await wait(500);
    expect(card()).toBeNull();
  });
});

test("the selected row's spoken description says which remotes its pushed branch is on", async () => {
  const live = () => document.getElementById(screen.getByLabelText("Commit graph").getAttribute("aria-describedby")!)!.textContent;
  const view = await show(() => refsOf(true));
  view.rerender(<GraphCanvas repoId={3} selectedOid={row(3).oid} onSelect={() => {}} refs={() => refsOf(true)} refsWidth={360} />);
  await frame();
  expect(live()).toBe("summary 3; main, on this computer and origin");
  view.rerender(<GraphCanvas repoId={3} selectedOid={row(5).oid} onSelect={() => {}} refs={() => refsOf(true)} refsWidth={360} />);
  await frame();
  expect(live()).toBe("summary 5");
});

test("a push while the row stays selected is said again", async () => {
  const live = () => document.getElementById(screen.getByLabelText("Commit graph").getAttribute("aria-describedby")!)!.textContent;
  let refs = refsOf(false);
  const view = await show(() => refs);
  view.rerender(<GraphCanvas repoId={3} selectedOid={row(3).oid} onSelect={() => {}} refs={() => refs} refsWidth={360} />);
  await frame();
  expect(live()).toBe("summary 3");
  refs = refsOf(true);
  view.rerender(<GraphCanvas repoId={3} selectedOid={row(3).oid} onSelect={() => {}} refs={() => refs} refsWidth={360} />);
  await frame();
  expect(live()).toBe("summary 3; main, on this computer and origin");
});

describe("two remotes on the same server, one behind: drawing, hit test, hidden count, card and spoken text agree", () => {
  const A = "a".repeat(40);
  const remoteLabel = (name: string): RefLabel => ({ name, kind: "Remote" });
  /** `main` is on `fork/main`'s commit; `origin/main`, its upstream, is behind. Both on GitHub. */
  const refs = (): Refs_Serialize => ({
    ...refsOf(true),
    remotes: [
      { name: "fork/main", oid: A },
      { name: "origin/main", oid: "b".repeat(40) },
    ],
    remote_names: ["fork", "origin"],
    remote_addresses: [
      { name: "fork", address: "git@github.com:f/app.git", separate_push: false, holds_secret: false },
      { name: "origin", address: "git@github.com:o/app.git", separate_push: false, holds_secret: false },
    ],
  });
  const scroller = () => screen.getByLabelText("Commit graph");
  const card = () => document.querySelector<HTMLElement>("[data-hover-card]");
  const move = (x: number, y: number) => fireEvent.pointerMove(scroller(), { clientX: x, clientY: y, buttons: 0, pointerId: 1 });
  const wait = (ms: number) => act(() => vi.advanceTimersByTime(ms));
  /** `main` is its local mark and gap, 28 px of text, 8 of padding, then the gap and GitHub's mark. */
  const MAIN_END = 8 + 14 + 28 + 8 + 14;

  beforeEach(() => {
    rowsAt = (i) => (i === 3 ? row(3, [local("main"), remoteLabel("fork/main")]) : i === 4 ? row(4, [remoteLabel("origin/main")]) : row(i));
  });

  test("one pill on `main`'s row with one icon; `origin/main` on its own row starts with its icon", async () => {
    await show(refs);
    // `main`'s local mark and GitHub's (row 3), then `origin/main`'s own icon (row 4): GitHub's.
    expect(marks).toEqual([LOCAL, "M12 .2", "M12 .2"]);
  });

  test("the folded pill is `main` for a double-click and a menu; where `fork/main` would be there is nothing", async () => {
    const onSwitch = vi.fn();
    const onRefMenu = vi.fn();
    render(<GraphCanvas repoId={3} selectedOid={null} onSelect={() => {}} refs={refs} refsWidth={360} onSwitch={onSwitch} onRefMenu={onRefMenu} />);
    await frame();
    await frame();
    await frame();
    const y = 3 * ROW_HEIGHT + 10;
    fireEvent.doubleClick(scroller(), { clientX: MAIN_END - 1, clientY: y });
    expect(onSwitch).toHaveBeenLastCalledWith({ kind: "Local", name: "main", oid: row(3).oid, isHead: false });
    fireEvent.contextMenu(scroller(), { clientX: MAIN_END - 1, clientY: y });
    expect(onRefMenu.mock.calls[0][0]).toEqual({ kind: "Local", name: "main", oid: row(3).oid, isHead: false });
    fireEvent.doubleClick(scroller(), { clientX: MAIN_END + 6, clientY: y });
    expect(onSwitch).toHaveBeenCalledTimes(1);
    // `origin/main`'s pill, icon first, takes a double-click from its left edge.
    fireEvent.doubleClick(scroller(), { clientX: 9, clientY: 4 * ROW_HEIGHT + 10 });
    expect(onSwitch).toHaveBeenLastCalledWith({ kind: "Remote", name: "origin/main", oid: row(4).oid });
  });

  test("the card lists `main` alone, with the local mark and one server icon, and two lines: On this computer, On fork (github.com)", async () => {
    await show(refs);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    move(20, 3 * ROW_HEIGHT + 10);
    await wait(120);
    const pills = [...card()!.querySelectorAll<HTMLElement>("[data-label-index]")];
    expect(pills.map((p) => p.textContent)).toEqual(["main"]);
    expect([...pills[0].querySelectorAll("svg")].map((s) => s.getAttribute("viewBox"))).toEqual(["0 0 16 16", "0 0 24 24"]);
    expect([...card()!.querySelectorAll("[data-where]")].map((l) => l.textContent)).toEqual(["On this computer", "On fork (github.com)"]);
    // Nothing hidden on `origin/main`'s row, and its pill carries no marks: no card.
    move(20, 4 * ROW_HEIGHT + 10);
    await wait(500);
    expect(card()).toBeNull();
  });

  test("a cut remote pill's card shows it whole, its server's icon first", async () => {
    // `origin/main` is 77 px of text, 8 of padding and its icon's 14: more than the 92 px the column gives.
    await show(refs, 100);
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    move(20, 4 * ROW_HEIGHT + 10);
    await wait(120);
    const pill = card()!.querySelector<HTMLElement>("[data-label-index]")!;
    expect(pill.textContent).toBe("origin/main");
    expect(pill.firstElementChild!.querySelector("svg")!.getAttribute("viewBox")).toBe("0 0 24 24");
    expect(card()!.querySelectorAll("[data-where]")).toHaveLength(0);
  });

  test("the spoken description says `main, on this computer and fork`, and nothing of the remote rows", async () => {
    const live = () => document.getElementById(screen.getByLabelText("Commit graph").getAttribute("aria-describedby")!)!.textContent;
    const view = await show(refs);
    view.rerender(<GraphCanvas repoId={3} selectedOid={row(3).oid} onSelect={() => {}} refs={refs} refsWidth={360} />);
    await frame();
    expect(live()).toBe("summary 3; main, on this computer and fork");
    view.rerender(<GraphCanvas repoId={3} selectedOid={row(4).oid} onSelect={() => {}} refs={refs} refsWidth={360} />);
    await frame();
    expect(live()).toBe("summary 4");
  });
});
