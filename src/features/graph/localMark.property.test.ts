/**
 * The local mark's layout against the layout without it, over seeded random rows: the reviewer's
 * counter-examples, and a differential property test. For every row and width the layout used
 * scores no worse than either candidate (readable, then fewer labels hidden, then more of a cut
 * name's first 3 characters), hides no more labels than the layout without local marks, keeps
 * every pill inside the column, and is what is drawn and hit.
 */
import { afterEach, expect, test, vi } from "vitest";
import type { GraphRow, RefLabel } from "../../ipc/bindings";
import type { HostKind } from "../remotes/host";
import { currentBranch, drawGraph, labelText, PAD, pillAt, REFS_MAX, REFS_MIN, ROW_HEIGHT, rowCandidates, TextFitter, type CandidateLayout, type CurrentBranch } from "./draw";
import { MARK_GAP, MARK_SIZE, marksFor, type BranchMarks, type PillMarks } from "./remoteMarks";

afterEach(() => vi.unstubAllGlobals());

/** A 13 px sans, roughly: what the reviewer's probe measured with. */
function widthOf(s: string): number {
  let w = 0;
  for (const ch of s) {
    const c = ch.codePointAt(0)!;
    if (c > 0xffff) w += 14;
    else if (c >= 0x2e80) w += 13;
    else if (ch === "m" || ch === "w" || ch === "M" || ch === "W") w += 10.3;
    else if (ch === "i" || ch === "l" || ch === "." || ch === "-" || ch === "/") w += 3.2;
    else if (ch >= "0" && ch <= "9") w += 7.4;
    else if (ch === "✓") w += 10;
    else if (ch === "…") w += 11;
    else if (ch >= "A" && ch <= "Z") w += 8.2;
    else w += 6.6;
  }
  return w;
}

/** A canvas that measures with `widthOf` and records the pills (rounded rectangles) and texts drawn left of `end`. */
function canvas(end: number, pills: { x: number; w: number }[] = [], texts: { s: string; x: number }[] = []): CanvasRenderingContext2D {
  return new Proxy(
    {},
    {
      get: (_t, name) => {
        if (name === "measureText") return (s: string) => ({ width: widthOf(s) });
        if (name === "roundRect") return (x: number, _y: number, w: number) => x < end && pills.push({ x, w });
        if (name === "fillText") return (s: string, x: number) => x < end && texts.push({ s, x });
        return () => {};
      },
      set: () => true,
    },
  ) as unknown as CanvasRenderingContext2D;
}

/** A fitter measuring with `widthOf`. */
function fitter(): TextFitter {
  const text = new TextFitter();
  text.setFont(canvas(0), "13px x");
  return text;
}

function row(refs: RefLabel[]): GraphRow {
  return { oid: "0".repeat(40), lane: 0, color: 0, edges: [], is_merge: false, summary: "s", author: "a", time: 0, refs };
}
const local = (name: string): RefLabel => ({ name, kind: "Local" });
const tag = (name: string): RefLabel => ({ name, kind: "Tag" });
const HEAD: RefLabel = { name: "HEAD", kind: "Head" };
const KINDS: HostKind[] = ["github", "gitlab", "bitbucket", "other"];
/** Marks for `name` on its first `count` kinds of server. */
const on = (count: number): BranchMarks => marksFor(KINDS.slice(0, count).map((kind, i) => ({ remote: `r${i}`, server: { kind, host: null } })));
const marksOfRows = (entries: [string, BranchMarks][], folds: [string, string[]][] = []): PillMarks => ({ local: new Map(entries), foldsInto: new Map(folds), kindOf: new Map() });

/** Code points shown of a branch's name: whole is infinite; a cut one less its `…` and, ticked, its `✓ `. */
function seen(name: string, shown: string, ticked: boolean): number {
  if (shown === name) return Infinity;
  return Math.max(0, [...shown].length - (shown === "" ? 0 : 1) - (ticked ? 2 : 0));
}

/** The texts a frame draws in the branch column of a one-row graph. */
function drawnTexts(r: GraphRow, refsWidth: number, current: CurrentBranch | null, marks: PillMarks | null): string[] {
  const texts: { s: string; x: number }[] = [];
  vi.stubGlobal("Path2D", undefined);
  drawGraph({
    ctx: canvas(refsWidth, [], texts),
    width: 900,
    height: ROW_HEIGHT,
    dpr: 1,
    scrollTop: 0,
    rowCount: 1,
    row: () => r,
    selectedOid: null,
    run: null,
    theme: { bg: "", fg: "", muted: "", accent: "", selection: "", lanes: [""], font: "13px x" },
    lanes: 1,
    now: 0,
    text: fitter(),
    ghost: null,
    refsWidth,
    current,
    target: null,
    marks,
  });
  return texts.map((t) => t.s);
}

test("`4vkKJ.e` on 4 remotes and `.A-` at 160 px: both show", () => {
  const r = row([local("4vkKJ.e"), local(".A-")]);
  const m = marksOfRows([["4vkKJ.e", on(4)]]);
  const texts = drawnTexts(r, 160, null, m);
  // The name whole, its pill's `+1` for the fourth kind of server, then `.A-`: nothing hidden.
  expect(texts).toEqual(["4vkKJ.e", "+1", ".A-"]);
});

test("dropping a server's mark never shows less of the name: `-r3q` on one remote keeps `-r…`, not `-…`", () => {
  // Giving the mark up adds the pill's `+1`, which can take more room than the mark freed.
  const name = "-r3q2x";
  const m = marksOfRows([[name, on(1)]]);
  const one = MARK_GAP + MARK_SIZE;
  for (let w = REFS_MIN; w <= 130; w++) {
    const r = row([local(name), tag("v12"), tag("v13")]);
    const text = fitter();
    const { chosen } = rowCandidates(r, w, null, text, m);
    const first = chosen.pills[0];
    // The room the name has with the mark, and with `+1` instead, beside the row's count `+2`.
    const lead = chosen.withLocal ? one : 0;
    const base = w - PAD - PAD - 8 - lead - (4 + text.width("+2"));
    const withMark = seen(name, text.fit(name, base - one), false);
    const without = seen(name, text.fit(name, base - MARK_GAP - text.width("+1")), false);
    expect(seen(name, first.shown, false), `${w}: ${first.shown}`).toBe(Math.max(withMark, without));
    // Equal: the mark stays.
    if (withMark >= without) expect(first.marksShown, `${w}`).toBe(1);
  }
});

test("at 80 px a shared first pill shows a name, not a mark alone, even at the cost of a label", () => {
  // With the local mark `dev` would be marks only beside `v1`; without it, `dev` and `+1`.
  const r = row([local("dev"), tag("v1")]);
  const m = marksOfRows([["dev", on(1)]]);
  const { a, b, chosen } = rowCandidates(r, REFS_MIN, null, fitter(), m);
  expect(a.pills[0].shown).toBe("");
  expect(a.left).toBe(0);
  expect(b.left).toBe(1);
  expect(chosen).toEqual(b);
  expect(drawnTexts(r, REFS_MIN, null, m)).toEqual(["dev", "+1"]);
  // Where no candidate shows any of the name, as with `mpnpGqn` on 3 remotes and 2 tags (the
  // layout without local marks had no name either), the mark is kept.
  const bare = row([local("mpnpGqn"), tag("v1"), tag("v2")]);
  const three = marksOfRows([["mpnpGqn", on(3)]]);
  const c = rowCandidates(bare, REFS_MIN, null, fitter(), three);
  expect([c.a.pills[0].shown, c.b.pills[0].shown, c.chosen.withLocal]).toEqual(["", "", true]);
});

test("a ticked name is counted in code points: `r🎉…` shows 1 character, not 2", () => {
  // The layout without the mark shows more of the name: it is readable, the marked one is not.
  const name = "r🎉能-tail";
  const r = row([HEAD, local(name), tag("v1")]);
  const current = currentBranch(name);
  for (let w = REFS_MIN; w <= 120; w++) {
    const c = rowCandidates(r, w, current, fitter(), null);
    const shown = c.chosen.pills[0]?.shown ?? "";
    const s = seen(current.text, shown, true);
    // A cut name keeps its mark only with at least 3 characters showing.
    if (c.chosen.withLocal && s !== Infinity && c.b.readable) expect(s, `${w}: ${shown}`).toBeGreaterThanOrEqual(3);
  }
});

/** A small seeded generator, so a failure names its case and repeats. */
function random(seed: number) {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const LETTERS = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._/";
const WIDE = ["支", "復", "能", "שׁ", "ל", "🎉", "👍🏽", "é"];

/** One random row: its labels, the marks its local branches carry, its current branch. */
function randomRow(next: () => number, i: number): { r: GraphRow; marks: PillMarks; current: CurrentBranch | null } {
  const name = () => {
    const len = 1 + Math.floor(next() ** 2 * 40);
    let s = "";
    for (let c = 0; c < len; c++) s += next() < 0.08 ? WIDE[Math.floor(next() * WIDE.length)] : LETTERS[Math.floor(next() * LETTERS.length)];
    return `${s}${i}`;
  };
  const refs: RefLabel[] = [];
  const entries: [string, BranchMarks][] = [];
  const folds: [string, string[]][] = [];
  let current: CurrentBranch | null = null;
  const count = 1 + Math.floor(next() * 6);
  for (let l = 0; l < count; l++) {
    const p = next();
    if (p < 0.45) {
      const n = name();
      refs.push(local(n));
      const remotes = Math.floor(next() * 5);
      if (remotes > 0) {
        entries.push([n, on(remotes)]);
        if (next() < 0.5) {
          refs.push({ name: `origin/${n}`, kind: "Remote" });
          folds.push([`origin/${n}`, [n]]);
        }
      }
      if (current === null && next() < 0.25) {
        current = currentBranch(n);
        refs.unshift(HEAD);
      }
    } else if (p < 0.65) refs.push({ name: `origin/${name()}`, kind: "Remote" });
    else if (p < 0.9) refs.push(tag(name()));
    else refs.push({ name: `/w/${name()}`, kind: "Worktree" });
  }
  return { r: row(refs), marks: marksOfRows(entries, folds), current };
}

/** Whether layout `b` scores better than `a`: readable, then fewer hidden, then more of a cut name's first 3 characters. */
function scoresBetter(b: CandidateLayout, a: CandidateLayout): boolean {
  if (b.readable !== a.readable) return b.readable;
  if (b.left !== a.left) return b.left < a.left;
  return b.seen3 > a.seen3;
}

test("seeded random rows at widths from 80 to 360: the layout used is the best candidate, drawn and hit as laid out", () => {
  const next = random(20261228);
  let cases = 0;
  const fewer: string[] = [];
  const empty: string[] = [];
  for (let i = 0; i < 2500; i++) {
    const { r, marks, current } = randomRow(next, i);
    const widths = [REFS_MIN, 96, 120, 160, 200, REFS_MAX, REFS_MIN + Math.floor(next() * (REFS_MAX - REFS_MIN))];
    for (const w of widths) {
      cases++;
      const end = w - PAD;
      const what = `row ${i} at ${w}: ${r.refs.map((l) => `${l.kind[0]}:${l.name}`).join(" ")}`;
      const { a, b, chosen } = rowCandidates(r, w, current, fitter(), marks);
      // The best of the two, the marks keeping a tie; never more hidden than without local marks.
      expect(scoresBetter(a, chosen), what).toBe(false);
      expect(scoresBetter(b, chosen), what).toBe(false);
      expect(chosen.left, what).toBeLessThanOrEqual(b.left);
      expect([a.pills, b.pills], what).toContainEqual(chosen.pills);
      // Every pill and the count inside the column.
      for (const p of chosen.pills) expect(p.x + p.w, what).toBeLessThanOrEqual(end + 1e-9);
      // What is drawn is what was laid out, and each pill answers its own label.
      const pills: { x: number; w: number }[] = [];
      vi.stubGlobal("Path2D", undefined);
      drawGraph({
        ctx: canvas(w, pills),
        width: 900,
        height: ROW_HEIGHT,
        dpr: 1,
        scrollTop: 0,
        rowCount: 1,
        row: () => r,
        selectedOid: null,
        run: null,
        theme: { bg: "", fg: "", muted: "", accent: "", selection: "", lanes: [""], font: "13px x" },
        lanes: 1,
        now: 0,
        text: fitter(),
        ghost: null,
        refsWidth: w,
        current,
        target: null,
        marks,
      });
      const laid = chosen.pills.filter((p) => p.k >= 0);
      expect(pills, what).toEqual(laid.map((p) => ({ x: p.x, w: p.w })));
      const text = fitter();
      for (const p of chosen.pills) {
        const hit = pillAt(r, p.x + p.w / 2, w, current, null, text, marks);
        expect(hit, what).toEqual(p.k >= 0 ? r.refs[p.k] : "count");
      }
      // The guarantee against the layout without local marks: per pill, fewer characters only to
      // keep a mark with a readable name.
      for (const p of chosen.pills) {
        if (p.k < 0) continue;
        const label = r.refs[p.k];
        if (label.kind !== "Local" && label.kind !== "Remote") continue;
        const q = b.pills.find((o) => o.k === p.k);
        if (q === undefined) continue;
        const ticked = label.kind === "Local" && current !== null && label.name === current.name && r.refs.some((l) => l.kind === "Head");
        const name = ticked ? current!.text : labelText(label);
        const mine = seen(name, p.shown, ticked);
        const theirs = seen(name, q.shown, ticked);
        if (mine < theirs && !(chosen.withLocal && mine >= 3)) fewer.push(`${what}: ${p.shown} for ${q.shown}`);
        if (p.shown === "" && theirs > 0) empty.push(`${what}: ${q.shown}`);
      }
    }
  }
  expect(cases).toBe(2500 * 7);
  expect(fewer.slice(0, 5)).toEqual([]);
  expect(empty.slice(0, 5)).toEqual([]);
});
