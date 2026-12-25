/**
 * The status store: `earlyStatus` (which whole-file stages and unstages move their rows early,
 * and which never do), when a status read is told to the followers, and when `moveEarly`
 * moves nothing.
 */
import { describe, expect, test, vi } from "vitest";
import { commands } from "../../ipc/bindings";
import type { ChangeKind, FileChange, Status, Status_Serialize } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", () => ({
  commands: {
    // The steps store: no steps, nothing to undo; every write can be undone.
    stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
    undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
    undoRun: vi.fn(() => Promise.resolve(null)),
    undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
    status: vi.fn(),
  },
  events: { stepsChanged: { listen: () => Promise.resolve(() => {}) }, repoChanged: { listen: () => Promise.resolve(() => {}) }, repoGone: { listen: () => Promise.resolve(() => {}) } },
}));

import { currentStatus, earlyStatus, moveEarly, refreshStatus, statusReads, subscribeStatus } from "./statusStore";

const f = (path: string, kind: ChangeKind, old_path: string | null = null): FileChange => ({ path, old_path, kind });
const st = (staged: FileChange[], unstaged: FileChange[], conflicted: string[] = []): Status => ({
  staged,
  unstaged,
  conflicted,
  in_progress: null,
});

type Row = [
  what: string,
  staged: ChangeKind | null,
  unstaged: ChangeKind | null,
  /** The kind the file is listed with afterwards, in the list the write moves it to; null when it leaves both. "same" when nothing moves early. */
  after: ChangeKind | null | "same",
];

/**
 * Staging one file, `git add --all` (crates/core/src/write/index_ops.rs): the index takes
 * the working tree's version, so the file leaves the unstaged list and is staged as HEAD
 * compared with the working tree.
 */
const STAGE: Row[] = [
  ["modified, nothing staged", null, "Modified", "Modified"],
  ["type changed, nothing staged", null, "TypeChanged", "TypeChanged"],
  ["deleted, nothing staged", null, "Deleted", "Deleted"],
  ["added with intent to add", null, "Added", "Added"],
  ["untracked file", null, "Untracked", "Added"],
  ["staged modified, then modified again: may match HEAD", "Modified", "Modified", "same"],
  ["staged modified, then deleted", "Modified", "Deleted", "Deleted"],
  ["staged modified, then type changed", "Modified", "TypeChanged", "TypeChanged"],
  ["staged type change, then modified", "TypeChanged", "Modified", "TypeChanged"],
  ["staged type change, then changed back: may match HEAD", "TypeChanged", "TypeChanged", "same"],
  ["staged type change, then deleted", "TypeChanged", "Deleted", "Deleted"],
  ["staged added, then modified", "Added", "Modified", "Added"],
  ["staged added, then type changed", "Added", "TypeChanged", "Added"],
  ["staged added, then deleted", "Added", "Deleted", null],
  ["staged deleted, untracked again: may match HEAD", "Deleted", "Untracked", "same"],
  ["listed as staged only", "Modified", null, "same"],
];

/**
 * Unstaging one file, `git restore --staged` (same file): the index takes HEAD's version,
 * so the file leaves the staged list and is listed unstaged as HEAD compared with the
 * working tree.
 */
const UNSTAGE: Row[] = [
  ["staged modified", "Modified", null, "Modified"],
  ["staged modified, then modified again: may match HEAD", "Modified", "Modified", "same"],
  ["staged modified, then deleted", "Modified", "Deleted", "Deleted"],
  ["staged modified, then type changed", "Modified", "TypeChanged", "TypeChanged"],
  ["staged type change", "TypeChanged", null, "TypeChanged"],
  ["staged type change, then modified", "TypeChanged", "Modified", "TypeChanged"],
  ["staged type change, then changed back: may match HEAD", "TypeChanged", "TypeChanged", "same"],
  ["staged type change, then deleted", "TypeChanged", "Deleted", "Deleted"],
  ["staged deletion", "Deleted", null, "Deleted"],
  ["staged deletion, untracked again: may match HEAD", "Deleted", "Untracked", "same"],
  // Its parent folder may hold nothing tracked afterwards, and an unborn branch has only additions.
  ["staged added", "Added", null, "same"],
  ["staged added, then modified", "Added", "Modified", "same"],
  ["listed as unstaged only", null, "Modified", "same"],
];

function single(staged: ChangeKind | null, unstaged: ChangeKind | null): Status {
  // Neighbours on both sides check the order is kept.
  return st(
    [f("a.txt", "Modified"), ...(staged ? [f("m.txt", staged)] : []), f("z.txt", "Modified")],
    [f("b.txt", "Modified"), ...(unstaged ? [f("m.txt", unstaged)] : []), f("y.txt", "Modified")],
  );
}

describe("earlyStatus: stage", () => {
  test.each(STAGE)("%s (%s / %s) -> %s", (_, staged, unstaged, after) => {
    const before = single(staged, unstaged);
    const s = earlyStatus(before, "stage", ["m.txt"]);
    if (after === "same") return expect(s).toBe(before);
    expect(s.unstaged).toEqual([f("b.txt", "Modified"), f("y.txt", "Modified")]);
    expect(s.staged).toEqual([f("a.txt", "Modified"), ...(after ? [f("m.txt", after)] : []), f("z.txt", "Modified")]);
  });
});

describe("earlyStatus: unstage", () => {
  test.each(UNSTAGE)("%s (%s / %s) -> %s", (_, staged, unstaged, after) => {
    const before = single(staged, unstaged);
    const s = earlyStatus(before, "unstage", ["m.txt"]);
    if (after === "same") return expect(s).toBe(before);
    expect(s.staged).toEqual([f("a.txt", "Modified"), f("z.txt", "Modified")]);
    expect(s.unstaged).toEqual([f("b.txt", "Modified"), ...(after ? [f("m.txt", after)] : []), f("y.txt", "Modified")]);
  });
});

describe("earlyStatus: what is never moved early", () => {
  test("an untracked folder entry", () => {
    const before = st([], [f("new/", "Untracked")]);
    expect(earlyStatus(before, "stage", ["new/"])).toBe(before);
  });

  test("a rename, staged or unstaged whole", () => {
    const before = st([f("new.txt", "Renamed", "old.txt")], [f("new.txt", "Modified")]);
    expect(earlyStatus(before, "stage", ["new.txt"])).toBe(before);
    expect(earlyStatus(before, "unstage", ["old.txt", "new.txt"])).toBe(before);
  });

  test("a conflicted path", () => {
    const before = st([], [], ["both.txt"]);
    expect(earlyStatus(before, "stage", ["both.txt"])).toBe(before);
    expect(earlyStatus(before, "unstage", ["both.txt"])).toBe(before);
  });

  test("a staged addition or deletion that Git may pair with another into a rename", () => {
    const deleted = st([f("gone.txt", "Deleted")], [f("moved.txt", "Untracked")]);
    expect(earlyStatus(deleted, "stage", ["moved.txt"])).toBe(deleted);
    const added = st([f("moved.txt", "Added")], [f("gone.txt", "Deleted")]);
    expect(earlyStatus(added, "stage", ["gone.txt"])).toBe(added);
    const renamed = st([f("b.txt", "Renamed", "a.txt")], [f("c.txt", "Untracked")]);
    expect(earlyStatus(renamed, "stage", ["c.txt"])).toBe(renamed);
    // Within one write too, and beside a path whose result is unknown (a folder may hold the pair).
    const both = st([], [f("gone.txt", "Deleted"), f("moved.txt", "Untracked")]);
    expect(earlyStatus(both, "stage", ["gone.txt", "moved.txt"])).toBe(both);
    const folder = st([], [f("gone.txt", "Deleted"), f("new/", "Untracked")]);
    expect(earlyStatus(folder, "stage", ["gone.txt", "new/"])).toBe(folder);
  });

  test("a removal from the index that can leave a folder holding only untracked files", () => {
    // `d/` may then be listed as one untracked folder in place of d/new.txt.
    const before = st([], [f("d/gone.txt", "Deleted"), f("d/new.txt", "Untracked")]);
    expect(earlyStatus(before, "stage", ["d/gone.txt"])).toBe(before);
    // Elsewhere in the tree it moves.
    const apart = st([], [f("d/gone.txt", "Deleted"), f("e/new.txt", "Untracked")]);
    expect(earlyStatus(apart, "stage", ["d/gone.txt"]).staged).toEqual([f("d/gone.txt", "Deleted")]);
  });

  test("a staged deletion whose place, or a folder above it, is listed as an untracked folder", () => {
    for (const folder of ["d/gone.txt/", "d/"]) {
      const before = st([f("d/gone.txt", "Deleted")], [f(folder, "Untracked")]);
      expect(earlyStatus(before, "unstage", ["d/gone.txt"])).toBe(before);
    }
  });
});

describe("earlyStatus: several files at once", () => {
  test("stage all moves each file and keeps the core's order", () => {
    const before = st(
      [f("b.txt", "TypeChanged"), f("x.txt", "Added")],
      [f("a.txt", "Modified"), f("b.txt", "Modified"), f("c/", "Untracked"), f("x.txt", "Deleted"), f("ü.txt", "Modified"), f("\u{1F600}.txt", "Modified"), f("\uFF5E.txt", "Modified")],
    );
    const s = earlyStatus(before, "stage", before.unstaged.map((c) => c.path));
    // The folder stays for the read to show; UTF-8 byte order puts U+1F600 after U+FF5E.
    expect(s.unstaged).toEqual([f("c/", "Untracked")]);
    expect(s.staged).toEqual([
      f("a.txt", "Modified"),
      f("b.txt", "TypeChanged"),
      f("ü.txt", "Modified"),
      f("\uFF5E.txt", "Modified"),
      f("\u{1F600}.txt", "Modified"),
    ]);
  });

  test("unstage all moves what is certain and leaves the rest", () => {
    const before = st(
      [f("a.txt", "Modified"), f("n.txt", "Added"), f("r.txt", "Renamed", "q.txt")],
      [f("a.txt", "Deleted"), f("b.txt", "Modified")],
    );
    const s = earlyStatus(before, "unstage", ["a.txt", "n.txt", "q.txt", "r.txt"]);
    expect(s.staged).toEqual([f("n.txt", "Added"), f("r.txt", "Renamed", "q.txt")]);
    expect(s.unstaged).toEqual([f("a.txt", "Deleted"), f("b.txt", "Modified")]);
  });

  test("a confirming read of the early lists is the same status", () => {
    const before = st([], [f("a.txt", "Modified")]);
    const s = earlyStatus(before, "stage", ["a.txt"]);
    expect(s).toEqual(st([f("a.txt", "Modified")], []));
  });
});

describe("a status read", () => {
  const settle = () => new Promise((r) => setTimeout(r, 0));

  test("that differs only in whether a commit was made at the rebase's stop is told (B103)", async () => {
    const step = { number: 2, total: 3, drops_joined: false, message_refused: false };
    const stopped = { ...st([], []), in_progress: "Rebase", rebase_step: step } as Status;
    const moved = { ...stopped, rebase_step: { ...step, head_moved: true } } as Status;
    const told: Status[] = [];
    vi.mocked(commands.status).mockResolvedValueOnce(stopped as Status_Serialize);
    const stop = subscribeStatus(43, { status: (s) => void told.push(s) });
    await settle();
    vi.mocked(commands.status).mockResolvedValueOnce(moved as Status_Serialize);
    refreshStatus(43);
    await settle();
    expect(told.at(-1)?.rebase_step?.head_moved).toBe(true);
    expect(currentStatus(43)).toEqual(moved);
    // And back (a reset to the commit it stopped at).
    vi.mocked(commands.status).mockResolvedValueOnce(stopped as Status_Serialize);
    refreshStatus(43);
    await settle();
    expect(told.at(-1)?.rebase_step?.head_moved).toBeUndefined();
    stop();
  });
});

describe("moveEarly", () => {
  const settle = () => new Promise((r) => setTimeout(r, 0));

  test("moves nothing once a read started after the write has answered (B128)", async () => {
    const before = st([], [f("m.txt", "Modified")]);
    // After `stage m.txt`, the file was deleted: the read after the write says so.
    const after = st([f("m.txt", "Modified")], [f("m.txt", "Deleted")]);
    vi.mocked(commands.status).mockResolvedValueOnce(before as Status_Serialize);
    const stop = subscribeStatus(41, { status: () => {} });
    await settle();
    expect(currentStatus(41)).toEqual(before);
    const since = statusReads(41);
    vi.mocked(commands.status).mockResolvedValueOnce(after as Status_Serialize);
    refreshStatus(41);
    await settle();
    moveEarly(41, "stage", ["m.txt"], since);
    expect(currentStatus(41)).toEqual(after);
    stop();
  });

  test("moves the rows of a status read before the write", async () => {
    vi.mocked(commands.status).mockResolvedValueOnce(st([], [f("m.txt", "Modified")]) as Status_Serialize);
    const stop = subscribeStatus(42, { status: () => {} });
    await settle();
    const since = statusReads(42);
    moveEarly(42, "stage", ["m.txt"], since);
    expect(currentStatus(42)).toEqual(st([f("m.txt", "Modified")], []));
    stop();
  });
});
