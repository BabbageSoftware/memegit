/**
 * Conflict blocks in the conflict editor's text editor (CodeMirror; loaded with it, in
 * the editor chunk): the blocks as a state field, a line of actions above each block,
 * the side lines tinted, and the commands the editor's bar and the side panes use.
 *
 * Drawing: the blocks are found again on every change of the text (`blocks.ts`, one pass
 * over the lines; only marker lines are kept). The action lines are block widgets, one
 * small object per block; CodeMirror makes the DOM of a widget only while its line is
 * in or near the viewport, so only the action lines on screen are drawn. The side lines'
 * tint is made for the visible lines only.
 *
 * An action is one transaction, its own undo step (Cmd+Z undoes exactly it), and an
 * edit like typing: the editor reports its text unsaved.
 */
import { isolateHistory } from "@codemirror/commands";
import { EditorSelection, type EditorState, type Extension, RangeSetBuilder, StateField, Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";
import { actionLabel, BLOCK_ACTIONS, blockAt, type Block, type BlockAction, parseBlocks } from "../conflicts/blocks";

export type ConflictHooks = {
  /** The side names (`labels.ts`). */
  labels: { ours: string; theirs: string };
  /** The blocks changed (taken, typed, undone); also called once at the start. */
  onBlocks: (blocks: readonly Block[]) => void;
  /** The cursor moved into block `index` (or out of every block: -1). */
  onCursorBlock?: (index: number) => void;
};

/**
 * The blocks of the text, found again whenever it changes. When they are where they
 * were (typing inside a line), the field keeps the same array, so nothing that follows
 * the blocks does any work.
 */
export const blockField = StateField.define<readonly Block[]>({
  create: (state) => parseBlocks(state.doc.iterLines()),
  update: (blocks, tr) => {
    if (!tr.docChanged) return blocks;
    const found = parseBlocks(tr.state.doc.iterLines());
    return sameBlocks(blocks, found) ? blocks : found;
  },
});

function sameBlocks(a: readonly Block[], b: readonly Block[]): boolean {
  return a.length === b.length && a.every((x, i) => x.start === b[i].start && x.base === b[i].base && x.separator === b[i].separator && x.end === b[i].end);
}

/** The change that resolves `block` by `action`, as `blocks.ts`'s `applyToText` does. */
function blockChange(state: EditorState, block: Block, action: BlockAction) {
  const { doc } = state;
  const line = (n: number) => doc.line(n + 1);
  const part = (from: number, to: number) => {
    const out: string[] = [];
    for (let n = from; n < to; n++) out.push(line(n).text);
    return out;
  };
  const ours = part(block.start + 1, block.base ?? block.separator);
  const theirs = part(block.separator + 1, block.end);
  const lines = action === "ours" ? ours : action === "theirs" ? theirs : action === "both" ? [...ours, ...theirs] : [...theirs, ...ours];
  if (lines.length > 0) return { from: line(block.start).from, to: line(block.end).to, insert: Text.of(lines) };
  if (block.end + 1 < doc.lines) return { from: line(block.start).from, to: line(block.end + 1).from };
  if (block.start > 0) return { from: line(block.start - 1).to, to: line(block.end).to };
  return { from: 0, to: doc.length };
}

/** Resolves block `index` by `action`; false when there is no such block. */
export function takeBlock(view: EditorView, index: number, action: BlockAction): boolean {
  const block = view.state.field(blockField)[index];
  if (!block) return false;
  const change = blockChange(view.state, block, action);
  view.dispatch({
    changes: change,
    selection: EditorSelection.cursor(change.from),
    annotations: isolateHistory.of("full"),
    userEvent: "input.conflict",
    scrollIntoView: true,
  });
  return true;
}

/**
 * Moves the cursor to the next block after it (`1`) or the previous one before it
 * (`-1`), wrapping round at the end, and scrolls it to the middle. Returns its index.
 */
export function moveToBlock(view: EditorView, direction: 1 | -1): number {
  const blocks = view.state.field(blockField);
  if (blocks.length === 0) return -1;
  const line = view.state.doc.lineAt(view.state.selection.main.head).number - 1;
  let index: number;
  if (direction === 1) {
    index = blocks.findIndex((b) => b.start > line);
    if (index < 0) index = 0;
  } else {
    index = blocks.length - 1;
    while (index >= 0 && blocks[index].end >= line) index--;
    if (index < 0) index = blocks.length - 1;
  }
  revealBlock(view, index, true);
  return index;
}

/** Scrolls block `index` to the middle; `select`: and puts the cursor at its start. */
export function revealBlock(view: EditorView, index: number, select: boolean): void {
  const block = view.state.field(blockField)[index];
  if (!block) return;
  const from = view.state.doc.line(block.start + 1).from;
  view.dispatch({
    selection: select ? EditorSelection.cursor(from) : undefined,
    effects: EditorView.scrollIntoView(from, { y: "center" }),
  });
}

/** The line of actions above a block. */
class ActionLine extends WidgetType {
  constructor(
    readonly index: number,
    readonly count: number,
    readonly labels: { ours: string; theirs: string },
  ) {
    super();
  }
  eq(other: WidgetType) {
    return other instanceof ActionLine && other.index === this.index && other.count === this.count && other.labels === this.labels;
  }
  toDOM(view: EditorView) {
    const row = document.createElement("div");
    row.className = "mg-block-actions";
    row.contentEditable = "false";
    row.setAttribute("role", "group");
    row.setAttribute("aria-label", `Conflict ${this.index + 1} of ${this.count}`);
    BLOCK_ACTIONS.forEach((action, i) => {
      if (i > 0) row.append(document.createTextNode(" · "));
      const button = document.createElement("button");
      button.type = "button";
      button.className = "mg-block-action";
      button.textContent = actionLabel(action, this.labels);
      button.addEventListener("click", () => {
        // The block is found from where the line is drawn now, not from when it was made.
        const at = view.state.doc.lineAt(view.posAtDOM(row)).number - 1;
        const index = blockAt(view.state.field(blockField), at);
        if (index >= 0 && takeBlock(view, index, action)) view.focus();
      });
      row.append(button);
    });
    return row;
  }
  ignoreEvent() {
    return true;
  }
}

const oursLine = Decoration.line({ class: "mg-ours" });
const baseLine = Decoration.line({ class: "mg-base" });
const theirsLine = Decoration.line({ class: "mg-theirs" });

/** The side lines of the blocks in view, tinted. */
const sideTint = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = tint(view);
    }
    update(update: ViewUpdate) {
      if (update.docChanged || update.viewportChanged) this.decorations = tint(update.view);
    }
  },
  { decorations: (p) => p.decorations },
);

function tint(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  const blocks = view.state.field(blockField);
  const { doc } = view.state;
  for (const { from, to } of view.visibleRanges) {
    const first = doc.lineAt(from).number - 1;
    const last = doc.lineAt(to).number - 1;
    for (let n = first; n <= last; n++) {
      const index = blockAt(blocks, n);
      if (index < 0) continue;
      const b = blocks[index];
      if (n === b.start || n === b.base || n === b.separator || n === b.end) continue;
      const deco = n < (b.base ?? b.separator) ? oursLine : n < b.separator ? baseLine : theirsLine;
      const start = doc.line(n + 1).from;
      builder.add(start, start, deco);
    }
  }
  return builder.finish();
}

/** The block features of the conflict editor's text editor. */
export function conflictBlocks(hooks: { current: ConflictHooks }): Extension {
  const labels = hooks.current.labels;
  const actionLines = EditorView.decorations.compute([blockField], (state) => {
    const blocks = state.field(blockField);
    const builder = new RangeSetBuilder<Decoration>();
    blocks.forEach((b, index) => {
      const from = state.doc.line(b.start + 1).from;
      builder.add(from, from, Decoration.widget({ widget: new ActionLine(index, blocks.length, labels), block: true, side: -1 }));
    });
    return builder.finish();
  });
  let cursorBlock = -2;
  const report = EditorView.updateListener.of((update) => {
    const blocks = update.state.field(blockField);
    if (blocks !== update.startState.field(blockField)) hooks.current.onBlocks(blocks);
    if (update.selectionSet || update.docChanged) {
      const index = blockAt(blocks, update.state.doc.lineAt(update.state.selection.main.head).number - 1);
      if (index !== cursorBlock) {
        cursorBlock = index;
        hooks.current.onCursorBlock?.(index);
      }
    }
  });
  return [blockField, actionLines, sideTint, report, blockTheme];
}

const blockTheme = EditorView.theme({
  ".mg-ours": { backgroundColor: "color-mix(in srgb, var(--mg-diff-add) 70%, transparent)" },
  ".mg-base": { backgroundColor: "color-mix(in srgb, var(--mg-fg-muted) 10%, transparent)" },
  ".mg-theirs": { backgroundColor: "color-mix(in srgb, var(--mg-accent) 12%, transparent)" },
  ".mg-block-actions": {
    padding: "1px 12px 1px 6px",
    color: "var(--mg-fg-muted)",
    fontFamily: "var(--mg-font-ui)",
    fontSize: "11px",
  },
  ".mg-block-action": { color: "var(--mg-accent)", padding: "0 2px", borderRadius: "3px" },
  ".mg-block-action:hover": { textDecoration: "underline" },
  ".mg-block-action:focus-visible": { outline: "2px solid var(--mg-accent)", outlineOffset: "1px" },
});
