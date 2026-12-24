import { afterEach, describe, expect, test, vi } from "vitest";
import type { GraphRow, RefLabel } from "../../ipc/bindings";
import { currentBranch, drawGraph, fullLabels, hiddenLabels, labelAt, PAD, paintColour, pillAt, PILL_STYLES, REFS_MIN, ROW_HEIGHT, TextFitter, type CurrentBranch, type Theme } from "./draw";
import { MARK_GAP, MARK_SIZE, marksFor, type RemoteMarks } from "./remoteMarks";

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
  const marks = new Map([
    ["main", marksFor([github])],
    ["fix", marksFor([github, other])],
    ["2026-12-21-memegit-look", marksFor([github])],
  ]);
  const one = MARK_GAP + MARK_SIZE;

  afterEach(() => vi.unstubAllGlobals());

  /** Draws a one-row graph; records texts, and each mark drawn as the path's first characters and its x. */
  function frame(r: GraphRow, refsWidth: number, current: CurrentBranch | null, m: RemoteMarks | null) {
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

  test("a branch on no remote, and remote branches, tags and worktrees of the same name, carry none", () => {
    const r = row([local("wip"), remote("main"), tag("main"), { name: "main", kind: "Worktree" }]);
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
    const many = new Map([["main", marksFor([all("gitlab", "a"), all("github", "b"), all("other", "c"), all("bitbucket", "d")])]]);
    const { texts, drawnMarks } = frame(row([local("main")]), 360, null, many);
    expect(drawnMarks.map((m) => m.d)).toEqual(["m23.60", "M12 .2", "M3.5 2"]);
    expect(texts).toEqual(["main", "+1"]);
  });

  test("at the narrowest column, the marks stay inside it: the name goes first, then marks, the rest counted in the pill", () => {
    const all = (kind: "github" | "gitlab" | "bitbucket" | "other", remote: string) => ({ remote, server: { kind, host: null } });
    const four = marksFor([all("gitlab", "a"), all("github", "b"), all("other", "c"), all("bitbucket", "d")]);
    const three = marksFor([all("gitlab", "a"), all("github", "b"), all("other", "c")]);
    const LONG = "2026-12-21-memegit-look";
    const narrow = new Map([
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
