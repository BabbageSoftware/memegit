/**
 * Tests of a file's history (`FileHistory.tsx`) against stand-in core commands: its rows
 * and the rename row, the first commit chosen and its diff read, choosing another row,
 * the next page asked for near the list's end (and only then), Show in graph, Escape, and
 * the page request cancelled when the view closes.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import type { FileDiff_Serialize, HistoryCommit_Serialize, HistoryPage_Serialize } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({ fileHistory: vi.fn(), diffCommitFile: vi.fn(), readCancel: vi.fn(() => Promise.resolve()) }));
vi.mock("../../ipc/bindings", () => ({ commands }));
vi.mock("../diff/DiffEditor", () => ({
  default: ({ text }: { text: string }) => <pre data-testid="diff-editor">{text}</pre>,
}));
vi.mock("../conflicts/ConflictWorkbench", () => ({ ConflictWorkbench: () => null }));

import { loadEditor } from "../diff/editorChunk";
import { FileHistory, HISTORY_ROW_HEIGHT } from "./FileHistory";

const START = "f".repeat(40);
/** Commit `n`'s id: its number in hexadecimal, 40 digits. */
const oid = (n: number) => n.toString(16).padStart(40, "0");

/** Commits `from` to `to - 1`; commit 3 renamed the file from `old name.txt`, older ones have that path. */
function commits(from: number, to: number): HistoryCommit_Serialize[] {
  return Array.from({ length: to - from }, (_, k) => {
    const n = from + k;
    return {
      oid: oid(n),
      author: n === 1 ? "Eve\u202eliM" : "Ana Author",
      email: "ana@example.com",
      time: 1_700_000_000 - n * 60,
      summary: `Change ${n}`,
      path: n > 3 ? "old name.txt" : "src/new name.txt",
      renamed_from: n === 3 ? "old name.txt" : null,
      change: n === 3 ? "Renamed" : "Modified",
    };
  });
}

/** A page of commits `from` to `to - 1`. */
const page = (from: number, to: number, more: boolean): HistoryPage_Serialize => ({ start: START, commits: commits(from, to), more, capped: false });

/** A diff of one added line. */
const diff = (path: string): FileDiff_Serialize => ({
  path,
  old_path: null,
  kind: "Modified",
  body: { Text: [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 1, lines: [{ kind: "Add", old_no: null, new_no: 1, text: `in ${path}`, no_newline: false }] }] },
  truncated: false,
  crlf: false,
  stamp: "s",
});

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

// The list's scroll box: tall content, a short view, scrolled where the test puts it.
let scrolled = 0;
beforeAll(async () => {
  await loadEditor();
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(function (this: HTMLElement) {
    return this.hasAttribute("data-file-scroller") ? (this.querySelector("ul")?.offsetHeight || Number.parseInt(this.querySelector("ul")?.style.height ?? "0")) : 0;
  });
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(function (this: HTMLElement) {
    return this.hasAttribute("data-file-scroller") ? 400 : 0;
  });
  vi.spyOn(HTMLElement.prototype, "scrollTop", "get").mockImplementation(function (this: HTMLElement) {
    return this.hasAttribute("data-file-scroller") ? scrolled : 0;
  });
});
beforeEach(() => {
  scrolled = 0;
  commands.fileHistory.mockReset();
  commands.diffCommitFile.mockReset().mockImplementation((_id: number, _oid: string, path: string) => Promise.resolve(diff(path)));
  commands.readCancel.mockClear();
});
afterEach(cleanup);

test("rows show subject, short id, author and the rename; the first commit's diff is shown", async () => {
  commands.fileHistory.mockResolvedValueOnce(page(0, 200, true));
  render(<FileHistory repoId={1} path="src/new name.txt" from={null} onClose={() => {}} onShowInGraph={() => {}} onError={() => {}} />);
  await settle();
  expect(commands.fileHistory).toHaveBeenCalledWith(1, "src/new name.txt", null, 0, expect.any(Number));
  const list = screen.getByRole("list", { name: "Commits that changed the file" });
  expect(list.style.height).toBe(`${200 * HISTORY_ROW_HEIGHT}px`);
  // Windowed: far fewer rows in the document than commits.
  expect(within(list).getAllByRole("button").length).toBeLessThan(60);
  const first = within(list).getAllByRole("button")[0];
  expect(first.textContent).toContain("Change 0");
  expect(first.textContent).toContain(oid(0).slice(0, 7));
  expect(first.getAttribute("aria-current")).toBe("true");
  // A name from the repository through `oneLine`.
  expect(within(list).getAllByRole("button")[1].textContent).toContain("Eve[U+202E]liM");
  expect(within(list).getAllByRole("button")[3].textContent).toContain("renamed from old name.txt");
  expect(commands.diffCommitFile).toHaveBeenCalledWith(1, oid(0), "src/new name.txt");
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("in src/new name.txt");

  // An older row: its diff at the path the file had then.
  fireEvent.click(within(list).getAllByRole("button")[5]);
  await settle();
  expect(commands.diffCommitFile).toHaveBeenLastCalledWith(1, oid(5), "old name.txt");
  expect(screen.getByTestId("diff-editor").textContent).toBe("in old name.txt");
  // Not near the end: no second page.
  expect(commands.fileHistory).toHaveBeenCalledTimes(1);
});

test("the next page is asked for near the list's end, from the same start, and follows the first", async () => {
  commands.fileHistory.mockResolvedValueOnce(page(0, 200, true)).mockResolvedValueOnce(page(200, 250, false));
  const { container } = render(<FileHistory repoId={1} path="src/new name.txt" from={null} onClose={() => {}} onShowInGraph={() => {}} onError={() => {}} />);
  await settle();
  expect(commands.fileHistory).toHaveBeenCalledTimes(1);
  scrolled = 200 * HISTORY_ROW_HEIGHT - 400 - 5 * HISTORY_ROW_HEIGHT;
  fireEvent.scroll(container.querySelector("[data-file-scroller]")!);
  await settle();
  expect(commands.fileHistory).toHaveBeenCalledTimes(2);
  expect(commands.fileHistory).toHaveBeenLastCalledWith(1, "src/new name.txt", START, 200, expect.any(Number));
  expect(screen.getByRole("list", { name: "Commits that changed the file" }).style.height).toBe(`${250 * HISTORY_ROW_HEIGHT}px`);
  // The last page: nothing more is asked for.
  fireEvent.scroll(container.querySelector("[data-file-scroller]")!);
  await settle();
  expect(commands.fileHistory).toHaveBeenCalledTimes(2);
});

test("a double click or Show in graph selects the commit in the graph; Escape closes", async () => {
  commands.fileHistory.mockResolvedValueOnce(page(0, 5, false));
  const onShowInGraph = vi.fn();
  const onClose = vi.fn();
  render(<FileHistory repoId={1} path="src/new name.txt" from={oid(0)} onClose={onClose} onShowInGraph={onShowInGraph} onError={() => {}} />);
  await settle();
  expect(commands.fileHistory).toHaveBeenCalledWith(1, "src/new name.txt", oid(0), 0, expect.any(Number));
  const rows = within(screen.getByRole("list")).getAllByRole("button");
  fireEvent.doubleClick(rows[2]);
  expect(onShowInGraph).toHaveBeenLastCalledWith(oid(2));
  fireEvent.click(screen.getByRole("button", { name: "Show in graph" }));
  expect(onShowInGraph).toHaveBeenLastCalledWith(oid(0));
  fireEvent.keyDown(screen.getByRole("region", { name: "File history" }), { key: "Escape" });
  expect(onClose).toHaveBeenCalled();
});

test("a file no commit changed says so", async () => {
  commands.fileHistory.mockResolvedValueOnce({ start: START, commits: [], more: false, capped: false });
  render(<FileHistory repoId={1} path="never.txt" from={null} onClose={() => {}} onShowInGraph={() => {}} onError={() => {}} />);
  expect(await screen.findByText("No commit changed this file.")).toBeTruthy();
  expect(commands.diffCommitFile).not.toHaveBeenCalled();
});

test("closing the view cancels the page still being read, by its number", async () => {
  commands.fileHistory.mockReturnValueOnce(new Promise(() => {}));
  const { unmount } = render(<FileHistory repoId={1} path="a.txt" from={null} onClose={() => {}} onShowInGraph={() => {}} onError={() => {}} />);
  await settle();
  const ask = commands.fileHistory.mock.calls[0][4];
  unmount();
  expect(commands.readCancel).toHaveBeenCalledWith(1, "History", ask);
});

test("a history that may not be on this computer says so in the core's words", async () => {
  const message = "This repository is a partial clone, and the history of this file may not be on this computer.";
  commands.fileHistory.mockRejectedValueOnce({ kind: "GitFailed", message, detail: null });
  const onError = vi.fn();
  render(<FileHistory repoId={1} path="h.txt" from={null} onClose={() => {}} onShowInGraph={() => {}} onError={onError} />);
  expect(await screen.findByText(message)).toBeTruthy();
  expect(onError).toHaveBeenCalled();
});
