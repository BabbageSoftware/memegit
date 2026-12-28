/**
 * Tests of the graph's drawing (`draw.ts`): how a row's labels are laid out, cut, counted and
 * hit, the pill looks, the selection and run fills, servers' marks in pills, relative dates
 * and the text fitter's cuts, against a stand-in canvas context.
 */
import { afterEach, describe, expect, test, vi } from "vitest";
import type { BranchInfo_Serialize, GraphRow, RefLabel, Refs_Serialize } from "../../ipc/bindings";
import { LOCAL_GLYPH } from "../icons/hostPaths";
import { currentBranch, drawGraph, fullLabels, rowLayouts, hiddenLabels, labelAt, PAD, paintColour, pillAt, PILL_STYLES, REFS_MIN, relativeTime, ROW_HEIGHT, TextFitter, type CurrentBranch, type DrawInput, type Theme } from "./draw";
import { MARK_GAP, MARK_SIZE, marksFor, pillMarks, type BranchMarks, type PillMarks } from "./remoteMarks";

const local = (name: string): RefLabel => ({ name, kind: "Local" });
const HEAD: RefLabel = { name: "HEAD", kind: "Head" };
const tag = (name: string): RefLabel => ({ name, kind: "Tag" });
const remote = (name: string): RefLabel => ({ name, kind: "Remote" });

/** Marks for these local branches alone: nothing folds, no remote label has a known server. */
const localMarks = (entries: [string, BranchMarks][]): PillMarks => ({ local: new Map(entries), foldsInto: new Map(), kindOf: new Map() });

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
    run: null,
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
  expect(hiddenLabels(row([local("2026-12-21-perseus-look")]), 160, null, new TextFitter())).toBe(true);
});

test("hiddenLabels is true when a count is placed", () => {
  // Each pill fits whole; the third does not, so `+1` follows the second.
  expect(hiddenLabels(row([local("aa"), local("bb"), local("cccccccccccccc")]), 120, null, new TextFitter())).toBe(true);
});

test("hiddenLabels agrees with what drawGraph drew at 80, 160 and 360 px", () => {
  const rows = [
    row([local("main")]),
    row([HEAD, local("main"), remote("origin/main"), local("typo-for-play-gy"), tag("v1")]),
    row([local("2026-12-21-perseus-look"), local("x")]),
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

test("the rows of a run are filled as the selected row is; a row between them that the run lacks is not", () => {
  const rows = [0, 1, 2, 3].map((i) => ({ ...row([]), oid: String(i).repeat(40) }));
  const fills: number[] = [];
  const state: Record<string, unknown> = {};
  const ctx = new Proxy(
    {},
    {
      get: (_t, name) => {
        if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
        if (name === "fillRect") return (_x: number, y: number) => state.fillStyle === "#sel" && fills.push(y / ROW_HEIGHT);
        return () => {};
      },
      set: (_t, name, value) => {
        state[String(name)] = value;
        return true;
      },
    },
  ) as unknown as CanvasRenderingContext2D;
  drawGraph({
    ctx,
    width: 800,
    height: 4 * ROW_HEIGHT,
    dpr: 1,
    scrollTop: 0,
    rowCount: 4,
    row: (i) => rows[i],
    selectedOid: rows[3].oid,
    run: new Set([rows[0].oid, rows[2].oid]),
    theme: { bg: "", fg: "", muted: "", accent: "", selection: "#sel", lanes: [""], font: "13px x" },
    lanes: 1,
    now: 0,
    text: new TextFitter(),
    ghost: null,
    refsWidth: 160,
    current: null,
    target: null,
  });
  expect(fills).toEqual([0, 2, 3]);
});

describe("a local branch on a remote carries its server's icons", () => {
  const github = { remote: "origin", server: { kind: "github" as const, host: "github.com" } };
  const other = { remote: "mirror", server: { kind: "other" as const, host: null } };
  const marks = localMarks([
    ["main", marksFor([github])],
    ["fix", marksFor([github, other])],
    ["2026-12-21-perseus-look", marksFor([github])],
  ]);
  const one = MARK_GAP + MARK_SIZE;
  /** Every local branch's pill starts with the local mark, before its name. */
  const LOCAL = LOCAL_GLYPH.slice(0, 6);

  afterEach(() => vi.unstubAllGlobals());

  /** Draws a one-row graph; records texts, and each mark drawn as the path's first characters and its x. */
  function frame(r: GraphRow, refsWidth: number, current: CurrentBranch | null, m: PillMarks | null) {
    vi.stubGlobal(
      "Path2D",
      class {
        constructor(public d: string) {}
      },
    );
    const texts: string[] = [];
    const drawnMarks: { d: string; x: number }[] = [];
    let x = 0;
    const ctx = new Proxy(
      {},
      {
        get: (_t, name) => {
          if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
          if (name === "fillText") return (s: string, at: number) => at < refsWidth && texts.push(s);
          if (name === "translate") return (at: number) => (x = at);
          if (name === "fill" || name === "stroke") return (p?: { d: string }) => p && drawnMarks.push({ d: p.d.slice(0, 6), x });
          return () => {};
        },
        set: () => true,
      },
    ) as unknown as CanvasRenderingContext2D;
    drawGraph({
      ctx,
      width: 800,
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
      text: new TextFitter(),
      ghost: null,
      refsWidth,
      current,
      target: null,
      marks: m,
    });
    return { texts, drawnMarks };
  }

  test("the pill is wider by a gap and a mark per kind of server, after the name", () => {
    const r = row([local("main"), tag("v1")]);
    const text = new TextFitter();
    // `main` is the local mark and its gap, 28 px of text, 8 of padding, then one mark.
    const end = PAD + one + 28 + 8 + one;
    expect(labelAt(r, end - 1, 360, null, null, text, marks)).toEqual(local("main"));
    expect(labelAt(r, end - 1, 360, null, null, text, null)).toEqual(tag("v1"));
    const { drawnMarks } = frame(r, 360, null, marks);
    expect(drawnMarks).toEqual([
      { d: LOCAL, x: PAD + 4 },
      { d: "M12 .2", x: PAD + 4 + one + 28 + MARK_GAP },
    ]);
  });

  test("one mark per kind, in order: GitHub's, then the server glyph", () => {
    const { drawnMarks } = frame(row([local("fix")]), 360, null, marks);
    expect(drawnMarks.map((m) => m.d)).toEqual([LOCAL, "M12 .2", "M3.5 2"]);
    expect(drawnMarks[2].x - drawnMarks[1].x).toBe(one);
  });

  test("a branch on no remote, and tags and worktrees of the same name, carry no server's mark", () => {
    // A remote branch's pill carries its own server's icon, first: see "a remote branch's pill".
    // A local branch's pill starts with the local mark all the same.
    const r = row([local("wip"), tag("main"), { name: "main", kind: "Worktree" }]);
    expect(frame(r, 360, null, marks).drawnMarks).toEqual([{ d: LOCAL, x: PAD + 4 }]);
    expect(frame(row([local("main")]), 360, null, null).drawnMarks).toEqual([{ d: LOCAL, x: PAD + 4 }]);
  });

  test("the current branch's ticked pill carries them too", () => {
    const { texts, drawnMarks } = frame(row([HEAD, local("main")]), 360, currentBranch("main"), marks);
    expect(texts).toEqual(["✓ main"]);
    expect(drawnMarks).toEqual([
      { d: LOCAL, x: PAD + 4 },
      { d: "M12 .2", x: PAD + 4 + one + 7 * 6 + MARK_GAP },
    ]);
  });

  test("a pill shortened for lack of room shortens the name, never the icons", () => {
    const r = row([local("2026-12-21-perseus-look")]);
    const plain = frame(r, 160, null, null).texts[0];
    const { texts, drawnMarks } = frame(r, 160, null, marks);
    expect(texts[0].endsWith("…")).toBe(true);
    expect(texts[0].length).toBeLessThan(plain.length);
    // The local mark, then the server's.
    expect(drawnMarks.map((m) => m.d)).toEqual([LOCAL, "M12 .2"]);
    // The mark ends inside the column.
    expect(drawnMarks[1].x + MARK_SIZE).toBeLessThanOrEqual(160 - PAD - 4);
    expect(hiddenLabels(r, 160, null, new TextFitter(), marks)).toBe(true);
    expect(hiddenLabels(row([local("main")]), 160, null, new TextFitter(), marks)).toBe(false);
  });

  test("more than three kinds: three marks, then the count in the pill", () => {
    const all = (kind: "github" | "gitlab" | "bitbucket" | "other", remote: string) => ({ remote, server: { kind, host: null } });
    const many = localMarks([["main", marksFor([all("gitlab", "a"), all("github", "b"), all("other", "c"), all("bitbucket", "d")])]]);
    const { texts, drawnMarks } = frame(row([local("main")]), 360, null, many);
    expect(drawnMarks.map((m) => m.d)).toEqual([LOCAL, "m23.60", "M12 .2", "M3.5 2"]);
    expect(texts).toEqual(["main", "+1"]);
  });

  test("at the narrowest column, the marks stay inside it: the name goes first, then marks, the rest counted in the pill", () => {
    const all = (kind: "github" | "gitlab" | "bitbucket" | "other", remote: string) => ({ remote, server: { kind, host: null } });
    const four = marksFor([all("gitlab", "a"), all("github", "b"), all("other", "c"), all("bitbucket", "d")]);
    const three = marksFor([all("gitlab", "a"), all("github", "b"), all("other", "c")]);
    const LONG = "2026-12-21-perseus-look";
    const narrow = localMarks([
      [LONG, four],
      ["x", three],
    ]);
    const width = REFS_MIN;
    const end = width - PAD;
    /** Everything drawn in the branch column of a one-row graph: [x, right edge] of each text and mark. */
    function spans(r: GraphRow) {
      vi.stubGlobal(
        "Path2D",
        class {
          constructor(public d: string) {}
        },
      );
      const out: { what: string; x: number; right: number }[] = [];
      let tx = 0;
      const ctx = new Proxy(
        {},
        {
          get: (_t, name) => {
            if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
            if (name === "fillText") return (s: string, at: number) => at < width && out.push({ what: s, x: at, right: at + s.length * 7 });
            if (name === "translate") return (at: number) => (tx = at);
            if (name === "fill" || name === "stroke") return (p?: { d: string }) => p && out.push({ what: p.d.slice(0, 6), x: tx, right: tx + MARK_SIZE });
            return () => {};
          },
          set: () => true,
        },
      ) as unknown as CanvasRenderingContext2D;
      drawGraph({
        ctx,
        width: 800,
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
        text: new TextFitter(),
        ghost: null,
        refsWidth: width,
        current: null,
        target: null,
        marks: narrow,
      });
      return out;
    }
    /** The servers' marks among what is drawn: paths, not texts, and not the local mark. */
    const serverMarks = (drawn: { what: string }[]) => drawn.filter((s) => /^[Mm]/.test(s.what) && s.what.length === 6 && s.what !== LOCAL);
    // Three marks fit with `x`, as before the local mark; with it `x` would be cut to nothing,
    // so the row is drawn without it.
    const alone = spans(row([local("x")]));
    expect(alone.map((s) => s.what)).toEqual(["x", "m23.60", "M12 .2", "M3.5 2"]);
    // Four kinds and another label to count: the name is cut to nothing, then marks give way to
    // the pill's count, which says how many kinds are not shown; the row's `+1` still follows.
    // As before the local mark: with it the pill would show fewer marks, so it is drawn without.
    const r = row([local(LONG), tag("v1")]);
    const drawn = spans(r);
    for (const s of drawn) expect(s.right, `${s.what} at ${s.x}`).toBeLessThanOrEqual(end);
    expect(drawn.map((s) => s.what)).toEqual(["", "m23.60", "+3", "+1"]);
    const marksDrawn = serverMarks(drawn);
    const texts = drawn.filter((s) => s.what !== LOCAL && !marksDrawn.includes(s)).map((s) => s.what);
    expect(marksDrawn.length).toBeLessThan(3);
    expect(texts).toContain(`+${4 - marksDrawn.length}`);
    expect(texts[texts.length - 1]).toBe("+1");
    // What is hidden is said: the card shows for this row.
    expect(hiddenLabels(r, width, null, new TextFitter(), narrow)).toBe(true);
  });

  test("the hidden-labels count is placed after a pill with marks as the layout says", () => {
    const r = row([local("main"), local("bb"), local("cccccccccccccc")]);
    const text = new TextFitter();
    // With local marks `main` would leave no room for `bb` with the count after it: the row is
    // laid out without them, `bb` fits, and the count `+1` follows it.
    expect(pillAt(r, PAD + 36 + one + 4 + 22 + 4, 130, null, null, text, marks)).toBe("count");
  });
});

describe("a remote branch's pill starts with its server's icon; a local pill folds it on the same commit", () => {
  const A = "a".repeat(40);
  const B = "b".repeat(40);
  const one = MARK_GAP + MARK_SIZE;
  const GITHUB = "M12 .2";
  const GLYPH = "M3.5 2";
  /** Every local branch's pill starts with the local mark. */
  const LOCAL = LOCAL_GLYPH.slice(0, 6);
  function branch(name: string, oid: string, upstream: string | null): BranchInfo_Serialize {
    return {
      name,
      oid,
      upstream,
      upstream_configured: upstream !== null,
      upstream_remote: upstream === null ? null : upstream.split("/")[0],
      upstream_branch: null,
      ahead: 0,
      behind: 0,
      is_head: false,
      worktree: null,
    };
  }
  const github = (name: string) => ({ name, address: `git@github.com:${name}/app.git`, separate_push: false, holds_secret: false });
  function refsOf(over: Partial<Refs_Serialize>): Refs_Serialize {
    return {
      head: { Branch: "main" },
      locals: [],
      remotes: [],
      tags: [],
      stashes: [],
      remote_names: ["origin"],
      active_remote: "origin",
      unborn_upstream: null,
      worktrees: [],
      remote_addresses: [github("origin")],
      ...over,
    };
  }
  /** `main` and `origin/main` on the same commit, on GitHub. */
  const same = pillMarks(refsOf({ locals: [branch("main", A, "origin/main")], remotes: [{ name: "origin/main", oid: A }] }));

  afterEach(() => vi.unstubAllGlobals());

  /** Draws a one-row graph; records each text and mark drawn in the branch column, with its x. */
  function frame(r: GraphRow, refsWidth: number, m: PillMarks | null, current: CurrentBranch | null = null) {
    vi.stubGlobal(
      "Path2D",
      class {
        constructor(public d: string) {}
      },
    );
    const out: { what: string; x: number; right: number }[] = [];
    let tx = 0;
    const ctx = new Proxy(
      {},
      {
        get: (_t, name) => {
          if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
          if (name === "fillText") return (s: string, at: number) => at < refsWidth && out.push({ what: s, x: at, right: at + s.length * 7 });
          if (name === "translate") return (at: number) => (tx = at);
          if (name === "fill" || name === "stroke") return (p?: { d: string }) => p && out.push({ what: p.d.slice(0, 6), x: tx, right: tx + MARK_SIZE });
          return () => {};
        },
        set: () => true,
      },
    ) as unknown as CanvasRenderingContext2D;
    drawGraph({
      ctx,
      width: 800,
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
      text: new TextFitter(),
      ghost: null,
      refsWidth,
      current,
      target: null,
      marks: m,
    });
    return out;
  }

  test("same commit: one pill, `main` then the icon; the hit test, the hidden count and the card's labels agree", () => {
    const r = row([local("main"), remote("origin/main")]);
    const drawn = frame(r, 360, same);
    expect(drawn.map((d) => d.what)).toEqual([LOCAL, "main", GITHUB]);
    expect(drawn[2].x).toBe(PAD + 4 + one + 28 + MARK_GAP);
    const text = new TextFitter();
    // The folded pill is the local branch's, all along; past it there is nothing.
    const end = PAD + one + 28 + 8 + one;
    for (let x = PAD; x < end; x++) expect(labelAt(r, x, 360, null, null, text, same)).toEqual(local("main"));
    for (let x = end; x < 360; x++) expect(pillAt(r, x, 360, null, null, text, same)).toBeNull();
    expect(hiddenLabels(r, 360, null, text, same)).toBe(false);
    expect(fullLabels(r, null, same)).toEqual([{ label: local("main"), ticked: false }]);
    // The current branch's ticked pill folds it too.
    const ticked = row([HEAD, local("main"), remote("origin/main")]);
    expect(frame(ticked, 360, same, currentBranch("main")).map((d) => d.what)).toEqual([LOCAL, "✓ main", GITHUB]);
    expect(hiddenLabels(ticked, 360, currentBranch("main"), text, same)).toBe(false);
    expect(fullLabels(ticked, currentBranch("main"), same)).toEqual([{ label: local("main"), ticked: true }]);
  });

  test("a row with only the remote branch: an outlined pill that starts with the icon, then `origin/main`", () => {
    const r = row([remote("origin/main")]);
    const drawn = frame(r, 360, same);
    expect(drawn).toEqual([
      { what: GITHUB, x: PAD + 4, right: PAD + 4 + MARK_SIZE },
      { what: "origin/main", x: PAD + 4 + one, right: PAD + 4 + one + 77 },
    ]);
    const text = new TextFitter();
    const w = 77 + 8 + one;
    expect(labelAt(r, PAD, 360, null, null, text, same)).toEqual(remote("origin/main"));
    expect(labelAt(r, PAD + w - 1, 360, null, null, text, same)).toEqual(remote("origin/main"));
    expect(labelAt(r, PAD + w, 360, null, null, text, same)).toBeNull();
    expect(hiddenLabels(r, 360, null, text, same)).toBe(false);
    // With no references read yet, the same room, and the generic glyph.
    expect(frame(r, 360, null).map((d) => d.what)).toEqual([GLYPH, "origin/main"]);
    expect(labelAt(r, PAD + w - 1, 360, null, null, text, null)).toEqual(remote("origin/main"));
  });

  test("different commits: the local pill carries no icon, the remote keeps its own pill", () => {
    const behind = pillMarks(refsOf({ locals: [branch("main", A, "origin/main")], remotes: [{ name: "origin/main", oid: B }] }));
    // Only possible while the rows are older than the references; drawn whole all the same.
    expect(frame(row([local("main"), remote("origin/main")]), 360, behind).map((d) => d.what)).toEqual([LOCAL, "main", GITHUB, "origin/main"]);
    expect(frame(row([local("main")]), 360, behind).map((d) => d.what)).toEqual([LOCAL, "main"]);
  });

  test("a remote label whose local branch's pill is on another row is drawn, never left out", () => {
    const r = row([remote("origin/main"), tag("v1")]);
    expect(frame(r, 360, same).map((d) => d.what)).toEqual([GITHUB, "origin/main", "v1"]);
    expect(fullLabels(r, null, same).map((l) => l.label)).toEqual([remote("origin/main"), tag("v1")]);
  });

  test("the narrowest column: a remote pill keeps its icon and shortens its name, then joins the hidden labels whole", () => {
    const LONG = "origin/2026-12-21-perseus-look";
    const end = REFS_MIN - PAD;
    // First on its row: the icon stays, the name is cut.
    const alone = row([remote(LONG)]);
    const drawn = frame(alone, REFS_MIN, same);
    expect(drawn[0]).toEqual({ what: GLYPH, x: PAD + 4, right: PAD + 4 + MARK_SIZE });
    expect(drawn[1].what.endsWith("…")).toBe(true);
    for (const d of drawn) expect(d.right, `${d.what} at ${d.x}`).toBeLessThanOrEqual(end);
    expect(hiddenLabels(alone, REFS_MIN, null, new TextFitter(), same)).toBe(true);
    // Not first: no room for it whole, so it is counted, icon and all.
    const after = row([tag("v1"), remote(LONG)]);
    expect(frame(after, REFS_MIN, same).map((d) => d.what)).toEqual(["v1", "+1"]);
    expect(pillAt(after, PAD + 14 + 8 + 4, REFS_MIN, null, null, new TextFitter(), same)).toBe("count");
    // A folded remote is not counted: nothing is hidden beside `main` and its icons.
    expect(frame(row([local("main"), remote("origin/main")]), REFS_MIN, same).map((d) => d.what)).toEqual([LOCAL, "main", GITHUB]);
    expect(hiddenLabels(row([local("main"), remote("origin/main")]), REFS_MIN, null, new TextFitter(), same)).toBe(false);
  });

  test("two remotes on the same server, one behind: one icon on `main`, `fork/main` folded, `origin/main` on its own row with its icon", () => {
    const m = pillMarks(
      refsOf({
        locals: [branch("main", A, "origin/main")],
        remotes: [
          { name: "fork/main", oid: A },
          { name: "origin/main", oid: B },
        ],
        remote_names: ["fork", "origin"],
        remote_addresses: [github("fork"), github("origin")],
      }),
    );
    const here = row([local("main"), remote("fork/main")]);
    const there = row([remote("origin/main")]);
    expect(frame(here, 360, m).map((d) => d.what)).toEqual([LOCAL, "main", GITHUB]);
    expect(frame(there, 360, m).map((d) => d.what)).toEqual([GITHUB, "origin/main"]);
    const text = new TextFitter();
    expect(labelAt(here, PAD + one + 28 + 8 + one + 2, 360, null, null, text, m)).toBeNull();
    expect(labelAt(there, PAD + 2, 360, null, null, text, m)).toEqual(remote("origin/main"));
    expect(hiddenLabels(here, 360, null, text, m)).toBe(false);
    expect(fullLabels(here, null, m)).toEqual([{ label: local("main"), ticked: false }]);
    expect(m.local.get("main")!.where).toEqual(["On this computer", "On fork (github.com)"]);
  });
});

describe("a local branch's pill starts with the local mark", () => {
  const A = "a".repeat(40);
  const one = MARK_GAP + MARK_SIZE;
  const LOCAL = LOCAL_GLYPH.slice(0, 6);
  const GITHUB = "M12 .2";
  /** `main` and `origin/main` on the same commit, on GitHub. */
  const same = pillMarks({
    head: { Branch: "main" },
    locals: [
      { name: "main", oid: A, upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
    ],
    remotes: [{ name: "origin/main", oid: A }],
    tags: [],
    stashes: [],
    remote_names: ["origin"],
    active_remote: "origin",
    unborn_upstream: null,
    worktrees: [],
    remote_addresses: [{ name: "origin", address: "git@github.com:o/app.git", separate_push: false, holds_secret: false }],
  });

  afterEach(() => vi.unstubAllGlobals());

  /** Draws a one-row graph; records each text and mark drawn in the branch column, with its x and right edge, and each ring's x and width. */
  function frame(r: GraphRow, refsWidth: number, m: PillMarks | null, current: CurrentBranch | null = null, target: DrawInput["target"] = null) {
    vi.stubGlobal(
      "Path2D",
      class {
        constructor(public d: string) {}
      },
    );
    const out: { what: string; x: number; right: number }[] = [];
    const rings: { x: number; w: number }[] = [];
    let tx = 0;
    let strokeStyle = "";
    const ctx = new Proxy(
      {},
      {
        get: (_t, name) => {
          if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
          if (name === "fillText") return (s: string, at: number) => at < refsWidth && out.push({ what: s, x: at, right: at + s.length * 7 });
          if (name === "translate") return (at: number) => (tx = at);
          if (name === "fill" || name === "stroke") return (p?: { d: string }) => p && out.push({ what: p.d.slice(0, 6), x: tx, right: tx + MARK_SIZE });
          // The ring is the one rounded rectangle in the accent colour, 2 px outside its pill.
          if (name === "roundRect") return (x: number, _y: number, w: number) => strokeStyle === "#acc" && rings.push({ x: x + 2, w: w - 4 });
          return () => {};
        },
        set: (_t, name, v) => {
          if (name === "strokeStyle") strokeStyle = v;
          return true;
        },
      },
    ) as unknown as CanvasRenderingContext2D;
    drawGraph({
      ctx,
      width: 800,
      height: ROW_HEIGHT,
      dpr: 1,
      scrollTop: 0,
      rowCount: 1,
      row: () => r,
      selectedOid: null,
      run: null,
      theme: { bg: "", fg: "", muted: "", accent: "#acc", selection: "", lanes: [""], font: "13px x" },
      lanes: 1,
      now: 0,
      text: new TextFitter(),
      ghost: null,
      refsWidth,
      current,
      target,
      marks: m,
    });
    return { out, rings };
  }

  test("the mark, then the name; the pill is wider by a mark and a gap, and the hit test and the ring agree", () => {
    const r = row([local("main"), tag("v1")]);
    const { out } = frame(r, 360, null);
    expect(out).toEqual([
      { what: LOCAL, x: PAD + 4, right: PAD + 4 + MARK_SIZE },
      { what: "main", x: PAD + 4 + one, right: PAD + 4 + one + 28 },
      { what: "v1", x: PAD + 28 + 8 + one + 4 + 4, right: PAD + 28 + 8 + one + 4 + 4 + 14 },
    ]);
    const text = new TextFitter();
    const w = 28 + 8 + one;
    expect(labelAt(r, PAD, 360, null, null, text, null)).toEqual(local("main"));
    expect(labelAt(r, PAD + w - 1, 360, null, null, text, null)).toEqual(local("main"));
    expect(labelAt(r, PAD + w + 1, 360, null, null, text, null)).toBeNull();
    expect(labelAt(r, PAD + w + 4, 360, null, null, text, null)).toEqual(tag("v1"));
    // A drag over `main` rings the pill as wide as it is drawn and hit.
    const { rings } = frame(r, 360, null, null, { oid: r.oid, name: "main" });
    expect(rings).toEqual([{ x: PAD, w }]);
  });

  test("the current branch's pill: the mark, then `✓ main`", () => {
    const r = row([HEAD, local("main")]);
    const { out } = frame(r, 360, null, currentBranch("main"));
    expect(out.map((d) => d.what)).toEqual([LOCAL, "✓ main"]);
    expect(out[1].x).toBe(PAD + 4 + one);
    const w = 6 * 7 + 8 + one;
    expect(labelAt(r, PAD + w - 1, 360, currentBranch("main"), null, new TextFitter(), null)).toEqual(local("main"));
    expect(labelAt(r, PAD + w, 360, currentBranch("main"), null, new TextFitter(), null)).toBeNull();
  });

  test("a label shared with a remote: the local mark, the name, then the server's mark; the hit test covers all of it", () => {
    const r = row([local("main"), remote("origin/main")]);
    const { out } = frame(r, 360, same);
    expect(out).toEqual([
      { what: LOCAL, x: PAD + 4, right: PAD + 4 + MARK_SIZE },
      { what: "main", x: PAD + 4 + one, right: PAD + 4 + one + 28 },
      { what: GITHUB, x: PAD + 4 + one + 28 + MARK_GAP, right: PAD + 4 + one + 28 + MARK_GAP + MARK_SIZE },
    ]);
    const end = PAD + 28 + 8 + one + one;
    const text = new TextFitter();
    for (let x = PAD; x < end; x++) expect(labelAt(r, x, 360, null, null, text, same)).toEqual(local("main"));
    expect(pillAt(r, end, 360, null, null, text, same)).toBeNull();
    // The ticked pill too: the local mark, `✓ main`, GitHub's mark.
    const ticked = frame(row([HEAD, local("main"), remote("origin/main")]), 360, same, currentBranch("main")).out;
    expect(ticked.map((d) => d.what)).toEqual([LOCAL, "✓ main", GITHUB]);
  });

  test("cut to fit, the pill keeps its mark whole and cuts the name", () => {
    const r = row([local("2026-12-21-perseus-look")]);
    const { out } = frame(r, REFS_MIN, null);
    expect(out[0]).toEqual({ what: LOCAL, x: PAD + 4, right: PAD + 4 + MARK_SIZE });
    expect(out[1].what.endsWith("…")).toBe(true);
    for (const d of out) expect(d.right, `${d.what} at ${d.x}`).toBeLessThanOrEqual(REFS_MIN - PAD);
    expect(hiddenLabels(r, REFS_MIN, null, new TextFitter(), null)).toBe(true);
  });

  /** The texts and marks of a frame, and whether every pill drawn answers its own label at its left edge, middle and right edge. */
  function agrees(r: GraphRow, refsWidth: number, m: PillMarks | null, current: CurrentBranch | null) {
    const text = new TextFitter();
    const pills: { x: number; w: number }[] = [];
    let last = PAD;
    layoutOf(r, refsWidth, m, current, (x, w) => pills.push({ x, w }));
    for (const p of pills) {
      const hit = pillAt(r, p.x, refsWidth, current, null, text, m);
      for (const x of [p.x + p.w / 2, p.x + p.w - 0.5]) expect(pillAt(r, x, refsWidth, current, null, text, m)).toBe(hit);
      expect(p.x).toBeGreaterThanOrEqual(last);
      last = p.x + p.w;
    }
    expect(last).toBeLessThanOrEqual(refsWidth - PAD);
  }
  /** Every pill (round rect) a frame draws in the branch column: its x and width. */
  function layoutOf(r: GraphRow, refsWidth: number, m: PillMarks | null, current: CurrentBranch | null, pill: (x: number, w: number) => void) {
    const ctx = new Proxy(
      {},
      {
        get: (_t, name) => {
          if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
          if (name === "roundRect") return (x: number, _y: number, w: number) => x < refsWidth && pill(x, w);
          return () => {};
        },
        set: () => true,
      },
    ) as unknown as CanvasRenderingContext2D;
    drawGraph({
      ctx,
      width: 800,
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
      text: new TextFitter(),
      ghost: null,
      refsWidth,
      current,
      target: null,
      marks: m,
    });
  }
  const V1 = tag("v1");

  test("at the default 160 px, the current branch, another local branch and a tag all show, drawn without local marks", () => {
    const r = row([HEAD, local("feature"), local("main"), V1]);
    const { out } = frame(r, 160, null, currentBranch("main"));
    expect(out.map((d) => d.what)).toEqual(["✓ main", "feature", "v1"]);
    expect(hiddenLabels(r, 160, currentBranch("main"), new TextFitter(), null)).toBe(false);
    // Hit testing reads the same layout: `✓ main` is 50 px, `feature` 57, `v1` 22, 4 apart.
    const text = new TextFitter();
    expect(labelAt(r, PAD + 49, 160, currentBranch("main"), null, text, null)).toEqual(local("main"));
    expect(labelAt(r, PAD + 54, 160, currentBranch("main"), null, text, null)).toEqual(local("feature"));
    expect(labelAt(r, PAD + 54 + 56, 160, currentBranch("main"), null, text, null)).toEqual(local("feature"));
    expect(labelAt(r, PAD + 50 + 4 + 57 + 4, 160, currentBranch("main"), null, text, null)).toEqual(V1);
    agrees(r, 160, null, currentBranch("main"));
    // A drag over `feature` rings the pill as wide as it is drawn without its mark.
    expect(frame(r, 160, null, currentBranch("main"), { oid: r.oid, name: "feature" }).rings).toEqual([{ x: PAD + 50 + 4, w: 57 }]);
    // Not current: `main`, `feature` and `v1` all show too.
    expect(frame(row([local("main"), local("feature"), V1]), 160, null).out.map((d) => d.what)).toEqual(["main", "feature", "v1"]);
  });

  test("three short local branches at 120 px all show, without local marks; with room, each has its mark", () => {
    const r = row([local("main"), local("dev"), local("fix")]);
    expect(frame(r, 120, null).out.map((d) => d.what)).toEqual(["main", "dev", "fix"]);
    agrees(r, 120, null, null);
    expect(frame(r, 200, null).out.map((d) => d.what)).toEqual([LOCAL, "main", LOCAL, "dev", LOCAL, "fix"]);
    agrees(r, 200, null, null);
  });

  test("a row keeps its marks when dropping them would not show more", () => {
    // The long tag fits neither way: `main` keeps its mark, the tag is counted.
    const r = row([local("main"), tag("a-very-long-tag-name")]);
    expect(frame(r, 120, null).out.map((d) => d.what)).toEqual([LOCAL, "main", "+1"]);
    agrees(r, 120, null, null);
  });

  test("a name cut with 3 characters or more keeps the mark; with fewer, the mark gives way", () => {
    // Alone at 80 px: `2026-…` beside the mark.
    const alone = row([local("2026-12-21-perseus-look")]);
    const { out } = frame(alone, REFS_MIN, null);
    expect(out[0].what).toBe(LOCAL);
    expect(out[1].what).toBe("2026-…");
    // With a count to keep room for, the mark would leave `20…` and `+1`: drawn without marks,
    // `2026…` and `b` both show.
    const crowded = row([local("2026-12-21-perseus-look"), local("b")]);
    expect(frame(crowded, REFS_MIN, null).out.map((d) => d.what)).toEqual(["2026…", "b"]);
    agrees(crowded, REFS_MIN, null, null);
  });

  test("the current branch's pill at 80 and 96 px keeps name characters: the mark gives way first", () => {
    const r = row([HEAD, local("main"), local("feature"), V1]);
    // 80 px: with the mark only `✓ …` would show.
    expect(frame(r, REFS_MIN, null, currentBranch("main")).out.map((d) => d.what)).toEqual(["✓ ma…", "+2"]);
    agrees(r, REFS_MIN, null, currentBranch("main"));
    // 96 px: with the mark `✓ ma…`; without, `✓ main` whole.
    expect(frame(r, 96, null, currentBranch("main")).out.map((d) => d.what)).toEqual(["✓ main", "+2"]);
    agrees(r, 96, null, currentBranch("main"));
  });

  test("the local mark gives way rather than cost a server's mark or a character of the name", () => {
    const github = { remote: "a", server: { kind: "github" as const, host: null } };
    const gitlab = { remote: "b", server: { kind: "gitlab" as const, host: null } };
    const other = { remote: "c", server: { kind: "other" as const, host: null } };
    const three = localMarks([["main", marksFor([github, gitlab, other])]]);
    // Alone at 96 px: with the mark `main` would be cut to `m…`; without it, whole with its three marks.
    expect(frame(row([local("main")]), 96, three).out.map((d) => d.what)).toEqual(["main", GITHUB, "m23.60", "M3.5 2"]);
    // With a tag after it at 120 px: `main`, its three marks and `v1`, as before the mark.
    const r = row([local("main"), V1]);
    expect(frame(r, 120, three).out.map((d) => d.what)).toEqual(["main", GITHUB, "m23.60", "M3.5 2", "v1"]);
    agrees(r, 120, three, null);
    // At 200 px it all fits with the mark.
    expect(frame(r, 200, three).out.map((d) => d.what)).toEqual([LOCAL, "main", GITHUB, "m23.60", "M3.5 2", "v1"]);
  });

  test("below any column the app draws, a first branch pill with no room even for its icon is counted, not placed", () => {
    // The layouts take any width; 30 px leaves 22 for the padding, the icon and the count `+1`.
    // A remote pill, as before the local mark: counted.
    const theirs = row([remote("origin/main")]);
    expect(frame(theirs, 30, null).out.map((d) => d.what)).toEqual(["+1"]);
    expect(pillAt(theirs, PAD, 30, null, null, new TextFitter(), null)).toBe("count");
    expect(hiddenLabels(theirs, 30, null, new TextFitter(), null)).toBe(true);
    // A local pill with its mark is counted too; that hides a label the layout without the mark
    // places (with an empty name, as before the mark), so that layout is used.
    const mine = row([local("main")]);
    const { a, b, chosen } = rowLayouts(mine, 30, null, null, new TextFitter(), null);
    expect(a.pills.map((p) => p.shown)).toEqual(["+1"]);
    expect(b.pills.map((p) => p.shown)).toEqual([""]);
    expect(chosen).toEqual(b);
    expect(frame(mine, 30, null).out.map((d) => d.what)).toEqual([""]);
  });

  test("tags, worktrees and HEAD's own pill carry no local mark", () => {
    const r = row([tag("v1"), { name: "/w/app", kind: "Worktree" }, HEAD]);
    expect(frame(r, 360, null).out.map((d) => d.what)).toEqual(["v1", "app", "HEAD"]);
  });
});

test("a cut text never splits an emoji, a skin tone or a combining sequence", () => {
  const text = new TextFitter();
  // Measured at 7 px a UTF-16 unit; room for 3 units and the ellipsis.
  expect(text.fit("ab👍🏽cd", 4 * 7)).toBe("ab…");
  expect(text.fit("ab👍🏽cd", 6 * 7)).toBe("ab…");
  expect(text.fit("ab👍🏽cd", 7 * 7)).toBe("ab👍🏽…");
  expect(text.fit("abe\u0301cd", 4 * 7)).toBe("ab…");
  expect(text.fit("abe\u0301cd", 5 * 7)).toBe("abe\u0301…");
  expect(text.fit("abcdef", 4 * 7)).toBe("abc…");
  // Cut at the 400 units measured, inside an emoji: back to before it.
  expect(text.fit(`${"a".repeat(399)}👍b`, 10_000)).toBe(`${"a".repeat(399)}…`);
});

describe("relativeTime", () => {
  const NOW = 2_000_000_000;
  const dateOf = (t: number) => {
    const d = new Date(t * 1000);
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  };

  test("seconds, minutes, hours and days change at their boundaries", () => {
    expect(relativeTime(NOW, NOW)).toBe("0s");
    expect(relativeTime(NOW - 59, NOW)).toBe("59s");
    expect(relativeTime(NOW - 59.9, NOW)).toBe("59s");
    expect(relativeTime(NOW - 60, NOW)).toBe("1m");
    expect(relativeTime(NOW - (59 * 60 + 59), NOW)).toBe("59m");
    expect(relativeTime(NOW - 3600, NOW)).toBe("1h");
    expect(relativeTime(NOW - (23 * 3600 + 3599), NOW)).toBe("23h");
    expect(relativeTime(NOW - 86_400, NOW)).toBe("1d");
    expect(relativeTime(NOW - (28 * 86_400 - 1), NOW)).toBe("27d");
  });

  test("a time in the future reads as 0s", () => {
    expect(relativeTime(NOW + 500, NOW)).toBe("0s");
  });

  test("four weeks and older, the local date as YYYY-MM-DD", () => {
    expect(relativeTime(NOW - 28 * 86_400, NOW)).toBe(dateOf(NOW - 28 * 86_400));
    expect(relativeTime(NOW - 28 * 86_400, NOW)).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(relativeTime(0, NOW)).toBe(dateOf(0));
    expect(relativeTime(1_234_567_890, NOW)).toBe(dateOf(1_234_567_890));
  });

  test("the same dates drawn again build no Date", () => {
    const rows = Array.from({ length: 30 }, (_, i): GraphRow => ({ ...row([]), oid: String(i).padStart(40, "0"), time: 1_000_000_000 + i * 86_400 }));
    // One fitter across frames, as a view keeps.
    const text = new TextFitter();
    const input = (texts: string[]) => ({
      ctx: recordingCtx(texts, 10_000),
      width: 800,
      height: 30 * ROW_HEIGHT,
      dpr: 1,
      scrollTop: 0,
      rowCount: rows.length,
      row: (i: number) => rows[i],
      selectedOid: null,
      run: null,
      theme: { bg: "", fg: "", muted: "", accent: "", selection: "", lanes: [""], font: "13px x" },
      lanes: 1,
      now: NOW,
      text,
      ghost: null,
      refsWidth: 160,
      current: null,
      target: null,
    });
    const first: string[] = [];
    drawGraph(input(first));
    let built = 0;
    const RealDate = Date;
    class CountingDate extends RealDate {
      constructor(...a: ConstructorParameters<typeof Date>) {
        super(...a);
        built++;
      }
    }
    vi.stubGlobal("Date", CountingDate);
    const second: string[] = [];
    try {
      drawGraph(input(second));
    } finally {
      vi.unstubAllGlobals();
    }
    expect(second).toEqual(first);
    expect(first).toContain(dateOf(1_000_000_000));
    expect(built).toBe(0);
  });
});

test("a row's summary, author and label names are drawn with hidden characters and line breaks as code points", () => {
  const texts: string[] = [];
  const r: GraphRow = { ...row([local("ma\u202Ein\u200B"), tag("v\n1")]), summary: "Fi\u202Ex\u200B\nit", author: "A\u202Ena\n" };
  drawGraph({
    ctx: recordingCtx(texts, Infinity),
    width: 1200,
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
    text: new TextFitter(),
    ghost: null,
    refsWidth: 400,
    current: null,
    target: null,
  });
  expect(texts).toEqual(expect.arrayContaining(["ma[U+202E]in[U+200B]", "v[U+000A]1", "Fi[U+202E]x[U+200B][U+000A]it", "A[U+202E]na[U+000A]"]));
  expect(texts.join("")).not.toMatch(/[\u202E\u200B\n]/);
  // The labels as the row holds them stay as the core listed them.
  expect(r.refs[0].name).toBe("ma\u202Ein\u200B");
});

test("the current branch's ticked pill shows its name's hidden characters as code points; the name kept for comparing stays as listed", () => {
  const current = currentBranch("ma\u202Ein\n");
  expect(current).toEqual({ name: "ma\u202Ein\n", text: "✓ ma[U+202E]in[U+000A]" });
});
