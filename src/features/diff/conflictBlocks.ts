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
import { EditorSelection, type EditorState, type Extension, RangeSetBuilder, StateField, Text, type TransactionSpec } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";
import { actionLabel, BLOCK_ACTIONS, blockAt, type Block, type BlockAction, blockEdit, type Conflicts, parseConflicts } from "../conflicts/blocks";

/** What the conflict editor hears from, and tells, its text editor's blocks; read through a ref, so a new callback rebuilds nothing. */
export type ConflictHooks = {
  /** The side names (`labels.ts`). */
  labels: { ours: string; theirs: string };
  /**
   * The blocks changed (taken, typed, undone), or the count of marker lines in no block
   * did; also called once at the start.
   */
  onBlocks: (blocks: readonly Block[], unread: number) => void;
  /** The cursor moved into block `index` (or out of every block: -1). */
  onCursorBlock?: (index: number) => void;
};

/**
 * The blocks of the text (and the count of marker lines in none), found again whenever it
 * changes. When nothing moved (typing inside a line), the field keeps the same value, so
 * nothing that follows the blocks does any work.
 */
export const conflictsField = StateField.define<Conflicts>({
  create: (state) => parseConflicts(state.doc.iterLines()),
  update: (was, tr) => {
    if (!tr.docChanged) return was;
    const found = parseConflicts(tr.state.doc.iterLines());
    return found.unread === was.unread && sameBlocks(was.blocks, found.blocks) ? was : found;
  },
});

/** The field's blocks. */
export const blocksOf = (state: EditorState): readonly Block[] => state.field(conflictsField).blocks;

/** Whether two lists of blocks have the same marker lines, block for block. */
function sameBlocks(a: readonly Block[], b: readonly Block[]): boolean {
  return a.length === b.length && a.every((x, i) => x.start === b[i].start && x.base === b[i].base && x.separator === b[i].separator && x.end === b[i].end);
}

/**
 * The transaction that resolves block `index` by `action` (`blocks.ts`'s `blockEdit`,
 * the one replacement), as its own undo step; null when there is no such block.
 */
export function applyBlock(state: EditorState, index: number, action: BlockAction): TransactionSpec | null {
  const block = blocksOf(state)[index];
  if (!block) return null;
  const { doc } = state;
  const lineDoc = { lines: doc.lines, line: (n: number) => doc.line(n + 1).text, start: (n: number) => doc.line(n + 1).from, end: (n: number) => doc.line(n + 1).to, length: doc.length };
  const edit = blockEdit(lineDoc, block, action);
  return {
    changes: { from: edit.from, to: edit.to, insert: edit.insert.length > 0 ? Text.of(edit.insert) : "" },
    selection: EditorSelection.cursor(edit.from),
    annotations: isolateHistory.of("full"),
    userEvent: "input.conflict",
    scrollIntoView: true,
  };
}

/** Resolves block `index` by `action`; false when there is no such block. */
export function takeBlock(view: EditorView, index: number, action: BlockAction): boolean {
  const spec = applyBlock(view.state, index, action);
  if (!spec) return false;
  view.dispatch(spec);
  return true;
}

/**
 * Moves the cursor to the next block after it (`1`) or the previous one before it
 * (`-1`), wrapping round at the end, and scrolls it to the middle. Returns its index.
 */
export function moveToBlock(view: EditorView, direction: 1 | -1): number {
  const blocks = blocksOf(view.state);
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
  const block = blocksOf(view.state)[index];
  if (!block) return;
  const from = view.state.doc.line(block.start + 1).from;
  view.dispatch({
    selection: select ? EditorSelection.cursor(from) : undefined,
    effects: EditorView.scrollIntoView(from, { y: "center" }),
  });
}

/** The line of actions above a block. */
class ActionLine extends WidgetType {
  /** The action line of block `index` of `count`, with the side names its buttons say. */
  constructor(
    readonly index: number,
    readonly count: number,
    readonly labels: { ours: string; theirs: string },
  ) {
    super();
  }
  /** Equal for the same place, count and the same names object: CodeMirror then keeps the drawn line. */
  eq(other: WidgetType) {
    return other instanceof ActionLine && other.index === this.index && other.count === this.count && other.labels === this.labels;
  }
  /** The line's group of buttons; a press finds its block from where the line is drawn then. */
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
        const index = blockAt(blocksOf(view.state), at);
        if (index >= 0 && takeBlock(view, index, action)) view.focus();
      });
      row.append(button);
    });
    return row;
  }
  /** The editor ignores every event inside the line: they are its buttons'. */
  ignoreEvent() {
    return true;
  }
}

/** The tint of a line on our side of a block, made once. */
const oursLine = Decoration.line({ class: "mg-ours" });
/** The tint of a line of the base (between `|||||||` and `=======`), made once. */
const baseLine = Decoration.line({ class: "mg-base" });
/** The tint of a line on their side of a block, made once. */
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

/** The tinted side lines among the lines in view (marker lines are not tinted). */
function tint(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  const blocks = blocksOf(view.state);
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
  const actionLines = EditorView.decorations.compute([conflictsField], (state) => {
    const blocks = blocksOf(state);
    const builder = new RangeSetBuilder<Decoration>();
    blocks.forEach((b, index) => {
      const from = state.doc.line(b.start + 1).from;
      builder.add(from, from, Decoration.widget({ widget: new ActionLine(index, blocks.length, labels), block: true, side: -1 }));
    });
    return builder.finish();
  });
  let cursorBlock = -2;
  const report = EditorView.updateListener.of((update) => {
    const found = update.state.field(conflictsField);
    const blocks = found.blocks;
    if (found !== update.startState.field(conflictsField)) hooks.current.onBlocks(blocks, found.unread);
    if (update.selectionSet || update.docChanged) {
      const index = blockAt(blocks, update.state.doc.lineAt(update.state.selection.main.head).number - 1);
      if (index !== cursorBlock) {
        cursorBlock = index;
        hooks.current.onCursorBlock?.(index);
      }
    }
  });
  return [conflictsField, actionLines, sideTint, report, blockTheme];
}

/** The blocks' look: the three sides' tints and the action lines, from the theme's variables. */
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
  ".mg-block-action:hover": { backgroundColor: "var(--mg-raised)" },
  ".mg-block-action:focus-visible": { outline: "2px solid var(--mg-accent)", outlineOffset: "1px" },
});
