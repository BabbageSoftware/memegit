/**
 * Tests of blame in the diff view (`DiffView.tsx`, `DiffEditor.tsx`, `blameGutter.ts`) with
 * the real editor and stand-in core commands: the Blame switch, the gutter's blocks, the
 * hover card's text through `oneLine`, the chosen block's bar, turning blame off, and the
 * gutter drawing only the lines in view of a 20,000-line file.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import type { Blame, BlameAnswer, FileDiff_Serialize } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({ blameFile: vi.fn(), readCancel: vi.fn(() => Promise.resolve()) }));
vi.mock("../../ipc/bindings", () => ({ commands }));
// The editor's chunk holds the conflict editor's workbench too; it plays no part here.
vi.mock("../conflicts/ConflictWorkbench", () => ({ ConflictWorkbench: () => null }));

import { DiffBar } from "./DiffBar";
import DiffEditor from "./DiffEditor";
import { DiffView } from "./DiffView";
import { layoutBlame } from "./blameLayout";
import { setBlameOn } from "./blameStore";
import { loadEditor } from "./editorChunk";
import type { LineMeta } from "./toDocument";

const A = "a".repeat(40);
const B = "b".repeat(40);

beforeAll(() => loadEditor());
beforeEach(() => {
  commands.blameFile.mockReset();
  commands.readCancel.mockClear();
});
afterEach(() => {
  cleanup();
  act(() => setBlameOn(1, false));
});

/** A diff of `lines` context lines of a file, numbered from 1. */
function diffOf(lines: number, path = "src/a.ts"): FileDiff_Serialize {
  return {
    path,
    old_path: null,
    kind: "Modified",
    body: {
      Text: [
        {
          old_start: 1,
          old_lines: lines,
          new_start: 1,
          new_lines: lines,
          lines: Array.from({ length: lines }, (_, i) => ({ kind: "Context" as const, old_no: i + 1, new_no: i + 1, text: `line ${i + 1}`, no_newline: false })),
        },
      ],
    },
    truncated: false,
    crlf: false,
    stamp: "s",
  };
}

/** Lines 1–2 by A (a subject with a line break and a right-to-left override), 3 by B, 4 not committed. */
const blame: Blame = {
  lines: 4,
  commits: [
    { oid: A, author: "Ana Author", email: "ana@example.com", time: 1_700_000_000, summary: "Fix\nthe \u202eparser", uncommitted: false },
    { oid: B, author: "Bo", email: "bo@example.com", time: 1_700_000_000, summary: "Add", uncommitted: false },
    { oid: "0".repeat(40), author: "", email: "", time: 1_700_000_000, summary: "", uncommitted: true },
  ],
  blocks: [
    { start: 1, lines: 2, commit: 0 },
    { start: 3, lines: 1, commit: 1 },
    { start: 4, lines: 1, commit: 2 },
  ],
};

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

/** The blame gutter's entries, as drawn. */
const entries = () => [...document.querySelectorAll(".mg-blame .cm-gutterElement")].filter((e) => e.className.includes("mg-blame-"));

test("blame off shows no gutter and asks nothing; on, the text shows first and the gutter fills in", async () => {
  let answer!: (a: BlameAnswer) => void;
  commands.blameFile.mockReturnValue(new Promise((r) => (answer = r)));
  const onShowCommit = vi.fn();
  const onFileHistory = vi.fn();
  render(
    <>
      <DiffBar path="src/a.ts" onClose={() => {}} blameRepo={1} blameRefused={null} />
      <DiffView diff={diffOf(4)} blame={{ repoId: 1, of: { Commit: A }, onShowCommit, onFileHistory }} />
    </>,
  );
  await screen.findByRole("textbox");
  expect(document.querySelector(".mg-blame")).toBeNull();
  expect(commands.blameFile).not.toHaveBeenCalled();

  const toggle = screen.getByRole("button", { name: "Blame" });
  expect(toggle.getAttribute("aria-pressed")).toBe("false");
  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-pressed")).toBe("true");
  expect(commands.blameFile).toHaveBeenCalledWith(1, "src/a.ts", { Commit: A }, expect.any(Number));
  // The text is there while blame is read; no gutter yet.
  expect(document.querySelectorAll(".cm-line")).toHaveLength(4);
  expect(document.querySelector(".mg-blame")).toBeNull();

  await act(async () => answer({ Blamed: blame }));
  const drawn = entries();
  expect(drawn).toHaveLength(4);
  expect(drawn[0].textContent).toMatch(/^aaaaaaa Ana A\. \d{4}-\d{2}-\d{2}$/);
  expect(drawn[1].textContent).toBe("");
  expect(drawn[2].textContent).toMatch(/^bbbbbbb Bo /);
  expect(drawn[3].textContent).toBe("Not committed yet");
  // Every other block shaded.
  expect(drawn.map((e) => (e.className.includes("mg-blame-b") ? "b" : "a"))).toEqual(["a", "a", "b", "a"]);

  // The hover card: the subject, name, e-mail and id, through `oneLine`.
  const gutter = document.querySelector(".mg-blame")!;
  fireEvent.mouseMove(entries()[0]);
  const card = await screen.findByRole("tooltip");
  expect(card.textContent).toContain("Fix[U+000A]the [U+202E]parser");
  expect(card.textContent).toContain("Ana Author <ana@example.com>");
  expect(card.textContent).toContain(A);
  fireEvent.mouseLeave(gutter);
  expect(screen.queryByRole("tooltip")).toBeNull();

  // A click chooses the block: its bar offers Show commit and File history.
  fireEvent.click(entries()[1]);
  const bar = screen.getByRole("toolbar", { name: "Chosen lines" });
  expect(bar.textContent).toContain("aaaaaaa");
  expect(bar.textContent).toContain("Fix[U+000A]the [U+202E]parser");
  expect(entries()[0].className).toContain("mg-blame-on");
  fireEvent.click(screen.getByRole("button", { name: "Show commit" }));
  expect(onShowCommit).toHaveBeenCalledWith(A);
  fireEvent.click(screen.getByRole("button", { name: "File history" }));
  expect(onFileHistory).toHaveBeenCalledWith("src/a.ts", A);

  // Off: the view is as it was, with the same text.
  fireEvent.click(toggle);
  expect(document.querySelector(".mg-blame")).toBeNull();
  expect(screen.queryByRole("toolbar")).toBeNull();
  expect(document.querySelectorAll(".cm-line")).toHaveLength(4);
});

test("turning blame off while it is read cancels that read by its number", async () => {
  commands.blameFile.mockReturnValue(new Promise(() => {}));
  act(() => setBlameOn(1, true));
  render(<DiffView diff={diffOf(3)} blame={{ repoId: 1, of: { Worktree: "Unstaged" } }} />);
  await screen.findByRole("textbox");
  await settle();
  const ask = commands.blameFile.mock.calls[0][3];
  act(() => setBlameOn(1, false));
  expect(commands.readCancel).toHaveBeenCalledWith(1, "Blame", ask);
});

test("a refused file says why and draws no gutter", async () => {
  commands.blameFile.mockResolvedValue({ Refused: "Binary" });
  act(() => setBlameOn(1, true));
  render(<DiffView diff={diffOf(2)} blame={{ repoId: 1, of: { Worktree: "Staged" } }} />);
  expect(await screen.findByText("Blame is not shown: the file is binary.")).toBeTruthy();
  expect(document.querySelector(".mg-blame")).toBeNull();
});

test("a deleted file is not blamed: the switch says why", () => {
  render(<DiffBar path="gone.txt" onClose={() => {}} blameRepo={1} blameRefused="The file is deleted here: no lines to blame" />);
  const toggle = screen.getByRole("button", { name: "Blame" }) as HTMLButtonElement;
  expect(toggle.disabled).toBe(true);
  expect(toggle.title).toContain("deleted");
});

test("the bar's context menu offers the file's history", () => {
  const onFileHistory = vi.fn();
  render(<DiffBar path="src/a.ts" onClose={() => {}} onFileHistory={onFileHistory} />);
  fireEvent.contextMenu(screen.getByText("src/a.ts"), { clientX: 10, clientY: 10 });
  fireEvent.click(screen.getByRole("menuitem", { name: "File history" }));
  expect(onFileHistory).toHaveBeenCalled();
});

test("the gutter of a 20,000-line file draws only the lines in view", async () => {
  const n = 20_000;
  const lineMeta: LineMeta[] = Array.from({ length: n }, (_, i) => ({ kind: "Context", oldNo: i + 1, newNo: i + 1, hunkStart: false, noNewline: false, hunk: 0, line: i }));
  const commits = Array.from({ length: 500 }, (_, i) => ({ oid: i.toString(16).padStart(40, "0"), author: `Author ${i}`, email: "", time: 1_700_000_000, summary: `s${i}`, uncommitted: false }));
  const big: Blame = { lines: n, commits, blocks: Array.from({ length: n / 2 }, (_, i) => ({ start: i * 2 + 1, lines: 2, commit: i % 500 })) };
  const layout = layoutBlame(big, lineMeta);
  const text = lineMeta.map((_, i) => `line ${i + 1}`).join("\n");
  render(
    <div style={{ height: 600 }}>
      <DiffEditor text={text} lineMeta={lineMeta} blame={{ layout, selected: null, onHover: () => {}, onPick: () => {} }} />
    </div>,
  );
  expect(document.querySelector(".mg-blame")).not.toBeNull();
  const drawn = entries().length;
  expect(drawn).toBeGreaterThan(0);
  expect(drawn).toBeLessThan(200);
  expect(document.querySelectorAll(".cm-line").length).toBeLessThan(200);
});

test("each new refusal says why in its own words", async () => {
  const words: [BlameAnswer, string][] = [
    [{ Refused: "Filtered" }, "Blame is not shown for files that pass through a filter, such as Git LFS files."],
    [{ Refused: "PartialClone" }, "Blame is not shown: this repository is a partial clone, and the history of this file may not be on this computer."],
    [{ Refused: "TooMuchOutput" }, "Blame is not shown: Git's answer for this file is larger than GitPerseus reads."],
  ];
  act(() => setBlameOn(1, true));
  for (const [answer, sentence] of words) {
    commands.blameFile.mockResolvedValueOnce(answer);
    const { unmount } = render(<DiffView diff={diffOf(2)} blame={{ repoId: 1, of: { Worktree: "Unstaged" } }} />);
    expect(await screen.findByText(sentence)).toBeTruthy();
    unmount();
  }
});

test("a working-tree blame is read again when HEAD moves; a commit's is not", async () => {
  commands.blameFile.mockResolvedValue({ Blamed: blame });
  act(() => setBlameOn(1, true));
  const { rerender } = render(<DiffView diff={diffOf(4)} blame={{ repoId: 1, of: { Worktree: "Unstaged" }, head: A }} />);
  await screen.findByRole("textbox");
  await settle();
  expect(commands.blameFile).toHaveBeenCalledTimes(1);
  rerender(<DiffView diff={diffOf(4)} blame={{ repoId: 1, of: { Worktree: "Unstaged" }, head: B }} />);
  await settle();
  expect(commands.blameFile).toHaveBeenCalledTimes(2);
  rerender(<DiffView diff={diffOf(4)} blame={{ repoId: 1, of: { Commit: A }, head: A }} />);
  await settle();
  expect(commands.blameFile).toHaveBeenCalledTimes(3);
  rerender(<DiffView diff={diffOf(4)} blame={{ repoId: 1, of: { Commit: A }, head: B }} />);
  await settle();
  expect(commands.blameFile).toHaveBeenCalledTimes(3);
});

test("Alt+B chooses the block at the cursor", async () => {
  commands.blameFile.mockResolvedValue({ Blamed: blame });
  act(() => setBlameOn(1, true));
  render(<DiffView diff={diffOf(4)} blame={{ repoId: 1, of: { Commit: A }, onShowCommit: () => {} }} />);
  const text = await screen.findByRole("textbox");
  await settle();
  expect(entries()).toHaveLength(4);
  // The cursor starts on line 1: commit A's block.
  fireEvent.keyDown(text, { key: "b", code: "KeyB", keyCode: 66, altKey: true });
  const bar = screen.getByRole("toolbar", { name: "Chosen lines" });
  expect(bar.textContent).toContain("aaaaaaa");
  expect(within(bar).getByRole("button", { name: "Show commit" })).toBeTruthy();
});

test("the hover card stays inside the window", async () => {
  commands.blameFile.mockResolvedValue({ Blamed: blame });
  act(() => setBlameOn(1, true));
  render(<DiffView diff={diffOf(4)} blame={{ repoId: 1, of: { Commit: A } }} />);
  await screen.findByRole("textbox");
  await settle();
  const [w, h] = [window.innerWidth, window.innerHeight];
  const rect = (x: number, y: number, width: number, height: number) => ({ x, y, left: x, top: y, right: x + width, bottom: y + height, width, height, toJSON: () => ({}) });
  const real = HTMLElement.prototype.getBoundingClientRect;
  // The card, and the gutter entry near the window's bottom right corner; everything else as it is.
  const spy = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    if (this.getAttribute("role") === "tooltip") return rect(0, 0, 300, 100);
    if (this.classList.contains("cm-gutterElement")) return rect(w - 20, h - 10, 20, 10);
    return real.call(this);
  });
  try {
    fireEvent.mouseMove(entries()[0]);
    const card = await screen.findByRole("tooltip");
    expect(card.style.left).toBe(`${w - 300 - 8}px`);
    expect(card.style.top).toBe(`${h - 100 - 8}px`);
  } finally {
    spy.mockRestore();
  }
});
