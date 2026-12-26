/**
 * Tests of the diff and text editors (`DiffEditor.tsx`): special characters shown visibly,
 * line endings, undo, keys, Select All, hunk headers, and the spoken kind of a changed line.
 */
import { act, cleanup, render } from "@testing-library/react";
import { EditorView } from "@codemirror/view";
import { createRef } from "react";
import { afterEach, expect, test, vi } from "vitest";
import DiffEditor, { TextEditor, type TextHandle } from "./DiffEditor";
import type { LineMeta } from "./toDocument";

afterEach(cleanup);

test("control and bidirectional characters are shown visibly, one line per diff line", () => {
  const lines = ["a\u202aem\u202cb", "\u202bx\u202dy\u202ez", "\u2066i\u2067j\u2068k\u2069", "c\u0007d\re", "plain"];
  const meta: LineMeta[] = lines.map((_, i) => ({ kind: "Context", oldNo: i + 1, newNo: i + 1, hunkStart: false, noNewline: false, hunk: 0, line: i }));
  const { container } = render(<DiffEditor text={lines.join("\n")} lineMeta={meta} />);
  expect(container.querySelectorAll(".cm-line")).toHaveLength(lines.length);
  const marked = [...container.querySelectorAll(".cm-specialChar")].map((e) => e.getAttribute("title"));
  expect(marked).toHaveLength(11);
  expect(container.querySelector(".cm-content")!.textContent).not.toMatch(/[\u202a-\u202e\u2066-\u2069\u0007\r]/);
});

test("the text editor keeps the file's line endings, reports edits and marks conflict markers", () => {
  const text = "<<<<<<< HEAD\r\nmine\r\n=======\r\ntheirs\r\n>>>>>>> feat\r\n";
  const handle = createRef<TextHandle>();
  const onDirty = vi.fn();
  const onUnmount = vi.fn();
  const { container, unmount } = render(
    <TextEditor initial={text} base={text} label="Resolve a.txt" onDirty={onDirty} onUnmount={onUnmount} handle={handle} />,
  );
  expect(onDirty).toHaveBeenLastCalledWith(false);
  expect(container.querySelectorAll(".mg-marker")).toHaveLength(3);
  expect(handle.current!.text()).toBe(text);

  const view = EditorView.findFromDOM(container.querySelector(".cm-editor") as HTMLElement)!;
  act(() => view.dispatch({ changes: { from: 0, to: view.state.doc.line(5).to, insert: "both" } }));
  expect(handle.current!.text()).toBe("both\r\n");
  expect(onDirty).toHaveBeenLastCalledWith(true);
  act(() => handle.current!.saved("both\r\n"));
  expect(onDirty).toHaveBeenLastCalledWith(false);
  unmount();
  expect(onUnmount).toHaveBeenCalledWith("both\r\n");
});

/** Presses `key` with Ctrl (CodeMirror's Mod outside macOS, as in jsdom). */
function press(view: EditorView, key: string, extra: Partial<KeyboardEventInit> = {}) {
  act(() => {
    view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", { key, ctrlKey: true, bubbles: true, cancelable: true, ...extra }));
  });
}

test("the text editor undoes and redoes edits", () => {
  const handle = createRef<TextHandle>();
  const { container } = render(<TextEditor initial={"a\n"} base={"a\n"} label="Resolve a.txt" onDirty={() => {}} handle={handle} />);
  const view = EditorView.findFromDOM(container.querySelector(".cm-editor") as HTMLElement)!;
  act(() => view.dispatch({ changes: { from: 1, insert: " typed" }, userEvent: "input.type" }));
  expect(handle.current!.text()).toBe("a typed\n");
  press(view, "z");
  expect(handle.current!.text()).toBe("a\n");
  press(view, "y");
  expect(handle.current!.text()).toBe("a typed\n");
});

test("the read-only diff editors gain no editing keys", () => {
  const meta: LineMeta[] = [{ kind: "Context", oldNo: 1, newNo: 1, hunkStart: false, noNewline: false, hunk: 0, line: 0 }];
  for (const onSelectionChange of [undefined, () => {}]) {
    const { container, unmount } = render(<DiffEditor text="line" lineMeta={meta} onSelectionChange={onSelectionChange} />);
    const view = EditorView.findFromDOM(container.querySelector(".cm-editor") as HTMLElement)!;
    for (const key of ["Enter", "Backspace", "Delete", "z", "y"]) press(view, key, { ctrlKey: key === "z" || key === "y" });
    press(view, "ArrowUp", { altKey: true, ctrlKey: false });
    expect(view.state.doc.toString()).toBe("line");
    unmount();
  }
});

test("Select All in a read-only diff selects the whole diff, not the page", () => {
  const meta: LineMeta[] = [0, 1].map((i) => ({ kind: "Context", oldNo: i + 1, newNo: i + 1, hunkStart: false, noNewline: false, hunk: 0, line: i }));
  for (const onSelectionChange of [undefined, () => {}]) {
    const { container, unmount } = render(<DiffEditor text={"first\nsecond"} lineMeta={meta} onSelectionChange={onSelectionChange} />);
    const view = EditorView.findFromDOM(container.querySelector(".cm-editor") as HTMLElement)!;
    view.contentDOM.focus();
    const e = new KeyboardEvent("keydown", { key: "a", ctrlKey: true, bubbles: true, cancelable: true });
    act(() => void view.contentDOM.dispatchEvent(e));
    expect(view.state.selection.main.from).toBe(0);
    expect(view.state.selection.main.to).toBe(view.state.doc.length);
    // The page's own Select All does not run.
    expect(e.defaultPrevented).toBe(true);
    unmount();
  }
});

test("each hunk gets a visible header, and its button acts on that hunk", () => {
  const meta: LineMeta[] = [
    { kind: "Context", oldNo: 1, newNo: 1, hunkStart: false, noNewline: false, hunk: 0, line: 0 },
    { kind: "Add", oldNo: null, newNo: 2, hunkStart: false, noNewline: false, hunk: 0, line: 1 },
    { kind: "Del", oldNo: 9, newNo: null, hunkStart: true, noNewline: false, hunk: 1, line: 0 },
  ];
  const onHunk = vi.fn();
  const { container, getAllByRole, rerender } = render(
    <DiffEditor text={"a\nb\nc"} lineMeta={meta} hunks={{ headers: ["first", "second"], action: "Stage hunk", onHunk, busy: false }} />,
  );
  expect(container.querySelectorAll(".cm-line")).toHaveLength(3);
  const headers = [...container.querySelectorAll(".mg-hunk-header")].map((h) => h.textContent);
  expect(headers).toEqual(["firstStage hunk", "secondStage hunk"]);
  const buttons = getAllByRole("button", { name: /Stage hunk/ });
  buttons[1].click();
  expect(onHunk).toHaveBeenCalledWith(1);
  rerender(<DiffEditor text={"a\nb\nc"} lineMeta={meta} hunks={{ headers: ["first", "second"], action: "Stage hunk", onHunk, busy: true }} />);
  expect((getAllByRole("button", { name: /Stage hunk/ })[0] as HTMLButtonElement).disabled).toBe(true);  expect(getAllByRole("button", { name: /Stage hunk/ })[0].hasAttribute("title")).toBe(false);
  // Waiting for a write of the repository: the buttons say why, and stop saying it when it ends.
  const why = "Wait for “Pushing main” to finish";
  rerender(<DiffEditor text={"a\nb\nc"} lineMeta={meta} hunks={{ headers: ["first", "second"], action: "Stage hunk", onHunk, busy: true, why }} />);
  expect(getAllByRole("button", { name: /Stage hunk/ }).map((b) => b.title)).toEqual([why, why]);
  rerender(<DiffEditor text={"a\nb\nc"} lineMeta={meta} hunks={{ headers: ["first", "second"], action: "Stage hunk", onHunk, busy: false, why: null }} />);
  expect(getAllByRole("button", { name: /Stage hunk/ }).map((b) => b.hasAttribute("title"))).toEqual([false, false]);
});

test("each added and deleted line says so to a screen reader, in text the selection and a copy leave out (B200)", () => {
  const lines = ["kept", "gone", "new"];
  const kinds: LineMeta["kind"][] = ["Context", "Del", "Add"];
  const meta: LineMeta[] = lines.map((_, i) => ({ kind: kinds[i], oldNo: i + 1, newNo: i + 1, hunkStart: false, noNewline: false, hunk: 0, line: i }));
  const { container } = render(<DiffEditor text={lines.join("\n")} lineMeta={meta} />);
  const rows = [...container.querySelectorAll(".cm-line")];
  expect(rows.map((r) => r.querySelector(".sr-only")?.textContent ?? null)).toEqual([null, "Deleted line: ", "Added line: "]);
  // The document is the diff's text alone.
  const view = EditorView.findFromDOM(container.querySelector(".cm-editor") as HTMLElement)!;
  expect(view.state.doc.toString()).toBe(lines.join("\n"));
});
