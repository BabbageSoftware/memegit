import { afterEach, expect, test, vi } from "vitest";
import type { GraphRow, RefLabel } from "../../ipc/bindings";
import type { RemotePlace } from "../refs/branchRemotes";
import { drawHostMark, MARK_SIZE, marksFor, rowOnRemote, spokenPlaces, whereLine } from "./remoteMarks";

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

test("the card says where, one line per remote in order: the host as far as the address gives one", () => {
  expect(whereLine(place("origin", "github", "github.com"))).toBe("On origin (github.com)");
  expect(whereLine(place("mirror", "other", "git.example.com"))).toBe("On mirror (git.example.com)");
  expect(whereLine(place("disk", "other", null))).toBe("On disk");
  expect(whereLine(place("v6", "other", "[::1]"))).toBe("On v6 ([::1])");
  expect(marksFor([place("origin", "github", "github.com"), place("upstream", "github", "github.com")]).where).toEqual([
    "On origin (github.com)",
    "On upstream (github.com)",
  ]);
  // A name with an invisible or line-breaking character shows it as a code point.
  expect(whereLine(place("ev\nil", "other", null))).not.toContain("\n");
});

test("a screen reader hears which remotes, in order", () => {
  expect(spokenPlaces(["origin"])).toBe("on origin");
  expect(spokenPlaces(["origin", "upstream"])).toBe("on origin and upstream");
  expect(spokenPlaces(["origin", "a", "b"])).toBe("on origin, a and b");
  expect(marksFor([place("origin", "github", "github.com")]).spoken).toBe("on origin");
});

test("rowOnRemote is true only for a row with a local branch that carries icons", () => {
  const marks = new Map([["main", marksFor([place("origin", "github", "github.com")])]]);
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

test("with no Path2D (a test's document), nothing is drawn and nothing throws", () => {
  vi.stubGlobal("Path2D", undefined);
  const ctx = new Proxy({}, { get: () => () => { throw new Error("drawn"); } }) as unknown as CanvasRenderingContext2D;
  expect(() => drawHostMark(ctx, "gitlab", 0, 0, "#000")).not.toThrow();
});
