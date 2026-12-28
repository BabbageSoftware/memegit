/**
 * The local mark's layout against the graph's layout before the mark (`baseLayout.fixture.ts`,
 * a verbatim copy of `placeLabels` at `da5e4204`): the reviewers' counter-examples, and a seeded
 * differential property test over random rows and widths. The layout without local marks is the
 * reference, pill for pill; the layout used never shows fewer labels, fewer server icons or less
 * of a name than the reference, except a local name cut to no fewer than 3 characters to keep
 * its mark; no pill passes the column's end; no row mixes marked and unmarked local pills; what
 * is laid out is what is drawn and hit.
 */
import { afterEach, expect, test, vi } from "vitest";
import type { GraphRow, RefLabel } from "../../ipc/bindings";
import type { HostKind } from "../remotes/host";
import { basePlaceLabels } from "./baseLayout.fixture";
import { currentBranch, drawGraph, PAD, pillAt, REFS_MAX, REFS_MIN, ROW_HEIGHT, rowLayouts, TextFitter, type CopiedLayout, type CurrentBranch } from "./draw";
import { marksFor, type BranchMarks, type PillMarks } from "./remoteMarks";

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
const remote = (name: string): RefLabel => ({ name, kind: "Remote" });
const tag = (name: string): RefLabel => ({ name, kind: "Tag" });
const HEAD: RefLabel = { name: "HEAD", kind: "Head" };
const KINDS: HostKind[] = ["github", "gitlab", "bitbucket", "other"];
/** Marks on the first `count` kinds of server. */
const on = (count: number): BranchMarks => marksFor(KINDS.slice(0, count).map((kind, i) => ({ remote: `r${i}`, server: { kind, host: null } })));
const marksOfRows = (entries: [string, BranchMarks][], folds: [string, string[]][] = []): PillMarks => ({ local: new Map(entries), foldsInto: new Map(folds), kindOf: new Map() });

/** Code points of a pill's name shown: whole is infinite; a cut one less its `…` and, ticked, its `✓ `. */
function seen(full: string, shown: string, ticked: boolean): number {
  if (shown === full) return Infinity;
  return Math.max(0, [...shown].length - (shown === "" ? 0 : 1) - (ticked ? 2 : 0));
}

/** The reference: the layout before the local mark, pill for pill, as `basePlaceLabels` places it. */
function reference(r: GraphRow, w: number, current: CurrentBranch | null, ghost: string | null, text: TextFitter, marks: PillMarks): CopiedLayout {
  const pills: CopiedLayout["pills"] = [];
  basePlaceLabels(r.refs, ghost, current, w - PAD, text, marks, (k, shown, x, pw, _ticked, marksShown) => pills.push({ k, shown, x, w: pw, marksShown }));
  const count = pills.find((p) => p.k === -2);
  return { pills, left: count === undefined ? 0 : Number(count.shown.slice(1)), withLocal: false };
}

/** The full text a pill was cut from: a ticked pill's `✓ name`, a ghost's text, else the label's text. */
function fullText(r: GraphRow, k: number, ticked: boolean, current: CurrentBranch | null, ghost: string | null, shown: string): string {
  if (k === -1) return ghost!;
  if (k === -2) return shown;
  if (ticked) return current!.text;
  const label = r.refs[k];
  if (label.kind === "Worktree") return label.name.slice(label.name.lastIndexOf("/") + 1) || label.name;
  return label.name;
}

/**
 * Checks one row at one width: B is the reference; the layout used costs nothing against it but
 * a local name cut to 3 or more characters to keep its mark; nothing past the column; no mixed
 * row; drawn and hit as laid out. Returns what the layout used is, for a test to look at.
 */
function check(r: GraphRow, w: number, current: CurrentBranch | null, marks: PillMarks, ghost: string | null = null, what = ""): CopiedLayout {
  const text = fitter();
  const { a, b, chosen } = rowLayouts(r, w, current, ghost, text, marks);
  const ref = reference(r, w, current, ghost, text, marks);
  // (i) Without local marks the layout is the one before them.
  expect(b, `${what} B`).toEqual(ref);
  expect([a, b], what).toContainEqual(chosen);
  // (ii) Nothing lost against the reference.
  expect(chosen.left, what).toBeLessThanOrEqual(ref.left);
  const tickedAt = (k: number) => current !== null && k >= 0 && r.refs[k].kind === "Local" && r.refs[k].name === current.name && r.refs.some((l) => l.kind === "Head");
  for (const q of ref.pills) {
    if (q.k === -2) continue;
    const p = chosen.pills.find((o) => o.k === q.k);
    expect(p, `${what}: pill ${q.k} placed`).toBeDefined();
    expect(p!.marksShown, `${what}: ${q.shown} marks`).toBeGreaterThanOrEqual(q.marksShown);
    if (q.shown !== "") expect(p!.shown, `${what}: ${q.shown} not emptied`).not.toBe("");
    const ticked = tickedAt(q.k);
    const full = fullText(r, q.k, ticked, current, ghost, q.shown);
    const mine = seen(full, p!.shown, ticked);
    const theirs = seen(full, q.shown, ticked);
    if (mine < theirs) {
      expect(chosen.withLocal && r.refs[q.k].kind === "Local", `${what}: ${p!.shown} for ${q.shown}`).toBe(true);
      expect(mine, `${what}: ${p!.shown} for ${q.shown}`).toBeGreaterThanOrEqual(3);
    }
  }
  // (iii) Nothing past the column's end.
  for (const p of chosen.pills) expect(p.x + p.w, what).toBeLessThanOrEqual(w - PAD + 1e-9);
  // (iv) and (v): drawn as laid out, every local pill marked or none, each pill hit as itself.
  const pills: { x: number; w: number }[] = [];
  const strokes: number[] = [];
  vi.stubGlobal("Path2D", class {});
  let tx = 0;
  const ctx = new Proxy(
    {},
    {
      get: (_t, name) => {
        if (name === "measureText") return (s: string) => ({ width: widthOf(s) });
        if (name === "roundRect") return (x: number, _y: number, pw: number) => x < w && pills.push({ x, w: pw });
        if (name === "translate") return (x: number) => (tx = x);
        if (name === "stroke") return (path?: object) => path !== undefined && tx < w && strokes.push(tx);
        return () => {};
      },
      set: () => true,
    },
  ) as unknown as CanvasRenderingContext2D;
  drawGraph({
    ctx,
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
    ghost: ghost === null ? null : { label: { oid: r.oid, text: ghost }, parents: [] },
    refsWidth: w,
    current,
    target: null,
    marks,
  });
  expect(pills, what).toEqual(chosen.pills.filter((p) => p.k !== -2).map((p) => ({ x: p.x, w: p.w })));
  // A local mark drawn at x + 4 of each local pill, or of none.
  const locals = chosen.pills.filter((p) => p.k >= 0 && r.refs[p.k].kind === "Local");
  for (const p of locals) expect(strokes.includes(p.x + 4), `${what}: ${p.shown} marked`).toBe(chosen.withLocal);
  for (const p of chosen.pills) {
    const hit = pillAt(r, p.x + p.w / 2, w, current, ghost, fitter(), marks);
    expect(hit, what).toEqual(p.k >= 0 ? r.refs[p.k] : p.k === -2 ? "count" : "ghost");
  }
  return chosen;
}

/** The texts of the layout used. */
const texts = (l: CopiedLayout) => l.pills.map((p) => p.shown);

test("`HEAD` + ticked `i8dx.0svK43.A35._MjGr.7JDi7KAo/0` on 2 remotes + `5` at 160 px: as before the mark", () => {
  const name = "i8dx.0svK43.A35._MjGr.7JDi7KAo/0";
  const r = row([HEAD, local(name), tag("5")]);
  const m = marksOfRows([[name, on(2)]]);
  const used = check(r, 160, currentBranch(name), m);
  expect(used.pills.map((p) => p.k)).toEqual([1, 2]);
  expect(used.left).toBe(0);
});

test("`vg-wcnN` on 2 remotes at 96 px keeps both server marks", () => {
  for (const refs of [[local("vg-wcnN")], [local("vg-wcnN"), tag("v1")]]) {
    const used = check(row(refs), 96, null, marksOfRows([["vg-wcnN", on(2)]]));
    expect(used.pills[0].marksShown).toBe(2);
  }
});

test("a local `m` on 4 remotes at 96 px keeps every server mark the layout before the mark shows", () => {
  for (const w of [88, 92, 96, 100, 104]) {
    check(row([local("m")]), w, null, marksOfRows([["m", on(4)]]), null, `${w}`);
  }
});

test("a ticked `LtIlb0H` on 1 remote at 80 px loses nothing against the layout before the mark", () => {
  const r = row([HEAD, local("wt-6r"), local("LtIlb0H"), remote("origin/urd6v2v"), tag("co")]);
  const used = check(r, REFS_MIN, currentBranch("LtIlb0H"), marksOfRows([["LtIlb0H", on(1)]]));
  expect(used.pills[0].shown).not.toBe("");
});

test("`✓ main`, `feature` and `v1` all show at 160 px; a shared `main` on 3 remotes and a tag show `main` at 120 px", () => {
  const first = check(row([HEAD, local("feature"), local("main"), tag("v1")]), 160, currentBranch("main"), marksOfRows([]));
  expect(texts(first)).toEqual(["✓ main", "feature", "v1"]);
  const shared = check(row([local("main"), tag("v1")]), 120, null, marksOfRows([["main", on(3)]]));
  expect(texts(shared)[0]).toBe("main");
});

test("a row that fits keeps its local marks; a cut name with 3 or more characters keeps its mark", () => {
  expect(check(row([local("main"), tag("v1")]), 160, null, marksOfRows([])).withLocal).toBe(true);
  const cut = check(row([local("2026-12-21-perseus-look")]), REFS_MIN, null, marksOfRows([]));
  expect(cut.withLocal).toBe(true);
  expect(seen("2026-12-21-perseus-look", cut.pills[0].shown, false)).toBeGreaterThanOrEqual(3);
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
const WIDE = ["支", "復", "能", "ש", "ל", "🎉", "👍🏽", "é"];

/** One random row: its labels, the marks its local branches carry, its current branch, and sometimes a ghost's pill. */
function randomRow(next: () => number, i: number): { r: GraphRow; marks: PillMarks; current: CurrentBranch | null; ghost: string | null } {
  const name = () => {
    // Now and then one letter alone, as `m`: a pill whose name never cuts, only its marks give way.
    if (next() < 0.05) return LETTERS[Math.floor(next() * 52)];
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
          refs.push(remote(`origin/${n}`));
          folds.push([`origin/${n}`, [n]]);
        }
      }
      if (current === null && next() < 0.25) {
        current = currentBranch(n);
        refs.unshift(HEAD);
      }
    } else if (p < 0.65) refs.push(remote(`origin/${name()}`));
    else if (p < 0.9) refs.push(tag(name()));
    else refs.push({ name: `/w/${name()}`, kind: "Worktree" });
  }
  return { r: row(refs), marks: marksOfRows(entries, folds), current, ghost: next() < 0.05 ? name() : null };
}

test("seeded random rows at widths from 80 to 360: B is the layout before the mark, and the layout used loses nothing against it", () => {
  const next = random(20261228);
  const ROWS = 2000;
  let cases = 0;
  let marked = 0;
  for (let i = 0; i < ROWS; i++) {
    const { r, marks, current, ghost } = randomRow(next, i);
    const widths = [REFS_MIN, 96, 120, 160, 200, REFS_MAX, REFS_MIN + Math.floor(next() * (REFS_MAX - REFS_MIN))];
    for (const w of widths) {
      cases++;
      const what = `row ${i} at ${w}: ${r.refs.map((l) => `${l.kind[0]}:${l.name}`).join(" ")}${ghost === null ? "" : ` ghost ${ghost}`}`;
      if (check(r, w, current, marks, ghost, what).withLocal) marked++;
    }
  }
  expect(cases).toBe(ROWS * 7);
  // Most rows keep their marks: the rule takes them away only when they would cost something.
  expect(marked / cases).toBeGreaterThan(0.5);
  // About a second alone; more under the whole suite's load.
}, 30_000);
