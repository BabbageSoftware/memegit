import { expect, test } from "vitest";
import type { GraphRow, RefLabel } from "../../ipc/bindings";
import { currentBranch, drawGraph, fullLabels, hiddenLabels, paintColour, PILL_STYLES, ROW_HEIGHT, TextFitter, type CurrentBranch, type Theme } from "./draw";

const local = (name: string): RefLabel => ({ name, kind: "Local" });
const HEAD: RefLabel = { name: "HEAD", kind: "Head" };
const tag = (name: string): RefLabel => ({ name, kind: "Tag" });
const remote = (name: string): RefLabel => ({ name, kind: "Remote" });

function row(refs: RefLabel[]): GraphRow {
  return { oid: "0".repeat(40), lane: 0, color: 0, edges: [], is_merge: false, summary: "s", author: "a", time: 0, refs };
}

/** A canvas that measures 7 px a character and records the texts drawn left of `end`. */
function recordingCtx(texts: string[], end: number): CanvasRenderingContext2D {
  return new Proxy(
    {},
    {
      get: (_t, name) => {
        if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
        if (name === "fillText") return (s: string, x: number) => x < end && texts.push(s);
        return () => {};
      },
      set: () => true,
    },
  ) as unknown as CanvasRenderingContext2D;
}

/** The texts `drawGraph` draws in the branch column of a one-row graph `refsWidth` wide. */
function drawn(r: GraphRow, refsWidth: number, current: CurrentBranch | null): string[] {
  const texts: string[] = [];
  drawGraph({
    ctx: recordingCtx(texts, refsWidth),
    width: 800,
    height: ROW_HEIGHT,
    dpr: 1,
    scrollTop: 0,
    rowCount: 1,
    row: () => r,
    selectedOid: null,
    theme: { bg: "", fg: "", muted: "", accent: "", selection: "", lanes: [""], font: "13px x" },
    lanes: 1,
    now: 0,
    text: new TextFitter(),
    ghost: null,
    refsWidth,
    current,
    target: null,
  });
  return texts;
}

test("hiddenLabels is false when every label fits", () => {
  expect(hiddenLabels(row([local("main")]), 160, null, new TextFitter())).toBe(false);
  expect(hiddenLabels(row([HEAD, local("main"), tag("v1")]), 160, currentBranch("main"), new TextFitter())).toBe(false);
  expect(hiddenLabels(row([]), 80, null, new TextFitter())).toBe(false);
});

test("hiddenLabels is true for a cut first name", () => {
  expect(hiddenLabels(row([local("2026-12-21-memegit-look")]), 160, null, new TextFitter())).toBe(true);
});

test("hiddenLabels is true when a count is placed", () => {
  // Each pill fits whole; the third does not, so `+1` follows the second.
  expect(hiddenLabels(row([local("aa"), local("bb"), local("cccccccccccccc")]), 120, null, new TextFitter())).toBe(true);
});

test("hiddenLabels agrees with what drawGraph drew at 80, 160 and 360 px", () => {
  const rows = [
    row([local("main")]),
    row([HEAD, local("main"), remote("origin/main"), local("typo-for-play-gy"), tag("v1")]),
    row([local("2026-12-21-memegit-look"), local("x")]),
    row([tag("v1"), tag("v2")]),
    row([HEAD, local("feature")]),
  ];
  for (const current of [null, currentBranch("main")]) {
    for (const r of rows) {
      for (const width of [80, 160, 360]) {
        const texts = drawn(r, width, current);
        // The current branch's pill is ticked only on HEAD's row.
        const ticks = current !== null && r.refs.some((l) => l.kind === "Head");
        const names = new Set(r.refs.map((l) => (ticks && l.name === current!.name && l.kind === "Local" ? current!.text : l.name)));
        const cut = texts.some((t) => t.endsWith("…") || t === "") || texts.some((t) => /^\+\d+$/.test(t));
        // Every pill drawn is a whole name, or the row hides something.
        const whole = texts.every((t) => names.has(t));
        const what = `${r.refs.map((l) => l.name).join(",")} at ${width}, current ${current?.name ?? "none"}`;
        expect(hiddenLabels(r, width, current, new TextFitter()), what).toBe(cut || !whole);
      }
    }
  }
  // The cases above include both answers.
  expect(hiddenLabels(rows[1], 80, currentBranch("main"), new TextFitter())).toBe(true);
  expect(hiddenLabels(rows[1], 360, currentBranch("main"), new TextFitter())).toBe(false);
});

test("fullLabels lists the ticked current branch first, without HEAD, then the rest in order", () => {
  const refs = [HEAD, local("feature"), local("main"), remote("origin/main"), tag("v1")];
  expect(fullLabels(row(refs), currentBranch("main"))).toEqual([
    { label: local("main"), ticked: true },
    { label: local("feature"), ticked: false },
    { label: remote("origin/main"), ticked: false },
    { label: tag("v1"), ticked: false },
  ]);
});

test("fullLabels keeps HEAD when nothing is ticked", () => {
  const refs = [HEAD, local("feature"), local("main")];
  // Detached: no current branch.
  expect(fullLabels(row(refs), null)).toEqual(refs.map((label) => ({ label, ticked: false })));
  // The current branch is not on this row: HEAD is not here either, so nothing is ticked.
  expect(fullLabels(row([local("main"), tag("v1")]), currentBranch("main"))).toEqual([
    { label: local("main"), ticked: false },
    { label: tag("v1"), ticked: false },
  ]);
  // A remote branch of the current branch's name is not ticked.
  expect(fullLabels(row([HEAD, remote("main")]), currentBranch("main"))).toEqual([
    { label: HEAD, ticked: false },
    { label: remote("main"), ticked: false },
  ]);
});

test("PILL_STYLES and paintColour give each kind the look drawLabel gave it before the table", () => {
  const theme: Theme = { bg: "#bg", fg: "#fg", muted: "#muted", accent: "#accent", selection: "#sel", lanes: ["#lane"], font: "13px x" };
  const lane = "#lane";
  const look = (kind: keyof typeof PILL_STYLES) => {
    const s = PILL_STYLES[kind];
    return {
      fill: s.fill === null ? null : paintColour(s.fill, theme, lane),
      stroke: s.stroke === null ? null : paintColour(s.stroke, theme, lane),
      text: paintColour(s.text, theme, lane),
      radius: s.radius,
    };
  };
  // As f4a2d29's drawLabel: HEAD filled with the accent, a local branch with its lane, both
  // with text in the background colour; a remote branch outlined in its lane with muted text;
  // a tag outlined and lettered in the foreground, with corners of 1 px; the others round (9).
  expect(look("Head")).toEqual({ fill: "#accent", stroke: null, text: "#bg", radius: 9 });
  expect(look("Local")).toEqual({ fill: "#lane", stroke: null, text: "#bg", radius: 9 });
  expect(look("Remote")).toEqual({ fill: null, stroke: "#lane", text: "#muted", radius: 9 });
  expect(look("Tag")).toEqual({ fill: null, stroke: "#fg", text: "#fg", radius: 1 });
  // The current branch's ticked pill is drawn, and shown on the card, as HEAD's.
  const ticked = fullLabels(row([HEAD, local("main")]), currentBranch("main"))[0];
  expect(ticked.ticked).toBe(true);
  expect(look(ticked.ticked ? "Head" : ticked.label.kind)).toEqual({ fill: "#accent", stroke: null, text: "#bg", radius: 9 });
});
