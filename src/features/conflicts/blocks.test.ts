import { expect, test } from "vitest";
import { sideLabels } from "./labels";
import { actionLabel, applyToText, BLOCK_ACTIONS, blockRange, locateBlocks, parseBlocks, sections, splitText, type Block } from "./blocks";

const parse = (text: string) => parseBlocks(splitText(text).lines);

test("a two-part block: its marker lines, and nothing else counted", () => {
  const text = "a\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> feature/login\nz\n";
  expect(parse(text)).toEqual<Block[]>([{ start: 1, base: null, separator: 3, end: 5 }]);
});

test("a three-part block: the ancestor's part is understood and never taken", () => {
  const text = "<<<<<<< ours\nmine\n||||||| base\nold\n=======\ntheirs\n>>>>>>> theirs\n";
  const blocks = parse(text);
  expect(blocks).toEqual<Block[]>([{ start: 0, base: 2, separator: 4, end: 6 }]);
  for (const action of BLOCK_ACTIONS) expect(applyToText(text, blocks[0], action)).not.toContain("old");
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

test("nested or broken markers are left as text and not counted", () => {
  const nested = "<<<<<<< a\n<<<<<<< b\nx\n=======\ny\n>>>>>>> b\n=======\nz\n>>>>>>> a\n";
  expect(parse(nested)).toEqual([]);
  const twoSeparators = "<<<<<<< a\nx\n=======\ny\n=======\nz\n>>>>>>> b\n";
  expect(parse(twoSeparators)).toEqual([]);
  const baseAfterSeparator = "<<<<<<< a\nx\n=======\n||||||| o\nz\n>>>>>>> b\n";
  expect(parse(baseAfterSeparator)).toEqual([]);
  const noSeparator = "<<<<<<< a\nx\n>>>>>>> b\n";
  expect(parse(noSeparator)).toEqual([]);
  // Stray markers around a whole block: the block is still a block.
  const whole = "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\n";
  for (const stray of ["<<<<<<< stray\n", ">>>>>>> stray\n", "=======\n", "|||||||\n", "<<<<<<<<<<<<<<<<<<<<\n"]) {
    expect(parse(stray + whole), stray).toEqual<Block[]>([{ start: 1, base: null, separator: 3, end: 5 }]);
    expect(parse(whole + stray), stray).toEqual<Block[]>([{ start: 0, base: null, separator: 2, end: 4 }]);
  }
  const unclosed = "<<<<<<< a\nx\n=======\ny\n";
  expect(parse(unclosed)).toEqual([]);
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

test("property: an action on block k changes no byte outside block k", () => {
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
    const [from, to] = blockRange(splitText(text).lines, separator, blocks[k]);
    const after = applyToText(text, blocks[k], action);
    const suffix = text.slice(to);
    expect(after.slice(0, from), text).toBe(text.slice(0, from));
    expect(after.slice(after.length - suffix.length), text).toBe(suffix);
    expect(after.length - suffix.length, text).toBeGreaterThanOrEqual(from);
    expect(parse(after), text).toHaveLength(count - 1);
  }
});

test("blocks are located in each side's text without a Git process: by the side's lines, in order", () => {
  const ours = "one\nshared\nmine\nmiddle\nalso mine\nend\n";
  const result = "one\nshared\n<<<<<<< HEAD\nmine\n=======\nyours\n>>>>>>> b\nmiddle\n<<<<<<< HEAD\nalso mine\n=======\n>>>>>>> b\nend\n";
  const { lines } = splitText(result);
  const blocks = parseBlocks(lines);
  expect(locateBlocks(splitText(ours).lines, lines, blocks, "ours")).toEqual([
    { from: 2, to: 3 },
    { from: 4, to: 5 },
  ]);
  // An empty side is placed after the line before its block, found in that side.
  const theirs = "one\nshared\nyours\nmiddle\nend\n";
  expect(locateBlocks(splitText(theirs).lines, lines, blocks, "theirs")).toEqual([
    { from: 2, to: 3 },
    { from: 4, to: 4 },
  ]);
  // A section not in the side (edited by hand) is not located.
  expect(locateBlocks(["other"], lines, blocks, "ours")).toEqual([null, null]);
  // CR at the ends of lines is ignored when comparing (the index holds the stored form).
  expect(locateBlocks(["mine"], splitText(result.replaceAll("\n", "\r\n")).lines, blocks, "ours")[0]).toEqual({ from: 0, to: 1 });
});

test("the parse is fast on a file at the diff's size limit with hundreds of blocks", () => {
  const lines: string[] = [];
  let bytes = 0;
  let blocks = 0;
  const filler = "    const value = compute(alpha, beta, gamma); // a line of ordinary code";
  while (bytes < 8 * 1024 * 1024) {
    for (let i = 0; i < 200; i++) {
      lines.push(filler);
      bytes += filler.length + 1;
    }
    lines.push("<<<<<<< HEAD", "mine", "=======", "theirs", ">>>>>>> feature/login");
    bytes += 50;
    blocks++;
  }
  expect(blocks).toBeGreaterThan(500);
  parseBlocks(lines); // warm up
  const times: number[] = [];
  for (let i = 0; i < 5; i++) {
    const t = performance.now();
    expect(parseBlocks(lines)).toHaveLength(blocks);
    times.push(performance.now() - t);
  }
  times.sort((a, b) => a - b);
  console.info(`parse of ${lines.length} lines, ${blocks} blocks: median ${times[2].toFixed(2)} ms`);
  expect(times[2]).toBeLessThan(50);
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
