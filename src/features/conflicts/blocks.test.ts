import { EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { applyBlock, conflictsField } from "../diff/conflictBlocks";
import { sideLabels } from "./labels";
import { actionLabel, applyToText, BLOCK_ACTIONS, locateBlocks, parseBlocks, parseConflicts, sections, splitText, type Block, type BlockAction } from "./blocks";

const parse = (text: string) => parseBlocks(splitText(text).lines);

/**
 * The characters `block` owns in the joined text, `[from, to)`, written out here as the
 * test's own statement of the property: its lines and the line ending after its last
 * line; at the end of a file without a final newline, the line ending before its first
 * line instead.
 */
function ownedRange(lines: readonly string[], separator: string, block: Block): [number, number] {
  let from = 0;
  for (let i = 0; i < block.start; i++) from += lines[i].length + separator.length;
  let to = from;
  for (let i = block.start; i <= block.end; i++) to += lines[i].length + separator.length;
  if (block.end < lines.length - 1) return [from, to];
  return [block.start > 0 ? from - separator.length : from, to - separator.length];
}

/** `text` with block `k` resolved through the editor's own transaction. */
function inEditor(text: string, k: number, action: BlockAction): string {
  const { separator } = splitText(text);
  const state = EditorState.create({ doc: text, extensions: [EditorState.lineSeparator.of(separator), conflictsField] });
  return state.update(applyBlock(state, k, action)!).state.sliceDoc();
}

test("a two-part block: its marker lines, and nothing else counted", () => {
  const text = "a\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> feature/login\nz\n";
  expect(parse(text)).toEqual<Block[]>([{ start: 1, base: null, separator: 3, end: 5 }]);
});

test("a three-part block: the ancestor's part is understood and never taken", () => {
  const text = "<<<<<<< ours\nmine\n||||||| base\nold\n=======\ntheirs\n>>>>>>> theirs\n";
  const blocks = parse(text);
  expect(blocks).toEqual<Block[]>([{ start: 0, base: 2, separator: 4, end: 6 }]);
  for (const action of BLOCK_ACTIONS) {
    expect(applyToText(text, blocks[0], action)).not.toContain("old");
    expect(inEditor(text, 0, action)).toBe(applyToText(text, blocks[0], action));
  }
  expect(applyToText(text, blocks[0], "ours")).toBe("mine\n");
  expect(applyToText(text, blocks[0], "theirs")).toBe("theirs\n");
  expect(applyToText(text, blocks[0], "both")).toBe("mine\ntheirs\n");
  expect(applyToText(text, blocks[0], "bothTheirsFirst")).toBe("theirs\nmine\n");
});

test("markers of any length Git writes (conflict-marker-size), the same length within a block", () => {
  const ten = "<<<<<<<<<< a\nx\n==========\ny\n>>>>>>>>>> b\n";
  expect(parse(ten)).toEqual<Block[]>([{ start: 0, base: null, separator: 2, end: 4 }]);
  // A line of seven `=` inside a block of ten is text: a setext heading, say.
  const heading = "<<<<<<<<<< a\nTitle\n=======\n==========\ny\n>>>>>>>>>> b\n";
  expect(parse(heading)).toEqual<Block[]>([{ start: 0, base: null, separator: 3, end: 5 }]);
  // Mixed lengths do not make a block.
  expect(parse("<<<<<<< a\nx\n========\ny\n>>>>>>> b\n")).toEqual([]);
  expect(parse("<<<<<<< a\nx\n=======\ny\n>>>>>>>> b\n")).toEqual([]);
  // Shorter than seven is never a marker.
  expect(parse("<<<<<< a\nx\n======\ny\n>>>>>> b\n")).toEqual([]);
  // A marker is the run alone, or followed by a space or tab.
  expect(parse("<<<<<<<a\nx\n=======\ny\n>>>>>>> b\n")).toEqual([]);
  expect(parse("<<<<<<<\nx\n=======\ny\n>>>>>>>\tb\n")).toHaveLength(1);
});

test("blocks at the file's first and last line, and a file without a final newline", () => {
  const text = "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\nmid\n<<<<<<< a\n3\n=======\n4\n>>>>>>> b";
  const blocks = parse(text);
  expect(blocks).toEqual<Block[]>([
    { start: 0, base: null, separator: 2, end: 4 },
    { start: 6, base: null, separator: 8, end: 10 },
  ]);
  expect(applyToText(text, blocks[1], "ours")).toBe("<<<<<<< a\n1\n=======\n2\n>>>>>>> b\nmid\n3");
  expect(applyToText(text, blocks[1], "both")).toBe("<<<<<<< a\n1\n=======\n2\n>>>>>>> b\nmid\n3\n4");
  expect(applyToText(text, blocks[0], "theirs")).toBe("2\nmid\n<<<<<<< a\n3\n=======\n4\n>>>>>>> b");
});

test("CRLF line ends are kept as they are", () => {
  const text = "a\r\n<<<<<<< HEAD\r\nmine\r\n=======\r\ntheirs\r\n>>>>>>> b\r\nz\r\n";
  const blocks = parse(text);
  expect(blocks).toHaveLength(1);
  expect(applyToText(text, blocks[0], "both")).toBe("a\r\nmine\r\ntheirs\r\nz\r\n");
  // Mixed endings: split on `\r\n` only (as the editor does), a lone `\n` stays inside its line.
  const mixed = "<<<<<<< a\r\nx\ny\r\n=======\r\nz\r\n>>>>>>> b\r\n";
  expect(splitText(mixed).separator).toBe("\r\n");
  expect(applyToText(mixed, parse(mixed)[0], "ours")).toBe("x\ny\r\n");
  // A marker line never holds a line break: a lone `\n` or `\r` inside it makes it text.
  expect(parse("<<<<<<< HEAD\nfoo\r\nx\r\n=======\r\ny\r\n>>>>>>> b\r\n")).toEqual([]);
  expect(parse("<<<<<<< HEAD\rfoo\nx\n=======\ny\n>>>>>>> b\n")).toEqual([]);
  expect(parse("<<<<<<< a\r\nx\r\n=======\nz\r\ny\r\n>>>>>>> b\r\n")).toEqual([]);
  // A last line that ends in a lone `\r` is still a marker.
  const lastCr = "<<<<<<< a\nx\n=======\ny\n>>>>>>> b\r";
  expect(applyToText(lastCr, parse(lastCr)[0], "theirs")).toBe("y");
});

test("a block with an empty side", () => {
  const text = "a\n<<<<<<< HEAD\n=======\ntheirs\n>>>>>>> b\nz\n";
  const blocks = parse(text);
  expect(blocks).toHaveLength(1);
  expect(applyToText(text, blocks[0], "ours")).toBe("a\nz\n");
  expect(applyToText(text, blocks[0], "both")).toBe("a\ntheirs\nz\n");
  // Both empty, at the very end without a final newline: the block and its line go.
  const end = "a\n<<<<<<< HEAD\n=======\n>>>>>>> b";
  expect(applyToText(end, parse(end)[0], "theirs")).toBe("a");
  const whole = "<<<<<<< HEAD\n=======\n>>>>>>> b\n";
  expect(applyToText(whole, parse(whole)[0], "ours")).toBe("");
});

test("nothing is guessed: only marker lines that read one way are a block", () => {
  const nested = "<<<<<<< a\n<<<<<<< b\nx\n=======\ny\n>>>>>>> b\n=======\nz\n>>>>>>> a\n";
  expect(parse(nested)).toEqual([]);
  const twoSeparators = "<<<<<<< a\nx\n=======\ny\n=======\nz\n>>>>>>> b\n";
  expect(parse(twoSeparators)).toEqual([]);
  const baseAfterSeparator = "<<<<<<< a\nx\n=======\n||||||| o\nz\n>>>>>>> b\n";
  expect(parse(baseAfterSeparator)).toEqual([]);
  const noSeparator = "<<<<<<< a\nx\n>>>>>>> b\n";
  expect(parse(noSeparator)).toEqual([]);
  const whole = "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\n";
  // A second start before the end: the outer block may hold a line that starts with
  // `<<<<<<< ` (reading 2), so neither is a block.
  expect(parseConflicts(splitText("<<<<<<< a\n" + whole).lines)).toEqual({ blocks: [], unread: 4 });
  expect(parse("<<<<<<< HEAD\nmine\n<<<<<<< quoted\nmore\n=======\ntheirs\n>>>>>>> b\n")).toEqual([]);
  // A second end: the incoming side may hold a line that starts with `>>>>>>> `.
  expect(parseConflicts(splitText(whole + ">>>>>>> quoted mail\n").lines)).toEqual({ blocks: [], unread: 4 });
  // A second separator: a Markdown heading rule inside a side.
  expect(parse("<<<<<<< a\nTitle\n=======\nx\n=======\ny\n>>>>>>> b\n")).toEqual([]);
  // A separator or ancestor line after the end, before the next start, is a second one.
  for (const stray of ["=======\n", "|||||||\n"]) expect(parse(whole + stray), stray).toEqual([]);
  // Unambiguous: markers before the first start, a start after a closed block, and marker
  // lines of another length, which are text.
  for (const stray of [">>>>>>> stray\n", "=======\n", "|||||||\n", "<<<<<<<<<<<<<<<<<<<<\n"]) {
    expect(parseConflicts(splitText(stray + whole).lines), stray).toEqual({ blocks: [{ start: 1, base: null, separator: 3, end: 5 }], unread: 1 });
  }
  for (const stray of ["<<<<<<< stray\n", "<<<<<<<<<<<<<<<<<<<<\n"]) {
    expect(parseConflicts(splitText(whole + stray).lines), stray).toEqual({ blocks: [{ start: 0, base: null, separator: 2, end: 4 }], unread: 1 });
  }
  // A start after an unclosed one is not a block either.
  expect(parse("<<<<<<< a\nx\n" + whole)).toEqual([]);
  const unclosed = "<<<<<<< a\nx\n=======\ny\n";
  expect(parseConflicts(splitText(unclosed).lines)).toEqual({ blocks: [], unread: 2 });
  // A block inside a block of another length: neither.
  expect(parse("<<<<<<<<< o\n" + whole + "=========\nz\n>>>>>>>>> t\n")).toEqual([]);
  // A marker of another length inside a block is text, not an unread marker.
  expect(parseConflicts(splitText("<<<<<<<<<< a\nTitle\n=======\n==========\ny\n>>>>>>>>>> b\n").lines).unread).toBe(0);
});

test("sections are each side's lines", () => {
  const { lines } = splitText("<<<<<<< a\n1\n2\n||||||| o\nb\n=======\n3\n>>>>>>> b\n");
  expect(sections(lines, parseBlocks(lines)[0])).toEqual({ ours: ["1", "2"], theirs: ["3"] });
});

/** A small deterministic generator, so a failure can be replayed. */
function random(seed: number) {
  return () => {
    seed = (seed * 1103515245 + 12345) & 0x7fffffff;
    return seed / 0x7fffffff;
  };
}

test("property: an action on block k changes no byte outside block k, in the editor's own transaction", () => {
  const next = random(7);
  const pick = <T,>(xs: readonly T[]) => xs[Math.floor(next() * xs.length)];
  const plain = ["", "x", "const a = 1;", "<<<<<<", "== heading", "  ", "|||||||x", "\t>>"];
  for (let round = 0; round < 400; round++) {
    const separator = pick(["\n", "\r\n"]);
    const lines: string[] = [];
    const count = 1 + Math.floor(next() * 4);
    for (let b = 0; b < count; b++) {
      for (let i = Math.floor(next() * 3); i > 0; i--) lines.push(pick(plain));
      const size = pick([7, 7, 9]);
      lines.push("<".repeat(size) + pick(["", " HEAD"]));
      for (let i = Math.floor(next() * 3); i > 0; i--) lines.push(pick(plain));
      if (next() < 0.3) {
        lines.push("|".repeat(size) + " base");
        for (let i = Math.floor(next() * 2); i > 0; i--) lines.push(pick(plain));
      }
      lines.push("=".repeat(size));
      for (let i = Math.floor(next() * 3); i > 0; i--) lines.push(pick(plain));
      lines.push(">".repeat(size) + pick(["", " feature"]));
    }
    for (let i = Math.floor(next() * 2); i > 0; i--) lines.push(pick(plain));
    if (next() < 0.5) lines.push(""); // a final newline
    const text = lines.join(separator);
    const blocks = parse(text);
    expect(blocks.length, text).toBe(count);
    const k = Math.floor(next() * blocks.length);
    const action = pick(BLOCK_ACTIONS);
    const [from, to] = ownedRange(splitText(text).lines, separator, blocks[k]);
    const after = inEditor(text, k, action);
    expect(applyToText(text, blocks[k], action), text).toBe(after);
    // What replaces the block is the chosen sides' lines only (never the ancestor's), with
    // the file's line ending, and a missing final newline stays missing.
    const { ours, theirs } = sections(splitText(text).lines, blocks[k]);
    const chosen = { ours, theirs, both: [...ours, ...theirs], bothTheirsFirst: [...theirs, ...ours] }[action];
    const atEnd = blocks[k].end === splitText(text).lines.length - 1;
    const middle = chosen.length === 0 ? "" : atEnd ? (blocks[k].start > 0 ? separator : "") + chosen.join(separator) : chosen.join(separator) + separator;
    const suffix = text.slice(to);
    expect(after.slice(from, after.length - suffix.length), text).toBe(middle);
    expect(after.slice(0, from), text).toBe(text.slice(0, from));
    expect(after.slice(after.length - suffix.length), text).toBe(suffix);
    expect(after.length - suffix.length, text).toBeGreaterThanOrEqual(from);
    expect(parse(after), text).toHaveLength(count - 1);
  }
});

test("a block is located in a side where it really is: its expected place first", () => {
  // `}` before the block and inside it: the first `}` in the side is not the block's.
  const result = "function a() {\n  return x;\n}\n<<<<<<< HEAD\n}\n=======\n  return y;\n}\n>>>>>>> b\n";
  const { lines } = splitText(result);
  const blocks = parseBlocks(lines);
  expect(locateBlocks(splitText("function a() {\n  return x;\n}\n}\n").lines, lines, blocks, "ours")).toEqual([{ from: 3, to: 4 }]);
  expect(locateBlocks(splitText("function a() {\n  return x;\n}\n  return y;\n}\n").lines, lines, blocks, "theirs")).toEqual([{ from: 3, to: 5 }]);
});

test("short repeated parts, blank lines and lines merged in from the other side", () => {
  const result = [
    "a", "", "return x;", "}", // 0-3
    "<<<<<<< HEAD", "return x;", "}", "=======", "", ">>>>>>> b", // 4-9
    "mid", "", // 10-11
    "<<<<<<< HEAD", "", "=======", "return x;", ">>>>>>> b", // 12-16
    "end", "",
  ];
  const blocks = parseBlocks(result);
  expect(blocks).toHaveLength(2);
  // Ours has two lines the incoming side added (merged cleanly into the result, so not in
  // ours): the expected place is off by two, and the part is found next to it with its
  // context, not at the first `return x;`.
  const ours = ["a", "", "return x;", "}", "return x;", "}", "mid", "", "", "end", ""];
  expect(locateBlocks(ours, result, blocks, "ours")).toEqual([
    { from: 4, to: 6 },
    { from: 8, to: 9 },
  ]);
  const theirs = ["a", "", "return x;", "}", "", "mid", "", "return x;", "end", ""];
  expect(locateBlocks(theirs, result, blocks, "theirs")).toEqual([
    { from: 4, to: 5 },
    { from: 7, to: 8 },
  ]);
  // Lines merged in from the incoming side shift the ours side's places.
  const shifted = ["a", "", "return x;", "}", "return x;", "}", "added 1", "added 2", "mid", "", "", "end", ""];
  const resultShifted = [...result.slice(0, 10), "added 1", "added 2", ...result.slice(10)];
  expect(locateBlocks(shifted, resultShifted, parseBlocks(resultShifted), "ours")).toEqual([
    { from: 4, to: 6 },
    { from: 10, to: 11 },
  ]);
});

test("a block whose place cannot be determined is not marked", () => {
  // The part was edited by hand: not in the side.
  const result = ["x", "<<<<<<< HEAD", "mine, edited", "=======", "yours", ">>>>>>> b", "y", ""];
  expect(locateBlocks(["x", "mine", "y", ""], result, parseBlocks(result), "ours")).toEqual([null]);
  // The lines around the block decide between two copies of its part.
  const twice = ["<<<<<<< HEAD", "}", "=======", "{", ">>>>>>> b", ""];
  expect(locateBlocks(["}", "}", ""], twice, parseBlocks(twice), "ours")).toEqual([{ from: 1, to: 2 }]);
  // Two places at the same distance fit equally: not guessed.
  const around = ["q", "q", "<<<<<<< HEAD", "}", "=======", "{", ">>>>>>> b", "q", ""];
  expect(locateBlocks(["q", "}", "q", "}", "q", ""], around, parseBlocks(around), "ours")).toEqual([null]);
  // An empty part with no line around it to place it by.
  const bare = ["<<<<<<< HEAD", "=======", "{", ">>>>>>> b"];
  expect(locateBlocks(["z"], bare, parseBlocks(bare), "ours")).toEqual([null]);
  // CR at the ends of lines is ignored when comparing (the index holds the stored form).
  const crlf = splitText("x\r\n<<<<<<< HEAD\r\nmine\r\n=======\r\nyours\r\n>>>>>>> b\r\ny\r\n").lines;
  expect(locateBlocks(["x", "mine", "y", ""], crlf, parseBlocks(crlf), "ours")).toEqual([{ from: 1, to: 2 }]);
});

test("the actions read with the editor's side names, so a rebase reads differently", () => {
  expect(BLOCK_ACTIONS.map((a) => actionLabel(a, sideLabels("Merge")))).toEqual([
    "Take current branch",
    "Take incoming change",
    "Take both",
    "Take both, incoming first",
  ]);
  expect(BLOCK_ACTIONS.map((a) => actionLabel(a, sideLabels("Rebase")))).toEqual([
    "Take branch being rebased onto",
    "Take your commit",
    "Take both",
    "Take both, your commit first",
  ]);
});

/** `locateBlocks` as it was before B267: every place tried by a scan outward over the side. */
function locateByScan(sideLines: readonly string[], lines: readonly string[], blocks: readonly Block[], side: "ours" | "theirs") {
  const bareLine = (l: string) => (l.endsWith("\r") ? l.slice(0, -1) : l);
  const plain = sideLines.map(bareLine);
  let floor = 0;
  let previousEnd = -1;
  let previousSideEnd = 0;
  return blocks.map((block, k) => {
    const part = sections(lines, block)[side].map(bareLine);
    const gap = block.start - previousEnd - 1;
    const expected = previousSideEnd + gap;
    const before = gap > 0 ? bareLine(lines[block.start - 1]) : null;
    const next = blocks[k + 1];
    const after = block.end + 1 < lines.length && (!next || next.start > block.end + 1) ? bareLine(lines[block.end + 1]) : null;
    const fits = (p: number) => {
      if (p < floor || p + part.length > plain.length) return false;
      for (let i = 0; i < part.length; i++) if (plain[p + i] !== part[i]) return false;
      if (before !== null && (p === 0 || plain[p - 1] !== before)) return false;
      if (after !== null && plain[p + part.length] !== after) return false;
      return true;
    };
    let at = -1;
    const placeable = part.length > 0 || before !== null || after !== null;
    if (placeable && fits(expected)) at = expected;
    else if (placeable) {
      for (let d = 1; expected - d >= floor || expected + d <= plain.length; d++) {
        const down = fits(expected - d);
        const up = fits(expected + d);
        if (down && up) break;
        if (down || up) {
          at = down ? expected - d : expected + d;
          break;
        }
      }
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

test("blocks are located where the scan over the whole side located them, on many made-up files (B267)", () => {
  // A small alphabet, so lines repeat and parts have several places, near and far.
  let seed = 7;
  const next = (n: number) => ((seed = (seed * 1103515245 + 12345) % 2147483648), seed % n);
  const word = () => ["a", "b", "}", "", "x\r"][next(5)];
  for (let run = 0; run < 3000; run++) {
    const result: string[] = [];
    const blocksWanted = 1 + next(3);
    for (let b = 0; b < blocksWanted; b++) {
      for (let i = next(3); i > 0; i--) result.push(word());
      result.push("<<<<<<< HEAD");
      for (let i = next(3); i > 0; i--) result.push(word());
      result.push("=======");
      for (let i = next(3); i > 0; i--) result.push(word());
      result.push(">>>>>>> b");
    }
    for (let i = next(3); i > 0; i--) result.push(word());
    const blocks = parseBlocks(result);
    const sideLines = Array.from({ length: next(12) }, word);
    for (const side of ["ours", "theirs"] as const) {
      expect(locateBlocks(sideLines, result, blocks, side), JSON.stringify({ result, sideLines, side })).toEqual(locateByScan(sideLines, result, blocks, side));
    }
  }
});

test("an edit in the result reads none of the side's lines again: they are indexed once (B267)", () => {
  const side = Array.from({ length: 5000 }, (_, i) => `line ${i}`);
  let reads = 0;
  const counted = new Proxy(side, {
    get(target, key, receiver) {
      if (typeof key === "string" && /^\d+$/.test(key)) reads++;
      return Reflect.get(target, key, receiver);
    },
  });
  // A block whose part was edited by hand: found nowhere.
  const result = ["line 10", "<<<<<<< HEAD", "line 11, edited", "=======", "yours", ">>>>>>> b", "line 12"];
  expect(locateBlocks(counted, result, parseBlocks(result), "ours")).toEqual([null]);
  expect(reads).toBe(5000);
  // Typed again: still nowhere, and no line of the side read.
  const typed = [...result.slice(0, 2), "line 11, edited more", ...result.slice(3)];
  reads = 0;
  expect(locateBlocks(counted, typed, parseBlocks(typed), "ours")).toEqual([null]);
  expect(reads).toBe(0);
  // Put back as it was: found, still reading nothing.
  const back = [...result.slice(0, 2), "line 11", ...result.slice(3)];
  expect(locateBlocks(counted, back, parseBlocks(back), "ours")).toEqual([{ from: 11, to: 12 }]);
  expect(reads).toBe(0);
});
