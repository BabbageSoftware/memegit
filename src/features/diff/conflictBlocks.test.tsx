import { act, cleanup, render } from "@testing-library/react";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { createRef } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { Block } from "../conflicts/blocks";
import { sideLabels } from "../conflicts/labels";
import { blockField } from "./conflictBlocks";
import { TextEditor, type TextHandle } from "./DiffEditor";

afterEach(cleanup);

const TEXT = "top\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> b\nmid\n<<<<<<< HEAD\nmine 2\n||||||| base\nold\n=======\ntheirs 2\n>>>>>>> b\nend\n";

function show(text = TEXT, op: "Merge" | "Rebase" = "Merge") {
  const handle = createRef<TextHandle>();
  const onDirty = vi.fn();
  const onBlocks = vi.fn<(blocks: readonly Block[]) => void>();
  const onCursorBlock = vi.fn<(index: number) => void>();
  const r = render(
    <TextEditor
      initial={text}
      base={text}
      label="Resolve a.txt"
      onDirty={onDirty}
      handle={handle}
      conflicts={{ labels: sideLabels(op), onBlocks, onCursorBlock }}
    />,
  );
  const view = EditorView.findFromDOM(r.container.querySelector(".cm-editor") as HTMLElement)!;
  return { ...r, handle, onDirty, onBlocks, onCursorBlock, view };
}

/** Presses `key` with Ctrl (CodeMirror's Mod outside macOS, as in jsdom). */
function press(view: EditorView, key: string) {
  act(() => {
    view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", { key, ctrlKey: true, bubbles: true, cancelable: true }));
  });
}

test("each block has a line of actions above it, with the side names", () => {
  const { container, onBlocks, getAllByRole } = show();
  expect(onBlocks).toHaveBeenCalledTimes(1);
  expect(onBlocks.mock.calls[0][0]).toHaveLength(2);
  const rows = [...container.querySelectorAll(".mg-block-actions")];
  expect(rows.map((r) => r.getAttribute("aria-label"))).toEqual(["Conflict 1 of 2", "Conflict 2 of 2"]);
  expect(rows[0].textContent).toBe("Take current branch · Take incoming change · Take both · Take both, incoming first");
  expect(getAllByRole("button", { name: "Take incoming change" })).toHaveLength(2);
  // The side lines are tinted, the ancestor's apart.
  expect(container.querySelectorAll(".mg-ours")).toHaveLength(2);
  expect(container.querySelectorAll(".mg-base")).toHaveLength(1);
  expect(container.querySelectorAll(".mg-theirs")).toHaveLength(2);
});

test("during a rebase the actions read with the rebase's words", () => {
  const { container } = show(TEXT, "Rebase");
  expect(container.querySelector(".mg-block-actions")!.textContent).toBe(
    "Take branch being rebased onto · Take your commit · Take both · Take both, your commit first",
  );
});

test("an action replaces only its block, is unsaved like typing, and one Cmd+Z undoes it", () => {
  const { getAllByRole, handle, onDirty, onBlocks, view } = show();
  act(() => getAllByRole("button", { name: "Take both, incoming first" })[1].click());
  expect(handle.current!.text()).toBe("top\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> b\nmid\ntheirs 2\nmine 2\nend\n");
  expect(onDirty).toHaveBeenLastCalledWith(true);
  expect(onBlocks).toHaveBeenLastCalledWith([{ start: 1, base: null, separator: 3, end: 5 }]);
  // Typing right after is a separate undo step.
  act(() => view.dispatch({ changes: { from: 0, insert: "x" }, userEvent: "input.type" }));
  press(view, "z");
  expect(handle.current!.text()).toBe("top\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> b\nmid\ntheirs 2\nmine 2\nend\n");
  press(view, "z");
  expect(handle.current!.text()).toBe(TEXT);
  expect(onDirty).toHaveBeenLastCalledWith(false);
  expect(onBlocks.mock.lastCall![0]).toHaveLength(2);
});

test("the handle takes a block, moves between blocks (wrapping round) and reports the block at the cursor", () => {
  const { handle, view, onCursorBlock } = show();
  const cursorLine = () => view.state.doc.lineAt(view.state.selection.main.head).number - 1;
  act(() => void handle.current!.moveToBlock(1));
  expect(cursorLine()).toBe(1);
  expect(onCursorBlock).toHaveBeenLastCalledWith(0);
  act(() => void handle.current!.moveToBlock(1));
  expect(cursorLine()).toBe(7);
  expect(onCursorBlock).toHaveBeenLastCalledWith(1);
  act(() => void handle.current!.moveToBlock(1));
  expect(cursorLine()).toBe(1);
  act(() => void handle.current!.moveToBlock(-1));
  expect(cursorLine()).toBe(7);
  act(() => void handle.current!.takeBlock(0, "ours"));
  expect(handle.current!.text()).toBe("top\nmine\nmid\n<<<<<<< HEAD\nmine 2\n||||||| base\nold\n=======\ntheirs 2\n>>>>>>> b\nend\n");
  expect(handle.current!.lines()[1]).toBe("mine");
  act(() => void handle.current!.takeBlock(0, "theirs"));
  expect(handle.current!.text()).toBe("top\nmine\nmid\ntheirs 2\nend\n");
  expect(handle.current!.moveToBlock(1)).toBe(-1);
  expect(handle.current!.takeBlock(0, "ours")).toBe(false);
});

test("CRLF files keep their line endings through an action", () => {
  const crlf = TEXT.replaceAll("\n", "\r\n");
  const { handle } = show(crlf);
  act(() => void handle.current!.takeBlock(1, "both"));
  expect(handle.current!.text()).toBe("top\r\n<<<<<<< HEAD\r\nmine\r\n=======\r\ntheirs\r\n>>>>>>> b\r\nmid\r\nmine 2\r\ntheirs 2\r\nend\r\n");
});

test("the blocks are found fast enough to follow typing in a file at the diff's size limit", () => {
  const lines: string[] = [];
  let bytes = 0;
  const filler = "    const value = compute(alpha, beta, gamma); // a line of ordinary code";
  while (bytes < 8 * 1024 * 1024) {
    for (let i = 0; i < 200; i++) {
      lines.push(filler);
      bytes += filler.length + 1;
    }
    lines.push("<<<<<<< HEAD", "mine", "=======", "theirs", ">>>>>>> feature/login");
    bytes += 50;
  }
  let state = EditorState.create({ doc: lines.join("\n"), extensions: [blockField] });
  const blocks = state.field(blockField).length;
  expect(blocks).toBeGreaterThan(500);
  const times: number[] = [];
  for (let i = 0; i < 7; i++) {
    const t = performance.now();
    state = state.update({ changes: { from: 0, insert: "x" } }).state;
    expect(state.field(blockField)).toHaveLength(blocks);
    times.push(performance.now() - t);
  }
  times.sort((a, b) => a - b);
  console.info(`one keystroke in ${lines.length} lines with ${blocks} blocks: median ${times[3].toFixed(2)} ms`);
  expect(times[3]).toBeLessThan(16);
});
