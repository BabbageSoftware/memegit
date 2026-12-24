/**
 * Conflict blocks in a file's text, found line by line: pure, so the editor, the
 * side-by-side panes and the tests share one reading.
 *
 * A block is the marker lines Git writes, in order: an opening `<<<<<<<` line, an
 * optional `|||||||` line (the common ancestor's part, the three-part style), a
 * `=======` line and a closing `>>>>>>>` line. A marker is a run of seven or more of
 * its character (Git's `conflict-marker-size`) alone on its line or followed by a space
 * or a tab; the opening line's run sets the block's size, and inside the block a marker
 * line of another size is text (a `=======` heading inside a block of ten, say).
 *
 * Nothing is guessed: markers that do not form one whole block are left as text and
 * not counted. That covers nested blocks of the same size (both are text), a second
 * `=======` or `|||||||`, an ancestor part after the separator, and an opening line
 * that is never closed; stray markers outside a block do not stop the blocks around
 * them from counting.
 *
 * Lines are the text split on its own line ending, as the editor splits it (`\r\n`
 * when the file has any, otherwise `\n`), so the line endings of what is kept are the
 * file's own and a missing final newline stays missing.
 */

/** A block's marker lines, as 0-based line numbers. */
export type Block = {
  start: number;
  /** The `|||||||` line of the three-part style. */
  base: number | null;
  separator: number;
  end: number;
};

/** What a block becomes: one side, or both in either order. The ancestor's part is never taken. */
export type BlockAction = "ours" | "theirs" | "both" | "bothTheirsFirst";

export const BLOCK_ACTIONS: readonly BlockAction[] = ["ours", "theirs", "both", "bothTheirsFirst"];

/** The words of an action, with the side names of `labels.ts`. */
export function actionLabel(action: BlockAction, labels: { ours: string; theirs: string }): string {
  switch (action) {
    case "ours":
      return `Take ${lower(labels.ours)}`;
    case "theirs":
      return `Take ${lower(labels.theirs)}`;
    case "both":
      return "Take both";
    case "bothTheirsFirst":
      return `Take both, ${FIRST[labels.theirs] ?? lower(labels.theirs)} first`;
  }
}

/** The incoming side's short name where the design shortens it. */
const FIRST: Record<string, string> = { "Incoming change": "incoming" };

/** "Current branch" reads "Take current branch"; the first letter only is lowered. */
function lower(label: string): string {
  return label.charAt(0).toLowerCase() + label.slice(1);
}

/** The text's line ending, as the editor chooses it, and its lines. */
export function splitText(text: string): { separator: "\n" | "\r\n"; lines: string[] } {
  const separator = text.includes("\r\n") ? "\r\n" : "\n";
  return { separator, lines: text.split(separator) };
}

const LT = 60; // <
const EQ = 61; // =
const GT = 62; // >
const BAR = 124; // |

type Marker = { line: number; char: number; size: number };

/** The marker `line` is, if it is one. */
function markerOf(text: string, line: number): Marker | null {
  const char = text.charCodeAt(0);
  if (char !== LT && char !== EQ && char !== GT && char !== BAR) return null;
  let size = 1;
  while (text.charCodeAt(size) === char) size++;
  if (size < 7) return null;
  const after = text.charCodeAt(size);
  const ok = Number.isNaN(after) || after === 32 || after === 9 || (after === 13 && size === text.length - 1);
  return ok ? { line, char, size } : null;
}

/** The blocks of `lines`, in order. Each line is read once; only marker lines are kept. */
export function parseBlocks(lines: Iterable<string>): Block[] {
  const markers: Marker[] = [];
  let n = 0;
  for (const text of lines) {
    const m = markerOf(text, n++);
    if (m) markers.push(m);
  }
  // An opening line that is never closed is text; reading again without it can only
  // close blocks it held open. Each round drops at least one marker.
  let skip = new Set<number>();
  for (;;) {
    const { blocks, unclosed } = pair(markers, skip);
    if (unclosed.length === 0) return blocks;
    skip = new Set([...skip, ...unclosed]);
  }
}

type Open = { line: number; size: number; base: number | null; separator: number | null; bad: boolean };

/** Pairs opening and closing lines; returns the whole blocks and the openings left open. */
function pair(markers: Marker[], skip: Set<number>): { blocks: Block[]; unclosed: number[] } {
  const blocks: Block[] = [];
  const stack: Open[] = [];
  for (const m of markers) {
    if (skip.has(m.line)) continue;
    const top = stack[stack.length - 1];
    if (top && m.size !== top.size) continue; // text inside a block of another size
    switch (m.char) {
      case LT:
        stack.push({ line: m.line, size: m.size, base: null, separator: null, bad: false });
        break;
      case BAR:
        if (!top) break;
        if (top.base !== null || top.separator !== null) top.bad = true;
        else top.base = m.line;
        break;
      case EQ:
        if (!top) break;
        if (top.separator !== null) top.bad = true;
        else top.separator = m.line;
        break;
      case GT: {
        if (!top) break;
        stack.pop();
        const outer = stack[stack.length - 1];
        // Nested: neither the inner block nor the one around it counts.
        if (outer) outer.bad = true;
        else if (!top.bad && top.separator !== null) {
          blocks.push({ start: top.line, base: top.base, separator: top.separator, end: m.line });
        }
        break;
      }
    }
  }
  return { blocks, unclosed: stack.map((o) => o.line) };
}

/** Each side's lines in `block`. */
export function sections(lines: readonly string[], block: Block): { ours: string[]; theirs: string[] } {
  return {
    ours: lines.slice(block.start + 1, block.base ?? block.separator),
    theirs: lines.slice(block.separator + 1, block.end),
  };
}

/** The lines `block` becomes under `action`. */
export function resolution(lines: readonly string[], block: Block, action: BlockAction): string[] {
  const { ours, theirs } = sections(lines, block);
  switch (action) {
    case "ours":
      return ours;
    case "theirs":
      return theirs;
    case "both":
      return [...ours, ...theirs];
    case "bothTheirsFirst":
      return [...theirs, ...ours];
  }
}

/**
 * The characters `block` covers in the joined text, `[from, to)`: its lines and the
 * line ending after its last line; at the end of a file without a final newline, the
 * line ending before its first line instead. An action changes nothing outside it.
 */
export function blockRange(lines: readonly string[], separator: string, block: Block): [number, number] {
  let from = 0;
  for (let i = 0; i < block.start; i++) from += lines[i].length + separator.length;
  let to = from;
  for (let i = block.start; i <= block.end; i++) to += lines[i].length + separator.length;
  if (block.end < lines.length - 1) return [from, to];
  to -= separator.length;
  return [block.start > 0 ? from - separator.length : from, to];
}

/** `text` with `block` resolved by `action`, as the editor's transaction makes it. */
export function applyToText(text: string, block: Block, action: BlockAction): string {
  const { separator, lines } = splitText(text);
  const replaced = resolution(lines, block, action);
  return [...lines.slice(0, block.start), ...replaced, ...lines.slice(block.end + 1)].join(separator);
}

/** Lines `[from, to)` of one side's text; `from === to` marks a place between two lines. */
export type Located = { from: number; to: number };

const bare = (line: string) => (line.endsWith("\r") ? line.slice(0, -1) : line);

/**
 * Where each block's part for `side` is in that side's text, found by its lines and
 * in order, with no Git process: each block's lines are looked for after the previous
 * block's. An empty part is placed after the line just before its block, looked for
 * the same way (or right after the previous block). A part not found, because it was
 * edited by hand since, is `null`. A `\r` at a line's end is ignored, since the index
 * holds a side as stored and the working tree may have other line endings.
 */
export function locateBlocks(sideLines: readonly string[], lines: readonly string[], blocks: readonly Block[], side: "ours" | "theirs"): (Located | null)[] {
  const plain = sideLines.map(bare);
  let cursor = 0;
  return blocks.map((block) => {
    const part = sections(lines, block)[side].map(bare);
    if (part.length > 0) {
      const at = find(plain, part, cursor);
      if (at < 0) return null;
      cursor = at + part.length;
      return { from: at, to: cursor };
    }
    const before = block.start > 0 ? find(plain, [bare(lines[block.start - 1])], cursor) : -1;
    if (before >= 0) cursor = before + 1;
    return { from: cursor, to: cursor };
  });
}

/** The first index from `from` where `part` occurs in `lines`, or -1. */
function find(lines: readonly string[], part: readonly string[], from: number): number {
  const first = part[0];
  for (let i = from; i + part.length <= lines.length; i++) {
    if (lines[i] !== first) continue;
    let j = 1;
    while (j < part.length && lines[i + j] === part[j]) j++;
    if (j === part.length) return i;
  }
  return -1;
}

/** The block whose lines hold `line` (0-based), if any, by a binary search. */
export function blockAt(blocks: readonly Block[], line: number): number {
  let lo = 0;
  let hi = blocks.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (blocks[mid].end < line) lo = mid + 1;
    else if (blocks[mid].start > line) hi = mid - 1;
    else return mid;
  }
  return -1;
}
