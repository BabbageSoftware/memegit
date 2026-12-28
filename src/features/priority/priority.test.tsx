/**
 * Tests of the priority branches: the store (`priority.ts`) with its reads and saves, also
 * when presses come faster than the core answers, the patterns (held to the table the core's
 * test reads too), and the dialog (`PriorityDialog.tsx`).
 */
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const notices = vi.hoisted(() => ({ notifyError: vi.fn() }));
vi.mock("../oplog/Notice", async (actual) => ({ ...(await actual<typeof import("../oplog/Notice")>()), notifyError: notices.notifyError }));

import { commands, resetBindings } from "../../test/bindings";
import { NO_PLACE, byPriority, expand, expansionsMade, forgetPriority, isPattern, loadPriority, matches, placedOf, priorityOf, ranked, setPriority, usePriority } from "./priority";
import { PriorityDialog } from "./PriorityDialog";

const REPO = 3;
const flush = () => act(async () => {});
const locals = (...names: string[]) => names.map((name) => ({ name }));

/** Holds `names` as the repository's list, as a read would. */
async function hold(names: string[]) {
  commands.priorityBranches.mockResolvedValue(names);
  await act(async () => loadPriority(REPO));
}

/** Each row of the dialog's list as its words: number, name, mark (not the hidden description). */
function rows(): string[] {
  return screen.getAllByRole("listitem").map((li) =>
    [...li.querySelectorAll("span:not([hidden])")]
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

describe("patterns, by the table shared with the core", () => {
  /** `crates/core/tests/data/priority-glob.json`, which the core's test reads too. */
  const table = JSON.parse(readFileSync(resolve(__dirname, "../../../crates/core/tests/data/priority-glob.json"), "utf8")) as {
    match: { pattern: string; name: string; matches: boolean }[];
    expand: { entries: string[]; locals: string[]; expected: string[] }[];
  };

  test("every match case holds", () => {
    expect(table.match.length).toBeGreaterThanOrEqual(40);
    for (const c of table.match) expect([c.pattern, c.name, matches(c.pattern, c.name)]).toEqual([c.pattern, c.name, c.matches]);
  });

  test("every expansion case holds, through expand and (for a list with a pattern) ranked", () => {
    for (const c of table.expand) {
      expect(expand(c.entries, locals(...c.locals)).map((p) => p.name)).toEqual(c.expected);
      // A list of names only keeps `ranked`'s plain filter, untouched by patterns.
      if (c.entries.some(isPattern)) expect(ranked(c.entries, locals(...c.locals))).toEqual(c.expected);
    }
  });

  test("? is one Unicode scalar value, not one UTF-16 unit", () => {
    expect(matches("?", "😀")).toBe(true);
    expect(matches("??", "😀")).toBe(false);
    expect(matches("?", "e\u0301")).toBe(false);
  });

  test("a pathological pattern finishes at once", () => {
    const start = performance.now();
    expect(matches("*a*a*a*a*a*a*a*b", "a".repeat(10_000))).toBe(false);
    expect(performance.now() - start).toBeLessThan(50);
  });

  test("each branch is told the pattern that placed it", () => {
    expect(expand(["main", "release/*"], locals("feature/x", "main", "release/1.0"))).toEqual([
      { name: "main", pattern: null },
      { name: "release/1.0", pattern: "release/*" },
    ]);
    expect(isPattern("release/*")).toBe(true);
    expect(isPattern("main")).toBe(false);
  });

  test("placedOf and ranked expand once per list and branches, however often asked", () => {
    const list = Object.freeze(["main", "release/*"]);
    const branches = locals("main", "release/1.0");
    const before = expansionsMade();
    for (let i = 0; i < 50; i++) {
      placedOf(list, branches);
      ranked(list, branches);
    }
    expect(expansionsMade()).toBe(before + 1);
    // A new references read (a new array) expands again.
    placedOf(list, locals("main", "release/1.0"));
    expect(expansionsMade()).toBe(before + 2);
  });

  test("byPriority puts the branches a pattern stands for first, in name order", () => {
    const out = byPriority(locals("a", "main", "release/1.0", "release/1.1"), ["release/1.1", "release/*", "main"]);
    expect(out.map((b) => b.name)).toEqual(["release/1.1", "release/1.0", "main", "a"]);
  });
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

describe("the dialog's patterns", () => {
  test("a pattern row says how many branches it stands for, their names in its tooltip", async () => {
    await hold(["main", "release/*", "nope/*"]);
    render(<PriorityDialog repoId={REPO} locals={locals("feature/x", "main", "release/1.0", "release/1.1")} onClose={() => {}} />);
    expect(rows()).toEqual(["1 main", "release/* 2 branches", "nope/* no branch matches"]);
    expect(screen.getByText("2 branches").getAttribute("title")).toBe("release/1.0\nrelease/1.1");
    for (const label of ["Move release/* up", "Move release/* down", "Remove release/* from the priority branches"]) expect(button(label)).toBeTruthy();
    fireEvent.click(button("Remove nope/* from the priority branches"));
    expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(REPO, ["main", "release/*"]);
  });

  test("Add a pattern asks the core, then adds it at the end", async () => {
    await hold(["main"]);
    render(<PriorityDialog repoId={REPO} locals={locals("main", "release/1.0")} onClose={() => {}} />);
    expect(screen.getByText("* matches any characters, ? matches one. Example: release/*")).toBeTruthy();
    const field = screen.getByLabelText("Add a pattern:") as HTMLInputElement;
    fireEvent.change(field, { target: { value: "release/*" } });
    await act(async () => fireEvent.click(button("Add")));
    expect(commands.priorityPatternCheck).toHaveBeenCalledWith("release/*");
    expect(commands.priorityBranchesSet).toHaveBeenLastCalledWith(REPO, ["main", "release/*"]);
    expect(field.value).toBe("");
    expect(rows()).toEqual(["1 main", "release/* 1 branch"]);
    expect(document.activeElement).toBe(field);
  });

  test("a refused pattern says why at the field, not as a notice, and saves nothing", async () => {
    await hold(["release/*"]);
    commands.priorityPatternCheck.mockRejectedValue({ kind: "Internal", message: "A pattern takes at most 8 wildcards (* or ?).", detail: null });
    render(<PriorityDialog repoId={REPO} locals={locals("main")} onClose={() => {}} />);
    const field = screen.getByLabelText("Add a pattern:") as HTMLInputElement;
    fireEvent.change(field, { target: { value: "*a*a*a*a*a*a*a*a*a" } });
    await act(async () => fireEvent.submit(field.form!));
    expect(screen.getByRole("alert").textContent).toBe("A pattern takes at most 8 wildcards (* or ?).");
    expect(field.getAttribute("aria-invalid")).toBe("true");
    expect(field.value).toBe("*a*a*a*a*a*a*a*a*a");
    expect(commands.priorityBranchesSet).not.toHaveBeenCalled();
    expect(notices.notifyError).not.toHaveBeenCalled();
    // Typing again clears it; the same pattern twice is refused at the field too.
    commands.priorityPatternCheck.mockResolvedValue(null);
    fireEvent.change(field, { target: { value: "release/*" } });
    expect(screen.queryByRole("alert")).toBeNull();
    await act(async () => fireEvent.submit(field.form!));
    expect(screen.getByRole("alert").textContent).toBe("This pattern is already on the list.");
    expect(commands.priorityBranchesSet).not.toHaveBeenCalled();
  });

  test("the pattern field is disabled when the list is full", async () => {
    await hold(Array.from({ length: 16 }, (_, i) => `b${i}`));
    render(<PriorityDialog repoId={REPO} locals={locals("main")} onClose={() => {}} />);
    const field = screen.getByLabelText("Add a pattern:") as HTMLInputElement;
    expect(field.disabled).toBe(true);
    expect(field.title).toBe("The priority list is full (16 branches).");
    expect(button("Add").disabled).toBe(true);
  });

  /** `n` branches `r/00`, `r/01`, … and `main`, in byte order. */
  const many = (n: number) => locals("main", ...Array.from({ length: n }, (_, i) => `r/${String(i).padStart(2, "0")}`));

  test("a name past the 16th place says so; a missing one says no such branch", async () => {
    await hold(["r/*", "main", "gone"]);
    render(<PriorityDialog repoId={REPO} locals={many(17)} onClose={() => {}} />);
    expect(rows()).toEqual(["r/* 16 of 17 branches", "main past the 16th place", "gone no such branch"]);
    // Nothing more can be added: it would get no place.
    const field = screen.getByLabelText("Add a pattern:") as HTMLInputElement;
    const picker = screen.getByLabelText("Add a branch:") as HTMLSelectElement;
    for (const control of [field, picker]) {
      expect(control.disabled).toBe(true);
      expect(control.title).toBe(NO_PLACE);
    }
  });

  test("a pattern row counts what it places of what it could take", async () => {
    await hold(["release/1.0", "release/*", "*", "x*"]);
    render(<PriorityDialog repoId={REPO} locals={locals("main", "release/1.0", "release/1.1")} onClose={() => {}} />);
    // `release/*` cannot take the named release/1.0; `*` takes only main; `x*` matches nothing.
    expect(rows()).toEqual(["1 release/1.0", "release/* 1 branch", "* 1 branch", "x* no branch matches"]);
    cleanup();
    await hold(["*", "release/*"]);
    render(<PriorityDialog repoId={REPO} locals={locals("main", "release/1.0")} onClose={() => {}} />);
    expect(rows()).toEqual(["* 2 branches", "release/* 0 branches"]);
  });

  test("the picker leaves out the branches a pattern places", async () => {
    await hold(["main", "release/*"]);
    render(<PriorityDialog repoId={REPO} locals={locals("feature/x", "main", "release/1.0")} onClose={() => {}} />);
    const options = [...(screen.getByLabelText("Add a branch:") as HTMLSelectElement).options].map((o) => o.value);
    expect(options).toEqual(["", "feature/x"]);
  });

  test("a pattern row's buttons are described by the names it places", async () => {
    await hold(["release/*"]);
    render(<PriorityDialog repoId={REPO} locals={locals("main", "release/1.0", "release/1.1")} onClose={() => {}} />);
    for (const label of ["Move release/* up", "Move release/* down", "Remove release/* from the priority branches"]) {
      const id = button(label).getAttribute("aria-describedby")!;
      expect(document.getElementById(id)!.textContent).toBe("Stands for release/1.0, release/1.1");
    }
  });

  test("the same refusal twice is a new alert each time", async () => {
    await hold(["release/*"]);
    render(<PriorityDialog repoId={REPO} locals={locals("main")} onClose={() => {}} />);
    const field = screen.getByLabelText("Add a pattern:") as HTMLInputElement;
    fireEvent.change(field, { target: { value: "release/*" } });
    await act(async () => fireEvent.submit(field.form!));
    const first = screen.getByRole("alert");
    await act(async () => fireEvent.submit(field.form!));
    const second = screen.getByRole("alert");
    expect(second.textContent).toBe("This pattern is already on the list.");
    expect(second).not.toBe(first);
  });

  test("a pattern the list has no room for once the core answered is refused at the field", async () => {
    await hold(Array.from({ length: 15 }, (_, i) => `b${i}`));
    let answer = (_: null) => {};
    commands.priorityPatternCheck.mockImplementation(() => new Promise((resolve) => (answer = resolve)));
    render(<PriorityDialog repoId={REPO} locals={locals("main")} onClose={() => {}} />);
    const field = screen.getByLabelText("Add a pattern:") as HTMLInputElement;
    fireEvent.change(field, { target: { value: "x/*" } });
    fireEvent.submit(field.form!);
    await act(async () => setPriority(REPO, [...priorityOf(REPO), "b15"]));
    await act(async () => answer(null));
    expect(screen.getByRole("alert").textContent).toBe("The priority list is full (16 branches).");
    expect(priorityOf(REPO)).not.toContain("x/*");
  });

  test("typing in the pattern field expands the list no more", async () => {
    await hold(["main", "release/*"]);
    const branches = locals("main", "release/1.0");
    render(<PriorityDialog repoId={REPO} locals={branches} onClose={() => {}} />);
    const before = expansionsMade();
    const field = screen.getByLabelText("Add a pattern:") as HTMLInputElement;
    for (const value of ["r", "re", "rel", "rele", "relea"]) fireEvent.change(field, { target: { value } });
    expect(expansionsMade()).toBe(before);
  });

  test("names take their number from the expanded list", async () => {
    await hold(["release/*", "main"]);
    render(<PriorityDialog repoId={REPO} locals={locals("main", "release/1.0", "release/1.1")} onClose={() => {}} />);
    expect(rows()).toEqual(["release/* 2 branches", "3 main"]);
  });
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
