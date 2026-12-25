/**
 * Tests of the working row's words (`workingText.ts`) and of the row itself (`WorkingRow.tsx`):
 * its name and summary, choosing it, its keys, its height, ghosts and drops.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { ChangeKind, FileChange, Refs_Serialize, Status } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  status: vi.fn(),
  forecast: vi.fn(),
}));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    repoChanged: { listen: () => Promise.resolve(() => {}) },
    repoGone: { listen: () => Promise.resolve(() => {}) },
  },
}));

import { refreshStatus } from "../changes/statusStore";
import { setDropTarget, watchPress } from "../drag/drag";
import { showGhost } from "../ghost/ghostStore";
import { PreviewLine, WorkingRow } from "./WorkingRow";
import { workingName, workingParts, workingSummary } from "./workingText";

const f = (path: string, kind: ChangeKind): FileChange => ({ path, old_path: null, kind });
const st = (over: Partial<Status> = {}): Status => ({ staged: [], unstaged: [], conflicted: [], in_progress: null, ...over });
const files = (n: number, kind: ChangeKind, prefix: string = kind) => Array.from({ length: n }, (_, i) => f(`${prefix}${i}`, kind));

/** 3 staged, 5 tracked changes and 2 untracked entries (one of them a folder). */
const busy = st({
  staged: files(3, "Modified", "s"),
  unstaged: [...files(5, "Modified"), f("new.txt", "Untracked"), f("new-folder/", "Untracked")],
});

describe("workingParts", () => {
  test("null before the first status", () => {
    expect(workingParts(null)).toBeNull();
  });
  test("nothing to name for a clean tree", () => {
    expect(workingParts(st())).toEqual([]);
  });
  test("staged, changed and untracked, in that order; untracked entries are not changes", () => {
    expect(workingParts(busy)).toEqual(["3 staged", "5 changed", "2 untracked"]);
  });
  test("the operation in progress comes first, then the conflicts", () => {
    expect(workingParts(st({ conflicted: ["a", "b"], in_progress: "Rebase" }))).toEqual(["Rebase in progress", "2 conflicted"]);
  });
  test("each operation is named in words", () => {
    expect(workingParts(st({ in_progress: "Merge" }))).toEqual(["Merge in progress"]);
    expect(workingParts(st({ in_progress: "CherryPick" }))?.[0]).toBe("Cherry-pick in progress");
    expect(workingParts(st({ in_progress: "Revert" }))).toEqual(["Revert in progress"]);
  });
  test("one stays one", () => {
    expect(workingParts(st({ staged: [f("a", "Added")] }))).toEqual(["1 staged"]);
  });
});

test("workingSummary joins the parts with a middle dot", () => {
  expect(workingSummary(busy)).toBe("3 staged · 5 changed · 2 untracked");
  expect(workingSummary(st())).toBe("No changes");
  expect(workingSummary(null)).toBe("");
});

test("workingName joins the parts with commas", () => {
  expect(workingName(busy)).toBe("Working changes: 3 staged, 5 changed, 2 untracked");
  expect(workingName(st())).toBe("Working changes: no changes");
  expect(workingName(null)).toBe("Working changes");
});

describe("WorkingRow", () => {
  let answer: (s: Status) => void;
  beforeEach(() => {
    commands.status.mockReset();
    commands.status.mockImplementation(() => new Promise<Status>((resolve) => (answer = resolve)));
  });
  afterEach(cleanup);

  const props = () => ({ repoId: 4, selected: true, onChoose: vi.fn(), onDown: vi.fn() });

  test("is a button named by its status, pressed exactly while no commit is selected", async () => {
    const p = props();
    const { rerender } = render(<WorkingRow {...p} />);
    await act(async () => answer(busy));
    const row = screen.getByRole("button", { name: "Working changes: 3 staged, 5 changed, 2 untracked" });
    expect(row.getAttribute("aria-pressed")).toBe("true");
    expect(row.textContent).toContain("3 staged · 5 changed · 2 untracked");
    rerender(<WorkingRow {...p} selected={false} />);
    expect(row.getAttribute("aria-pressed")).toBe("false");
  });

  test("a click chooses it; Down goes down and no other key does anything", async () => {
    const p = props();
    render(<WorkingRow {...p} selected={false} />);
    const row = screen.getByRole("button", { name: "Working changes" });
    fireEvent.click(row);
    expect(p.onChoose).toHaveBeenCalledTimes(1);
    for (const key of ["ArrowUp", "ArrowLeft", "ArrowRight", "Home", "End", "PageDown", "a"]) fireEvent.keyDown(row, { key });
    expect(p.onDown).not.toHaveBeenCalled();
    expect(p.onChoose).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(row, { key: "ArrowDown" });
    expect(p.onDown).toHaveBeenCalledTimes(1);
    expect(p.onChoose).toHaveBeenCalledTimes(1);
  });

  test("a click gives it the focus, so Down after a click goes down", async () => {
    const p = props();
    render(<WorkingRow {...p} selected={false} />);
    const row = screen.getByRole("button", { name: "Working changes" });
    fireEvent.click(row);
    expect(document.activeElement).toBe(row);
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    expect(p.onDown).toHaveBeenCalledTimes(1);
  });

  test("is 28 px tall before the first status and after it", async () => {
    render(<WorkingRow {...props()} />);
    const row = screen.getByRole("button", { name: "Working changes" });
    expect(row.style.height).toBe("28px");
    expect(row.textContent).not.toContain("No changes");
    await act(async () => answer(st()));
    expect(row.style.height).toBe("28px");
    expect(row.getAttribute("aria-label")).toBe("Working changes: no changes");
    expect(row.textContent).toContain("No changes");
  });

  test("its ring, 9 px across, stands on lane 0, after the branch column", () => {
    render(<WorkingRow {...props()} />);
    const row = screen.getByRole("button", { name: "Working changes" });
    const ring = row.querySelector<HTMLElement>('span[aria-hidden="true"]')!;
    expect(ring.style.width).toBe("9px");
    expect(ring.style.height).toBe("9px");
    // Its centre is at the branch column's width + 15 px: lane 0's dots.
    expect(ring.style.left).toContain("var(--mg-refs-col");
    expect(ring.style.left).toContain("10.5px");
    // Its text starts 12 px right of the ring.
    expect(row.style.paddingLeft).toContain("var(--mg-refs-col");
    expect(row.style.paddingLeft).toContain("31.5px");
  });

  test("follows a status change delivered through the store", async () => {
    render(<WorkingRow {...props()} />);
    await act(async () => answer(st()));
    const row = screen.getByRole("button", { name: "Working changes: no changes" });
    refreshStatus(4);
    await act(async () => answer(st({ staged: [f("a", "Added")], in_progress: "Merge", conflicted: ["b"] })));
    expect(row.getAttribute("aria-label")).toBe("Working changes: Merge in progress, 1 conflicted, 1 staged");
    expect(row.textContent).toContain("Merge in progress · 1 conflicted · 1 staged");
  });

  test("draws a keyboard focus ring as the scope chips do", () => {
    render(<WorkingRow {...props()} />);
    const classes = screen.getByRole("button", { name: "Working changes" }).className.split(/\s+/);
    expect(classes).toContain("focus-visible:outline-solid");
    expect(classes).not.toContain("outline-none");
  });
});

describe("WorkingRow with a ghost", () => {
  let answer: (s: Status) => void;
  beforeEach(() => {
    commands.status.mockReset();
    commands.status.mockImplementation(() => new Promise<Status>((resolve) => (answer = resolve)));
    commands.forecast.mockReset();
  });
  afterEach(() => {
    act(() => showGhost(4, null));
    cleanup();
  });

  const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));
  const live = () => document.querySelector("[aria-live=polite]");

  test("says the ghost's sentence in place of the summary, and again in a polite live region", async () => {
    render(<WorkingRow repoId={4} selected={false} onChoose={vi.fn()} onDown={vi.fn()} />);
    await act(async () => answer(busy));
    const row = screen.getByRole("button", { name: "Working changes: 3 staged, 5 changed, 2 untracked" });
    commands.forecast.mockResolvedValue({ Adds: { parents: ["a".repeat(40), "b".repeat(40)], joins: 2 } });
    showGhost(4, { kind: "Merge", rev: "refs/heads/feature", name: "feature", branch: "main" });
    await settle();
    const sentence = "Merge: a new merge commit would join feature into main, bringing in 2 commits.";
    expect(row.textContent).toContain(sentence);
    expect(row.textContent).not.toContain("3 staged");
    expect(live()?.textContent).toBe(sentence);
    expect(row.getAttribute("data-ghost")).toBe("adds");

    commands.forecast.mockResolvedValue({ Moves: { to: "a".repeat(40), leaves: 0, joins: 3 } });
    showGhost(4, { kind: "Merge", rev: "refs/heads/feature", name: "feature", branch: "main" });
    await settle();
    expect(row.getAttribute("data-ghost")).toBe("moves");

    act(() => showGhost(4, null));
    expect(row.textContent).toContain("3 staged · 5 changed · 2 untracked");
    expect(row.hasAttribute("data-ghost")).toBe(false);
    expect(live()?.textContent).toBe("");
  });

  test("the live region keeps its place, the same element, as the row shows and hides", async () => {
    const props = { repoId: 4, selected: false, onChoose: vi.fn(), onDown: vi.fn() };
    const { rerender } = render(<WorkingRow {...props} shown={true} />);
    await act(async () => answer(busy));
    const region = live();
    expect(region).not.toBeNull();
    rerender(<WorkingRow {...props} shown={false} />);
    expect(screen.queryByRole("button")).toBeNull();
    expect(live()).toBe(region);
    rerender(<WorkingRow {...props} shown={true} />);
    expect(screen.getByRole("button")).toBeTruthy();
    expect(live()).toBe(region);
  });

  test("not shown, only its live region is in the document, saying the sentence; the heading line's PreviewLine shows it", async () => {
    render(
      <>
        <WorkingRow repoId={4} selected={false} shown={false} onChoose={vi.fn()} onDown={vi.fn()} />
        <PreviewLine repoId={4} />
      </>,
    );
    await act(async () => answer(busy));
    expect(screen.queryByRole("button")).toBeNull();
    expect(document.querySelector("[data-preview]")).toBeNull();
    expect(live()?.textContent).toBe("");
    commands.forecast.mockResolvedValue({ Adds: { parents: ["a".repeat(40), "b".repeat(40)], joins: 2 } });
    showGhost(4, { kind: "Merge", rev: "refs/heads/feature", name: "feature", branch: "main" });
    await settle();
    const sentence = "Merge: a new merge commit would join feature into main, bringing in 2 commits.";
    expect(live()?.textContent).toBe(sentence);
    const line = document.querySelector<HTMLElement>("[data-preview]")!;
    expect(line.textContent).toBe(sentence);
    expect(line.getAttribute("aria-hidden")).toBe("true");
    expect(line.className).toContain("text-accent");
    expect(line.className).toContain("truncate");
    expect(screen.queryByRole("button")).toBeNull();
    act(() => showGhost(4, null));
    expect(document.querySelector("[data-preview]")).toBeNull();
    expect(live()?.textContent).toBe("");
  });
});

describe("WorkingRow as a drop target", () => {
  const oid = (c: string) => c.repeat(40);
  const refsOf = (head: Refs_Serialize["head"]): Refs_Serialize => ({ head, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, unborn_upstream: null, worktrees: [] });
  let stopTarget: () => void;
  let from: HTMLElement;

  beforeEach(() => {
    commands.status.mockReset();
    commands.status.mockResolvedValue(st());
    commands.forecast.mockReset();
    commands.forecast.mockResolvedValue("Unknown");
    vi.spyOn(Element.prototype, "setPointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "releasePointerCapture").mockImplementation(() => {});
    vi.spyOn(Element.prototype, "hasPointerCapture").mockReturnValue(true);
    // What is dragged is pressed here: the branch `feature`.
    from = document.createElement("div");
    from.addEventListener("pointerdown", (e) =>
      watchPress(4, e, from, () => ({ kind: "Ref", target: { kind: "Local", name: "feature", oid: oid("b"), isHead: false } })),
    );
    document.body.append(from);
  });
  afterEach(() => {
    fireEvent.blur(window);
    fireEvent.pointerDown(document.body);
    stopTarget();
    from.remove();
    cleanup();
    vi.restoreAllMocks();
  });

  async function show(head: Refs_Serialize["head"]) {
    render(<WorkingRow repoId={4} selected={false} onChoose={vi.fn()} onDown={vi.fn()} />);
    const row = await screen.findByRole("button", { name: "Working changes: no changes" });
    row.getBoundingClientRect = () => new DOMRect(0, 0, 800, 24);
    const bench = { repoId: 4, refs: () => refsOf(head), watch: () => ({ signal: new AbortController().signal, stop() {} }), openDialog() {} };
    stopTarget = setDropTarget(4, { bench, row: () => row, drop: vi.fn() });
    return row;
  }
  const move = async (y: number) => {
    fireEvent.pointerMove(from, { clientX: 40, clientY: y, pointerId: 1, buttons: 1 });
    await act(async () => new Promise((r) => setTimeout(r, 0)));
  };

  test("carries data-drop: ready while a drag is live elsewhere, over while it is on the row", async () => {
    const row = await show({ Branch: "main" });
    expect(row.hasAttribute("data-drop")).toBe(false);
    fireEvent.pointerDown(from, { button: 0, clientX: 40, clientY: 300, pointerId: 1 });
    await move(320);
    expect(row.getAttribute("data-drop")).toBe("ready");
    expect(row.textContent).toContain("Drop feature here to choose what to do with main");
    await move(10);
    expect(row.getAttribute("data-drop")).toBe("over");
    await move(320);
    expect(row.getAttribute("data-drop")).toBe("ready");
    fireEvent.pointerUp(from, { clientX: 40, clientY: 320, pointerId: 1 });
    await act(async () => {});
    expect(row.hasAttribute("data-drop")).toBe(false);
    expect(row.textContent).toContain("No changes");
  });

  test("with nothing to offer for the pair, the row neither marks itself nor changes its text", async () => {
    const row = await show({ Unborn: "main" });
    fireEvent.pointerDown(from, { button: 0, clientX: 40, clientY: 300, pointerId: 1 });
    await move(320);
    expect(row.hasAttribute("data-drop")).toBe(false);
    expect(row.textContent).toBe("Working changesNo changes");
    await move(10);
    expect(row.hasAttribute("data-drop")).toBe(false);
    expect(row.textContent).toBe("Working changesNo changes");
    expect(commands.forecast).not.toHaveBeenCalled();
  });
});
