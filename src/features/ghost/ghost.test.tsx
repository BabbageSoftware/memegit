/**
 * Tests of ghosts: what each forecast says and marks (`ghostText.ts`), and the store
 * (`ghostStore.ts`): one request at a time, the ghost kept until an answer, failures not
 * reported, asks after a setting change, and the listener for changes.
 */
import { act } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import type { ChangeScope, Forecast, ForecastKind } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({ forecast: vi.fn(), settingsSetMergeFastForward: vi.fn() }));
const changed = vi.hoisted(() => ({ listeners: [] as ((e: { payload: { id: number; scopes: ChangeScope[] } }) => void)[], started: 0 }));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    repoChanged: {
      listen: (cb: (e: { payload: { id: number; scopes: ChangeScope[] } }) => void) => {
        changed.listeners.push(cb);
        changed.started++;
        return Promise.resolve(() => {
          changed.listeners = changed.listeners.filter((l) => l !== cb);
        });
      },
    },
    repoGone: { listen: () => Promise.resolve(() => {}) },
  },
}));

import type { GhostAsk } from "../actions/types";
import { chooseFastForward, resetFastForwardForTests } from "../settings/fastForward";
import { currentGhost, showGhost, subscribeGhost, type Ghost } from "./ghostStore";
import { ghostMarks, ghostSentence } from "./ghostText";

const TO = "a".repeat(40);
const HEAD = "b".repeat(40);
const ask = (kind: ForecastKind, over: Partial<GhostAsk> = {}): GhostAsk => ({ kind, rev: "refs/heads/feature", name: "feature", branch: "main", ...over });
const say = (kind: ForecastKind, forecast: Forecast, over: Partial<GhostAsk> = {}) => ghostSentence({ ask: ask(kind, over), forecast });
const moves = (leaves: number, joins: number): Forecast => ({ Moves: { to: TO, leaves, joins } });
const adds = (joins: number, parents = [HEAD]): Forecast => ({ Adds: { parents, joins } });

describe("ghostSentence", () => {
  test("merge", () => {
    expect(say("Merge", "Nothing")).toBe("Merge: main already contains feature. Nothing would change.");
    expect(say("Merge", moves(0, 4))).toBe("Merge: main would move forward 4 commits to feature, with no merge commit.");
    expect(say("Merge", moves(0, 1))).toBe("Merge: main would move forward 1 commit to feature, with no merge commit.");
    expect(say("Merge", adds(2, [HEAD, TO]))).toBe("Merge: a new merge commit would join feature into main, bringing in 2 commits.");
    expect(say("Merge", adds(1, [HEAD, TO]))).toBe("Merge: a new merge commit would join feature into main, bringing in 1 commit.");
    expect(say("Merge", adds(1200, [HEAD, TO]))).toBe("Merge: a new merge commit would join feature into main, bringing in 1,200 commits.");
  });

  test("rebase", () => {
    expect(say("Rebase", "Nothing")).toBe("Rebase: main is already on top of feature. Nothing would change.");
    expect(say("Rebase", moves(0, 3))).toBe("Rebase: main would move forward 3 commits to feature.");
    expect(say("Rebase", { Copies: { onto: TO, commits: 5 } })).toBe("Rebase: up to 5 commits of main would be copied onto feature.");
    expect(say("Rebase", { Copies: { onto: TO, commits: 1 } })).toBe("Rebase: up to 1 commit of main would be copied onto feature.");
  });

  test("cherry-pick and revert", () => {
    const commit = { rev: TO, name: "aaaaaaa" };
    expect(say("CherryPick", adds(1), commit)).toBe("Cherry-pick: a copy of aaaaaaa would be added on top of main.");
    expect(say("CherryPick", "Moot", commit)).toBe("Cherry-pick: main already contains aaaaaaa, so there may be nothing to copy.");
    expect(say("Revert", adds(1), commit)).toBe("Revert: a new commit undoing aaaaaaa would be added on top of main.");
    expect(say("Revert", "Moot", commit)).toBe("Revert: main does not contain aaaaaaa, so there may be nothing to undo.");
  });

  test("reset", () => {
    expect(say("Reset", "Nothing")).toBe("Reset: main is already at feature. Nothing would change.");
    expect(say("Reset", moves(2, 1))).toBe("Reset: main would move to feature; 2 commits would leave it and 1 would join it.");
    expect(say("Reset", moves(2, 0))).toBe("Reset: main would move back to feature; 2 commits would leave it.");
    expect(say("Reset", moves(1, 0))).toBe("Reset: main would move back to feature; 1 commit would leave it.");
    expect(say("Reset", moves(0, 3))).toBe("Reset: main would move forward 3 commits to feature.");
  });

  test("no preview, for every kind", () => {
    expect(say("Merge", "Unknown")).toBe("Merge: no preview for this one.");
    expect(say("Rebase", "Unknown")).toBe("Rebase: no preview for this one.");
    expect(say("CherryPick", "Unknown")).toBe("Cherry-pick: no preview for this one.");
    expect(say("Revert", "Unknown")).toBe("Revert: no preview for this one.");
    expect(say("Reset", "Unknown")).toBe("Reset: no preview for this one.");
  });

  test("names are shown on one line", () => {
    const sentence = say("Merge", "Nothing", { branch: "ma\nin", name: "fea\rture" });
    expect(sentence).not.toMatch(/[\n\r]/);
    expect(sentence.startsWith("Merge: ma")).toBe(true);
  });
});

describe("ghostMarks", () => {
  const marks = (forecast: Forecast, kind: ForecastKind = "Merge") => ghostMarks({ ask: ask(kind), forecast });
  test("Moves: a pill with the branch's name on the commit it would point at", () => {
    expect(marks(moves(0, 2))).toEqual({ label: { oid: TO, text: "main" }, parents: [] });
  });
  test("Copies: a pill with the branch's name and the count on the commit copied onto", () => {
    expect(marks({ Copies: { onto: TO, commits: 3 } }, "Rebase")).toEqual({ label: { oid: TO, text: "main +3" }, parents: [] });
  });
  test("Adds: the parents, no pill", () => {
    expect(marks(adds(2, [HEAD, TO]))).toEqual({ label: null, parents: [HEAD, TO] });
  });
  test("Nothing, Moot and Unknown have no marks", () => {
    expect(marks("Nothing")).toBeNull();
    expect(marks("Moot", "CherryPick")).toBeNull();
    expect(marks("Unknown")).toBeNull();
  });
  test("the pill's name is one line", () => {
    expect(ghostMarks({ ask: ask("Reset", { branch: "ma\nin" }), forecast: moves(1, 0) })?.label?.text).not.toMatch(/\n/);
  });
});

describe("the ghost store", () => {
  let answers: { resolve: (f: Forecast) => void; reject: (e: unknown) => void }[];
  let seen: (Ghost | null)[];
  let stop: () => void;
  const REPO = 7;
  const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));
  const change = async (scopes: ChangeScope[]) => {
    for (const l of [...changed.listeners]) l({ payload: { id: REPO, scopes } });
    await settle();
  };

  beforeEach(() => {
    commands.forecast.mockReset();
    answers = [];
    commands.forecast.mockImplementation(() => new Promise<Forecast>((resolve, reject) => answers.push({ resolve, reject })));
    seen = [];
    stop = subscribeGhost(REPO, (g) => seen.push(g));
  });
  afterEach(async () => {
    showGhost(REPO, null);
    stop();
    await settle();
  });

  test("asks the core once and tells its answer", async () => {
    const a = ask("Merge");
    showGhost(REPO, a);
    expect(commands.forecast).toHaveBeenCalledTimes(1);
    expect(commands.forecast).toHaveBeenCalledWith(REPO, "Merge", "refs/heads/feature");
    expect(seen).toEqual([]);
    answers[0].resolve("Nothing");
    await settle();
    expect(seen).toEqual([{ ask: a, forecast: "Nothing" }]);
    expect(currentGhost(REPO)).toEqual({ ask: a, forecast: "Nothing" });
  });

  test("a newer request wins: the first answer, arriving later, is never told", async () => {
    const rebase = ask("Rebase");
    showGhost(REPO, ask("Merge"));
    showGhost(REPO, rebase);
    answers[1].resolve(moves(0, 2));
    await settle();
    answers[0].resolve("Nothing");
    await settle();
    expect(seen).toEqual([{ ask: rebase, forecast: moves(0, 2) }]);
    expect(currentGhost(REPO)?.ask).toBe(rebase);
  });

  test("the previous ghost stays current while a new request is unanswered", async () => {
    const merge = ask("Merge");
    showGhost(REPO, merge);
    answers[0].resolve("Nothing");
    await settle();
    showGhost(REPO, ask("Rebase"));
    await settle();
    expect(currentGhost(REPO)).toEqual({ ask: merge, forecast: "Nothing" });
    expect(seen).toHaveLength(1);
  });

  test("null clears at once, and a late answer to the cleared request tells nothing", async () => {
    showGhost(REPO, ask("Merge"));
    answers[0].resolve("Nothing");
    await settle();
    showGhost(REPO, ask("Rebase"));
    showGhost(REPO, null);
    expect(seen.at(-1)).toBeNull();
    expect(currentGhost(REPO)).toBeNull();
    const told = seen.length;
    answers[1].resolve(moves(0, 1));
    await settle();
    expect(seen).toHaveLength(told);
    expect(currentGhost(REPO)).toBeNull();
  });

  test("a rejected call shows no ghost and is not reported", async () => {
    const error = vi.spyOn(console, "error");
    showGhost(REPO, ask("Merge"));
    answers[0].resolve("Nothing");
    await settle();
    showGhost(REPO, ask("Reset"));
    answers[1].reject({ kind: "Internal", message: "no", detail: null });
    await settle();
    expect(seen.at(-1)).toBeNull();
    expect(currentGhost(REPO)).toBeNull();
    expect(error).not.toHaveBeenCalled();
  });

  test("a change of the references while a ghost is shown asks again with the same arguments", async () => {
    showGhost(REPO, ask("Reset", { rev: TO }));
    answers[0].resolve(moves(1, 0));
    await settle();
    await change(["Worktree", "Index"]);
    expect(commands.forecast).toHaveBeenCalledTimes(1);
    await change(["Refs"]);
    expect(commands.forecast).toHaveBeenCalledTimes(2);
    expect(commands.forecast).toHaveBeenLastCalledWith(REPO, "Reset", TO);
    answers[1].resolve(moves(2, 0));
    await settle();
    expect(currentGhost(REPO)?.forecast).toEqual(moves(2, 0));
  });

  test("a merge's ghost is asked again once a new fast-forward setting is saved; another kind's is not", async () => {
    commands.settingsSetMergeFastForward.mockResolvedValue(null);
    showGhost(REPO, ask("Merge"));
    answers[0].resolve(adds(2, [HEAD, TO]));
    await settle();
    chooseFastForward(true, vi.fn());
    expect(commands.forecast).toHaveBeenCalledTimes(1);
    await settle();
    expect(commands.settingsSetMergeFastForward).toHaveBeenCalledWith(true);
    expect(commands.forecast).toHaveBeenCalledTimes(2);
    expect(commands.forecast).toHaveBeenLastCalledWith(REPO, "Merge", "refs/heads/feature");
    answers[1].resolve(moves(0, 2));
    await settle();
    expect(currentGhost(REPO)?.forecast).toEqual(moves(0, 2));

    showGhost(REPO, ask("Rebase"));
    chooseFastForward(false, vi.fn());
    await settle();
    expect(commands.forecast).toHaveBeenCalledTimes(3);
    resetFastForwardForTests();
  });

  test("with no ghost requested, a change of the references asks nothing", async () => {
    showGhost(REPO, ask("Merge"));
    showGhost(REPO, null);
    await settle();
    await change(["Refs"]);
    expect(commands.forecast).toHaveBeenCalledTimes(1);
  });

  test("passing from item to item of a menu starts one listener for changes, not one per item; the last follower gone stops it (B255)", async () => {
    const started = changed.started;
    for (let i = 0; i < 10; i++) {
      showGhost(REPO, ask("Merge"));
      showGhost(REPO, null);
    }
    await settle();
    expect(changed.started - started).toBe(1);
    expect(changed.listeners).toHaveLength(1);
    // Still asked again on a change while a ghost stands; nothing asked with none.
    showGhost(REPO, ask("Rebase"));
    await change(["Refs"]);
    expect(commands.forecast).toHaveBeenCalledTimes(12);
    showGhost(REPO, null);
    await change(["Refs"]);
    expect(commands.forecast).toHaveBeenCalledTimes(12);
    // No one follows and no ghost stands: nothing listens.
    stop();
    await settle();
    expect(changed.listeners).toHaveLength(0);
    stop = subscribeGhost(REPO, (g) => seen.push(g));
  });
});
