/**
 * `Reset BRANCH to NAME?` (`ResetDialog.tsx`): the facts it reads when it opens, the three
 * choices with their default and their reasons, the new branch's name and its refusals, the
 * button for each choice, the case where nothing is lost, and every name from the repository
 * shown as one visible line. Against stand-in core commands.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Refs_Serialize, ResetLook_Serialize } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { commands, resetBindings } from "../../test/bindings";
import { passArming } from "../../test/clock";
import type { Workbench } from "./actions";
import { backupName, changedLine, DISCARD, GROUP, KEEP, leavesLine, NO_CHANGES, NOTHING_LOST, nothingToKeep, ResetDialog, STASH, STASH_LINE, strandedLine } from "./ResetDialog";

const oid = (c: string) => c.repeat(40);
const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));
const rlo = String.fromCodePoint(0x202e);

const local = (name: string, at = oid("a")) => ({
  name,
  oid: at,
  upstream: null,
  upstream_configured: false,
  upstream_remote: null,
  upstream_branch: null,
  ahead: 0,
  behind: 0,
  is_head: name === "main",
  worktree: null,
});

let refsNow: Refs_Serialize;
const bench: Workbench = {
  repoId: 1,
  refs: () => refsNow,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
};

const look = (over: Partial<ResetLook_Serialize> = {}): ResetLook_Serialize => ({
  branch: "main",
  head: oid("a"),
  target: oid("b"),
  subject: "Fix the parser",
  leaves: 3,
  leaves_more: false,
  changed: 2,
  ...over,
});

beforeEach(() => {
  resetBindings();
  refsNow = { head: { Branch: "main" }, locals: [local("main")], remotes: [{ name: "origin/main", oid: oid("b") }], tags: [], stashes: [], remote_names: ["origin"], active_remote: "origin", unborn_upstream: null, worktrees: [] } as Refs_Serialize;
  commands.resetLook.mockResolvedValue(look());
  commands.undoCover.mockResolvedValue({ undoable: true, reason: null });
  commands.resetTo.mockResolvedValue(null);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

async function open(branch = "main", name = "origin/main") {
  const onClose = vi.fn();
  render(<ResetDialog bench={bench} oid={oid("b")} name={name} branch={branch} onClose={onClose} />);
  await settle();
  const dialog = screen.getByRole("dialog");
  return { dialog, onClose };
}

const radio = (dialog: HTMLElement, label: string) => within(dialog).getByRole("radio", { name: label }) as HTMLInputElement;

test("it reads the facts when it opens and asks whether a hard reset there could be undone", async () => {
  const { dialog } = await open();
  expect(commands.resetLook).toHaveBeenCalledWith(1, oid("b"));
  expect(commands.undoCover).toHaveBeenCalledWith(1, { ResetHard: { oid: oid("b") } });
  expect(within(dialog).getByRole("heading").textContent).toBe("Reset main to origin/main?");
  expect(dialog.textContent).toContain("main moves to bbbbbbb: Fix the parser");
  expect(dialog.textContent).toContain("3 commits leave main.");
  expect(dialog.textContent).toContain("Uncommitted changes in 2 files.");
  // The facts are what the dialog is described by, and can be selected.
  const facts = document.getElementById(dialog.getAttribute("aria-describedby")!)!;
  expect(facts.classList).toContain("select-text");
  expect(facts.textContent).toContain("3 commits leave main.");
});

test("the facts' words: one, many, none, more than the bound", () => {
  expect(leavesLine(1, false, "main")).toBe("1 commit leaves main.");
  expect(leavesLine(0, false, "main")).toBe("No commit leaves main.");
  expect(leavesLine(4, false, "main")).toBe("4 commits leave main.");
  expect(leavesLine(10000, true, "main")).toBe("More than 10000 commits leave main.");
  expect(changedLine(0)).toBe("No uncommitted changes.");
  expect(changedLine(1)).toBe("Uncommitted changes in 1 file.");
  expect(changedLine(7)).toBe("Uncommitted changes in 7 files.");
  expect(strandedLine(1, false, "main")).toBe("The commit leaves main and stays on no branch.");
  expect(strandedLine(3, false, "main")).toBe("The 3 commits leave main and stay on no branch.");
  expect(strandedLine(10000, true, "main")).toBe("More than 10000 commits leave main and stay on no branch.");
});

test("the three choices in a labelled group, in order, the first selected; keeping sends the name and closes", async () => {
  const { dialog, onClose } = await open();
  const group = within(dialog).getByRole("group", { name: GROUP });
  expect(within(group).getAllByRole("radio").map((r) => r.getAttribute("value"))).toEqual(["Keep", "Stash", "Discard"]);
  expect(radio(dialog, KEEP).checked).toBe(true);
  expect(document.activeElement).toBe(radio(dialog, KEEP));
  const field = within(dialog).getByRole("textbox", { name: "New branch:" }) as HTMLInputElement;
  expect(field.value).toBe("main-backup");
  expect(dialog.textContent).toContain("main-backup stays where main is now.");
  expect(dialog.textContent).toContain(STASH_LINE);
  const button = within(dialog).getByRole("button", { name: "Reset" });
  expect(button.className).not.toContain("bg-danger");
  fireEvent.click(button);
  await settle();
  expect(commands.resetTo).toHaveBeenCalledWith(1, oid("b"), { Keep: { name: "main-backup" } }, expect.any(String));
  expect(onClose).toHaveBeenCalled();
});

test("the stash choice says what goes and what leaves, and sends Stash", async () => {
  const { dialog } = await open();
  fireEvent.click(radio(dialog, STASH));
  const said = document.getElementById(radio(dialog, STASH).getAttribute("aria-describedby")!)!;
  expect(said.textContent).toBe(STASH_LINE + strandedLine(3, false, "main"));
  fireEvent.click(within(dialog).getByRole("button", { name: "Reset" }));
  await settle();
  expect(commands.resetTo).toHaveBeenCalledWith(1, oid("b"), "Stash", expect.any(String));
});

test("discarding is the hard reset: its question's words, its undo line, a danger button that waits to be armed and never answers Enter", async () => {
  const { dialog } = await open();
  fireEvent.click(radio(dialog, DISCARD));
  const said = document.getElementById(radio(dialog, DISCARD).getAttribute("aria-describedby")!)!;
  expect(said.textContent).toContain("You can undo this with ⌘Z.");
  expect(said.textContent).toContain("All uncommitted changes in the working tree and the index are removed:");
  expect(said.textContent).toContain("Untracked files are kept, except those in the way of files in bbbbbbb");
  const button = within(dialog).getByRole("button", { name: "Reset hard" });
  expect(button.className).toContain("bg-danger");
  expect(within(dialog).queryByRole("button", { name: "Reset" })).toBeNull();
  // Enter in the form, and a press before the dialog is armed, do nothing.
  fireEvent.submit(dialog);
  fireEvent.click(button);
  await settle();
  expect(commands.resetTo).not.toHaveBeenCalled();
  passArming();
  fireEvent.click(button);
  await settle();
  expect(commands.resetTo).toHaveBeenCalledWith(1, oid("b"), "Discard", expect.any(String));
});

test("a hard reset that cannot be undone says so and calls the changes lost", async () => {
  commands.undoCover.mockResolvedValue({ undoable: false, reason: { TooLarge: { megabytes: 312 } } });
  const { dialog } = await open();
  fireEvent.click(radio(dialog, DISCARD));
  const said = document.getElementById(radio(dialog, DISCARD).getAttribute("aria-describedby")!)!;
  expect(said.textContent).toContain("This cannot be undone: the changes are too large to keep a copy (312 MB).");
  expect(said.textContent).toContain("are lost:");
});

test("a choice that would do nothing is disabled with its reason, and the first enabled one is selected", async () => {
  commands.resetLook.mockResolvedValue(look({ leaves: 0 }));
  let { dialog } = await open();
  expect(radio(dialog, KEEP).disabled).toBe(true);
  const why = document.getElementById(radio(dialog, KEEP).getAttribute("aria-describedby")!)!;
  expect(why.textContent).toBe(nothingToKeep("main"));
  expect(why.textContent).toBe("No commit leaves main, so a new branch has nothing to keep.");
  expect(radio(dialog, STASH).checked).toBe(true);
  cleanup();

  commands.resetLook.mockResolvedValue(look({ changed: 0 }));
  ({ dialog } = await open());
  expect(radio(dialog, STASH).disabled).toBe(true);
  expect(document.getElementById(radio(dialog, STASH).getAttribute("aria-describedby")!)!.textContent).toBe(NO_CHANGES);
  expect(radio(dialog, KEEP).checked).toBe(true);
  // With no uncommitted changes, keeping says nothing of a stash.
  expect(document.getElementById(radio(dialog, KEEP).getAttribute("aria-describedby")!)!.textContent).not.toContain(STASH_LINE);
});

test("with nothing to lose there is no choice: one line, and Reset", async () => {
  commands.resetLook.mockResolvedValue(look({ leaves: 0, changed: 0 }));
  const { dialog } = await open();
  expect(within(dialog).queryByRole("group")).toBeNull();
  expect(within(dialog).queryByRole("radio")).toBeNull();
  expect(dialog.textContent).toContain(NOTHING_LOST);
  expect(dialog.textContent).toContain("No commit leaves main.");
  expect(dialog.textContent).toContain("No uncommitted changes.");
  fireEvent.click(within(dialog).getByRole("button", { name: "Reset" }));
  await settle();
  // A stash, which makes nothing when there is nothing: work that appeared since is kept.
  expect(commands.resetTo).toHaveBeenCalledWith(1, oid("b"), "Stash", expect.any(String));
});

test("the new branch's name is numbered past taken ones; a taken name is refused at the field before anything is sent", async () => {
  expect(backupName("main", [])).toBe("main-backup");
  expect(backupName("main", ["main-backup"])).toBe("main-backup-2");
  expect(backupName("main", ["main-backup", "main-backup-2"])).toBe("main-backup-3");
  refsNow = { ...refsNow, locals: [local("main"), local("main-backup"), local("main-backup-2")] };
  const { dialog } = await open();
  const field = within(dialog).getByRole("textbox", { name: "New branch:" }) as HTMLInputElement;
  expect(field.value).toBe("main-backup-3");
  fireEvent.change(field, { target: { value: "main-backup" } });
  const alert = within(dialog).getByRole("alert");
  expect(alert.textContent).toBe("A branch named main-backup exists.");
  expect(alert.classList).toContain("select-text");
  expect((within(dialog).getByRole("button", { name: "Reset" }) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.change(field, { target: { value: "  " } });
  expect((within(dialog).getByRole("button", { name: "Reset" }) as HTMLButtonElement).disabled).toBe(true);
});

test("the core's refusal of the name is shown at the field, announced, and the dialog stays open to correct it", async () => {
  commands.resetTo.mockRejectedValueOnce({ kind: "GitFailed", message: "That is not a valid branch name.", detail: null, log_entry: null });
  const { dialog, onClose } = await open();
  const field = within(dialog).getByRole("textbox", { name: "New branch:" });
  fireEvent.change(field, { target: { value: "bad..name" } });
  fireEvent.click(within(dialog).getByRole("button", { name: "Reset" }));
  await settle();
  expect(commands.resetTo).toHaveBeenCalledWith(1, oid("b"), { Keep: { name: "bad..name" } }, expect.any(String));
  expect(within(dialog).getByRole("alert").textContent).toBe("That is not a valid branch name.");
  expect(onClose).not.toHaveBeenCalled();
  // Changed, the refusal goes.
  fireEvent.change(field, { target: { value: "good" } });
  expect(within(dialog).queryByRole("alert")).toBeNull();
});

test("a branch, a reference and a summary from the repository are each one visible line; such a branch fills no field", async () => {
  commands.resetLook.mockResolvedValue(look({ branch: `m${rlo}x`, subject: `Fix${rlo}\nit` }));
  const { dialog } = await open(`m${rlo}x`, `t${rlo}g`);
  expect(within(dialog).getByRole("heading").textContent).toBe("Reset m[U+202E]x to t[U+202E]g?");
  expect(dialog.textContent).toContain("m[U+202E]x moves to bbbbbbb: Fix[U+202E][U+000A]it");
  expect((within(dialog).getByRole("textbox", { name: "New branch:" }) as HTMLInputElement).value).toBe("");
  expect(document.body.innerHTML).not.toContain(rlo);
});

test("a look that fails is reported and closes the dialog", async () => {
  commands.resetLook.mockRejectedValue({ kind: "GitFailed", message: "That commit is not in this repository.", detail: null, log_entry: null });
  const { onClose } = await open();
  expect(onClose).toHaveBeenCalled();
  expect(commands.resetTo).not.toHaveBeenCalled();
});
