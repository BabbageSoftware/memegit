/**
 * Tests of the conflict editor's upper panes (`SidePane.tsx`): marked blocks with `Take`,
 * choosing by cursor, blocks resolved or edited in the result, and mixed line endings.
 */
import { act, cleanup, render } from "@testing-library/react";
import { EditorSelection } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { afterEach, expect, test, vi } from "vitest";
import { parseConflicts, splitText } from "../conflicts/blocks";
import { sideLabels } from "../conflicts/labels";
import SidePane from "./SidePane";

afterEach(cleanup);

const RESULT = "one\n<<<<<<< HEAD\nmine\n=======\nyours\n>>>>>>> b\nmid\n<<<<<<< HEAD\nmine 2\n=======\nyours 2\n>>>>>>> b\nend\n";

function show(result = RESULT) {
  const lines = splitText(result).lines;
  const onTake = vi.fn();
  const onChoose = vi.fn();
  const r = render(
    <SidePane
      text={"one\nmine\nmid\nmine 2\nend\n"}
      side="ours"
      labels={sideLabels("Merge")}
      blocks={parseConflicts(lines).blocks}
      lines={() => lines}
      revision={0}
      take="Take ▸"
      onTake={onTake}
      onChoose={onChoose}
      chosen={null}
    />,
  );
  const view = EditorView.findFromDOM(r.container.querySelector(".cm-editor") as HTMLElement)!;
  return { ...r, onTake, onChoose, view };
}

test("the side's text, read-only, each block marked with Take beside it", () => {
  const { container, getAllByRole, onTake, view } = show();
  expect(view.state.doc.toString()).toBe("one\nmine\nmid\nmine 2\nend\n");
  expect(view.state.readOnly).toBe(true);
  expect(view.contentDOM.getAttribute("aria-label")).toBe("Current branch");
  expect(container.querySelectorAll(".mg-side-block")).toHaveLength(2);
  const takes = getAllByRole("button", { name: /Take current branch, conflict/ });
  expect(takes.map((b) => b.textContent)).toEqual(["Take ▸", "Take ▸"]);
  takes[1].click();
  expect(onTake).toHaveBeenCalledWith(1);
});

test("the cursor on a block's lines chooses it", () => {
  const { onChoose, view } = show();
  act(() => view.dispatch({ selection: EditorSelection.cursor(view.state.doc.line(4).from) }));
  expect(onChoose).toHaveBeenLastCalledWith(1);
  onChoose.mockClear();
  act(() => view.dispatch({ selection: EditorSelection.cursor(0) }));
  expect(onChoose).not.toHaveBeenCalled();
});

test("a block resolved in the result leaves the pane; one edited by hand is not marked", () => {
  const resolved = "one\nmine\nmid\n<<<<<<< HEAD\nmine 2\n=======\nyours 2\n>>>>>>> b\nend\n";
  const { getAllByRole, container } = show(resolved);
  expect(getAllByRole("button", { name: /Take current branch/ })).toHaveLength(1);
  expect(container.querySelectorAll(".mg-side-block")).toHaveLength(1);
  cleanup();
  const edited = "one\n<<<<<<< HEAD\nmine, edited\n=======\nyours\n>>>>>>> b\nend\n";
  const { queryAllByRole } = show(edited);
  expect(queryAllByRole("button", { name: /Take current branch/ })).toHaveLength(0);
});

test("a side with mixed line endings is handed to the view with no line break inside a line", () => {
  const lines = ["x"];
  const { container } = render(
    <SidePane text={"a\r\nb\nc\rd\n"} side="ours" labels={sideLabels("Merge")} blocks={[]} lines={() => lines} revision={0} take="Take ▸" onTake={() => {}} onChoose={() => {}} chosen={null} />,
  );
  const view = EditorView.findFromDOM(container.querySelector(".cm-editor") as HTMLElement)!;
  const shown = view.state.doc.toJSON();
  expect(shown).toEqual(["a", "b", "c", "d", ""]);
  for (const line of shown) expect(line).not.toMatch(/[\r\n]/);
});
