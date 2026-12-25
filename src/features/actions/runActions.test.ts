/**
 * The run menu's entries (`runMenuEntries`): their order, labels, tips and preview keys, each
 * disabled reason in its order, and what cherry-pick, squash, drop, the rebase and copy run.
 */
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  status: vi.fn(() => Promise.resolve({ staged: [], unstaged: [], conflicted: [], in_progress: null })),
  cherryPickRun: vi.fn(),
}));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  return { commands, events: { stepsChanged: quiet, repoChanged: quiet, repoGone: quiet } };
});
const notice = vi.hoisted(() => ({ notifyError: vi.fn(), notifyInfo: vi.fn() }));
vi.mock("../oplog/Notice", () => notice);

import { runWrite, writeInFlight } from "../layout/writeGate";
import type { Run } from "../graph/run";
import type { Workbench } from "../refs/actions";
import { DETACHED, HOLDS_MERGE } from "../rebase/open";
import { newestOfBranch, RUN_HOLDS_MERGE, runMenuEntries } from "./runActions";
import { busyTitle } from "./busyTitle";
import type { Action, Entry } from "./types";

const oid = (c: string) => c.repeat(40);
const local = (name: string, at: string) => ({
  name,
  oid: oid(at),
  upstream: null,
  upstream_configured: false,
  upstream_remote: null,
  upstream_branch: null,
  ahead: 0,
  behind: 0,
  is_head: name === "main",
  worktree: null,
});
const REFS: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [local("main", "a")],
  remotes: [],
  tags: [],
  stashes: [],
  remote_names: [],
  active_remote: null,
  unborn_upstream: null,
  worktrees: [],
};
const benchOf = (refs: Refs_Serialize): Workbench => ({
  repoId: 4,
  refs: () => refs,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
});
const commit = (c: string, row: number, is_merge = false) => ({ oid: oid(c), row, summary: `summary ${c}`, author: "ana", time: 0, is_merge });
/** Three commits, newest first: e, f, 9; anchored at the newest. */
const RUN: Run = { anchor: oid("e"), commits: [commit("e", 1), commit("f", 2), commit("9", 3)], capped: false };
const MERGED: Run = { ...RUN, commits: [commit("e", 1), commit("f", 2, true), commit("9", 3)] };

const actions = (entries: Entry[]) => entries.filter((e): e is Action => e !== "separator");
const byId = (entries: Entry[], id: string) => actions(entries).find((a) => a.id === id)!;
const settle = () => new Promise((r) => setTimeout(r, 0));
const NO_HEAD = "There is no commit on the current branch yet";

let release: (() => void) | null = null;
const writeText = vi.fn();
beforeEach(() => {
  vi.clearAllMocks();
  commands.cherryPickRun.mockResolvedValue("Done");
  writeText.mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText } });
});
afterEach(async () => {
  release?.();
  release = null;
  await settle();
  vi.unstubAllGlobals();
});

describe("runMenuEntries", () => {
  test("the entries of a run of 3, in order, with their labels, titles and preview keys; none has a ghost", () => {
    const entries = runMenuEntries(benchOf(REFS), RUN, null);
    expect(entries.map((e) => (e === "separator" ? e : [e.id, e.label, e.title, e.preview, e.disabled]))).toEqual([
      ["run.cherryPick", "Cherry-pick 3 commits", "Applies these 3 commits on top of main, oldest first", "CherryPickRun", null],
      "separator",
      ["run.squash", "Squash 3 commits…", "Joins these 3 commits into one. Opens the interactive rebase to edit the message.", "RebaseInteractive", null],
      ["run.drop", "Drop 3 commits…", "Removes these 3 commits from main. Opens the interactive rebase to confirm.", "RebaseInteractive", null],
      ["run.rebaseInteractive", "Rebase interactively from here…", "Reorders, rewords, squashes or drops the oldest of these commits and every later one of main", "RebaseInteractive", null],
      "separator",
      ["run.copyIds", "Copy 3 commit ids", undefined, null, null],
    ]);
    expect(actions(entries).some((a) => a.ghost !== undefined)).toBe(false);
  });

  test("each disabled reason in its order: busy, then a merge, then no commit yet, then detached", () => {
    const busy = "Wait for “Fetching” to finish";
    const unborn = benchOf({ ...REFS, head: { Unborn: "main" }, locals: [] });
    const detached = benchOf({ ...REFS, head: { Detached: oid("a") } });
    const writes = ["run.cherryPick", "run.squash", "run.drop", "run.rebaseInteractive"];
    const reasons = (bench: Workbench, run: Run, b: string | null) => writes.map((id) => byId(runMenuEntries(bench, run, b), id).disabled);

    // Busy wins over everything.
    expect(reasons(unborn, MERGED, busy)).toEqual([busy, busy, busy, busy]);
    // A merge: cherry-pick says its own sentence before no commit; the rebase entries say no commit first.
    expect(reasons(unborn, MERGED, null)).toEqual([RUN_HOLDS_MERGE, NO_HEAD, NO_HEAD, NO_HEAD]);
    expect(reasons(benchOf(REFS), MERGED, null)).toEqual([RUN_HOLDS_MERGE, HOLDS_MERGE, HOLDS_MERGE, HOLDS_MERGE]);
    expect(reasons(unborn, RUN, null)).toEqual([NO_HEAD, NO_HEAD, NO_HEAD, NO_HEAD]);
    // Detached: cherry-pick can run; the rebase entries cannot, before the merge's reason.
    expect(reasons(detached, MERGED, null)).toEqual([RUN_HOLDS_MERGE, DETACHED, DETACHED, DETACHED]);
    expect(reasons(detached, RUN, null)).toEqual([null, DETACHED, DETACHED, DETACHED]);
    expect(RUN_HOLDS_MERGE).toBe("These commits include a merge.");
  });

  test("Drop is disabled when the run's newest commit is the current branch's tip, and enabled when it is not", () => {
    const atTip = benchOf({ ...REFS, locals: [local("main", "e")] });
    const entries = runMenuEntries(atTip, RUN, null);
    expect(byId(entries, "run.drop").disabled).toBe(newestOfBranch("main"));
    expect(newestOfBranch("main")).toBe("These are the newest commits of main. Reset main to the commit below them instead.");
    expect(actions(entries).filter((a) => a.disabled !== null).map((a) => a.id)).toEqual(["run.drop"]);
    expect(byId(runMenuEntries(benchOf(REFS), RUN, null), "run.drop").disabled).toBeNull();
  });

  test("Squash, Drop and Rebase open the interactive rebase from the oldest commit, with their presets", () => {
    const bench = benchOf(REFS);
    const entries = runMenuEntries(bench, RUN, null);
    byId(entries, "run.squash").run();
    byId(entries, "run.drop").run();
    byId(entries, "run.rebaseInteractive").run();
    expect(vi.mocked(bench.openDialog).mock.calls).toEqual([
      [{ kind: "RebaseInteractive", from: { Commit: oid("9") }, ontoName: null, preset: { action: "Squash", ids: [oid("e"), oid("f")] } }],
      [{ kind: "RebaseInteractive", from: { Commit: oid("9") }, ontoName: null, preset: { action: "Drop", ids: [oid("e"), oid("f"), oid("9")] } }],
      [{ kind: "RebaseInteractive", from: { Commit: oid("9") }, ontoName: null }],
    ]);
  });

  test("Cherry-pick sends the ids newest first, under its label", async () => {
    let done!: () => void;
    commands.cherryPickRun.mockImplementation(() => new Promise((r) => (done = () => r("Done"))));
    byId(runMenuEntries(benchOf(REFS), RUN, null), "run.cherryPick").run();
    await settle();
    expect(writeInFlight(4)).toBe("Cherry-picking 3 commits");
    expect(commands.cherryPickRun).toHaveBeenCalledWith(4, [oid("e"), oid("f"), oid("9")], expect.any(String));
    done();
    await settle();
  });

  test("Copy writes the ids joined by newlines, and is enabled while a write runs", async () => {
    void runWrite(4, "Fetching", () => new Promise<void>((r) => (release = r)));
    const busy = busyTitle(4);
    expect(busy).not.toBeNull();
    const copy = byId(runMenuEntries(benchOf(REFS), RUN, busy), "run.copyIds");
    expect(copy.disabled).toBeNull();
    copy.run();
    await settle();
    expect(writeText).toHaveBeenCalledWith(`${oid("e")}\n${oid("f")}\n${oid("9")}`);
  });
});
