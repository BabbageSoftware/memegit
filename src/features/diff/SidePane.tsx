/**
 * The upper panes of the conflict editor's side-by-side view (loaded with the editors,
 * in their chunk): each is the file as one side has it, read-only (CodeMirror), or says
 * why it cannot be (`Deleted on this side.`, binary, too large, not UTF-8). Each conflict
 * block of the result is marked where it is in this side's text and has `Take` beside
 * it; choosing a block here (a click or the cursor on its lines) tells the editor,
 * which scrolls the other panes to it, and a block chosen elsewhere is scrolled to here.
 *
 * Where a block is in this side is found from the result's text (`blocks.ts`'s
 * `locateBlocks`: the block's part for this side, looked for in order), with no Git
 * process. It is found again whenever the result's blocks change; a block resolved in
 * the result is no longer a block, so its mark and its `Take` leave this pane, and the
 * side's text stays as it is. A part edited by hand in the result is not found, so it
 * has no mark here.
 */
import { EditorState, RangeSetBuilder, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, highlightSpecialChars, lineNumbers, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";
import { useEffect, useMemo, useRef } from "react";
import type { ConflictSides } from "../../ipc/bindings";
import { actionLabel, type Block, type Located, locateBlocks } from "../conflicts/blocks";

/** What one upper pane is given. */
export type SidePaneProps = {
  /** The side's text. */
  text: string;
  /** Which side the pane shows. */
  side: "ours" | "theirs";
  /** The side names (`labels.ts`); this side's is the pane's accessible name. */
  labels: { ours: string; theirs: string };
  /** The result's blocks, and its lines they were found in. */
  blocks: readonly Block[];
  /** The result's lines as they are now, read only when the located blocks are worked out again. */
  lines: () => readonly string[];
  /** Changes when the result's text changed since: the marks are worked out again. */
  revision: number;
  /** The button beside a block: `Take ▸` on the left, `◂ Take` on the right. */
  take: string;
  /** `Take` beside block `index` was pressed. */
  onTake: (index: number) => void;
  /** The cursor moved onto block `index`'s lines in this pane (a click or a key). */
  onChoose: (index: number) => void;
  /** The block chosen last, and where: this pane scrolls to it when it was chosen elsewhere. */
  chosen: { index: number; from: string; seq: number } | null;
};

/** What the two upper panes are given; each callback is told which side it came from. */
export type SidePanesProps = {
  /** The two sides as read; a sentence when reading them failed; null while they are read. */
  sides: ConflictSides | string | null;
  /** The side names (`labels.ts`): each pane's heading and accessible name. */
  labels: { ours: string; theirs: string };
  /** The result's blocks. */
  blocks: readonly Block[];
  /** The result's lines as they are now. */
  lines: () => readonly string[];
  /** Changes when the result's text changed. */
  revision: number;
  /** `Take` beside block `index` in `side`'s pane was pressed. */
  onTake: (index: number, side: "ours" | "theirs") => void;
  /** Block `index` was chosen in `side`'s pane. */
  onChoose: (index: number, side: "ours" | "theirs") => void;
  /** The block chosen last, and where. */
  chosen: SidePaneProps["chosen"];
};

/** Both upper panes, side by side, each under its side's name. */
export function SidePanes({ sides, labels, blocks, lines, revision, onTake, onChoose, chosen }: SidePanesProps) {
  const pane = (side: "ours" | "theirs") => {
    const note = (text: string) => <p className="px-3 py-1 text-xs text-fg-muted">{text}</p>;
    if (sides === null) return note(`Reading ${labels[side]}…`);
    if (typeof sides === "string") return note(sides);
    const shown = sides[side];
    if (shown === "Absent") return note("Deleted on this side.");
    if (shown.CannotShow !== undefined) return note(shown.CannotShow);
    return (
      <SidePane
        text={shown.Text}
        side={side}
        labels={labels}
        blocks={blocks}
        lines={lines}
        revision={revision}
        take={side === "ours" ? "Take ▸" : "◂ Take"}
        onTake={(index) => onTake(index, side)}
        onChoose={(index) => onChoose(index, side)}
        chosen={chosen}
      />
    );
  };
  return (
    <div className="flex h-full min-h-0">
      {(["ours", "theirs"] as const).map((side) => (
        <section key={side} aria-label={labels[side]} className={`flex min-w-0 flex-1 flex-col ${side === "ours" ? "border-r border-line" : ""}`}>
          <h3 className="shrink-0 border-b border-line px-3 py-px text-xs font-medium text-fg-muted">{labels[side]}</h3>
          <div className="min-h-0 flex-1">{pane(side)}</div>
        </section>
      ))}
    </div>
  );
}

/** What a pane marks: where each block of the result is in this side (null: not found), and the `Take` button's text and accessible name. */
type Marks = { located: (Located | null)[]; take: string; takeName: string };

/** Hands a pane's view new marks, when the blocks, the result or the side's text change. */
const setMarks = StateEffect.define<Marks>();

/** The marks in force in a pane's view; changed only by `setMarks`. */
const marksField = StateField.define<Marks>({
  create: () => ({ located: [], take: "", takeName: "" }),
  update: (marks, tr) => tr.effects.reduce((m, e) => (e.is(setMarks) ? e.value : m), marks),
});

/**
 * One side's text in a read-only CodeMirror view, its located blocks marked and each with
 * `Take`. The view is built again only when the text or the label changes; new marks are
 * dispatched into it, and only a new choice made elsewhere scrolls it.
 */
export default function SidePane({ text, side, labels, blocks, lines, revision, take, onTake, onChoose, chosen }: SidePaneProps) {
  const label = labels[side];
  // What the button does, for its accessible name: `Take current branch`.
  const takeName = actionLabel(side, labels);
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const actions = useRef({ onTake, onChoose });
  actions.current = { onTake, onChoose };
  // Split as CodeMirror splits it, so no line handed to the view holds a line break.
  const sideLines = useMemo(() => text.split(/\r\n?|\n/), [text]);
  // `lines` reads the result as it is now; the blocks or the revision say it changed.
  const located = useMemo(() => locateBlocks(sideLines, lines(), blocks, side), [sideLines, blocks, side, revision]);
  const locatedNow = useRef(located);
  locatedNow.current = located;

  useEffect(() => {
    const v = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc: text,
        extensions: [
          EditorState.readOnly.of(true),
          // Editable only so the cursor can move by keyboard; read-only keeps the text.
          EditorView.editable.of(true),
          lineNumbers(),
          highlightSpecialChars({ addSpecialChars: /[\u202a-\u202e\u2066-\u2069]/ }),
          EditorView.contentAttributes.of({ "aria-label": label, "aria-readonly": "true" }),
          marksField,
          EditorView.decorations.compute([marksField], (state) => takeLines(state, (i) => actions.current.onTake(i))),
          markedLines,
          EditorView.updateListener.of((update) => {
            if (!update.selectionSet || update.docChanged) return;
            const line = update.state.doc.lineAt(update.state.selection.main.head).number - 1;
            const index = locatedNow.current.findIndex((l) => l !== null && (l.from === l.to ? l.from === line : l.from <= line && line < l.to));
            if (index >= 0) actions.current.onChoose(index);
          }),
          paneTheme,
        ],
      }),
    });
    view.current = v;
    return () => {
      view.current = null;
      v.destroy();
    };
  }, [text, label]);

  useEffect(() => {
    view.current?.dispatch({ effects: setMarks.of({ located, take, takeName }) });
  }, [located, take, takeName, sideLines, label]);

  useEffect(() => {
    const v = view.current;
    const at = chosen && chosen.from !== side ? located[chosen.index] : null;
    if (!v || !at) return;
    const pos = v.state.doc.line(Math.min(at.from, v.state.doc.lines - 1) + 1).from;
    v.dispatch({ effects: EditorView.scrollIntoView(pos, { y: "center" }) });
    // Only a new choice scrolls, not a change of the blocks.
  }, [chosen?.seq]);

  return <div ref={host} className="h-full min-h-0" />;
}

/** The `Take` line above each located block. */
class TakeLine extends WidgetType {
  /** The `Take` line of located block `index`: the button's text, its accessible name, and what a press does. */
  constructor(
    readonly index: number,
    readonly take: string,
    readonly name: string,
    readonly onTake: (index: number) => void,
  ) {
    super();
  }
  /** Equal for the same block, text and name: CodeMirror then keeps the drawn line. */
  eq(other: WidgetType) {
    return other instanceof TakeLine && other.index === this.index && other.take === this.take && other.name === this.name;
  }
  /** The line with its one button. */
  toDOM() {
    const row = document.createElement("div");
    row.className = "mg-take-line";
    row.contentEditable = "false";
    const button = document.createElement("button");
    button.type = "button";
    button.className = "mg-take";
    button.textContent = this.take;
    button.setAttribute("aria-label", `${this.name}, conflict ${this.index + 1}`);
    button.addEventListener("click", () => this.onTake(this.index));
    row.append(button);
    return row;
  }
  /** The editor ignores every event inside the line: they are its button's. */
  ignoreEvent() {
    return true;
  }
}

/** A `Take` line above each located block (below the last line for a part at the very end of the side). */
function takeLines(state: EditorState, onTake: (index: number) => void): DecorationSet {
  const { located, take, takeName } = state.field(marksField);
  const builder = new RangeSetBuilder<Decoration>();
  located.forEach((l, index) => {
    if (!l) return;
    // A part at the very end of the side is drawn below its last line.
    const end = l.from >= state.doc.lines;
    const pos = end ? state.doc.length : state.doc.line(l.from + 1).from;
    builder.add(pos, pos, Decoration.widget({ widget: new TakeLine(index, take, takeName, onTake), block: true, side: end ? 1 : -1 }));
  });
  return builder.finish();
}

/** The tint of a located block's line, made once. */
const markedLine = Decoration.line({ class: "mg-side-block" });

/** The located blocks' lines in view, marked. */
const markedLines = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = marked(view);
    }
    update(update: ViewUpdate) {
      if (update.viewportChanged || update.transactions.some((t) => t.effects.some((e) => e.is(setMarks)))) this.decorations = marked(update.view);
    }
  },
  { decorations: (p) => p.decorations },
);

/** The located blocks' lines among the lines in view only. */
function marked(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  const { located } = view.state.field(marksField);
  const { doc } = view.state;
  const ranges = located.filter((l): l is Located => l !== null && l.to > l.from);
  let r = 0;
  for (const { from, to } of view.visibleRanges) {
    const first = doc.lineAt(from).number - 1;
    const last = doc.lineAt(to).number - 1;
    while (r < ranges.length && ranges[r].to <= first) r++;
    for (let i = r; i < ranges.length && ranges[i].from <= last; i++) {
      for (let n = Math.max(first, ranges[i].from); n < Math.min(last + 1, ranges[i].to); n++) {
        const pos = doc.line(n + 1).from;
        builder.add(pos, pos, markedLine);
      }
    }
  }
  return builder.finish();
}

/** A pane's look, from the theme's variables, as the diff editor's. */
const paneTheme = EditorView.theme({
  "&": { height: "100%", backgroundColor: "var(--mg-bg)", color: "var(--mg-fg)", fontSize: "12px" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--mg-font-mono)", lineHeight: "1.55", overflow: "auto" },
  ".cm-content": { padding: "0", caretColor: "var(--mg-fg)" },
  ".cm-content:focus-visible": { outline: "2px solid var(--mg-accent)", outlineOffset: "-2px" },
  ".cm-line": { padding: "0 12px 0 6px" },
  ".cm-gutters": { backgroundColor: "var(--mg-surface)", color: "var(--mg-fg-muted)", borderRight: "1px solid var(--mg-border)" },
  ".cm-gutterElement": { padding: "0 6px", textAlign: "right", fontVariantNumeric: "tabular-nums" },
  ".cm-specialChar": { color: "var(--mg-accent)" },
  ".mg-side-block": { backgroundColor: "color-mix(in srgb, var(--mg-accent) 14%, transparent)" },
  ".mg-take-line": {
    display: "flex",
    justifyContent: "flex-end",
    padding: "1px 12px 1px 6px",
    borderTop: "1px solid var(--mg-border)",
    backgroundColor: "var(--mg-surface)",
  },
  ".mg-take": {
    border: "1px solid var(--mg-border)",
    borderRadius: "3px",
    padding: "0 6px",
    color: "var(--mg-fg)",
    backgroundColor: "var(--mg-bg)",
    fontFamily: "var(--mg-font-ui)",
    fontSize: "11px",
  },
  ".mg-take:focus-visible": { outline: "2px solid var(--mg-accent)", outlineOffset: "1px" },
  "&.cm-editor ::selection, & .cm-selectionBackground": { backgroundColor: "var(--mg-selection)" },
});
