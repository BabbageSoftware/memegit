/**
 * Tests of the selected commit's details (`CommitDetails.tsx`) against stand-in core
 * commands: files and diffs, answers for an older selection dropped, failures, the diff's
 * host and bar, Escape, many files, and the header's text.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { resetViews } from "../layout/viewState";
import type { CommitDetails_Serialize, FileDiff_Serialize } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  commitDetails: vi.fn(), diffCommitFile: vi.fn(), oplogList: vi.fn(() => Promise.resolve([])),
}));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: { stepsChanged: { listen: () => Promise.resolve(() => {}) }, opLogAdded: { listen: () => Promise.resolve(() => {}) } },
}));
vi.mock("../diff/DiffEditor", () => ({
  default: ({ text }: { text: string }) => <pre data-testid="diff-editor">{text}</pre>,
}));

import { useState } from "react";
import { BottomPanel } from "../layout/BottomPanel";
import { resetBottomPanel } from "../layout/panelState";
import { CommitDetails } from "./CommitDetails";
import { loadEditor } from "../diff/editorChunk";

const A = "a".repeat(40);
const B = "b".repeat(40);

function details(oid: string, message: string, paths: string[]): CommitDetails_Serialize {
  return {
    oid,
    message,
    author: { name: "Ana Author", email: "ana@example.com" },
    committer: { name: "Ana Author", email: "ana@example.com" },
    time: 1_700_000_000,
    parents: ["c".repeat(40)],
    files: paths.map((path) => ({ path, old_path: null, kind: "Modified" })),
  };
}

function diff(path: string, line: string): FileDiff_Serialize {
  return {
    path,
    old_path: null,
    kind: "Modified",
    body: { Text: [{ old_start: 1, old_lines: 0, new_start: 1, new_lines: 1, lines: [{ kind: "Add", old_no: null, new_no: 1, text: line, no_newline: false }] }] },
    truncated: false,
    crlf: false,
    stamp: "s",
  };
}

/** A promise settled by the test, to hold an answer back. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => ((resolve = res), (reject = rej)));
  return { promise, resolve, reject };
}

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

// The editors' chunk (the stand-in above, the conflict workbench and CodeMirror) is in
// before any test, so no test races its first load (`changes.test.tsx` says more).
beforeAll(() => loadEditor());

beforeEach(() => {
  vi.clearAllMocks();
  resetBottomPanel();
  commands.commitDetails.mockImplementation((_id: number, oid: string) =>
    Promise.resolve(oid === A ? details(A, "First\n\nbody", ["src/a.ts", "src/b.ts"]) : details(B, "Second", ["src/z.ts"])),
  );
  commands.diffCommitFile.mockImplementation((_id: number, oid: string, path: string) => Promise.resolve(diff(path, `${oid[0]}:${path}`)));
});
afterEach(() => {
  cleanup();
  resetViews();
});

const files = () => screen.getByRole("list", { name: "Changed files" });

test("CommitDetails lists files and requests a diff on click", async () => {
  render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  expect(commands.commitDetails).toHaveBeenCalledWith(3, A);
  const b = await screen.findByRole("button", { name: /src\/b\.ts/ });
  expect(within(files()).getAllByRole("button").map((el) => el.textContent)).toEqual(["Msrc/a.ts", "Msrc/b.ts"]);
  expect(screen.getByText(/Ana Author/)).toBeTruthy();
  expect(commands.diffCommitFile).not.toHaveBeenCalled();
  fireEvent.click(b);
  expect(commands.diffCommitFile).toHaveBeenCalledWith(3, A, "src/b.ts");
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("a:src/b.ts");
  expect(b.getAttribute("aria-current")).toBe("true");
});

test("commit message renders as text", async () => {
  const message = '<img src=x onerror="alert(1)"> <b>bold</b>\n\n<script>x()</script>';
  commands.commitDetails.mockResolvedValue({ ...details(A, message, []), oid: A });
  const { container } = render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  await screen.findByText(/<b>bold<\/b>/);
  expect(container.querySelector("img, b, script")).toBeNull();
  expect(container.textContent).toContain("<script>x()</script>");
});

test("details for a commit that is no longer selected are dropped", async () => {
  const slow = deferred<CommitDetails_Serialize>();
  commands.commitDetails.mockImplementationOnce(() => slow.promise);
  const { rerender } = render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  rerender(<CommitDetails repoId={3} oid={B} onError={() => {}} />);
  await screen.findByRole("button", { name: /src\/z\.ts/ });
  await act(async () => slow.resolve(details(A, "First", ["src/a.ts"])));
  expect(screen.queryByText("src/a.ts")).toBeNull();
  expect(screen.getByText("src/z.ts")).toBeTruthy();
});

test("a newer selection never shows an older commit's files or diff", async () => {
  const slowDiff = deferred<FileDiff_Serialize>();
  commands.diffCommitFile.mockImplementationOnce(() => slowDiff.promise);
  const later = deferred<CommitDetails_Serialize>();
  const onError = vi.fn();
  const { rerender } = render(<CommitDetails repoId={3} oid={A} onError={onError} />);
  fireEvent.click(await screen.findByRole("button", { name: /src\/a\.ts/ }));
  commands.commitDetails.mockImplementationOnce(() => later.promise);
  rerender(<CommitDetails repoId={3} oid={B} onError={onError} />);
  // B's details are not in yet: nothing of A's remains on screen.
  expect(screen.queryByText("src/a.ts")).toBeNull();
  await act(async () => slowDiff.resolve(diff("src/a.ts", "stale")));
  await settle();
  expect(screen.queryByTestId("diff-editor")).toBeNull();
  await act(async () => later.resolve(details(B, "Second", ["src/z.ts"])));
  expect(screen.getByText("src/z.ts")).toBeTruthy();
  expect(screen.queryByTestId("diff-editor")).toBeNull();
  expect(onError).not.toHaveBeenCalled();
});

test("only the last file clicked shows its diff", async () => {
  const first = deferred<FileDiff_Serialize>();
  commands.diffCommitFile.mockImplementationOnce(() => first.promise);
  render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: /src\/a\.ts/ }));
  fireEvent.click(screen.getByRole("button", { name: /src\/b\.ts/ }));
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("a:src/b.ts");
  await act(async () => first.resolve(diff("src/a.ts", "stale")));
  await settle();
  expect(screen.getByTestId("diff-editor").textContent).toBe("a:src/b.ts");
});

test("closing the diff removes the editor; failures are reported", async () => {
  const onError = vi.fn();
  render(<CommitDetails repoId={3} oid={A} onError={onError} />);
  fireEvent.click(await screen.findByRole("button", { name: /src\/a\.ts/ }));
  await screen.findByTestId("diff-editor");
  fireEvent.click(screen.getByRole("button", { name: "Close diff" }));
  expect(screen.queryByTestId("diff-editor")).toBeNull();
  commands.diffCommitFile.mockRejectedValueOnce({ kind: "Io", message: "gone", detail: null });
  fireEvent.click(screen.getByRole("button", { name: /src\/b\.ts/ }));
  await settle();
  expect(onError).toHaveBeenCalledWith({ kind: "Io", message: "gone", detail: null });
});

test("an unmounted panel drops answers still on their way", async () => {
  const slow = deferred<CommitDetails_Serialize>();
  commands.commitDetails.mockImplementationOnce(() => slow.promise);
  const onError = vi.fn();
  const { unmount } = render(<CommitDetails repoId={3} oid={A} onError={onError} />);
  unmount();
  await act(async () => slow.reject({ kind: "Io", message: "late", detail: null }));
  expect(onError).not.toHaveBeenCalled();
});

test("the diff goes to the host element when one is given", async () => {
  const host = document.createElement("section");
  document.body.append(host);
  render(<CommitDetails repoId={3} oid={A} onError={() => {}} diffHost={host} />);
  fireEvent.click(await screen.findByRole("button", { name: /src\/a\.ts/ }));
  await screen.findByTestId("diff-editor");
  expect(host.querySelector("[data-testid=diff-editor]")).toBeTruthy();
  host.remove();
});

test("a rejected diff shows a failure line instead of loading, and another file still opens", async () => {
  const onError = vi.fn();
  commands.diffCommitFile.mockRejectedValueOnce({ kind: "Io", message: "gone", detail: null });
  render(<CommitDetails repoId={3} oid={A} onError={onError} />);
  fireEvent.click(await screen.findByRole("button", { name: /src\/a\.ts/ }));
  await settle();
  expect(onError).toHaveBeenCalledWith({ kind: "Io", message: "gone", detail: null });
  expect(screen.queryByText("Loading diff…")).toBeNull();
  expect(screen.getByRole("note").textContent).toBe("Could not read this diff.");
  fireEvent.click(screen.getByRole("button", { name: /src\/b\.ts/ }));
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("a:src/b.ts");
  expect(screen.queryByText("Could not read this diff.")).toBeNull();
});

test("clicking a file whose diff failed tries again", async () => {
  commands.diffCommitFile.mockRejectedValueOnce({ kind: "Io", message: "gone", detail: null });
  render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: /src\/a\.ts/ }));
  await screen.findByText("Could not read this diff.");
  fireEvent.click(screen.getByRole("button", { name: /src\/a\.ts/ }));
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("a:src/a.ts");
});

test("rejected details show a failure line; selecting another commit shows that commit", async () => {
  const onError = vi.fn();
  commands.commitDetails.mockRejectedValueOnce({ kind: "Io", message: "no such commit", detail: null });
  const { rerender } = render(<CommitDetails repoId={3} oid={A} onError={onError} />);
  expect(await screen.findByText("Could not read this commit.")).toBeTruthy();
  expect(screen.queryByText("Loading commit…")).toBeNull();
  expect(onError).toHaveBeenCalledTimes(1);
  rerender(<CommitDetails repoId={3} oid={B} onError={onError} />);
  expect(screen.queryByText("Could not read this commit.")).toBeNull();
  expect(await screen.findByText("src/z.ts")).toBeTruthy();
});

test("a commit whose details failed, chosen again before another's came, says Loading while asked again", async () => {
  commands.commitDetails.mockRejectedValueOnce({ kind: "Io", message: "no such commit", detail: null });
  const { rerender } = render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  expect(await screen.findByText("Could not read this commit.")).toBeTruthy();
  const forB = deferred<CommitDetails_Serialize>();
  const again = deferred<CommitDetails_Serialize>();
  commands.commitDetails.mockImplementationOnce(() => forB.promise).mockImplementationOnce(() => again.promise);
  rerender(<CommitDetails repoId={3} oid={B} onError={() => {}} />);
  rerender(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  expect(screen.queryByText("Could not read this commit.")).toBeNull();
  expect(screen.getByText("Loading commit…")).toBeTruthy();
  await act(async () => again.resolve(details(A, "again", ["src/a.ts"])));
  expect(screen.getByText("src/a.ts")).toBeTruthy();
});

test("a late rejection of an older request changes nothing on screen", async () => {
  const oldDetails = deferred<CommitDetails_Serialize>();
  const oldDiff = deferred<FileDiff_Serialize>();
  commands.diffCommitFile.mockImplementationOnce(() => oldDiff.promise);
  const { rerender } = render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: /src\/a\.ts/ }));
  fireEvent.click(screen.getByRole("button", { name: /src\/b\.ts/ }));
  await screen.findByTestId("diff-editor");
  await act(async () => oldDiff.reject({ kind: "Io", message: "late", detail: null }));
  expect(screen.getByTestId("diff-editor").textContent).toBe("a:src/b.ts");
  expect(screen.queryByText("Could not read this diff.")).toBeNull();
  commands.commitDetails.mockImplementationOnce(() => oldDetails.promise);
  rerender(<CommitDetails repoId={3} oid={A + "x"} onError={() => {}} />);
  rerender(<CommitDetails repoId={3} oid={B} onError={() => {}} />);
  await screen.findByText("src/z.ts");
  await act(async () => oldDetails.reject({ kind: "Io", message: "late", detail: null }));
  expect(screen.queryByText("Could not read this commit.")).toBeNull();
  expect(screen.getByText("src/z.ts")).toBeTruthy();
});

test("choosing a file shows its diff in the host and leaves the bottom panel as it is", async () => {
  const told = vi.fn();
  function WithPanel() {
    const [host, setHost] = useState<HTMLElement | null>(null);
    return (
      <>
        <CommitDetails repoId={3} oid={A} onError={() => {}} diffHost={host} onDiffOpen={told} />
        <div ref={setHost} data-testid="host" />
        <BottomPanel repoId={3} />
      </>
    );
  }
  render(<WithPanel />);
  const pressed = (name: string) => screen.getByRole("button", { name }).getAttribute("aria-pressed") === "true";
  fireEvent.click(await screen.findByRole("button", { name: "Operation log" }));
  await settle();
  fireEvent.click(await screen.findByRole("button", { name: /src\/a\.ts/ }));
  await screen.findByTestId("diff-editor");
  expect(screen.getByTestId("host").contains(screen.getByTestId("diff-editor"))).toBe(true);
  expect(pressed("Operation log")).toBe(true);
  // Mounted with nothing remembered: null; then the chosen file's diff, with how to close it.
  expect(told.mock.calls[0]).toEqual([null]);
  expect(told.mock.calls[1][0]).toEqual({ close: expect.any(Function), waiting: null, file: expect.any(Function) });
  expect(told).toHaveBeenCalledTimes(2);

  fireEvent.click(screen.getByRole("button", { name: "Collapse the bottom panel" }));
  fireEvent.click(screen.getByRole("button", { name: /src\/b\.ts/ }));
  await settle();
  expect(screen.getByRole("button", { name: "Expand the bottom panel" })).toBeTruthy();
  expect(screen.getByTestId("diff-editor").textContent).toBe("a:src/b.ts");
  expect(told).toHaveBeenCalledTimes(2);

  act(() => (told.mock.calls[1][0].close as () => void)());
  expect(screen.queryByRole("region", { name: "Diff" })).toBeNull();
  expect(told).toHaveBeenLastCalledWith(null);
});

test("Escape in the diff closes it and puts focus on the file's line; an Escape the editor used does not", async () => {
  render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: /src\/a\.ts/ }));
  const editor = await screen.findByTestId("diff-editor");
  editor.addEventListener("keydown", (e) => e.preventDefault(), { once: true });
  fireEvent.keyDown(editor, { key: "Escape" });
  expect(screen.getByRole("region", { name: "Diff" })).toBeTruthy();
  fireEvent.keyDown(editor, { key: "Escape" });
  expect(screen.queryByRole("region", { name: "Diff" })).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: /src\/a\.ts/ }));
});

test("the diff's bar names the file, then what is compared; a failed read names the file once", async () => {
  commands.diffCommitFile.mockRejectedValueOnce({ kind: "Io", message: "gone", detail: null });
  render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: /src\/a\.ts/ }));
  await screen.findByText("Could not read this diff.");
  const bar = screen.getByRole("button", { name: "Close diff" }).parentElement!;
  expect(bar.style.height).toBe("30px");
  expect(bar.textContent).toBe("src/a.tsBlame×");
  expect(within(screen.getByRole("region", { name: "Diff" })).getAllByText("src/a.ts")).toHaveLength(1);

  fireEvent.click(screen.getByRole("button", { name: /src\/b\.ts/ }));
  await screen.findByTestId("diff-editor");
  const [path, sentence] = [...screen.getByRole("button", { name: "Close diff" }).parentElement!.children];
  expect(path.textContent).toBe("src/b.ts");
  expect(path.getAttribute("title")).toBe("src/b.ts");
  expect(sentence.textContent).toMatch(/^Compared with /);
  // The button closes it, and focus goes to the file's line.
  fireEvent.click(screen.getByRole("button", { name: "Close diff" }));
  expect(screen.queryByRole("region", { name: "Diff" })).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: /src\/b\.ts/ }));
});

test("a commit of 10,000 files renders a bounded number of rows", async () => {
  commands.commitDetails.mockResolvedValue(details(A, "Big", Array.from({ length: 10_000 }, (_, i) => `f/${i}.txt`)));
  render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  await screen.findByText("f/0.txt");
  expect(within(files()).getAllByRole("listitem").length).toBeLessThan(100);
  expect(screen.getByRole("heading", { name: /Changed files/ }).textContent).toContain("10000");
});

test("the header is on the raised colour and each kind letter has a colour as well as a letter", async () => {
  const { container } = render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  const b = await screen.findByRole("button", { name: /src\/b\.ts/ });
  expect(b.textContent).toBe("Msrc/b.ts");
  expect((b.firstElementChild as HTMLElement).className).toContain("text-warn");
  expect(container.querySelector("header")!.className).toContain("bg-raised");
});

test("the header's text can be copied, the commit id in full", async () => {
  const OID = "0123456789abcdef0123456789abcdef01234567";
  commands.commitDetails.mockResolvedValue({
    ...details(OID, "Summary\n\nBody text", []),
    committer: { name: "Cy Committer", email: "cy@example.com" },
    parents: [],
  });
  render(<CommitDetails repoId={3} oid={OID} onError={() => {}} />);
  expect((await screen.findByText(OID)).classList).toContain("select-text");
  for (const text of ["Summary", "Body text", /^Ana Author/, /^committed by Cy Committer/]) expect(screen.getByText(text).classList).toContain("select-text");
});

test("the id line names the parents by 7 characters", async () => {
  render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  expect((await screen.findByText(new RegExp(`^${A}`))).textContent).toBe(`${A} ← ccccccc`);
});

// Text from the repository with hidden characters: a right-to-left override, a zero-width space
// and, where a name must stay on one line, a line feed.
const HIDDEN = /[\u202E\u200B]/;

test("a changed file's row shows its path's hidden characters and line breaks as code points; its diff is asked for the path as listed", async () => {
  const path = "a\u202Eb\u200B\n.ts";
  const shown = "a[U+202E]b[U+200B][U+000A].ts";
  commands.commitDetails.mockResolvedValue({
    ...details(A, "x", []),
    files: [
      { path, old_path: null, kind: "Modified" },
      { path: "n\u202Eew\n.ts", old_path: "o\u200Bld\n.ts", kind: "Renamed" },
    ],
  });
  render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  const row = await within(await screen.findByRole("list", { name: "Changed files" })).findByTitle(shown);
  expect(row.textContent).toBe(`M${shown}`);
  const renamed = within(files()).getByTitle("o[U+200B]ld[U+000A].ts → n[U+202E]ew[U+000A].ts");
  expect(renamed.textContent).toBe("Rn[U+202E]ew[U+000A].ts");
  expect(files().textContent).not.toMatch(/[\u202E\u200B\n]/);
  fireEvent.click(row);
  expect(commands.diffCommitFile).toHaveBeenCalledWith(3, A, path);
});

test("the message keeps its line breaks and shows hidden characters as code points; names and emails stay on one line", async () => {
  commands.commitDetails.mockResolvedValue({
    ...details(A, "Fi\u202Ex\u200B\n\nbo\u202Edy\nline two", []),
    author: { name: "A\u202Ena\n", email: "a\u200B@example.com" },
    committer: { name: "C\u202Eo", email: "c\n@example.com" },
  });
  const { container } = render(<CommitDetails repoId={3} oid={A} onError={() => {}} />);
  await screen.findByText("Fi[U+202E]x[U+200B]");
  expect(screen.getByText(/bo\[U\+202E\]dy/).textContent).toBe("bo[U+202E]dy\nline two");
  expect(screen.getByText(/A\[U\+202E\]na/).textContent).toContain("A[U+202E]na[U+000A] <a[U+200B]@example.com>");
  expect(screen.getByText(/committed by/).textContent).toBe("committed by C[U+202E]o <c[U+000A]@example.com>");
  expect(container.querySelector("header")!.textContent).not.toMatch(HIDDEN);
});

test("a changed file's context menu offers its history as of this commit; the heading has none", async () => {
  commands.commitDetails.mockResolvedValue(details(A, "subject", ["src/a.ts", "src/b.ts"]));
  const onFileHistory = vi.fn();
  render(<CommitDetails repoId={3} oid={A} onError={() => {}} onFileHistory={onFileHistory} />);
  fireEvent.contextMenu(await screen.findByRole("button", { name: /src\/b\.ts/ }), { clientX: 5, clientY: 5 });
  fireEvent.click(screen.getByRole("menuitem", { name: "File history" }));
  expect(onFileHistory).toHaveBeenCalledWith("src/b.ts", A);
  fireEvent.contextMenu(screen.getByText("Changed files"), { clientX: 5, clientY: 5 });
  expect(screen.queryByRole("menu")).toBeNull();
});
