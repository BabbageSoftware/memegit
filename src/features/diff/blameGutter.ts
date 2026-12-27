/**
 * The blame gutter of the diff editor, left of the line numbers: one entry per block of
 * lines from one commit (its short id, short name and date, on the block's first line),
 * every other block shaded, the chosen block marked. Imported only by `DiffEditor.tsx`,
 * so it loads with the editor's chunk.
 *
 * Like the editor's other gutters it makes markers only for the lines in view, so a file
 * of 50,000 lines costs the DOM of the few dozen lines on screen. It is held in a
 * compartment: blame arriving, a block chosen, or blame turned off replaces only the
 * gutter, never the view, so the text and its scroll position stay as they are.
 */
import { Compartment, type Extension } from "@codemirror/state";
import { type EditorView, gutter, GutterMarker } from "@codemirror/view";
import { type BlameLayout, entryText } from "./blameLayout";

/** What the editor's owner hands the blame gutter. */
export type BlameView = {
  /** The blame laid over the document. */
  layout: BlameLayout;
  /** The chosen block (an index into `layout.blocks`), or null. */
  selected: number | null;
  /** The pointer is over block `block` (null: over no block, or it left the gutter); `at` is where its card goes: the entry's right edge and top, in window pixels. */
  onHover: (block: number | null, at: { x: number; y: number } | null) => void;
  /** Block `block` was clicked. */
  onPick: (block: number) => void;
};

/** Holds the blame gutter; one per editor view (`blameCompartment()`). */
export function blameCompartment(): Compartment {
  return new Compartment();
}

/** A gutter entry: the block's words on its first line, else nothing; its classes shade and mark it. */
class BlameMarker extends GutterMarker {
  /** An entry with `text` (null on a block's later lines) and `classes`. */
  constructor(
    readonly text: string | null,
    readonly classes: string,
  ) {
    super();
    this.elementClass = classes;
  }
  /** Equal when the words and classes are: CodeMirror then keeps the drawn entry. */
  eq(other: GutterMarker) {
    return other instanceof BlameMarker && other.text === this.text && other.classes === this.classes;
  }
  /** The words, as a text node: repository text is never markup. */
  toDOM() {
    return document.createTextNode(this.text ?? "");
  }
}

/** The width the gutter keeps: an entry of the widest kind. */
const SPACER = new BlameMarker("0000000 Wwwwwwwwwwwww… 0000-00-00", "");

/** The block of the document line at `pos`, or -1. */
function blockAt(view: EditorView, layout: BlameLayout, pos: number): number {
  const line = view.state.doc.lineAt(pos).number - 1;
  return layout.blockOf[line] ?? -1;
}

/** The gutter for `blame`, or nothing when blame is off. */
export function blameExtension(blame: BlameView | null): Extension {
  if (!blame) return [];
  const { layout, selected } = blame;
  let hovered = -1;
  return gutter({
    class: "mg-blame",
    lineMarker: (view, line) => {
      const b = blockAt(view, layout, line.from);
      if (b < 0) return null;
      const block = layout.blocks[b];
      const first = view.state.doc.lineAt(line.from).number - 1 === block.first;
      const classes = `mg-blame-${block.parity ? "b" : "a"}${first ? " mg-blame-first" : ""}${b === selected ? " mg-blame-on" : ""}`;
      return new BlameMarker(first ? entryText(block.commit) : null, classes);
    },
    initialSpacer: () => SPACER,
    domEventHandlers: {
      mousemove: (view, line, event) => {
        const b = blockAt(view, layout, line.from);
        if (b === hovered) return false;
        hovered = b;
        const target = event.target instanceof Element ? event.target.closest(".cm-gutterElement") : null;
        const box = target?.getBoundingClientRect();
        const pointer = event as MouseEvent;
        const at = box ? { x: box.right, y: box.top } : { x: pointer.clientX, y: pointer.clientY };
        blame.onHover(b < 0 ? null : b, at);
        return false;
      },
      mouseleave: () => {
        hovered = -1;
        blame.onHover(null, null);
        return false;
      },
      click: (view, line) => {
        const b = blockAt(view, layout, line.from);
        if (b >= 0) blame.onPick(b);
        return b >= 0;
      },
    },
  });
}
