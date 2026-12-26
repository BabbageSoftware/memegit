/**
 * The drop menu's entries (`pairEntries`): what a branch, a tag, a commit or a run dropped on
 * the working row, the current branch or another local branch offers, their labels and
 * disabled reasons, and what the two-step entries run and say when the second step does not.
 */
import { beforeEach, describe, expect, test, vi } from "vitest";
import type { Refs_Serialize } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  status: vi.fn(() => Promise.resolve({ staged: [], unstaged: [], conflicted: [], in_progress: null })),
  branchSwitch: vi.fn(),
  merge: vi.fn(),
  rebase: vi.fn(),
  cherryPick: vi.fn(),
  revert: vi.fn(),
  cherryPickRun: vi.fn(),
}));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  return { commands, events: { stepsChanged: quiet, repoChanged: quiet, repoGone: quiet } };
});
const notice = vi.hoisted(() => ({ notifyError: vi.fn(), notifyInfo: vi.fn() }));
vi.mock("../oplog/Notice", () => notice);

import { runWrite, writeInFlight } from "../layout/writeGate";
import type { CommitTarget, Workbench } from "../refs/actions";
import type { DragSource } from "../drag/drag";
import { pairEntries } from "./pairActions";
import { busyTitle } from "./busyTitle";
import { setOsForTests } from "../../platform";
import type { Action } from "./types";

const oid = (c: string) => c.repeat(40);
const REFS: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    { name: "feature", oid: oid("b"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
    { name: "main", oid: oid("a"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true, worktree: null },
    { name: "release", oid: oid("c"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
  ],
  remotes: [{ name: "origin/main", oid: oid("a") }],
  tags: [{ name: "v1", oid: oid("f") }],
  stashes: [{ index: 0, message: "WIP", oid: oid("e") }],
  remote_names: ["origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
};
const bench: Workbench = {
  repoId: 9,
  refs: () => REFS,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
};
const feature: DragSource = { kind: "Ref", target: { kind: "Local", name: "feature", oid: oid("b"), isHead: false } };
const main: DragSource = { kind: "Ref", target: { kind: "Local", name: "main", oid: oid("a"), isHead: true } };
const remote: DragSource = { kind: "Ref", target: { kind: "Remote", name: "origin/main", oid: oid("a") } };
const tag: DragSource = { kind: "Ref", target: { kind: "Tag", name: "v1", oid: oid("f") } };
const stash: DragSource = { kind: "Ref", target: { kind: "Stash", index: 0, oid: oid("e"), message: "WIP" } };
const commitOf = (c: Partial<CommitTarget> = {}): DragSource => ({ kind: "Commit", commit: { oid: oid("d"), summary: "Fix it", isMerge: false, ...c } });

const runCommit = (c: string, row: number, is_merge = false) => ({ oid: oid(c), row, summary: `summary ${c}`, author: "ana", time: 0, is_merge });
const runOf = (merge = false): DragSource => ({ kind: "Run", run: { anchor: oid("d"), commits: [runCommit("d", 1), runCommit("8", 2, merge), runCommit("7", 3)], capped: false } });

const TITLE = "Two steps: the switch and the action. Each can be undone on its own.";
/** What a menu shows of an entry; `run` and the ghost's identity aside. */
const shown = (a: Action) => ({ id: a.id, label: a.label, title: a.title, disabled: a.disabled, ghost: a.ghost, preview: a.preview });
const settle = () => new Promise((r) => setTimeout(r, 0));

beforeEach(() => {
  vi.clearAllMocks();
  commands.branchSwitch.mockResolvedValue(null);
  commands.merge.mockResolvedValue("Done");
  commands.rebase.mockResolvedValue("Done");
  commands.cherryPick.mockResolvedValue("Done");
  commands.revert.mockResolvedValue("Done");
  commands.cherryPickRun.mockResolvedValue("Done");
});

describe("pairEntries with a target", () => {
  test("without a target, and with the current branch as target, the entries are today's", () => {
    for (const source of [feature, remote, tag, commitOf(), commitOf({ isMerge: true })]) {
      for (const busy of [null, "Wait for it"]) {
        const today = pairEntries(bench, source, busy).map(shown);
        expect(today.length).toBeGreaterThan(0);
        expect(pairEntries(bench, source, busy, { name: "main" }).map(shown)).toEqual(today);
      }
    }
    // The current branch dragged onto its own name: nothing, as onto the working row.
    expect(pairEntries(bench, main, null, { name: "main" })).toEqual([]);
    expect(pairEntries(bench, main, null)).toEqual([]);
  });

  test("a branch, a remote branch or a tag onto another branch: switch, then merge; switch, then rebase; switch, then merge the current branch", () => {
    for (const [source, a] of [
      [feature, "feature"],
      [remote, "origin/main"],
      [tag, "v1"],
    ] as const) {
      expect(pairEntries(bench, source, null, { name: "release" }).map(shown)).toEqual([
        { id: "pair.switch.merge", label: `Switch to release, then merge ${a} into it`, title: TITLE, disabled: null, ghost: undefined, preview: null },
        { id: "pair.switch.rebase", label: `Switch to release, then rebase it onto ${a}`, title: TITLE, disabled: null, ghost: undefined, preview: null },
        { id: "pair.switch.mergeCurrent", label: "Switch to release, then merge main into it", title: TITLE, disabled: null, ghost: undefined, preview: null },
      ]);
    }
  });

  test("a tag named like a local branch says tag NAME in the first two entries; nothing else changes", () => {
    const named: DragSource = { kind: "Ref", target: { kind: "Tag", name: "main", oid: oid("f") } };
    const withTag: Workbench = { ...bench, refs: () => ({ ...REFS, tags: [...REFS.tags, { name: "main", oid: oid("f") }] }) };
    expect(pairEntries(withTag, named, null, { name: "release" }).map((a) => a.label)).toEqual([
      "Switch to release, then merge tag main into it",
      "Switch to release, then rebase it onto tag main",
      "Switch to release, then merge main into it",
    ]);
    // A tag no local branch is named like, and a branch, keep their words.
    expect(pairEntries(withTag, tag, null, { name: "release" }).map((a) => a.label)[0]).toBe("Switch to release, then merge v1 into it");
    expect(pairEntries(withTag, feature, null, { name: "release" }).map((a) => a.label)[0]).toBe("Switch to release, then merge feature into it");
  });

  test("the current branch onto another branch: its two entries, no third", () => {
    expect(pairEntries(bench, main, null, { name: "release" }).map(shown)).toEqual([
      { id: "pair.switch.merge", label: "Switch to release, then merge main into it", title: TITLE, disabled: null, ghost: undefined, preview: null },
      { id: "pair.switch.rebase", label: "Switch to release, then rebase it onto main", title: TITLE, disabled: null, ghost: undefined, preview: null },
    ]);
  });

  test("with HEAD detached or unborn there is no current branch to merge: two entries", () => {
    for (const head of [{ Detached: oid("a") }, { Unborn: "main" }] as const) {
      const other: Workbench = { ...bench, refs: () => ({ ...REFS, head }) };
      for (const source of [feature, remote, tag]) {
        expect(pairEntries(other, source, null, { name: "release" }).map((a) => a.id)).toEqual(["pair.switch.merge", "pair.switch.rebase"]);
      }
    }
  });

  test("a commit onto another branch gets no entry for the current branch", () => {
    expect(pairEntries(bench, commitOf(), null, { name: "release" }).map((a) => a.id)).toEqual(["pair.switch.cherryPick", "pair.switch.revert"]);
  });

  test("the third entry switches, then merges the current branch by its full name as it was when built", async () => {
    const order: string[] = [];
    commands.branchSwitch.mockImplementation(() => (order.push("switch"), Promise.resolve(null)));
    commands.merge.mockImplementation(() => (order.push("merge"), Promise.resolve("Done")));
    // A tag named like the current branch: a short name would be ambiguous.
    let refs: Refs_Serialize = { ...REFS, tags: [...REFS.tags, { name: "main", oid: oid("f") }] };
    const moving: Workbench = { ...bench, refs: () => refs };
    const third = pairEntries(moving, feature, null, { name: "release" })[2];
    // After the switch HEAD is the target: the merge must not read it then.
    refs = { ...refs, head: { Branch: "release" } };
    third.run();
    expect(writeInFlight(9)).toBe("Switching to release");
    await settle();
    await settle();
    expect(order).toEqual(["switch", "merge"]);
    expect(commands.branchSwitch).toHaveBeenCalledWith(9, "release", expect.any(String));
    expect(commands.merge).toHaveBeenCalledTimes(1);
    expect(commands.merge).toHaveBeenCalledWith(9, "refs/heads/main", expect.any(String));
  });

  test("the third entry merges under the merge's own label", async () => {
    let release!: () => void;
    commands.merge.mockImplementation(() => new Promise((r) => (release = () => r("Done"))));
    pairEntries(bench, feature, null, { name: "release" })[2].run();
    await settle();
    expect(writeInFlight(9)).toBe("Merging main");
    release();
    await settle();
  });

  test("when the switch fails the third entry merges nothing", async () => {
    commands.branchSwitch.mockRejectedValue({ kind: "Git", message: "Your local changes would be overwritten by checkout", detail: null });
    pairEntries(bench, tag, null, { name: "release" })[2].run();
    await settle();
    await settle();
    expect(commands.merge).not.toHaveBeenCalled();
    expect(notice.notifyError).toHaveBeenCalledTimes(1);
  });

  test("a commit onto another branch: switch, then cherry-pick; switch, then revert", () => {
    expect(pairEntries(bench, commitOf(), null, { name: "release" }).map(shown)).toEqual([
      { id: "pair.switch.cherryPick", label: "Switch to release, then cherry-pick ddddddd", title: TITLE, disabled: null, ghost: undefined, preview: null },
      { id: "pair.switch.revert", label: "Switch to release, then revert ddddddd", title: TITLE, disabled: null, ghost: undefined, preview: null },
    ]);
  });

  test("a merge commit's two entries are disabled with today's sentence", () => {
    const today = pairEntries(bench, commitOf({ isMerge: true }), null).find((a) => a.id === "commit.cherryPick")!.disabled;
    expect(today).toBe("memegit cannot do this with a merge commit: it needs a choice of parent");
    const entries = pairEntries(bench, commitOf({ isMerge: true }), null, { name: "release" });
    expect(entries.map((a) => a.disabled)).toEqual([today, today]);
  });

  test("a stash, a branch onto itself, and a branch that is gone give nothing", () => {
    expect(pairEntries(bench, stash, null, { name: "release" })).toEqual([]);
    expect(pairEntries(bench, feature, null, { name: "feature" })).toEqual([]);
    expect(pairEntries(bench, feature, null, { name: "gone" })).toEqual([]);
    expect(pairEntries(bench, commitOf(), null, { name: "gone" })).toEqual([]);
  });

  test("run switches to the branch, then runs the second write by revision, in order", async () => {
    const order: string[] = [];
    commands.branchSwitch.mockImplementation(() => (order.push("switch"), Promise.resolve(null)));
    commands.merge.mockImplementation(() => (order.push("merge"), Promise.resolve("Done")));
    const [merge, rebase] = pairEntries(bench, feature, null, { name: "release" });
    merge.run();
    // The switch runs under its own label.
    expect(writeInFlight(9)).toBe("Switching to release");
    await settle();
    await settle();
    expect(order).toEqual(["switch", "merge"]);
    expect(commands.branchSwitch).toHaveBeenCalledWith(9, "release", expect.any(String));
    expect(commands.merge).toHaveBeenCalledWith(9, "refs/heads/feature", expect.any(String));

    rebase.run();
    await settle();
    expect(writeInFlight(9)).toBe(null);
    expect(commands.rebase).toHaveBeenCalledWith(9, "refs/heads/feature", expect.any(String));

    const [pick, revert] = pairEntries(bench, commitOf(), null, { name: "release" });
    pick.run();
    await settle();
    expect(commands.cherryPick).toHaveBeenCalledWith(9, oid("d"), expect.any(String));
    revert.run();
    await settle();
    expect(commands.revert).toHaveBeenCalledWith(9, oid("d"), expect.any(String));
    expect(commands.branchSwitch).toHaveBeenCalledTimes(4);
  });

  test("the second write runs under the working row entry's own label", async () => {
    let release!: () => void;
    commands.merge.mockImplementation(() => new Promise((r) => (release = () => r("Done"))));
    pairEntries(bench, feature, null, { name: "release" })[0].run();
    await settle();
    expect(writeInFlight(9)).toBe("Merging feature");
    release();
    await settle();
  });

  test("when the switch fails the second write is not run, and the failure is shown", async () => {
    const refused = { kind: "Git", message: "Your local changes would be overwritten by checkout", detail: null };
    commands.branchSwitch.mockRejectedValue(refused);
    pairEntries(bench, feature, null, { name: "release" })[0].run();
    await settle();
    await settle();
    expect(commands.merge).not.toHaveBeenCalled();
    expect(notice.notifyError).toHaveBeenCalledTimes(1);
    // The switch did not run: nothing says it did.
    expect(notice.notifyInfo).not.toHaveBeenCalled();
  });

  test("after the switch, a second step that fails or is cancelled adds one notice: the switch ran, the step did not", async () => {
    const failed = { kind: "Git", message: "refusing to merge unrelated histories", detail: null };
    const cancelled = { kind: "Cancelled", message: "Cancelled.", detail: null };
    const said = (label: string) => `You are on release now: the switch ran, “${label}” did not. Undo (⌘Z) switches back.`;
    const cases = [
      [feature, 0, commands.merge, failed, "Merging feature"],
      [feature, 1, commands.rebase, cancelled, "Rebasing onto feature"],
      [feature, 2, commands.merge, cancelled, "Merging main"],
      [commitOf(), 0, commands.cherryPick, failed, "Cherry-picking ddddddd"],
      [commitOf(), 1, commands.revert, cancelled, "Reverting ddddddd"],
    ] as const;
    for (const [source, i, command, error, label] of cases) {
      notice.notifyInfo.mockClear();
      command.mockRejectedValueOnce(error);
      pairEntries(bench, source, null, { name: "release" })[i].run();
      await settle();
      await settle();
      expect(notice.notifyInfo.mock.calls, label).toEqual([[said(label)]]);
    }
  });

  test("after the switch, a second step that fails but stays in progress does not offer Undo: undo waits for it", async () => {
    const stopped = { kind: "GitFailed", message: "Git could not apply a commit. The rebase is still in progress: continue or abort it.", detail: null };
    const hook = { kind: "GitFailed", message: "The hook refused. The cherry-pick is still in progress: continue or abort it.", detail: null };
    for (const [source, i, command, error, label] of [
      [feature, 1, commands.rebase, stopped, "Rebasing onto feature"],
      [commitOf(), 0, commands.cherryPick, hook, "Cherry-picking ddddddd"],
    ] as const) {
      notice.notifyInfo.mockClear();
      command.mockRejectedValueOnce(error);
      pairEntries(bench, source, null, { name: "release" })[i].run();
      await settle();
      await settle();
      expect(notice.notifyInfo.mock.calls, label).toEqual([
        [`You are on release now: the switch ran, “${label}” stopped and is still in progress. Abort it, then Undo (⌘Z) switches back.`],
      ]);
    }
  });

  test("after the switch, a second step that succeeds or stops in a conflict adds no notice", async () => {
    commands.merge.mockResolvedValueOnce("Conflicts");
    pairEntries(bench, feature, null, { name: "release" })[0].run();
    await settle();
    await settle();
    pairEntries(bench, commitOf(), null, { name: "release" })[0].run();
    await settle();
    await settle();
    expect(commands.merge).toHaveBeenCalledTimes(1);
    expect(commands.cherryPick).toHaveBeenCalledTimes(1);
    expect(notice.notifyInfo).not.toHaveBeenCalled();
  });

  test("while a write runs every entry is disabled with the busy text, and running one calls neither", async () => {
    let finish!: () => void;
    void runWrite(9, "Fetching", () => new Promise<null>((r) => (finish = () => r(null))));
    const busy = busyTitle(9);
    expect(busy).toBe("Wait for “Fetching” to finish");
    const entries = pairEntries(bench, feature, busy, { name: "release" });
    expect(entries.map((a) => a.disabled)).toEqual([busy, busy, busy]);
    entries[0].run();
    entries[2].run();
    await settle();
    expect(commands.branchSwitch).not.toHaveBeenCalled();
    expect(commands.merge).not.toHaveBeenCalled();
    finish();
    await settle();
  });
});

describe("a run dropped", () => {
  test("on the current branch or the working row: the run menu's own cherry-pick", () => {
    expect(pairEntries(bench, runOf(), null).map((a) => a.id)).toEqual(["run.cherryPick"]);
    expect(pairEntries(bench, runOf(), null, { name: "main" }).map((a) => a.id)).toEqual(["run.cherryPick"]);
    expect(pairEntries(bench, runOf(), null)[0].label).toBe("Cherry-pick 3 commits");
  });

  test("on another branch: switch, then cherry-pick the run, disabled as the menu's cherry-pick", () => {
    expect(pairEntries(bench, runOf(), null, { name: "release" }).map(shown)).toEqual([
      { id: "pair.switch.cherryPickRun", label: "Switch to release, then cherry-pick 3 commits", title: TITLE, disabled: null, ghost: undefined, preview: null },
    ]);
    expect(pairEntries(bench, runOf(true), null, { name: "release" })[0].disabled).toBe("These commits include a merge.");
    expect(pairEntries(bench, runOf(), "Wait for it", { name: "release" })[0].disabled).toBe("Wait for it");
    // On an unborn branch the switch may still go somewhere with commits.
    const unborn: Workbench = { ...bench, refs: () => ({ ...REFS, head: { Unborn: "main" } }) };
    expect(pairEntries(unborn, runOf(), null, { name: "release" })[0].disabled).toBeNull();
    expect(pairEntries(bench, runOf(), null, { name: "gone" })).toEqual([]);
  });

  test("on another branch it switches, then picks the run's ids newest first under its label", async () => {
    const order: string[] = [];
    commands.branchSwitch.mockImplementation(() => (order.push("switch"), Promise.resolve(null)));
    commands.cherryPickRun.mockImplementation(() => (order.push("pick"), Promise.resolve("Done")));
    pairEntries(bench, runOf(), null, { name: "release" })[0].run();
    await settle();
    await settle();
    expect(order).toEqual(["switch", "pick"]);
    expect(commands.cherryPickRun).toHaveBeenCalledWith(9, [oid("d"), oid("8"), oid("7")], expect.any(String));
  });

  test("a failed switch runs no pick; a pick that fails after the switch says the switch ran", async () => {
    commands.branchSwitch.mockRejectedValueOnce({ kind: "Git", message: "Your local changes would be overwritten by checkout", detail: null });
    pairEntries(bench, runOf(), null, { name: "release" })[0].run();
    await settle();
    await settle();
    expect(commands.cherryPickRun).not.toHaveBeenCalled();
    expect(notice.notifyInfo).not.toHaveBeenCalled();

    commands.cherryPickRun.mockRejectedValueOnce({ kind: "Git", message: "bad", detail: null });
    pairEntries(bench, runOf(), null, { name: "release" })[0].run();
    await settle();
    await settle();
    expect(notice.notifyInfo.mock.calls).toEqual([["You are on release now: the switch ran, “Cherry-picking 3 commits” did not. Undo (⌘Z) switches back."]]);
  });

  test("on Windows and Linux the notice names Ctrl+Z", async () => {
    for (const which of ["windows", "linux"] as const) {
      setOsForTests(which);
      try {
        notice.notifyInfo.mockClear();
        commands.cherryPickRun.mockRejectedValueOnce({ kind: "Git", message: "bad", detail: null });
        pairEntries(bench, runOf(), null, { name: "release" })[0].run();
        await settle();
        await settle();
        expect(notice.notifyInfo.mock.calls).toEqual([["You are on release now: the switch ran, “Cherry-picking 3 commits” did not. Undo (Ctrl+Z) switches back."]]);
      } finally {
        setOsForTests("macos");
      }
    }
  });
});

test("the notice after a second step that did not run names the branch and the step on one line, with hidden characters as code points", async () => {
  const target = "re\u202Ele\n";
  const name = "fe\u200Bat\n";
  const hostile: Workbench = {
    ...bench,
    refs: () => ({
      ...REFS,
      locals: [
        ...REFS.locals,
        { name: target, oid: oid("c"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
        { name, oid: oid("b"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
      ],
    }),
  };
  const source: DragSource = { kind: "Ref", target: { kind: "Local", name, oid: oid("b"), isHead: false } };
  commands.merge.mockRejectedValueOnce({ kind: "Git", message: "refusing to merge unrelated histories", detail: null });
  pairEntries(hostile, source, null, { name: target })[0].run();
  await settle();
  await settle();
  expect(commands.branchSwitch).toHaveBeenCalledWith(9, target, expect.any(String));
  expect(notice.notifyInfo.mock.calls).toEqual([
    ["You are on re[U+202E]le[U+000A] now: the switch ran, “Merging fe[U+200B]at[U+000A]” did not. Undo (⌘Z) switches back."],
  ]);
});
