import { describe, expect, test } from "vitest";
import type { RebaseList_Serialize as RebaseList } from "../../ipc/bindings";
import { blocker, changed, edited, initialLines, joinedDefault, lineInfo, messageOf, move, resultText, setAction, setMessage, toPlan, warningText } from "./plan";

const id = (c: string) => c.repeat(40);

/** Four commits, newest first: d (newest) .. a (oldest). */
const list: RebaseList = {
  branch: "feature/login",
  base: id("0"),
  tip: id("d"),
  published_on: null,
  commits: [
    { id: id("d"), short_id: "ddddddd", subject: "Fix the typo", message: "Fix the typo\n", remote: null },
    { id: id("c"), short_id: "ccccccc", subject: "wip", message: "wip\n\nmore words\n\n", remote: null },
    { id: id("b"), short_id: "bbbbbbb", subject: "Add login form", message: "Add login form\n", remote: null },
    { id: id("a"), short_id: "aaaaaaa", subject: "debug printing", message: "debug printing\n", remote: null },
  ],
};

describe("the dialog's plan", () => {
  test("starts as the list, every line Pick, nothing changed", () => {
    const lines = initialLines(list);
    expect(lines.map((l) => l.action)).toEqual(["Pick", "Pick", "Pick", "Pick"]);
    expect(changed(list, lines, false)).toBe(false);
    expect(changed(list, lines, true)).toBe(true);
    expect(blocker(list, lines, false)).toBe("Nothing would change: choose an action or move a line first.");
    expect(blocker(list, lines, true)).toBeNull();
    expect(resultText(lines)).toBe("Result: 4 commits.");
  });

  test("a move, Alt+Up / Alt+Down style, changes the order and stays in bounds", () => {
    const lines = initialLines(list);
    const moved = move(lines, 1, -1);
    expect(moved.map((l) => l.shortId)).toEqual(["ccccccc", "ddddddd", "bbbbbbb", "aaaaaaa"]);
    expect(changed(list, moved, false)).toBe(true);
    expect(move(lines, 0, -1)).toBe(lines);
    expect(move(lines, 3, 1)).toBe(lines);
  });

  test("squash and fixup join into the nearest kept line below; the count follows", () => {
    let lines = initialLines(list);
    lines = setAction(lines, 1, "Squash");
    lines = setAction(lines, 3, "Drop");
    expect(lineInfo(lines)[1].joinsInto).toBe(2);
    expect(lineInfo(lines)[2].joined).toEqual([1]);
    expect(resultText(lines)).toBe("Result: 2 commits.");
    // A dropped line between: the join skips it.
    lines = setAction(initialLines(list), 2, "Drop");
    lines = setAction(lines, 1, "Fixup");
    expect(lineInfo(lines)[1].joinsInto).toBe(3);
    expect(resultText(setAction(lines, 0, "Drop"))).toBe("Result: 1 commit.");
  });

  test("the oldest kept line cannot be joined into anything", () => {
    let lines = setAction(initialLines(list), 3, "Squash");
    expect(lineInfo(lines)[3].joinsInto).toBeNull();
    expect(blocker(list, lines, false)).toBe("Commit aaaaaaa has nothing below it to join into.");
    lines = setAction(setAction(initialLines(list), 3, "Drop"), 2, "Fixup");
    expect(blocker(list, lines, false)).toBe("Commit bbbbbbb has nothing below it to join into.");
  });

  test("every line dropped leaves nothing", () => {
    let lines = initialLines(list);
    for (let i = 0; i < 4; i++) lines = setAction(lines, i, "Drop");
    expect(resultText(lines)).toBe("Nothing would be left.");
    expect(blocker(list, lines, true)).toBe("Nothing would be left.");
  });

  test("the joined message is prefilled as Git joins them: squashes kept, fixups left out", () => {
    let lines = setAction(initialLines(list), 0, "Fixup");
    lines = setAction(lines, 1, "Squash");
    // c squashed into b; d fixed up into b too.
    expect(lineInfo(lines)[2].joined).toEqual([1, 0]);
    expect(joinedDefault(lines, 2)).toBe("Add login form\n\nwip\n\nmore words\n");
    expect(messageOf(lines, 2)).toBe("Add login form\n\nwip\n\nmore words\n");
    // Fixups only: no joined message, the target keeps its own.
    expect(messageOf(setAction(initialLines(list), 0, "Fixup"), 1)).toBeNull();
  });

  test("an edited joined message is what is sent; a change of who joins resets it", () => {
    let lines = setAction(initialLines(list), 1, "Squash");
    lines = setMessage(lines, 2, "Both, as I want it  \n\n# kept\n");
    expect(edited(lines)).toBe(true);
    const plan = toPlan(list, { Commit: id("a") }, lines);
    expect(plan.lines[2]).toEqual({ id: id("b"), action: "Pick", message: "Both, as I want it  \n\n# kept\n" });
    expect(plan.lines[1]).toEqual({ id: id("c"), action: "Squash", message: null });
    expect(plan.tip).toBe(id("d"));
    expect(plan.base).toBe(id("0"));
    lines = setAction(lines, 0, "Squash");
    expect(messageOf(lines, 2)).toBe("Add login form\n\nwip\n\nmore words\n\nFix the typo\n");
  });

  test("reword sends the typed bytes; an empty one blocks", () => {
    let lines = setAction(initialLines(list), 2, "Reword");
    expect(messageOf(lines, 2)).toBe("Add login form\n");
    expect(edited(lines)).toBe(false);
    lines = setMessage(lines, 2, "Add the login form\r\n\tbody  ");
    expect(toPlan(list, { Commit: id("a") }, lines).lines[2].message).toBe("Add the login form\r\n\tbody  ");
    expect(blocker(list, setMessage(lines, 2, "  \n"), false)).toBe("A reworded or squashed commit needs a message.");
    expect(toPlan(list, { Commit: id("a") }, initialLines(list)).lines.every((l) => l.message === null)).toBe(true);
  });

  test("the warning names the first remote branch and counts what it reaches", () => {
    expect(warningText(list)).toBeNull();
    const published: RebaseList = {
      ...list,
      published_on: "origin/feature/login",
      commits: list.commits.map((c, i) => ({ ...c, remote: i >= 2 ? "origin/feature/login" : null })),
    };
    expect(warningText(published)).toBe("2 of these commits are already on origin/feature/login. Rewriting them means a force push.");
    const one: RebaseList = { ...published, commits: published.commits.map((c, i) => ({ ...c, remote: i === 3 ? "origin/x" : null })), published_on: "origin/x" };
    expect(warningText(one)).toBe("1 of these commits is already on origin/x. Rewriting it means a force push.");
  });
});
