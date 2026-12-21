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
