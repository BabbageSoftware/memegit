/**
 * Turns a file diff into one CodeMirror document: one document line per diff line, in
 * hunk order, with what the editor needs to decorate each line kept beside it.
 */
import type { FileDiff, LineKind } from "../../ipc/bindings";

/** What the editor shows around document line `i` (0-based): `lineMeta[i]`. */
export type LineMeta = {
  /** Added, removed or context. */
  kind: LineKind;
  /** 1-based number in the old side; null for an added line. */
  oldNo: number | null;
  /** 1-based number in the new side; null for a deleted line. */
  newNo: number | null;
  /** The first line of a hunk after the first: the lines above it are not adjacent. */
  hunkStart: boolean;
  /** The file's last line, with no newline after it. */
  noNewline: boolean;
  /** Where the line is in the diff: its hunk's index, and its index in that hunk's lines. */
  hunk: number;
  /** Its index in that hunk's lines (with `hunk`). */
  line: number;
};

/** A diff as one editor document: its text (lines joined by `\n`) and each line's `LineMeta`, index for index. */
export type DiffDocument = { text: string; lineMeta: LineMeta[] };

/** An empty document for a binary, too large, or unchanged body. */
export function toDocument(diff: FileDiff): DiffDocument {
  const body = diff.body;
  if (typeof body === "string" || !("Text" in body) || !body.Text) return { text: "", lineMeta: [] };
  const texts: string[] = [];
  const lineMeta: LineMeta[] = [];
  body.Text.forEach((hunk, h) => {
    hunk.lines.forEach((line, i) => {
      texts.push(line.text);
      lineMeta.push({
        kind: line.kind,
        oldNo: line.old_no ?? null,
        newNo: line.new_no ?? null,
        hunkStart: h > 0 && i === 0,
        noNewline: line.no_newline,
        hunk: h,
        line: i,
      });
    });
  });
  return { text: texts.join("\n"), lineMeta };
}
