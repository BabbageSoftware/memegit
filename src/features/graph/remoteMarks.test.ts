/**
 * Tests of the remote marks on the graph's pills (`remoteMarks.ts`): which pills carry which
 * servers' icons, which remote labels fold, what the card and a screen reader say, and how a
 * mark is drawn.
 */
import { afterEach, describe, expect, test, vi } from "vitest";
import type { BranchInfo_Serialize, GraphRow, RefLabel, Refs_Serialize } from "../../ipc/bindings";
import type { RemotePlace } from "../refs/branchRemotes";
import { LOCAL_GLYPH } from "../icons/hostPaths";
import { drawHostMark, drawLocalMark, foldedOnRow, MARK_SIZE, marksFor, pillMarks, rowOnRemote, spokenPlaces, whereLine, type PillMarks } from "./remoteMarks";

const place = (remote: string, kind: RemotePlace["server"]["kind"], host: string | null): RemotePlace => ({ remote, server: { kind, host } });

test("one icon per kind of server, in the remotes' order, at most three, then a count", () => {
  expect(marksFor([place("origin", "github", "github.com")]).kinds).toEqual(["github"]);
  const two = marksFor([place("origin", "github", "github.com"), place("upstream", "github", "github.com")]);
  expect(two.kinds).toEqual(["github"]);
  expect(two.more).toBeNull();
  const mixed = marksFor([place("a", "other", "git.a.example"), place("b", "github", "github.com"), place("c", "other", null)]);
  expect(mixed.kinds).toEqual(["other", "github"]);
  const four = marksFor([
    place("a", "gitlab", "gitlab.com"),
    place("b", "github", "github.com"),
    place("c", "other", null),
    place("d", "bitbucket", "bitbucket.org"),
  ]);
  expect(four.kinds).toEqual(["gitlab", "github", "other"]);
  expect(four.more).toBe("+1");
});

test("the card says where: this computer first, then one line per remote in order, the host as far as the address gives one", () => {
  expect(whereLine(place("origin", "github", "github.com"))).toBe("On origin (github.com)");
  expect(whereLine(place("mirror", "other", "git.example.com"))).toBe("On mirror (git.example.com)");
  expect(whereLine(place("disk", "other", null))).toBe("On disk");
  expect(whereLine(place("v6", "other", "[::1]"))).toBe("On v6 ([::1])");
  expect(marksFor([place("origin", "github", "github.com"), place("upstream", "github", "github.com")]).where).toEqual([
    "On this computer",
    "On origin (github.com)",
    "On upstream (github.com)",
  ]);
  // A name with an invisible or line-breaking character shows it as a code point.
  expect(whereLine(place("ev\nil", "other", null))).not.toContain("\n");
});

test("a screen reader hears which remotes, in order; a branch's marks say `this computer` first", () => {
  expect(spokenPlaces(["origin"])).toBe("on origin");
  expect(spokenPlaces(["origin", "upstream"])).toBe("on origin and upstream");
  expect(spokenPlaces(["origin", "a", "b"])).toBe("on origin, a and b");
  expect(marksFor([place("origin", "github", "github.com")]).spoken).toBe("on this computer and origin");
  expect(marksFor([place("origin", "github", "github.com"), place("upstream", "github", "github.com")]).spoken).toBe("on this computer, origin and upstream");
  // A remote named `local` still reads apart from this computer.
  expect(marksFor([place("local", "other", null)]).spoken).toBe("on this computer and local");
});

test("rowOnRemote is true only for a row with a local branch that carries icons", () => {
  const marks: PillMarks = { local: new Map([["main", marksFor([place("origin", "github", "github.com")])]]), foldsInto: new Map(), kindOf: new Map() };
  const row = (refs: RefLabel[]): GraphRow => ({ oid: "0".repeat(40), lane: 0, color: 0, edges: [], is_merge: false, summary: "s", author: "a", time: 0, refs });
  expect(rowOnRemote(row([{ name: "main", kind: "Local" }]), marks)).toBe(true);
  expect(rowOnRemote(row([{ name: "main", kind: "Remote" }, { name: "main", kind: "Tag" }]), marks)).toBe(false);
  expect(rowOnRemote(row([{ name: "wip", kind: "Local" }]), marks)).toBe(false);
  expect(rowOnRemote(row([{ name: "main", kind: "Local" }]), null)).toBe(false);
});

afterEach(() => vi.unstubAllGlobals());

test("each mark is prepared once as a Path2D and filled or stroked in the colour given, scaled to the pill", () => {
  const made: string[] = [];
  class FakePath {
    constructor(public d: string) {
      made.push(d);
    }
  }
  vi.stubGlobal("Path2D", FakePath);
  const calls: [string, unknown[]][] = [];
  const state: Record<string, unknown> = {};
  const ctx = new Proxy(state, {
    get: (_t, name) => (name in state ? state[name as string] : (...args: unknown[]) => calls.push([String(name), args])),
    set: (_t, name, v) => {
      calls.push([`set ${String(name)}`, [v]]);
      return true;
    },
  }) as unknown as CanvasRenderingContext2D;
  for (let i = 0; i < 3; i++) {
    drawHostMark(ctx, "github", 10, 20, "#fff");
    drawHostMark(ctx, "other", 10, 20, "#fff");
  }
  // Four paths at most, made on first use, never again.
  expect(made.length).toBe(2);
  const fills = calls.filter(([n]) => n === "fill");
  const strokes = calls.filter(([n]) => n === "stroke");
  expect(fills).toHaveLength(3);
  expect(strokes).toHaveLength(3);
  // The same prepared path every time.
  expect(new Set(fills.map(([, a]) => a[0])).size).toBe(1);
  expect((fills[0][1][0] as FakePath).d).toMatch(/^M12 \.297c/);
  expect(calls.filter(([n]) => n === "set fillStyle").every(([, a]) => a[0] === "#fff")).toBe(true);
  expect(calls.filter(([n]) => n === "set strokeStyle").every(([, a]) => a[0] === "#fff")).toBe(true);
  // Centred on cy, MARK_SIZE high: a 24 px mark scaled by MARK_SIZE / 24.
  expect(calls).toContainEqual(["translate", [10, 20 - MARK_SIZE / 2]]);
  expect(calls).toContainEqual(["scale", [MARK_SIZE / 24, MARK_SIZE / 24]]);
  expect(calls).toContainEqual(["scale", [MARK_SIZE / 16, MARK_SIZE / 16]]);
  expect(calls.filter(([n]) => n === "save").length).toBe(calls.filter(([n]) => n === "restore").length);
});

test("the local mark is prepared once from the shared glyph and stroked as the server glyph is, in the colour given", () => {
  const made: string[] = [];
  class FakePath {
    constructor(public d: string) {
      made.push(d);
    }
  }
  vi.stubGlobal("Path2D", FakePath);
  const calls: [string, unknown[]][] = [];
  const ctx = new Proxy(
    {},
    {
      get: (_t, name) => (...args: unknown[]) => calls.push([String(name), args]),
      set: (_t, name, v) => {
        calls.push([`set ${String(name)}`, [v]]);
        return true;
      },
    },
  ) as unknown as CanvasRenderingContext2D;
  for (let i = 0; i < 3; i++) drawLocalMark(ctx, 10, 20, "#fff");
  // Made on first use, never again (an earlier test of this file may have made it already).
  expect(made.length).toBeLessThanOrEqual(1);
  const strokes = calls.filter(([n]) => n === "stroke");
  expect(strokes).toHaveLength(3);
  expect(new Set(strokes.map(([, a]) => a[0])).size).toBe(1);
  expect((strokes[0][1][0] as FakePath).d).toBe(LOCAL_GLYPH);
  expect(calls.filter(([n]) => n === "fill")).toHaveLength(0);
  expect(calls.filter(([n]) => n === "set strokeStyle").every(([, a]) => a[0] === "#fff")).toBe(true);
  expect(calls).toContainEqual(["set lineWidth", [1.5]]);
  expect(calls).toContainEqual(["translate", [10, 20 - MARK_SIZE / 2]]);
  expect(calls).toContainEqual(["scale", [MARK_SIZE / 16, MARK_SIZE / 16]]);
  expect(calls.filter(([n]) => n === "save").length).toBe(calls.filter(([n]) => n === "restore").length);
});

test("with no Path2D (a test's document), nothing is drawn and nothing throws", () => {
  vi.stubGlobal("Path2D", undefined);
  const ctx = new Proxy({}, { get: () => () => { throw new Error("drawn"); } }) as unknown as CanvasRenderingContext2D;
  expect(() => drawHostMark(ctx, "gitlab", 0, 0, "#000")).not.toThrow();
  expect(() => drawLocalMark(ctx, 0, 0, "#000")).not.toThrow();
});

describe("which pills carry a server's icon and which remote labels fold", () => {
  const A = "a".repeat(40);
  const B = "b".repeat(40);
  function branch(name: string, oid: string, upstream: string | null = null): BranchInfo_Serialize {
    return {
      name,
      oid,
      upstream,
      upstream_configured: upstream !== null,
      upstream_remote: upstream === null ? null : upstream.split("/")[0],
      upstream_branch: upstream === null ? null : upstream.slice(upstream.indexOf("/") + 1),
      ahead: 0,
      behind: 0,
      is_head: false,
      worktree: null,
    };
  }
  const github = (name: string) => ({ name, address: `git@github.com:${name}/app.git`, separate_push: false, holds_secret: false });
  function refs(over: Partial<Refs_Serialize>): Refs_Serialize {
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
  const L = (name: string): RefLabel => ({ name, kind: "Local" });
  const R = (name: string): RefLabel => ({ name, kind: "Remote" });

  test("same commit: the local carries the mark, the remote folds into it", () => {
    const m = pillMarks(refs({ locals: [branch("main", A, "origin/main")], remotes: [{ name: "origin/main", oid: A }] }));
    expect(m.local.get("main")?.kinds).toEqual(["github"]);
    expect(m.local.get("main")?.where).toEqual(["On this computer", "On origin (github.com)"]);
    expect(m.local.get("main")?.spoken).toBe("on this computer and origin");
    expect(m.foldsInto.get("origin/main")).toEqual(["main"]);
    expect(m.kindOf.get("origin/main")).toBe("github");
  });

  test("same name, no upstream, same commit: it folds too", () => {
    const m = pillMarks(refs({ locals: [branch("fix", A)], remotes: [{ name: "origin/fix", oid: A }] }));
    expect(m.local.has("fix")).toBe(true);
    expect(m.foldsInto.get("origin/fix")).toEqual(["fix"]);
  });

  test("different commits: the local carries nothing and nothing folds", () => {
    const m = pillMarks(refs({ locals: [branch("main", A, "origin/main")], remotes: [{ name: "origin/main", oid: B }] }));
    expect(m.local.has("main")).toBe(false);
    expect(m.foldsInto.size).toBe(0);
    expect(m.kindOf.get("origin/main")).toBe("github");
  });

  test("a remote branch with no commit id is never on the same commit", () => {
    const m = pillMarks(refs({ locals: [branch("main", A, "origin/main")], remotes: [{ name: "origin/main", oid: null }] }));
    expect(m.local.has("main")).toBe(false);
    expect(m.foldsInto.size).toBe(0);
  });

  test("only the counterparts on the same commit are marked: two remotes on the same server, one behind", () => {
    const m = pillMarks(
      refs({
        locals: [branch("main", A, "origin/main")],
        remotes: [
          { name: "fork/main", oid: A },
          { name: "origin/main", oid: B },
        ],
        remote_names: ["fork", "origin"],
        remote_addresses: [github("fork"), github("origin")],
      }),
    );
    expect(m.local.get("main")?.kinds).toEqual(["github"]);
    expect(m.local.get("main")?.where).toEqual(["On this computer", "On fork (github.com)"]);
    expect(m.foldsInto.get("fork/main")).toEqual(["main"]);
    expect(m.foldsInto.has("origin/main")).toBe(false);
  });

  test("a remote's HEAD pointer gets a kind and never folds", () => {
    const m = pillMarks(
      refs({
        locals: [branch("HEAD", A), branch("main", A, "origin/HEAD")],
        remotes: [
          { name: "origin/HEAD", oid: A },
          { name: "origin/main", oid: B },
        ],
      }),
    );
    expect(m.kindOf.get("origin/HEAD")).toBe("github");
    expect(m.foldsInto.has("origin/HEAD")).toBe(false);
    expect(m.local.has("main")).toBe(false);
    expect(foldedOnRow(R("origin/HEAD"), [L("main"), L("HEAD"), R("origin/HEAD")], m)).toBe(false);
  });

  test("a branch of no configured remote gets the generic kind", () => {
    const m = pillMarks(refs({ remotes: [{ name: "old/main", oid: A }], remote_addresses: [github("origin")] }));
    expect(m.kindOf.get("old/main")).toBe("other");
  });

  test("a remote's name with a `/` owns its branches: the longest name wins", () => {
    const m = pillMarks(
      refs({
        remotes: [{ name: "up/stream/x", oid: A }],
        remote_names: ["up", "up/stream"],
        remote_addresses: [{ name: "up", address: "/srv/a.git", separate_push: false, holds_secret: false }, github("up/stream")],
      }),
    );
    expect(m.kindOf.get("up/stream/x")).toBe("github");
  });

  test("two locals whose counterpart is the same remote branch: it folds into both", () => {
    const m = pillMarks(refs({ locals: [branch("main", A, "origin/main"), branch("mirror", A, "origin/main")], remotes: [{ name: "origin/main", oid: A }] }));
    expect(m.foldsInto.get("origin/main")).toEqual(["main", "mirror"]);
    expect(foldedOnRow(R("origin/main"), [L("mirror"), R("origin/main")], m)).toBe(true);
  });

  test("a remote label folds only on a row that carries a local it folds into", () => {
    const m = pillMarks(refs({ locals: [branch("main", A, "origin/main")], remotes: [{ name: "origin/main", oid: A }] }));
    expect(foldedOnRow(R("origin/main"), [L("main"), R("origin/main")], m)).toBe(true);
    // The rows are older than the references: the local's pill is on another row.
    expect(foldedOnRow(R("origin/main"), [R("origin/main")], m)).toBe(false);
    expect(foldedOnRow(R("origin/main"), [L("other"), { name: "main", kind: "Tag" }, R("origin/main")], m)).toBe(false);
    // Only remote labels fold.
    expect(foldedOnRow(L("main"), [L("main"), R("origin/main")], m)).toBe(false);
    expect(foldedOnRow(R("origin/main"), [L("main"), R("origin/main")], null)).toBe(false);
  });

  test("no references: nothing is marked and nothing folds", () => {
    const m = pillMarks(null);
    expect(m.local.size + m.foldsInto.size + m.kindOf.size).toBe(0);
  });
});
