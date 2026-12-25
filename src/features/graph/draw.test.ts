/**
 * Tests of the graph's drawing (`draw.ts`): how a row's labels are laid out, cut, counted and
 * hit, the pill looks, the selection and run fills, servers' marks in pills, relative dates
 * and the text fitter's cuts, against a stand-in canvas context.
 */
import { afterEach, describe, expect, test, vi } from "vitest";
import type { BranchInfo_Serialize, GraphRow, RefLabel, Refs_Serialize } from "../../ipc/bindings";
import { currentBranch, drawGraph, fullLabels, hiddenLabels, labelAt, PAD, paintColour, pillAt, PILL_STYLES, REFS_MIN, relativeTime, ROW_HEIGHT, TextFitter, type CurrentBranch, type Theme } from "./draw";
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
    ["2026-12-21-memegit-look", marksFor([github])],
  ]);
  const one = MARK_GAP + MARK_SIZE;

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
    // `main` is 28 px of text, 8 of padding, then one mark.
    const end = PAD + 28 + 8 + one;
    expect(labelAt(r, end - 1, 360, null, null, text, marks)).toEqual(local("main"));
    expect(labelAt(r, end - 1, 360, null, null, text, null)).toEqual(tag("v1"));
    const { drawnMarks } = frame(r, 360, null, marks);
    expect(drawnMarks).toEqual([{ d: "M12 .2", x: PAD + 4 + 28 + MARK_GAP }]);
  });

  test("one mark per kind, in order: GitHub's, then the server glyph", () => {
    const { drawnMarks } = frame(row([local("fix")]), 360, null, marks);
    expect(drawnMarks.map((m) => m.d)).toEqual(["M12 .2", "M3.5 2"]);
    expect(drawnMarks[1].x - drawnMarks[0].x).toBe(one);
  });

  test("a branch on no remote, and tags and worktrees of the same name, carry none", () => {
    // A remote branch's pill carries its own server's icon, first: see "a remote branch's pill".
    const r = row([local("wip"), tag("main"), { name: "main", kind: "Worktree" }]);
    expect(frame(r, 360, null, marks).drawnMarks).toEqual([]);
    expect(frame(row([local("main")]), 360, null, null).drawnMarks).toEqual([]);
  });

  test("the current branch's ticked pill carries them too", () => {
    const { texts, drawnMarks } = frame(row([HEAD, local("main")]), 360, currentBranch("main"), marks);
    expect(texts).toEqual(["✓ main"]);
    expect(drawnMarks).toEqual([{ d: "M12 .2", x: PAD + 4 + 7 * 6 + MARK_GAP }]);
  });

  test("a pill shortened for lack of room shortens the name, never the icons", () => {
    const r = row([local("2026-12-21-memegit-look")]);
    const plain = frame(r, 160, null, null).texts[0];
    const { texts, drawnMarks } = frame(r, 160, null, marks);
    expect(texts[0].endsWith("…")).toBe(true);
    expect(texts[0].length).toBeLessThan(plain.length);
    expect(drawnMarks).toHaveLength(1);
    // The mark ends inside the column.
    expect(drawnMarks[0].x + MARK_SIZE).toBeLessThanOrEqual(160 - PAD - 4);
    expect(hiddenLabels(r, 160, null, new TextFitter(), marks)).toBe(true);
    expect(hiddenLabels(row([local("main")]), 160, null, new TextFitter(), marks)).toBe(false);
  });

  test("more than three kinds: three marks, then the count in the pill", () => {
    const all = (kind: "github" | "gitlab" | "bitbucket" | "other", remote: string) => ({ remote, server: { kind, host: null } });
    const many = localMarks([["main", marksFor([all("gitlab", "a"), all("github", "b"), all("other", "c"), all("bitbucket", "d")])]]);
    const { texts, drawnMarks } = frame(row([local("main")]), 360, null, many);
    expect(drawnMarks.map((m) => m.d)).toEqual(["m23.60", "M12 .2", "M3.5 2"]);
    expect(texts).toEqual(["main", "+1"]);
  });

  test("at the narrowest column, the marks stay inside it: the name goes first, then marks, the rest counted in the pill", () => {
    const all = (kind: "github" | "gitlab" | "bitbucket" | "other", remote: string) => ({ remote, server: { kind, host: null } });
    const four = marksFor([all("gitlab", "a"), all("github", "b"), all("other", "c"), all("bitbucket", "d")]);
    const three = marksFor([all("gitlab", "a"), all("github", "b"), all("other", "c")]);
    const LONG = "2026-12-21-memegit-look";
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
    // Three marks fit with a cut name.
    const alone = spans(row([local("x")]));
    expect(alone.filter((s) => s.what !== "x").length).toBe(3);
    // Four kinds and another label to count: the name is cut to nothing, then marks give way to
    // the pill's count, which says how many kinds are not shown; the row's `+1` still follows.
    const r = row([local(LONG), tag("v1")]);
    const drawn = spans(r);
    for (const s of drawn) expect(s.right, `${s.what} at ${s.x}`).toBeLessThanOrEqual(end);
    const marksDrawn = drawn.filter((s) => /^[Mm]/.test(s.what) && s.what.length === 6);
    const texts = drawn.filter((s) => !marksDrawn.includes(s)).map((s) => s.what);
    expect(marksDrawn.length).toBeLessThan(3);
    expect(texts).toContain(`+${4 - marksDrawn.length}`);
    expect(texts[texts.length - 1]).toBe("+1");
    // What is hidden is said: the card shows for this row.
    expect(hiddenLabels(r, width, null, new TextFitter(), narrow)).toBe(true);
  });

  test("the hidden-labels count is placed after a pill with marks as the layout says", () => {
    const r = row([local("main"), local("bb"), local("cccccccccccccc")]);
    const text = new TextFitter();
    expect(pillAt(r, PAD + 36 + one + 4 + 22 + 4, 130, null, null, text, marks)).toBe("count");
  });
});

describe("a remote branch's pill starts with its server's icon; a local pill folds it on the same commit", () => {
  const A = "a".repeat(40);
  const B = "b".repeat(40);
  const one = MARK_GAP + MARK_SIZE;
  const GITHUB = "M12 .2";
  const GLYPH = "M3.5 2";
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
    expect(drawn.map((d) => d.what)).toEqual(["main", GITHUB]);
    expect(drawn[1].x).toBe(PAD + 4 + 28 + MARK_GAP);
    const text = new TextFitter();
    // The folded pill is the local branch's, all along; past it there is nothing.
    const end = PAD + 28 + 8 + one;
    for (let x = PAD; x < end; x++) expect(labelAt(r, x, 360, null, null, text, same)).toEqual(local("main"));
    for (let x = end; x < 360; x++) expect(pillAt(r, x, 360, null, null, text, same)).toBeNull();
    expect(hiddenLabels(r, 360, null, text, same)).toBe(false);
    expect(fullLabels(r, null, same)).toEqual([{ label: local("main"), ticked: false }]);
    // The current branch's ticked pill folds it too.
    const ticked = row([HEAD, local("main"), remote("origin/main")]);
    expect(frame(ticked, 360, same, currentBranch("main")).map((d) => d.what)).toEqual(["✓ main", GITHUB]);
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
    expect(frame(row([local("main"), remote("origin/main")]), 360, behind).map((d) => d.what)).toEqual(["main", GITHUB, "origin/main"]);
    expect(frame(row([local("main")]), 360, behind).map((d) => d.what)).toEqual(["main"]);
  });

  test("a remote label whose local branch's pill is on another row is drawn, never left out", () => {
    const r = row([remote("origin/main"), tag("v1")]);
    expect(frame(r, 360, same).map((d) => d.what)).toEqual([GITHUB, "origin/main", "v1"]);
    expect(fullLabels(r, null, same).map((l) => l.label)).toEqual([remote("origin/main"), tag("v1")]);
  });

  test("the narrowest column: a remote pill keeps its icon and shortens its name, then joins the hidden labels whole", () => {
    const LONG = "origin/2026-12-21-memegit-look";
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
    // A folded remote is not counted: nothing is hidden beside `main` and its icon.
    expect(frame(row([local("main"), remote("origin/main")]), REFS_MIN, same).map((d) => d.what)).toEqual(["main", GITHUB]);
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
    expect(frame(here, 360, m).map((d) => d.what)).toEqual(["main", GITHUB]);
    expect(frame(there, 360, m).map((d) => d.what)).toEqual([GITHUB, "origin/main"]);
    const text = new TextFitter();
    expect(labelAt(here, PAD + 28 + 8 + one + 2, 360, null, null, text, m)).toBeNull();
    expect(labelAt(there, PAD + 2, 360, null, null, text, m)).toEqual(remote("origin/main"));
    expect(hiddenLabels(here, 360, null, text, m)).toBe(false);
    expect(fullLabels(here, null, m)).toEqual([{ label: local("main"), ticked: false }]);
    expect(m.local.get("main")!.where).toEqual(["On fork (github.com)"]);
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
