/**
 * Tests of the priority branches: the store (`priority.ts`) with its reads and saves, also
 * when presses come faster than the core answers, and the dialog (`PriorityDialog.tsx`).
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const notices = vi.hoisted(() => ({ notifyError: vi.fn() }));
vi.mock("../oplog/Notice", async (actual) => ({ ...(await actual<typeof import("../oplog/Notice")>()), notifyError: notices.notifyError }));

import { commands, resetBindings } from "../../test/bindings";
import { byPriority, forgetPriority, loadPriority, priorityOf, ranked, setPriority, usePriority } from "./priority";
import { PriorityDialog } from "./PriorityDialog";

const REPO = 3;
const flush = () => act(async () => {});
const locals = (...names: string[]) => names.map((name) => ({ name }));

/** Holds `names` as the repository's list, as a read would. */
async function hold(names: string[]) {
  commands.priorityBranches.mockResolvedValue(names);
  await act(async () => loadPriority(REPO));
}

/** Each row of the dialog's list as its words: number, name, mark. */
function rows(): string[] {
  return screen.getAllByRole("listitem").map((li) =>
    [...li.querySelectorAll("span")]
      .map((s) => s.textContent)
      .filter((t) => t)
      .join(" "),
  );
}

const button = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;

beforeEach(() => {
  resetBindings();
  notices.notifyError.mockReset();
});
afterEach(() => {
  cleanup();
  forgetPriority(REPO);
});

test("ranked keeps list order and skips names with no branch", () => {
  expect(ranked(["staging", "main", "develop"], locals("develop", "main"))).toEqual(["main", "develop"]);
  expect(ranked([], locals("main"))).toEqual([]);
});

test("byPriority puts ranked branches first and keeps the rest in order", () => {
  const out = byPriority(locals("a", "develop", "main", "z"), ["main", "nope", "develop"]);
  expect(out.map((b) => b.name)).toEqual(["main", "develop", "a", "z"]);
  // The very objects given, not copies.
  const given = locals("a", "b");
  expect(byPriority(given, ["b"])[0]).toBe(given[1]);
});

test("the store holds the list as last read, empty before, and drops it when forgotten", async () => {
  expect(priorityOf(REPO)).toEqual([]);
  await hold(["main", "develop"]);
  expect(priorityOf(REPO)).toEqual(["main", "develop"]);
  expect(commands.priorityBranches).toHaveBeenCalledWith(REPO);
  forgetPriority(REPO);
  expect(priorityOf(REPO)).toEqual([]);
});

test("an older read answering after a newer one is dropped", async () => {
  let first: (v: string[]) => void = () => {};
  commands.priorityBranches.mockReturnValueOnce(new Promise((r) => (first = r))).mockResolvedValueOnce(["develop"]);
  void loadPriority(REPO);
  await act(async () => loadPriority(REPO));
  await act(async () => first(["main"]));
  expect(priorityOf(REPO)).toEqual(["develop"]);
});

test("a save holds the list as saved; a failed save is told and leaves the list as it was", async () => {
  await hold(["main"]);
  commands.priorityBranchesSet.mockResolvedValueOnce(["main", "develop"]);
  await act(async () => setPriority(REPO, ["main", "develop", "develop"]));
  expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(REPO, ["main", "develop", "develop"]);
  expect(priorityOf(REPO)).toEqual(["main", "develop"]);
  commands.priorityBranchesSet.mockRejectedValueOnce({ kind: "Internal", message: "settings could not be written", detail: null });
  await act(async () => setPriority(REPO, ["develop"]));
  expect(priorityOf(REPO)).toEqual(["main", "develop"]);
  expect(notices.notifyError).toHaveBeenCalledWith(expect.objectContaining({ message: "settings could not be written" }));
});

test("the dialog lists the names in order with their numbers and marks a missing branch", async () => {
  await hold(["main", "staging", "develop"]);
  render(<PriorityDialog repoId={REPO} locals={locals("develop", "main")} onClose={() => {}} />);
  const dialog = screen.getByRole("dialog", { name: "Priority branches" });
  expect(within(dialog).getByText("The first is the most significant: on top in the list, leftmost in the graph.")).toBeTruthy();
  // A missing name has no number; the others are numbered among the branches that exist.
  expect(rows()).toEqual(["1 main", "staging no such branch", "2 develop"]);
});

test("Move develop up saves the new order at once", async () => {
  await hold(["main", "develop"]);
  render(<PriorityDialog repoId={REPO} locals={locals("develop", "main")} onClose={() => {}} />);
  fireEvent.click(button("Move develop up"));
  await flush();
  expect(commands.priorityBranchesSet).toHaveBeenCalledWith(REPO, ["develop", "main"]);
  expect(rows()).toEqual(["1 develop", "2 main"]);
  fireEvent.click(button("Move develop down"));
  await flush();
  expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(REPO, ["main", "develop"]);
  expect(rows()).toEqual(["1 main", "2 develop"]);
});

test("the first row's up and the last row's down are disabled", async () => {
  await hold(["main", "staging", "develop"]);
  render(<PriorityDialog repoId={REPO} locals={locals("develop", "main")} onClose={() => {}} />);
  expect(button("Move main up").disabled).toBe(true);
  expect(button("Move main down").disabled).toBe(false);
  expect(button("Move staging up").disabled).toBe(false);
  expect(button("Move staging down").disabled).toBe(false);
  expect(button("Move develop up").disabled).toBe(false);
  expect(button("Move develop down").disabled).toBe(true);
});

test("Remove takes the name off the list; a missing name can be removed too", async () => {
  await hold(["main", "staging", "develop"]);
  render(<PriorityDialog repoId={REPO} locals={locals("develop", "main")} onClose={() => {}} />);
  fireEvent.click(button("Remove staging from the priority branches"));
  await flush();
  expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(REPO, ["main", "develop"]);
  expect(rows()).toEqual(["1 main", "2 develop"]);
  fireEvent.click(button("Remove main from the priority branches"));
  await flush();
  expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(REPO, ["develop"]);
  expect(rows()).toEqual(["1 develop"]);
});

test("Add a branch offers only local branches not on the list and appends the chosen one", async () => {
  await hold(["main", "staging"]);
  render(<PriorityDialog repoId={REPO} locals={locals("develop", "feature/login", "main")} onClose={() => {}} />);
  const picker = screen.getByRole("combobox", { name: "Add a branch:" }) as HTMLSelectElement;
  const offered = [...picker.options].filter((o) => o.value !== "").map((o) => o.value);
  expect(offered).toEqual(["develop", "feature/login"]);
  fireEvent.change(picker, { target: { value: "feature/login" } });
  await flush();
  expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(REPO, ["main", "staging", "feature/login"]);
  expect(rows()).toEqual(["1 main", "staging no such branch", "2 feature/login"]);
  // The picker is ready for the next one, and no longer offers the one added.
  expect(picker.value).toBe("");
  expect([...picker.options].map((o) => o.value)).not.toContain("feature/login");
});

test("the picker is disabled at 16 names", async () => {
  const sixteen = Array.from({ length: 16 }, (_, i) => `b${i}`);
  await hold(sixteen);
  render(<PriorityDialog repoId={REPO} locals={locals(...sixteen, "more")} onClose={() => {}} />);
  expect((screen.getByRole("combobox", { name: "Add a branch:" }) as HTMLSelectElement).disabled).toBe(true);
  // Fifteen: open again.
  await hold(sixteen.slice(1));
  expect((screen.getByRole("combobox", { name: "Add a branch:" }) as HTMLSelectElement).disabled).toBe(false);
});

test("a branch that disappears while the dialog is open turns to no such branch", async () => {
  await hold(["main", "develop"]);
  const { rerender } = render(<PriorityDialog repoId={REPO} locals={locals("develop", "main")} onClose={() => {}} />);
  expect(rows()).toEqual(["1 main", "2 develop"]);
  rerender(<PriorityDialog repoId={REPO} locals={locals("main")} onClose={() => {}} />);
  expect(rows()).toEqual(["1 main", "develop no such branch"]);
  fireEvent.click(button("Move develop up"));
  await flush();
  expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(REPO, ["develop", "main"]);
  fireEvent.click(button("Remove develop from the priority branches"));
  await flush();
  expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(REPO, ["main"]);
});

test("Done closes; there is no Cancel", async () => {
  await hold(["main"]);
  const onClose = vi.fn();
  render(<PriorityDialog repoId={REPO} locals={locals("main")} onClose={onClose} />);
  expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
  fireEvent.click(button("Done"));
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("Escape closes; focus starts in the dialog", async () => {
  await hold(["main"]);
  const onClose = vi.fn();
  render(<PriorityDialog repoId={REPO} locals={locals("main", "develop")} onClose={onClose} />);
  expect(screen.getByRole("dialog").contains(document.activeElement)).toBe(true);
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("after a move the focus stays on the moved name's buttons", async () => {
  await hold(["main", "develop"]);
  render(<PriorityDialog repoId={REPO} locals={locals("develop", "main")} onClose={() => {}} />);
  button("Move develop up").focus();
  fireEvent.click(button("Move develop up"));
  await flush();
  // Now first: its up is disabled, so its down has the focus.
  expect(document.activeElement).toBe(button("Move develop down"));
});

test("an answer equal to the list shown tells no one and keeps the very list", async () => {
  await hold(["main", "develop"]);
  const shown = priorityOf(REPO);
  let renders = 0;
  function Reader() {
    usePriority(REPO);
    renders++;
    return null;
  }
  render(<Reader />);
  const before = renders;
  // Every references read asks again; the same answer re-renders nothing.
  await hold(["main", "develop"]);
  expect(priorityOf(REPO)).toBe(shown);
  expect(renders).toBe(before);
  await hold(["develop"]);
  expect(priorityOf(REPO)).toEqual(["develop"]);
  expect(renders).toBe(before + 1);
});

describe("presses faster than the core answers", () => {
  /** Each save waits until the test answers it, in order. */
  let answers: { resolve: () => void; reject: (e: unknown) => void }[];
  beforeEach(() => {
    answers = [];
    commands.priorityBranchesSet.mockImplementation(
      (_id: unknown, names: string[]) =>
        new Promise((resolve, reject) => answers.push({ resolve: () => resolve(names), reject })),
    );
  });

  test("two removes before the first save answers end with both names gone", async () => {
    await hold(["main", "staging", "develop"]);
    render(<PriorityDialog repoId={REPO} locals={locals("develop", "main")} onClose={() => {}} />);
    fireEvent.click(button("Remove staging from the priority branches"));
    fireEvent.click(button("Remove main from the priority branches"));
    expect(commands.priorityBranchesSet.mock.calls.map((c) => c[1])).toEqual([["main", "develop"], ["develop"]]);
    // Shown at once, before any answer.
    expect(rows()).toEqual(["1 develop"]);
    await act(async () => answers.forEach((a) => a.resolve()));
    expect(rows()).toEqual(["1 develop"]);
    expect(priorityOf(REPO)).toEqual(["develop"]);
  });

  test("two Move up presses before the first answers move the name two places", async () => {
    await hold(["a", "b", "develop"]);
    render(<PriorityDialog repoId={REPO} locals={locals("a", "b", "develop")} onClose={() => {}} />);
    fireEvent.click(button("Move develop up"));
    fireEvent.click(button("Move develop up"));
    expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(REPO, ["develop", "a", "b"]);
    expect(rows()).toEqual(["1 develop", "2 a", "3 b"]);
    await act(async () => answers.forEach((a) => a.resolve()));
    expect(priorityOf(REPO)).toEqual(["develop", "a", "b"]);
  });

  test("a save that fails puts the list back as it was last confirmed and tells the error", async () => {
    await hold(["main", "develop"]);
    render(<PriorityDialog repoId={REPO} locals={locals("develop", "main")} onClose={() => {}} />);
    fireEvent.click(button("Remove main from the priority branches"));
    expect(rows()).toEqual(["1 develop"]);
    await act(async () => answers[0].reject({ kind: "Internal", message: "settings could not be written", detail: null }));
    expect(rows()).toEqual(["1 main", "2 develop"]);
    expect(notices.notifyError).toHaveBeenCalledWith(expect.objectContaining({ message: "settings could not be written" }));
  });

  test("the newest save failing while an older one succeeds ends on what the older one saved", async () => {
    await hold(["main", "develop"]);
    void setPriority(REPO, ["develop"]);
    void setPriority(REPO, []);
    expect(priorityOf(REPO)).toEqual([]);
    await act(async () => answers[1].reject({ kind: "Internal", message: "no", detail: null }));
    await act(async () => answers[0].resolve());
    expect(priorityOf(REPO)).toEqual(["develop"]);
  });

  test("the branch menu's entries build on the list the previous press left", async () => {
    await hold(["main"]);
    void setPriority(REPO, [...priorityOf(REPO), "develop"]);
    expect(priorityOf(REPO)).toEqual(["main", "develop"]);
  });
});
