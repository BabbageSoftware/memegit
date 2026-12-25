/**
 * Conflict blocks in a file's text, found line by line: pure, so the editor, the
 * side-by-side panes and the tests share one reading, and one way of replacing a block.
 *
 * A marker line is a run of seven or more of one of `<`, `|`, `=`, `>` (Git's
 * `conflict-marker-size`) alone on its line or followed by a space or a tab; it never
 * holds a line break (a lone `\n` or `\r` inside it, possible in a file with mixed line
 * endings, makes it text; a single `\r` closing the file's last line is allowed).
 *
 * Nothing is guessed. Marker lines are a block only when they read one way: one start
 * line (`<<<<<<<`), at most one ancestor line (`|||||||`, the three-part style), exactly
 * one separator (`=======`) and exactly one end line (`>>>>>>>`), in that order, all of
 * the same length, with no other marker line of that length between the start line and
 * the next start line of that length (or the end of the file), and not after a start line
 * of that length that was never ended. A block inside another block is not a block
 * either. Everything else (a second start before the end, a second end, a second
 * separator such as a Markdown heading rule inside a side) is text: it gets no actions and
 * is not counted, and the marker lines in no block are counted apart (`unread`), so the
 * editor can say some cannot be read as blocks. Inside a block, a marker line of another
 * length is plain text.
 *
 * Lines are the text split on its own line ending, as the editor splits it (`\r\n`
 * when the file has any, otherwise `\n`), so the line endings of what is kept are the
 * file's own and a missing final newline stays missing.
 */

/** A block's marker lines, as 0-based line numbers. */
export type Block = {
  /** The `<<<<<<<` line; the current side's lines follow it. */
  start: number;
  /** The `|||||||` line of the three-part style. */
  base: number | null;
  /** The `=======` line; the incoming side's lines follow it. */
  separator: number;
  /** The `>>>>>>>` line, the block's last. */
  end: number;
};

/** The blocks of a text, and how many marker lines are in no block. */
export type Conflicts = { blocks: Block[]; unread: number };

/** What a block becomes: one side, or both in either order. The ancestor's part is never taken. */
export type BlockAction = "ours" | "theirs" | "both" | "bothTheirsFirst";

/** The actions in the order the editor's row of buttons above each block shows them. */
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

// The character codes a marker line is read by: its four marker characters, and the two
// line-break characters that make a would-be marker line plain text.
/** A start line's character. */
const LT = 60; // <
/** A separator line's character. */
const EQ = 61; // =
/** An end line's character. */
const GT = 62; // >
/** An ancestor line's character (the three-part style). */
const BAR = 124; // |
/** A line feed: inside a would-be marker line, it makes the line text. */
const LF = 10;
/** A carriage return: allowed only as the last character of a marker line. */
const CR = 13;

/** One marker line: its 0-based number, its character's code and how many times it repeats. */
type Marker = { line: number; char: number; size: number };

/** The marker `line` is, if it is one. */
function markerOf(text: string, line: number): Marker | null {
  const char = text.charCodeAt(0);
  if (char !== LT && char !== EQ && char !== GT && char !== BAR) return null;
  let size = 1;
  while (text.charCodeAt(size) === char) size++;
  if (size < 7) return null;
  const after = text.charCodeAt(size);
  if (!(Number.isNaN(after) || after === 32 || after === 9 || (after === CR && size === text.length - 1))) return null;
  // A line break inside it: not one line Git wrote.
  for (let i = size + 1; i < text.length; i++) {
    const c = text.charCodeAt(i);
    if (c === LF || (c === CR && i !== text.length - 1)) return null;
  }
  return { line, char, size };
}

/** Whether `text` has a marker line, in a block or in none, its lines read as the editor reads them. */
export function hasMarkerLine(text: string): boolean {
  return splitText(text).lines.some((line, n) => markerOf(line, n) !== null);
}

/** The blocks of `lines`, in order, and the marker lines in none. Each line is read once. */
export function parseConflicts(lines: Iterable<string>): Conflicts {
  const bySize = new Map<number, Marker[]>();
  const markers: Marker[] = [];
  let n = 0;
  for (const text of lines) {
    const m = markerOf(text, n++);
    if (!m) continue;
    markers.push(m);
    let list = bySize.get(m.size);
    if (!list) bySize.set(m.size, (list = []));
    list.push(m);
  }
  let found: Block[] = [];
  for (const list of bySize.values()) found.push(...blocksOfOneLength(list));
  found.sort((a, b) => a.start - b.start);
  // A block inside another (of another length): neither is read as a block.
  const inside = new Set<Block>();
  for (let i = 0; i + 1 < found.length; i++) {
    for (let j = i + 1; j < found.length && found[j].start <= found[i].end; j++) inside.add(found[i]).add(found[j]);
  }
  if (inside.size > 0) found = found.filter((b) => !inside.has(b));
  let unread = 0;
  let k = 0;
  for (const m of markers) {
    while (k < found.length && found[k].end < m.line) k++;
    if (!(k < found.length && found[k].start <= m.line)) unread++;
  }
  return { blocks: found, unread };
}

/** The blocks made of marker lines of one length (`list`, in line order). */
function blocksOfOneLength(list: Marker[]): Block[] {
  const blocks: Block[] = [];
  // Whether the start line before this one was ended before this one.
  let previousEnded = true;
  for (let i = 0; i < list.length; i++) {
    if (list[i].char !== LT) continue;
    let j = i + 1;
    while (j < list.length && list[j].char !== LT) j++;
    const part = list.slice(i + 1, j);
    const ended = part.some((m) => m.char === GT);
    const shape = part.map((m) => m.char);
    const whole = shape.length === 2 ? shape[0] === EQ && shape[1] === GT : shape.length === 3 && shape[0] === BAR && shape[1] === EQ && shape[2] === GT;
    if (whole && previousEnded) {
      const base = shape.length === 3 ? part[0].line : null;
      blocks.push({ start: list[i].line, base, separator: part[part.length - 2].line, end: part[part.length - 1].line });
    }
    previousEnded = ended;
    i = j - 1;
  }
  return blocks;
}

/** Each side's lines in `block`. */
export function sections(lines: readonly string[], block: Block): { ours: string[]; theirs: string[] } {
  return {
    ours: lines.slice(block.start + 1, block.base ?? block.separator),
    theirs: lines.slice(block.separator + 1, block.end),
  };
}

/**
 * A text as lines, as the one replacement below sees it: how many there are, each
 * line's text, and where each starts and ends (as the caller counts positions: the
 * editor counts a line break as one, a string as its length).
 */
export type LineDoc = {
  /** How many lines the text has. */
  lines: number;
  /** Line `n`'s text (0-based), without its line break. */
  line(n: number): string;
  /** The position of line `n`'s first character. */
  start(n: number): number;
  /** The position just after line `n`'s last character, before its line break. */
  end(n: number): number;
  /** The whole text's length, in the caller's positions. */
  length: number;
};

/** The one change that resolves `block` by `action`: replace `[from, to)` with `insert`'s lines. */
export type BlockEdit = { from: number; to: number; insert: string[] };

/**
 * Replacing block `block` with a choice: the chosen sides' lines (the ancestor's part
 * never) in place of the block's lines. With nothing chosen, the block's lines go with
 * the line ending after them, or, at the end of a file without a final newline, the one
 * before them. Nothing outside the block changes. Used by the editor (`diff/conflictBlocks.ts`).
 */
export function blockEdit(doc: LineDoc, block: Block, action: BlockAction): BlockEdit {
  const part = (from: number, to: number) => {
    const out: string[] = [];
    for (let n = from; n < to; n++) out.push(doc.line(n));
    return out;
  };
  const ours = part(block.start + 1, block.base ?? block.separator);
  const theirs = part(block.separator + 1, block.end);
  const insert = action === "ours" ? ours : action === "theirs" ? theirs : action === "both" ? [...ours, ...theirs] : [...theirs, ...ours];
  if (insert.length > 0) return { from: doc.start(block.start), to: doc.end(block.end), insert };
  if (block.end + 1 < doc.lines) return { from: doc.start(block.start), to: doc.start(block.end + 1), insert };
  if (block.start > 0) return { from: doc.end(block.start - 1), to: doc.end(block.end), insert };
  return { from: 0, to: doc.length, insert };
}

/** One side's lines without a `\r` at their end, and where each line is (in order). */
type SideIndex = { plain: string[]; at: Map<string, number[]> };

/** Built once per side's lines (they do not change while the editor is open), not on every edit. */
const sideIndexes = new WeakMap<readonly string[], SideIndex>();

/** The index of `sideLines`, made on first use and then kept (by the array, weakly). */
function sideIndex(sideLines: readonly string[]): SideIndex {
  let index = sideIndexes.get(sideLines);
  if (index) return index;
  const plain = sideLines.map(bare);
  const at = new Map<string, number[]>();
  plain.forEach((line, i) => {
    const list = at.get(line);
    if (list) list.push(i);
    else at.set(line, [i]);
  });
  index = { plain, at };
  sideIndexes.set(sideLines, index);
  return index;
}

/** The first index of sorted `list` whose value is at least `value`. */
function firstAtLeast(list: readonly number[], value: number): number {
  let lo = 0;
  let hi = list.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (list[mid] < value) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** Lines `[from, to)` of one side's text; `from === to` marks a place between two lines. */
export type Located = { from: number; to: number };

/** `line` without one `\r` at its end, so a side's lines and the result's compare whichever line ending each was split on. */
const bare = (line: string) => (line.endsWith("\r") ? line.slice(0, -1) : line);

/**
 * Where each block's part for `side` is in that side's text, with no Git process.
 *
 * Each block's expected place is worked out from the result first: the text between
 * blocks is taken to be the side's own, so the place is just after the previous block's
 * part in the side plus the lines between the two blocks in the result. The part fits a
 * place when its lines are there and so are the result's lines just around the block
 * (where the block has them; a neighbouring block's marker is not one). If it does not
 * fit at the expected place (lines merged in from the other side, or edited), places
 * nearer the expected one are tried first, outward; two that fit at the same distance
 * are not chosen between. A part that fits nowhere, or an empty part with no line
 * around it to place it by, is `null`: its place cannot be determined. A `\r` at a
 * line's end is ignored, since the index holds a side as stored. The places tried are
 * only those where the part's first line is, from an index of the side's lines made once
 * for them: an edit in the result does not scan the whole side again.
 */
export function locateBlocks(sideLines: readonly string[], lines: readonly string[], blocks: readonly Block[], side: "ours" | "theirs"): (Located | null)[] {
  const { plain, at: where } = sideIndex(sideLines);
  // Where the previous located block's part ends in the side; the search never goes before it.
  let floor = 0;
  // The previous block's end in the result and its part's end in the side (found or expected).
  let previousEnd = -1;
  let previousSideEnd = 0;
  return blocks.map((block, k) => {
    const part = sections(lines, block)[side].map(bare);
    const gap = block.start - previousEnd - 1;
    const expected = previousSideEnd + gap;
    const before = gap > 0 ? bare(lines[block.start - 1]) : null;
    const next = blocks[k + 1];
    const after = block.end + 1 < lines.length && (!next || next.start > block.end + 1) ? bare(lines[block.end + 1]) : null;
    const fits = (p: number) => {
      if (p < floor || p + part.length > plain.length) return false;
      for (let i = 0; i < part.length; i++) if (plain[p + i] !== part[i]) return false;
      if (before !== null && (p === 0 || plain[p - 1] !== before)) return false;
      if (after !== null && plain[p + part.length] !== after) return false;
      return true;
    };
    let at = -1;
    // An empty part with no line around it has nothing to place it by.
    const placeable = part.length > 0 || before !== null || after !== null;
    if (placeable && fits(expected)) at = expected;
    else if (placeable) {
      // Only the places where the part's first line is (or the line just around an empty
      // part) can fit: looked up in the side's index, not by a scan of the whole side.
      const shift = part.length > 0 ? 0 : before !== null ? 1 : 0;
      const places = where.get(part.length > 0 ? part[0] : (before ?? after)!) ?? [];
      // The nearest place that fits below `expected`, and the nearest above it.
      let i = firstAtLeast(places, expected - shift);
      let up = -1;
      for (let j = i; j < places.length; j++) {
        const p = places[j] + shift;
        if (p !== expected && fits(p)) {
          up = p;
          break;
        }
      }
      let down = -1;
      for (i = i - 1; i >= 0; i--) {
        const p = places[i] + shift;
        if (p < floor) break;
        if (p !== expected && fits(p)) {
          down = p;
          break;
        }
      }
      // Two equally near: not guessed.
      if (down >= 0 && up >= 0) at = expected - down < up - expected ? down : up - expected < expected - down ? up : -1;
      else at = down >= 0 ? down : up;
    }
    previousEnd = block.end;
    if (at < 0) {
      previousSideEnd = Math.min(plain.length, Math.max(floor, expected) + part.length);
      return null;
    }
    floor = previousSideEnd = at + part.length;
    return { from: at, to: at + part.length };
  });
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
