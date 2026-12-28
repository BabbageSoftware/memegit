/**
 * The diff editor: one read-only CodeMirror view over a diff document, and the text
 * editor the conflict editor edits a file in. The door to CodeMirror: it and the files
 * that use CodeMirror beside it (`conflictBlocks.ts`, `SidePane.tsx`) are loaded with
 * `React.lazy` through `editorChunk.ts` (`chunk.ts`), so their code stays out of the
 * first bundle until an editor is shown. Each view is created on mount and destroyed on
 * unmount, never hidden and kept.
 *
 * With `onSelectionChange` the diff can be selected (still never changed), by mouse or
 * keyboard, and every change of selection reports the document lines it covers.
 *
 * With `hunks` each hunk starts with a header line (its text, and a button that acts on
 * the whole hunk: staging or unstaging it), drawn as a block above its first line.
 *
 * With `blame` a gutter left of the line numbers shows which commit owns each block of
 * lines (`blameGutter.ts`). It comes and goes without the view being built again: the
 * text is shown first, and blame fills in when it arrives.
 */
import { defaultKeymap, history, historyKeymap, selectAll } from "@codemirror/commands";
import { EditorState, RangeSetBuilder, Text } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  gutter,
  GutterMarker,
  highlightSpecialChars,
  keymap,
  lineNumbers,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { useEffect, useImperativeHandle, useRef, type Ref } from "react";
import { diffPainted } from "../../measure/measure";
import { blameCompartment, blameExtension, type BlameView } from "./blameGutter";
import type { BlockAction } from "../conflicts/blocks";
import { conflictBlocks, conflictsField, type ConflictHooks, moveToBlock, revealBlock, takeBlock } from "./conflictBlocks";
import type { LineMeta } from "./toDocument";

/** What `DiffView` hands the diff editor. */
type Props = {
  /** The document: one line per diff line (`toDocument`). */
  text: string;
  /** Each document line's meta, index for index: numbers, sign, colour, hunk. */
  lineMeta: LineMeta[];
  /** The editor's accessible name. */
  label?: string;
  /**
   * Makes the lines selectable and reports each new selection as the first and last
   * document line it covers (0-based); a cursor covers its own line.
   */
  onSelectionChange?: (fromLine: number, toLine: number) => void;
  /** A header above each hunk, with a button acting on it. */
  hunks?: HunkHeaders;
  /** The blame gutter's blame and what it reports; absent or null: no gutter. */
  blame?: BlameView | null;
};

/** The hunks' header lines and what their buttons do. */
export type HunkHeaders = {
  /** Each hunk's header text, in hunk order. */
  headers: string[];
  /** The button's label: "Stage hunk". */
  action: string;
  /** A hunk's button was pressed (not while `busy`): act on hunk `hunk`. */
  onHunk: (hunk: number) => void;
  /** The button waits. */
  busy: boolean;
  /** Why it waits (a write of the repository runs: the write gate's reason), its tip then; null or absent when not said. */
  why?: string | null;
};

/** Chooses `blame`'s block at `view`'s cursor; false (the key not used) with no blame or no block there. */
function pickBlockAtCursor(view: EditorView, blame: BlameView | null): boolean {
  if (!blame) return false;
  const line = view.state.doc.lineAt(view.state.selection.main.head).number - 1;
  const block = blame.layout.blockOf[line] ?? -1;
  if (block < 0) return false;
  blame.onPick(block);
  return true;
}

/**
 * The read-only diff of one file in a CodeMirror view: old and new line numbers, signs, line
 * colours, a spoken kind per changed line, and the hunks' headers when given. The view is built
 * again when the document, its meta, the label, whether it is selectable or the headers change;
 * a change of `busy` (or `why`) only enables or disables the hunk buttons, and sets their tip, in place.
 * With blame shown, ⌥B (Alt+B) chooses the block at the cursor.
 */
export default function DiffEditor({ text, lineMeta, label = "Diff", onSelectionChange, hunks, blame = null }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const blameSlot = useRef(blameCompartment());
  const blameNow = useRef(blame);
  blameNow.current = blame;
  const report = useRef(onSelectionChange);
  report.current = onSelectionChange;
  const selectable = onSelectionChange !== undefined;
  const hunkState = useRef({ onHunk: hunks?.onHunk, busy: hunks?.busy ?? false, why: hunks?.why ?? null });
  hunkState.current = { onHunk: hunks?.onHunk, busy: hunks?.busy ?? false, why: hunks?.why ?? null };
  const headers = hunks?.headers;
  const action = hunks?.action;

  // The hunk buttons wait while a line operation runs; widgets drawn later read it too.
  useEffect(() => {
    for (const b of host.current?.querySelectorAll<HTMLButtonElement>(".mg-hunk-action") ?? []) waitShown(b, hunkState.current);
  }, [hunks?.busy, hunks?.why]);

  useEffect(() => {
    // Split on `\n` only: a lone `\r` inside a line stays in it, so the document keeps
    // exactly one line per entry of `lineMeta`.
    const doc = Text.of(text.split("\n"));
    const built = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc,
        extensions: [
          EditorState.lineSeparator.of("\n"),
          EditorState.readOnly.of(true),
          // Editable only so the text can be selected; read-only keeps it unchanged.
          EditorView.editable.of(selectable),
          selectable ? selectionReporter((from, to) => report.current?.(from, to)) : [],
          // Select All selects the diff, never the page around it.
          keymap.of([
            { key: "Mod-a", run: selectAll },
            // Chooses the blame block at the cursor, as a click on its gutter entry does.
            { key: "Alt-b", run: (v) => pickBlockAtCursor(v, blameNow.current) },
          ]),
          // Control characters and every bidirectional embedding, override and isolate
          // (U+202A–202E, U+2066–2069; CodeMirror's default misses some) are shown as
          // visible marks, never left to reorder or hide text from the reviewer.
          highlightSpecialChars({ addSpecialChars: /[\u202a-\u202e\u2066-\u2069]/ }),
          EditorView.contentAttributes.of({ tabindex: "0", "aria-label": label, "aria-readonly": "true" }),
          blameSlot.current.of(blameExtension(blameNow.current)),
          numberGutter("mg-old-no", lineMeta, (m) => m.oldNo),
          numberGutter("mg-new-no", lineMeta, (m) => m.newNo),
          signGutter(lineMeta),
          EditorView.decorations.of(lineDecorations(doc, lineMeta)),
          headers && action ? EditorView.decorations.of(hunkHeaders(doc, lineMeta, headers, action, hunkState)) : [],
          diffTheme,
          selectable ? caretTheme : [],
        ],
      }),
    });
    view.current = built;
    diffPainted();
    return () => {
      view.current = null;
      built.destroy();
    };
  }, [text, lineMeta, label, selectable, headers, action]);

  // Blame arriving, a block chosen, or blame turned off: only the gutter is replaced.
  useEffect(() => {
    const v = view.current;
    if (!v) return;
    v.dispatch({ effects: blameSlot.current.reconfigure(blameExtension(blame)) });
  }, [blame]);

  return <div ref={host} className="h-full" />;
}

/**
 * Reports the document lines the main selection covers whenever it changes. A selection
 * that ends at the very start of a line does not cover that line.
 */
function selectionReporter(report: (fromLine: number, toLine: number) => void) {
  return EditorView.updateListener.of((update) => {
    if (!update.selectionSet) return;
    const { doc, selection } = update.state;
    const { from, to } = selection.main;
    const first = doc.lineAt(from);
    let last = doc.lineAt(to);
    if (to > from && to === last.from && last.number > first.number) last = doc.line(last.number - 1);
    report(first.number - 1, last.number - 1);
  });
}

/** A gutter marker that is only text (a line number or a sign); equal markers are not redrawn. */
class TextMarker extends GutterMarker {
  /** A marker showing `text`. */
  constructor(readonly text: string) {
    super();
  }
  /** Equal when the text is: CodeMirror then keeps the drawn marker. */
  eq(other: GutterMarker) {
    return other instanceof TextMarker && other.text === this.text;
  }
  /** The marker's text node. */
  toDOM() {
    return document.createTextNode(this.text);
  }
}

/** The meta of the document line that block `from` starts. */
function metaAt(view: EditorView, from: number, lineMeta: LineMeta[]): LineMeta | undefined {
  return lineMeta[view.state.doc.lineAt(from).number - 1];
}

/** A gutter of line numbers for one side; markers are made only for lines in view. */
function numberGutter(className: string, lineMeta: LineMeta[], number: (m: LineMeta) => number | null) {
  const widest = lineMeta.reduce((max, m) => Math.max(max, number(m) ?? 0), 0);
  return gutter({
    class: className,
    lineMarker: (view, line) => {
      const n = metaAt(view, line.from, lineMeta);
      const value = n ? number(n) : null;
      return value === null ? null : new TextMarker(String(value));
    },
    initialSpacer: () => new TextMarker("9".repeat(String(widest).length)),
  });
}

/** Each line kind's sign in the sign gutter. */
const SIGNS: Record<LineMeta["kind"], string> = { Add: "+", Del: "−", Context: "" };

/** The gutter of `+` and `−` signs; a context line has none. Markers are made only for lines in view. */
function signGutter(lineMeta: LineMeta[]) {
  return gutter({
    class: "mg-sign",
    lineMarker: (view, line) => {
      const m = metaAt(view, line.from, lineMeta);
      return m && m.kind !== "Context" ? new TextMarker(SIGNS[m.kind]) : null;
    },
    initialSpacer: () => new TextMarker("+"),
  });
}

/** One line decoration per set of classes, made once and shared by every line and every diff. */
const lineDecorationCache = new Map<string, Decoration>();

/**
 * What a screen reader is told at the start of an added or deleted line: the gutters' signs
 * and the lines' colours do not reach it. Not part of the document, so a selection or a copy
 * leaves it out.
 */
class SpokenKind extends WidgetType {
  /** The words said before the line's text. */
  constructor(readonly text: string) {
    super();
  }
  /** Equal when the words are: CodeMirror then keeps the drawn widget. */
  eq(other: SpokenKind) {
    return other.text === this.text;
  }
  /** A visually hidden span holding the words. */
  toDOM() {
    const span = document.createElement("span");
    span.className = "sr-only";
    span.textContent = this.text;
    return span;
  }
}
/** The spoken kind of an added and a deleted line, made once. */
const SPOKEN: Partial<Record<LineMeta["kind"], Decoration>> = {
  Add: Decoration.widget({ widget: new SpokenKind("Added line: "), side: -1 }),
  Del: Decoration.widget({ widget: new SpokenKind("Deleted line: "), side: -1 }),
};

/** One line decoration per added, deleted, hunk-starting or unterminated line; an added or deleted one is also spoken. */
function lineDecorations(doc: Text, lineMeta: LineMeta[]): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  lineMeta.forEach((m, i) => {
    const classes = [
      m.kind === "Add" ? "mg-add" : m.kind === "Del" ? "mg-del" : "",
      m.hunkStart ? "mg-hunk-start" : "",
      m.noNewline ? "mg-no-newline" : "",
    ]
      .filter(Boolean)
      .join(" ");
    if (!classes || i >= doc.lines) return;
    let deco = lineDecorationCache.get(classes);
    if (!deco) lineDecorationCache.set(classes, (deco = Decoration.line({ class: classes })));
    const from = doc.line(i + 1).from;
    builder.add(from, from, deco);
    const spoken = SPOKEN[m.kind];
    if (spoken) builder.add(from, from, spoken);
  });
  return builder.finish();
}

/** What a hunk button reads of the hunks: what it does, whether it waits, and why. */
type HunkState = { onHunk?: (hunk: number) => void; busy: boolean; why: string | null };

/** Shows on hunk button `b` whether it waits (disabled) and why (its tip). */
function waitShown(b: HTMLButtonElement, state: HunkState) {
  b.disabled = state.busy;
  if (state.busy && state.why) b.title = state.why;
  else b.removeAttribute("title");
}

/** One hunk's header: its text and a button acting on the whole hunk. */
class HunkHeader extends WidgetType {
  /** The header of hunk `hunk`: its words, its button's label, and the hunks' state read when the button is pressed. */
  constructor(
    readonly hunk: number,
    readonly text: string,
    readonly action: string,
    readonly state: { current: HunkState },
  ) {
    super();
  }
  /** Equal for the same hunk, words and label: CodeMirror then keeps the drawn header (its button reads `state` when pressed). */
  eq(other: WidgetType) {
    return other instanceof HunkHeader && other.hunk === this.hunk && other.text === this.text && other.action === this.action;
  }
  /** The header's row: its words, then its button, disabled while `busy`. */
  toDOM() {
    const row = document.createElement("div");
    row.className = "mg-hunk-header";
    row.contentEditable = "false";
    const text = document.createElement("span");
    text.className = "mg-hunk-text";
    text.textContent = this.text;
    const button = document.createElement("button");
    button.type = "button";
    button.className = "mg-hunk-action";
    button.textContent = this.action;
    button.setAttribute("aria-label", `${this.action} ${this.hunk + 1}: ${this.text}`);
    waitShown(button, this.state.current);
    button.addEventListener("click", () => {
      if (!this.state.current.busy) this.state.current.onHunk?.(this.hunk);
    });
    row.append(text, button);
    return row;
  }
  /** The editor ignores every event inside the header: they are its button's. */
  ignoreEvent() {
    return true;
  }
}

/** A header block above the first line of each hunk. */
function hunkHeaders(
  doc: Text,
  lineMeta: LineMeta[],
  headers: string[],
  action: string,
  state: { current: HunkState },
): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  lineMeta.forEach((m, i) => {
    if (m.line !== 0 || i >= doc.lines || headers[m.hunk] === undefined) return;
    const from = doc.line(i + 1).from;
    builder.add(from, from, Decoration.widget({ widget: new HunkHeader(m.hunk, headers[m.hunk], action, state), block: true, side: -1 }));
  });
  return builder.finish();
}

/** A visible caret where lines can be selected with the keyboard. */
const caretTheme = EditorView.theme({ ".cm-content": { caretColor: "var(--mg-fg)" } });

/** GitPerseus's own look, from the theme's variables: follows light and dark by itself. */
const diffTheme = EditorView.theme({
  "&": {
    height: "100%",
    backgroundColor: "var(--mg-bg)",
    color: "var(--mg-fg)",
    fontSize: "12px",
  },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--mg-font-mono)", lineHeight: "1.55", overflow: "auto" },
  ".cm-content": { padding: "0", caretColor: "transparent" },
  ".cm-content:focus-visible": { outline: "2px solid var(--mg-accent)", outlineOffset: "-2px" },
  ".cm-line": { padding: "0 12px 0 6px" },
  ".cm-gutters": {
    backgroundColor: "var(--mg-surface)",
    color: "var(--mg-fg-muted)",
    borderRight: "1px solid var(--mg-border)",
  },
  ".cm-gutterElement": { padding: "0 6px", textAlign: "right", fontVariantNumeric: "tabular-nums" },
  ".mg-sign .cm-gutterElement": { padding: "0 0 0 4px", textAlign: "center" },
  ".mg-add": { backgroundColor: "var(--mg-diff-add)" },
  ".mg-del": { backgroundColor: "var(--mg-diff-del)" },
  ".mg-hunk-start": { boxShadow: "inset 0 1px var(--mg-border)" },
  ".mg-hunk-header": {
    display: "flex",
    alignItems: "center",
    gap: "8px",
    padding: "1px 12px 1px 6px",
    backgroundColor: "var(--mg-surface)",
    borderTop: "1px solid var(--mg-border)",
    borderBottom: "1px solid var(--mg-border)",
    color: "var(--mg-fg-muted)",
  },
  ".mg-hunk-text": { flex: "1", minWidth: "0", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  ".mg-hunk-action": {
    border: "1px solid var(--mg-border)",
    borderRadius: "3px",
    padding: "0 6px",
    color: "var(--mg-fg)",
    backgroundColor: "var(--mg-bg)",
  },
  ".mg-hunk-action:disabled": { opacity: "0.5" },
  ".mg-hunk-action:focus-visible": { outline: "2px solid var(--mg-accent)", outlineOffset: "1px" },
  ".cm-specialChar": { color: "var(--mg-accent)" },
  ".mg-blame .cm-gutterElement": { textAlign: "left", whiteSpace: "pre", overflow: "hidden", cursor: "default" },
  ".mg-blame .mg-blame-b": { backgroundColor: "var(--mg-raised)" },
  ".mg-blame .mg-blame-first": { boxShadow: "inset 0 1px var(--mg-border)" },
  ".mg-blame .mg-blame-on": { backgroundColor: "color-mix(in srgb, var(--mg-accent) 22%, transparent)", color: "var(--mg-fg)" },
  ".mg-no-newline::after": {
    content: '"  no newline at end of file"',
    color: "var(--mg-fg-muted)",
    fontStyle: "italic",
  },
  "&.cm-editor ::selection, & .cm-selectionBackground": { backgroundColor: "var(--mg-selection)" },
});

/** What the conflict editor can ask of its text editor. */
export type TextHandle = {
  /** The text as edited, with the file's own line endings. */
  text(): string;
  /** `text` was saved: it is the file's content now, and edits are measured from it. */
  saved(text: string): void;
  /** The text's lines, without their line endings. */
  lines(): string[];
  /**
   * With `conflicts`: moves the cursor to the next (`1`) or previous (`-1`) conflict
   * block, wrapping round, and returns its index (-1 when there is none).
   */
  moveToBlock(direction: 1 | -1): number;
  /** With `conflicts`: resolves block `index` by `action`, as its line of actions does. */
  takeBlock(index: number, action: BlockAction): boolean;
  /** With `conflicts`: scrolls block `index` to the middle, leaving the cursor. */
  revealBlock(index: number): void;
};

/** What the conflict editor hands its text editor. */
type TextEditorProps = {
  /** The text to start from: the file, or unsaved edits made earlier. */
  initial: string;
  /** The file's content on disk; the editor reports whether its text differs from it. */
  base: string;
  /** The editor's accessible name. */
  label: string;
  /** Called after each change with whether the text differs from `base`. */
  onDirty: (dirty: boolean) => void;
  /** Called with the text as edited when the editor goes away. */
  onUnmount?: (text: string) => void;
  /** Receives what the conflict editor can ask of the editor. */
  handle: Ref<TextHandle>;
  /** Conflict blocks: a line of actions above each, and the handle's block commands. */
  conflicts?: ConflictHooks;
};

/**
 * An editable view of one text file. The file's line endings are kept: a file with
 * `\r\n` endings is split and joined on `\r\n` only, any other on `\n` only, so saving
 * changes only what was edited. Lines that look like conflict markers are marked.
 * Edits can be undone and redone (Cmd+Z, Cmd+Shift+Z or Cmd+Y).
 */
export function TextEditor({ initial, base, label, onDirty, onUnmount, handle, conflicts }: TextEditorProps) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const baseDoc = useRef<Text | null>(null);
  const callbacks = useRef({ onDirty, onUnmount });
  callbacks.current = { onDirty, onUnmount };
  const hooks = useRef(conflicts);
  hooks.current = conflicts;

  useImperativeHandle(handle, () => ({
    text: () => view.current?.state.sliceDoc() ?? initial,
    saved: (text: string) => {
      const v = view.current;
      if (!v) return;
      baseDoc.current = v.state.toText(text);
      callbacks.current.onDirty(!v.state.doc.eq(baseDoc.current));
    },
    lines: () => view.current?.state.doc.toJSON() ?? initial.split(/\r?\n/),
    moveToBlock: (direction) => (view.current && hooks.current ? moveToBlock(view.current, direction) : -1),
    takeBlock: (index, action) => (view.current && hooks.current ? takeBlock(view.current, index, action) : false),
    revealBlock: (index) => {
      if (view.current && hooks.current) revealBlock(view.current, index, false);
    },
  }));

  useEffect(() => {
    const separator = initial.includes("\r\n") || base.includes("\r\n") ? "\r\n" : "\n";
    const state = EditorState.create({
      doc: initial,
      extensions: [
        EditorState.lineSeparator.of(separator),
        lineNumbers(),
        // Editing keys and undo/redo, in this editable view only; the diff views keep
        // none. The default keymap leaves Tab alone, so Tab and Shift+Tab move focus
        // out of the editor as anywhere else, and Escape only collapses a multiple
        // selection, otherwise passing on.
        history(),
        keymap.of([...historyKeymap, ...defaultKeymap]),
        highlightSpecialChars({ addSpecialChars: /[\u202a-\u202e\u2066-\u2069]/ }),
        EditorView.contentAttributes.of({ "aria-label": label, "aria-multiline": "true" }),
        markerLines,
        EditorView.updateListener.of((update) => {
          if (update.docChanged && baseDoc.current) callbacks.current.onDirty(!update.state.doc.eq(baseDoc.current));
        }),
        diffTheme,
        caretTheme,
        textTheme,
        hooks.current ? conflictBlocks(hooks as { current: ConflictHooks }) : [],
      ],
    });
    baseDoc.current = state.toText(base);
    const v = new EditorView({ parent: host.current!, state });
    view.current = v;
    callbacks.current.onDirty(!state.doc.eq(baseDoc.current));
    const found = state.field(conflictsField, false);
    if (found) hooks.current?.onBlocks(found.blocks, found.unread);
    return () => {
      callbacks.current.onUnmount?.(v.state.sliceDoc());
      view.current = null;
      v.destroy();
    };
  }, []);

  return <div ref={host} className="h-full" />;
}

/** A line that looks like a conflict marker: seven `<`, `=`, `>` or `|`, then whitespace or the end. */
const MARKER = /^(<{7}|={7}|>{7}|\|{7})(\s|$)/;
/** The decoration of a marker line, made once. */
const markerLine = Decoration.line({ class: "mg-marker" });

/** Marks the lines in view that look like conflict markers. */
const markerLines = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = markers(view);
    }
    update(update: ViewUpdate) {
      if (update.docChanged || update.viewportChanged) this.decorations = markers(update.view);
    }
  },
  { decorations: (p) => p.decorations },
);

/** The marker lines among the lines in view only: never the whole document. */
function markers(view: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  for (const { from, to } of view.visibleRanges) {
    for (let pos = from; pos <= to; ) {
      const line = view.state.doc.lineAt(pos);
      if (MARKER.test(line.text)) builder.add(line.from, line.from, markerLine);
      pos = line.to + 1;
    }
  }
  return builder.finish();
}

/** The text editor's additions to `diffTheme`: its line padding and the marker lines' tint. */
const textTheme = EditorView.theme({
  ".cm-line": { padding: "0 12px 0 6px" },
  ".mg-marker": { backgroundColor: "color-mix(in srgb, var(--mg-accent) 18%, transparent)", fontWeight: "600" },
});
