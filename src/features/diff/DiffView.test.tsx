/**
 * Tests of one file's diff (`DiffView.tsx`): the editor shown without a hold, the notices,
 * renamed paths, and the hunk buttons in stage and unstage mode.
 */
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { FileDiff_Serialize } from "../../ipc/bindings";

// The real editor is CodeMirror; here a stand-in shows what it was given.
vi.mock("./DiffEditor", () => ({
  default: ({ text, label, hunks }: { text: string; label: string; hunks?: { headers: string[]; action: string; onHunk: (h: number) => void } }) => (
    <div>
      <pre data-testid="diff-editor" aria-label={label}>
        {text}
      </pre>
      {hunks?.headers.map((h, i) => (
        <button key={i} onClick={() => hunks.onHunk(i)}>
          {hunks.action} {h}
        </button>
      ))}
    </div>
  ),
}));

// The editor's chunk holds the conflict editor's workbench too; it plays no part here.
vi.mock("../conflicts/ConflictWorkbench", () => ({ ConflictWorkbench: () => null }));

import { fireEvent } from "@testing-library/react";
import { DiffView } from "./DiffView";

afterEach(cleanup);

const base: FileDiff_Serialize = {
  path: "img/logo.png",
  old_path: null,
  kind: "Modified",
  body: "Binary",
  truncated: false,
  crlf: false,
  stamp: "opaque",
};

const text: FileDiff_Serialize["body"] = {
  Text: [{ old_start: 1, old_lines: 1, new_start: 1, new_lines: 1, lines: [{ kind: "Add", old_no: null, new_no: 1, text: "hello", no_newline: false }] }],
};

// First in this file: the editor's code is not loaded yet.
test("the editor shows as soon as its code is in, without React's 300 ms hold on revealing suspended content", async () => {
  const started = performance.now();
  render(<DiffView diff={{ ...base, path: "b.txt", body: text }} />);
  await screen.findByTestId("diff-editor", {}, { timeout: 1000, interval: 5 });
  expect(performance.now() - started).toBeLessThan(150);
});

test("Binary and TooLarge bodies render a notice, not an editor", async () => {
  const { rerender } = render(<DiffView diff={base} />);
  expect(screen.getByRole("note").textContent).toMatch(/binary/i);
  rerender(<DiffView diff={{ ...base, path: "big.bin", body: { TooLarge: { bytes: 52_428_800 } } }} />);
  expect(screen.getByRole("note").textContent).toMatch(/too large/i);
  expect(screen.getByRole("note").textContent).toContain("52.4 MB");
  await new Promise((r) => setTimeout(r, 0));
  expect(screen.queryByTestId("diff-editor")).toBeNull();
});

test("truncated diffs show a truncation notice", async () => {
  render(<DiffView diff={{ ...base, path: "a.txt", body: text, truncated: true }} />);
  expect(screen.getByRole("note").textContent).toMatch(/only the first .* lines/i);
  expect((await screen.findByTestId("diff-editor")).textContent).toBe("hello");
});

test("a text diff shows the editor without a notice; a rename names both paths", async () => {
  render(<DiffView diff={{ ...base, path: "new.txt", old_path: "old.txt", kind: "Renamed", body: text }} />);
  expect(await screen.findByTestId("diff-editor")).toBeTruthy();
  expect(screen.queryByRole("note")).toBeNull();
  expect(screen.getByText("old.txt")).toBeTruthy();
  expect(screen.getByText("new.txt")).toBeTruthy();
});

test("a diff without line changes says so instead of showing an empty editor", () => {
  render(<DiffView diff={{ ...base, path: "mode.sh", body: { Text: [] } }} />);
  expect(screen.getByRole("note").textContent).toMatch(/no changes to the content/i);
});

const twoHunks: FileDiff_Serialize["body"] = {
  Text: [
    {
      old_start: 1,
      old_lines: 3,
      new_start: 1,
      new_lines: 3,
      lines: [
        { kind: "Context", old_no: 1, new_no: 1, text: "a", no_newline: false },
        { kind: "Del", old_no: 2, new_no: null, text: "b", no_newline: false },
        { kind: "Add", old_no: null, new_no: 2, text: "B", no_newline: false },
        { kind: "Context", old_no: 3, new_no: 3, text: "c", no_newline: false },
      ],
    },
    {
      old_start: 20,
      old_lines: 1,
      new_start: 20,
      new_lines: 2,
      lines: [
        { kind: "Context", old_no: 20, new_no: 20, text: "x", no_newline: false },
        { kind: "Add", old_no: null, new_no: 21, text: "y", no_newline: false },
      ],
    },
  ],
};

test("each hunk has a header with Stage hunk, which stages every changed line of that hunk", async () => {
  const onApply = vi.fn();
  render(<DiffView diff={{ ...base, path: "a.txt", body: twoHunks }} mode="stage" onApply={onApply} />);
  await screen.findByTestId("diff-editor");
  const buttons = screen.getAllByRole("button", { name: /^Stage hunk/ });
  expect(buttons).toHaveLength(2);
  expect(buttons[1].textContent).toContain("20");
  fireEvent.click(buttons[1]);
  expect(onApply).toHaveBeenLastCalledWith([{ hunk: 1, lines: [1] }]);
  fireEvent.click(buttons[0]);
  expect(onApply).toHaveBeenLastCalledWith([{ hunk: 0, lines: [1, 2] }]);
});

test("in unstage mode the hunk control unstages; while busy or when lines cannot be chosen, none is offered", async () => {
  const onApply = vi.fn();
  const { rerender } = render(<DiffView diff={{ ...base, path: "a.txt", body: twoHunks }} mode="unstage" onApply={onApply} />);
  await screen.findByTestId("diff-editor");
  fireEvent.click(screen.getAllByRole("button", { name: /^Unstage hunk/ })[0]);
  expect(onApply).toHaveBeenCalledWith([{ hunk: 0, lines: [1, 2] }]);
  onApply.mockClear();
  rerender(<DiffView diff={{ ...base, path: "a.txt", body: twoHunks }} mode="unstage" onApply={onApply} busy />);
  fireEvent.click(screen.getAllByRole("button", { name: /^Unstage hunk/ })[0]);
  expect(onApply).not.toHaveBeenCalled();
  rerender(<DiffView diff={{ ...base, path: "a.txt", body: twoHunks, truncated: true }} mode="stage" onApply={onApply} />);
  expect(screen.queryByRole("button", { name: /hunk/ })).toBeNull();
  rerender(<DiffView diff={{ ...base, path: "a.txt", body: twoHunks }} />);
  expect(screen.queryByRole("button", { name: /hunk/ })).toBeNull();
});

test("while a write of the repository runs, the line button waits and says why; the tip goes when it ends", async () => {
  const onApply = vi.fn();
  const reason = "Wait for “Pushing main” to finish";
  const { rerender } = render(<DiffView diff={{ ...base, path: "a.txt", body: twoHunks }} mode="stage" onApply={onApply} busy why={reason} />);
  await screen.findByTestId("diff-editor");
  const lines = screen.getByRole("button", { name: "Stage selected lines" }) as HTMLButtonElement;
  expect(lines.disabled).toBe(true);
  expect(lines.title).toBe(reason);
  rerender(<DiffView diff={{ ...base, path: "a.txt", body: twoHunks }} mode="stage" onApply={onApply} />);
  expect(screen.getByRole("button", { name: "Stage selected lines" }).title).toBe("Select changed lines first");
});

test("a renamed file's arrow is said in words to a screen reader (B200)", () => {
  render(<DiffView diff={{ ...base, old_path: "old.txt", path: "new.txt", kind: "Renamed" }} />);
  const sr = document.querySelector("header .sr-only");
  expect(sr?.textContent).toBe(" renamed to ");
});

test("the diff's paths and the editor's name show hidden characters and line breaks as code points, on one line", async () => {
  render(<DiffView diff={{ ...base, path: "n\u202Eew\u200B\n.txt", old_path: "o\u202Eld\n.txt", kind: "Renamed", body: text }} />);
  const editor = await screen.findByTestId("diff-editor");
  expect(editor.getAttribute("aria-label")).toBe("Diff of n[U+202E]ew[U+200B][U+000A].txt");
  expect(screen.getByText("o[U+202E]ld[U+000A].txt")).toBeTruthy();
  expect(screen.getByText("n[U+202E]ew[U+200B][U+000A].txt")).toBeTruthy();
});
