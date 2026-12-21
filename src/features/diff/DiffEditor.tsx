/**
 * The diff editor: one read-only CodeMirror view over a diff document. The only file
 * that imports CodeMirror; it is loaded with `React.lazy` by `DiffView`, so its code
 * stays out of the first bundle until a diff is shown. The view is created on mount and
 * destroyed on unmount, never hidden and kept.
 *
 * With `onSelectionChange` the text can be selected (still never changed), by mouse or
 * keyboard, and every change of selection reports the document lines it covers.
 */
import { EditorState, RangeSetBuilder, Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, gutter, GutterMarker, highlightSpecialChars } from "@codemirror/view";
import { useEffect, useRef } from "react";
import { diffPainted } from "../../measure/measure";
import type { LineMeta } from "./toDocument";

type Props = {
  text: string;
  lineMeta: LineMeta[];
  /** The editor's accessible name. */
  label?: string;
  /**
   * Makes the lines selectable and reports each new selection as the first and last
   * document line it covers (0-based); a cursor covers its own line.
   */
  onSelectionChange?: (fromLine: number, toLine: number) => void;
};

export default function DiffEditor({ text, lineMeta, label = "Diff", onSelectionChange }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const report = useRef(onSelectionChange);
  report.current = onSelectionChange;
  const selectable = onSelectionChange !== undefined;

  useEffect(() => {
    // Split on `\n` only: a lone `\r` inside a line stays in it, so the document keeps
    // exactly one line per entry of `lineMeta`.
    const doc = Text.of(text.split("\n"));
    const view = new EditorView({
      parent: host.current!,
      state: EditorState.create({
        doc,
        extensions: [
          EditorState.lineSeparator.of("\n"),
          EditorState.readOnly.of(true),
          // Editable only so the text can be selected; read-only keeps it unchanged.
          EditorView.editable.of(selectable),
          selectable ? selectionReporter((from, to) => report.current?.(from, to)) : [],
          // Control characters and every bidirectional embedding, override and isolate
          // (U+202A–202E, U+2066–2069; CodeMirror's default misses some) are shown as
          // visible marks, never left to reorder or hide text from the reviewer.
          highlightSpecialChars({ addSpecialChars: /[\u202a-\u202e\u2066-\u2069]/ }),
          EditorView.contentAttributes.of({ tabindex: "0", "aria-label": label, "aria-readonly": "true" }),
          numberGutter("mg-old-no", lineMeta, (m) => m.oldNo),
          numberGutter("mg-new-no", lineMeta, (m) => m.newNo),
          signGutter(lineMeta),
          EditorView.decorations.of(lineDecorations(doc, lineMeta)),
          diffTheme,
          selectable ? caretTheme : [],
        ],
      }),
    });
    diffPainted();
    return () => view.destroy();
  }, [text, lineMeta, label, selectable]);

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

class TextMarker extends GutterMarker {
  constructor(readonly text: string) {
    super();
  }
  eq(other: GutterMarker) {
    return other instanceof TextMarker && other.text === this.text;
  }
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

const SIGNS: Record<LineMeta["kind"], string> = { Add: "+", Del: "−", Context: "" };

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

const lineDecorationCache = new Map<string, Decoration>();

/** One line decoration per added, deleted, hunk-starting or unterminated line. */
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
  });
  return builder.finish();
}

/** A visible caret where lines can be selected with the keyboard. */
const caretTheme = EditorView.theme({ ".cm-content": { caretColor: "var(--mg-fg)" } });

/** memegit's own look, from the theme's variables: follows light and dark by itself. */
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
  ".cm-specialChar": { color: "var(--mg-accent)" },
  ".mg-no-newline::after": {
    content: '"  no newline at end of file"',
    color: "var(--mg-fg-muted)",
    fontStyle: "italic",
  },
  "&.cm-editor ::selection, & .cm-selectionBackground": { backgroundColor: "var(--mg-selection)" },
});
