/**
 * Worktrees in the interface: the WORKTREES section, the menus of a worktree and of a
 * branch checked out in another one, the double-click, the two dialogs, the graph's pill,
 * and the palette's `New worktree…`.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { GraphRow, RefLabel, Refs_Serialize, WorktreeInfo_Serialize } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
// The app's tabs, as `appContext()` gives them: which are open, and what was asked of them.
const app = vi.hoisted(() => ({ tabs: [] as { id: number; path: string }[], activateTab: vi.fn(), closeTab: vi.fn() }));
vi.mock("../actions/context", async (original) => ({ ...(await original<typeof import("../actions/context")>()), appContext: () => app }));

import { commands, resetBindings } from "../../test/bindings";
import { refMenuEntries, switchOnDoubleClick } from "../actions/refActions";
import type { Action } from "../actions/types";
import { drawGraph, hiddenLabels, labelText, ROW_HEIGHT, TextFitter } from "../graph/draw";
import type { Workbench } from "../refs/actions";
import { HomeIcon, WorktreeIcon } from "../icons/icons";
import { RefsPanel } from "../refs/RefsPanel";
import { NewWorktreeDialog } from "./NewWorktreeDialog";
import { commitsLine, detachedLine, filesLine, RemoveWorktreeDialog, removeButton, submodulesLine } from "./RemoveWorktreeDialog";
import { insideRepository, suggestedFolder, worktreeTarget } from "./worktrees";

const oid = (c: string) => c.repeat(40);
const settle = () => act(async () => {});

const wt = (over: Partial<WorktreeInfo_Serialize>): WorktreeInfo_Serialize => ({
  path: "/r/app",
  name: "app",
  branch: "main",
  head: oid("a"),
  is_main: true,
  is_current: true,
  locked: false,
  missing: false,
  ...over,
});
const MAIN = wt({});
const FEAT = wt({ path: "/r/app-feat", name: "app-feat", branch: "feat", head: oid("b"), is_main: false, is_current: false });
const LOCKED = wt({ path: "/r/app-old", name: "app-old", branch: null, head: oid("c"), is_main: false, is_current: false, locked: true, missing: true });

const local = (name: string, over: Partial<Refs_Serialize["locals"][number]> = {}) => ({
  name,
  oid: oid("a"),
  upstream: null,
  upstream_configured: false,
  upstream_remote: null,
  upstream_branch: null,
  ahead: 0,
  behind: 0,
  is_head: false,
  worktree: null,
  ...over,
});

const REFS: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [local("feat", { oid: oid("b"), worktree: "/r/app-feat" }), local("free"), local("main", { is_head: true })],
  remotes: [],
  tags: [],
  stashes: [],
  remote_names: [],
  active_remote: null,
  unborn_upstream: null,
  worktrees: [MAIN, FEAT, LOCKED],
};

let refsNow: Refs_Serialize = REFS;
const bench: Workbench = {
  repoId: 1,
  refs: () => refsNow,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
};

beforeEach(() => {
  resetBindings();
  vi.clearAllMocks();
  refsNow = REFS;
  commands.refsList.mockResolvedValue(REFS);
  app.tabs = [];
});
afterEach(cleanup);

const actions = (entries: (Action | "separator")[]) => entries.filter((e): e is Action => e !== "separator");

test("WORKTREES is the fifth section: each worktree's folder, branch and chips, its path as tip, the plus", async () => {
  const onAdd = vi.fn();
  const onSwitch = vi.fn();
  const onJump = vi.fn();
  render(<RefsPanel repoId={1} onJump={onJump} onAddRemote={() => {}} onAddWorktree={onAdd} onSwitch={onSwitch} />);
  const group = await screen.findByRole("group", { name: "Worktrees (3)" });
  const groups = screen.getAllByRole("group").map((g) => g.getAttribute("aria-label")!.replace(/ \(\d+\)$/, ""));
  expect(groups).toEqual(["Local", "Remote", "Tags", "Stashes", "Worktrees"]);
  const line = (name: string) => within(group).getByText(name).closest<HTMLElement>("[title]")!;
  expect(line("app").getAttribute("title")).toBe("/r/app\nThe main worktree cannot be removed.");
  expect(line("app-feat").textContent).toContain("feat");
  // No branch: the short commit; locked and missing as chips.
  expect(line("app-old").textContent).toContain("ccccccc");
  expect(line("app-old").textContent).toContain("locked");
  expect(line("app-old").textContent).toContain("missing");
  // A click does nothing; a double-click asks for the worktree.
  fireEvent.click(within(group).getByText("app-feat"));
  expect(onJump).not.toHaveBeenCalled();
  fireEvent.doubleClick(within(group).getByText("app-feat"));
  expect(onSwitch).toHaveBeenCalledWith(worktreeTarget(FEAT));
  fireEvent.click(screen.getByRole("button", { name: "New worktree…" }));
  expect(onAdd).toHaveBeenCalledOnce();
});

test("the main worktree's line has no chip of its own: only locked and missing are chips, and its tip says it cannot be removed", async () => {
  refsNow = { ...REFS, worktrees: [wt({ locked: true, missing: true }), FEAT, LOCKED] };
  commands.refsList.mockResolvedValue(refsNow);
  render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} />);
  const group = await screen.findByRole("group", { name: "Worktrees (3)" });
  const line = (name: string) => within(group).getByText(name).closest<HTMLElement>("[title]")!;
  const chips = (name: string) => [...line(name).querySelectorAll("span.rounded-sm")].map((c) => c.textContent);
  expect(chips("app")).toEqual(["locked", "missing"]);
  expect(line("app").getAttribute("title")).toBe("/r/app\nThe main worktree cannot be removed.");
  // Screen readers hear the chips as text.
  expect(within(line("app")).getByText("locked").getAttribute("aria-hidden")).toBeNull();
  expect(chips("app-feat")).toEqual([]);
  expect(line("app-feat").getAttribute("title")).toBe("/r/app-feat");
  expect(chips("app-old")).toEqual(["locked", "missing"]);
  // The chips main worktree and here are gone from the whole panel.
  const all = [...document.querySelectorAll("span.rounded-sm")].map((c) => c.textContent);
  expect(all).not.toContain("main worktree");
  expect(all).not.toContain("here");
});

/** The drawing of an icon, to tell which one a line starts with. */
const drawingOf = (Icon: typeof HomeIcon) => {
  const { container, unmount } = render(<Icon />);
  const inner = container.querySelector("svg")!.innerHTML;
  unmount();
  return inner;
};

test("the main worktree's line starts with the home icon, a linked one's with the worktree icon", async () => {
  const home = drawingOf(HomeIcon);
  const tree = drawingOf(WorktreeIcon);
  render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} />);
  const group = await screen.findByRole("group", { name: "Worktrees (3)" });
  const line = (name: string) => within(group).getByText(name).closest<HTMLElement>("[title]")!;
  const first = (name: string) => line(name).firstElementChild!;
  expect(first("app").tagName.toLowerCase()).toBe("svg");
  expect(first("app").getAttribute("aria-hidden")).toBe("true");
  expect(first("app").innerHTML).toBe(home);
  expect(first("app-feat").innerHTML).toBe(tree);
  expect(first("app-old").innerHTML).toBe(tree);
});

test("for a screen reader the main worktree's name ends , main worktree and this window's ends , shown in this window", async () => {
  refsNow = { ...REFS, worktrees: [wt({ is_current: false }), wt({ ...FEAT, is_current: true }), LOCKED] };
  commands.refsList.mockResolvedValue(refsNow);
  render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} />);
  const group = await screen.findByRole("group", { name: "Worktrees (3)" });
  const name = (n: string) => within(group).getByText(n);
  expect(name("app").textContent).toBe("app, main worktree");
  expect(name("app-feat").textContent).toBe("app-feat, shown in this window");
  expect(name("app-old").textContent).toBe("app-old");
  // The endings are for a screen reader only: the line shows the name alone.
  expect(within(name("app")).getByText(", main worktree").className).toBe("sr-only");
  expect(within(name("app-feat")).getByText(", shown in this window").className).toBe("sr-only");
});

test("the main worktree shown in this window: both endings, the main one's first", async () => {
  render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} />);
  const group = await screen.findByRole("group", { name: "Worktrees (3)" });
  expect(within(group).getByText("app").textContent).toBe("app, main worktree, shown in this window");
});

/** The current line's highlight: the accent tint and the 2 px accent bar, inside the line. */
const HIGHLIGHT = ["bg-accent/15", "before:absolute", "before:inset-y-0", "before:left-0", "before:w-0.5", "before:bg-accent"];
const lit = (box: HTMLElement) => HIGHLIGHT.every((c) => box.classList.contains(c));

test("the worktree this window shows is highlighted as the current branch is, with aria-current; no other is", async () => {
  refsNow = { ...REFS, worktrees: [wt({ is_current: false }), wt({ ...FEAT, is_current: true }), LOCKED] };
  commands.refsList.mockResolvedValue(refsNow);
  render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} onMenu={() => {}} />);
  const group = await screen.findByRole("group", { name: "Worktrees (3)" });
  const box = (name: string) => within(group).getByText(name).closest<HTMLElement>("div.absolute")!;
  const line = (name: string) => within(group).getByText(name).closest<HTMLElement>("[title]")!;
  expect(lit(box("app-feat"))).toBe(true);
  expect(lit(box("app"))).toBe(false);
  expect(lit(box("app-old"))).toBe(false);
  expect(line("app-feat").getAttribute("aria-current")).toBe("true");
  expect(line("app").getAttribute("aria-current")).toBeNull();
  expect(line("app-old").getAttribute("aria-current")).toBeNull();
  // The same look as the current branch's line under LOCAL.
  const local = screen.getByRole("group", { name: /^Local/ });
  const branchBox = within(local).getByText("main").closest<HTMLElement>("div.absolute")!;
  expect(lit(branchBox)).toBe(true);
  expect(box("app-feat").className).toBe(branchBox.className);
  // The whole line: its menu's button is inside the lit box.
  expect(within(box("app-feat")).getByRole("button", { name: "Actions for worktree app-feat" })).toBeTruthy();
  // Filtered, the highlight follows the line, never the place it had.
  fireEvent.change(screen.getByRole("searchbox", { name: "Filter references" }), { target: { value: "app-" } });
  const kept = screen.getByRole("group", { name: "Worktrees (2)" });
  expect(lit(within(kept).getByText("app-feat").closest<HTMLElement>("div.absolute")!)).toBe(true);
  expect(lit(within(kept).getByText("app-old").closest<HTMLElement>("div.absolute")!)).toBe(false);
});

test("on this window's worktree line the branch, the chips and the menu button are fg; on another they stay fg-muted", async () => {
  refsNow = { ...REFS, worktrees: [wt({ is_current: false }), wt({ ...LOCKED, is_current: true }), wt({ ...LOCKED, path: "/r/app-gone", name: "app-gone", is_current: false })] };
  commands.refsList.mockResolvedValue(refsNow);
  render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} onMenu={() => {}} />);
  const group = await screen.findByRole("group", { name: "Worktrees (3)" });
  const line = (name: string) => within(group).getByText(name).closest<HTMLElement>("[title]")!;
  const muted = (el: Element) => el.classList.contains("text-fg-muted");
  const fg = (el: Element) => el.classList.contains("text-fg");
  const shown = line("app-old");
  expect(fg(within(shown).getByText("ccccccc"))).toBe(true);
  expect(muted(within(shown).getByText("ccccccc"))).toBe(false);
  expect(fg(within(shown).getByText("locked"))).toBe(true);
  expect(muted(within(shown).getByText("locked"))).toBe(false);
  expect(fg(screen.getByRole("button", { name: "Actions for worktree app-old" }))).toBe(true);
  const other = line("app-gone");
  expect(muted(within(other).getByText("ccccccc"))).toBe(true);
  expect(muted(within(other).getByText("locked"))).toBe(true);
  expect(muted(within(line("app")).getByText("main"))).toBe(true);
});

test("in a narrow panel the branch's name is cut before the worktree's: the branch takes only the room left over", async () => {
  render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} />);
  const group = await screen.findByRole("group", { name: "Worktrees (3)" });
  const line = within(group).getByText("app-feat").closest<HTMLElement>("[title]")!;
  const name = within(group).getByText("app-feat");
  const branch = within(line).getByText("feat");
  // The name keeps its own width (flex 0 1 auto) and is cut only when nothing else is left
  // to give; the branch starts from nothing (flex 1 1 0%) and grows into the room left.
  expect(name.classList).toContain("truncate");
  expect(name.classList).toContain("min-w-0");
  expect([...name.classList].some((c) => /^(flex-1|grow|basis-|shrink-0)/.test(c))).toBe(false);
  expect(branch.classList).toContain("flex-1");
  expect(branch.classList).toContain("min-w-0");
  expect(branch.classList).toContain("truncate");
  // The icon never gives its room.
  expect(line.firstElementChild!.getAttribute("class")).toContain("shrink-0");
});

test("the filter keeps a worktree by its folder's name or its branch's", async () => {
  render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} />);
  await screen.findByRole("group", { name: "Worktrees (3)" });
  const field = screen.getByRole("searchbox", { name: "Filter references" });
  fireEvent.change(field, { target: { value: "OLD" } });
  expect(within(screen.getByRole("group", { name: "Worktrees (1)" })).getByText("app-old")).toBeTruthy();
  fireEvent.change(field, { target: { value: "feat" } });
  expect(within(screen.getByRole("group", { name: "Worktrees (1)" })).getByText("app-feat")).toBeTruthy();
});

test("a branch checked out in another worktree has the mark and says where in its tip", async () => {
  render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} />);
  const localGroup = await screen.findByRole("group", { name: /^Local/ });
  const feat = within(localGroup).getByText("feat").closest<HTMLElement>("[title]")!;
  expect(feat.getAttribute("title")).toBe("Checked out in the worktree at /r/app-feat");
  expect(within(feat).getByText("checked out in another worktree")).toBeTruthy();
  expect(within(localGroup).getByRole("button", { name: /^free/ }).textContent).not.toContain("checked out in another worktree");
});

test("a path with control or direction characters is shown as code points, never as markup", async () => {
  const odd = wt({ path: "/r/<b>x\u202e", name: "<b>x\u202e", branch: "b", is_main: false, is_current: false });
  commands.refsList.mockResolvedValue({ ...REFS, worktrees: [MAIN, odd] });
  const { container } = render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} />);
  const group = await screen.findByRole("group", { name: "Worktrees (2)" });
  expect(container.querySelector("b")).toBeNull();
  expect(within(group).getAllByTitle("/r/<b>x[U+202E]")).toHaveLength(1);
});

test("worktree menus: Open in a tab and Remove worktree…; the main one cannot be removed, from any tab; this tab's is removed from another", () => {
  const view = (t: WorktreeInfo_Serialize) => actions(refMenuEntries(bench, worktreeTarget(t), null)).map((a) => [a.label, a.disabled]);
  // The main worktree in its own tab: no Remove worktree…, only Open in a tab, disabled (this tab shows it).
  expect(view(MAIN)).toEqual([["Open in a tab", "This tab shows this worktree."]]);
  expect(view({ ...MAIN, is_current: false })).toEqual([["Open in a tab", null]]);
  // A linked worktree in its own tab: removed from another.
  expect(view({ ...FEAT, is_current: true })).toEqual([["Remove worktree…", "This tab shows this worktree. Remove it from another tab."]]);
  expect(view(FEAT)).toEqual([
    ["Open in a tab", null],
    ["Remove worktree…", null],
  ]);
  expect(view(LOCKED)).toEqual([
    ["Open in a tab", "The folder /r/app-old is gone"],
    ["Remove worktree…", "app-old is locked. Unlock it with git worktree unlock, then remove it."],
  ]);
  const remove = actions(refMenuEntries(bench, worktreeTarget(FEAT), null)).find((a) => a.id === "worktree.remove")!;
  expect(remove.danger).toBe(true);
  remove.run();
  expect(bench.openDialog).toHaveBeenCalledWith({ kind: "RemoveWorktree", path: "/r/app-feat", from: "Worktree" });
});

test("a branch checked out elsewhere: Switch disabled with the reason, Open its worktree, Rename allowed, Delete asks to remove the worktree", async () => {
  const entries = actions(refMenuEntries(bench, { kind: "Local", name: "feat", oid: oid("b"), isHead: false }, null));
  const by = (id: string) => entries.find((a) => a.id === id)!;
  expect(by("ref.switch").disabled).toBe("Checked out in the worktree at /r/app-feat");
  expect(by("ref.rename").disabled).toBeNull();
  expect(entries.some((a) => a.id === "ref.newWorktree")).toBe(false);
  by("ref.delete").run();
  expect(bench.openDialog).toHaveBeenCalledWith({ kind: "RemoveWorktree", path: "/r/app-feat", from: "Branch", branch: "feat" });
  commands.worktreeOpen.mockResolvedValue({ id: 7 });
  by("ref.openWorktree").run();
  await settle();
  expect(commands.worktreeOpen).toHaveBeenCalledWith(1, "/r/app-feat");
  expect(app.activateTab).toHaveBeenCalledWith(7);
});

test("Pull NAME of a branch checked out in another worktree is disabled with the same reason as its switch; Push NAME is not", () => {
  refsNow = { ...REFS, remotes: [{ name: "origin/feat", oid: oid("d") }], remote_names: ["origin"], active_remote: "origin" };
  const entries = actions(refMenuEntries(bench, { kind: "Local", name: "feat", oid: oid("b"), isHead: false }, null));
  const by = (id: string) => entries.find((a) => a.id === id)!;
  expect(by("ref.pull").disabled).toBe("Checked out in the worktree at /r/app-feat");
  expect(by("ref.push").disabled).toBeNull();
  // A branch checked out nowhere: not that reason. With no upstream it is disabled for that (remotes design).
  const free = actions(refMenuEntries(bench, { kind: "Local", name: "free", oid: oid("a"), isHead: false }, null));
  expect(free.find((a) => a.id === "ref.pull")!.disabled).toBe("free has no upstream. Set one from its menu.");
});

test("a branch checked out in the main worktree (seen from a linked tab) cannot be deleted, in words", () => {
  refsNow = { ...REFS, head: { Branch: "feat" }, locals: [local("main", { worktree: "/r/app" }), local("feat", { is_head: true })], worktrees: [{ ...MAIN, is_current: false }, { ...FEAT, is_current: true }] };
  const entries = actions(refMenuEntries(bench, { kind: "Local", name: "main", oid: oid("a"), isHead: false }, null));
  expect(entries.find((a) => a.id === "ref.delete")!.disabled).toBe(
    "main is checked out in the main worktree at /r/app. Switch that worktree to another branch first.",
  );
});

test("a branch checked out nowhere offers Open NAME in a new worktree…", () => {
  const entries = actions(refMenuEntries(bench, { kind: "Local", name: "free", oid: oid("a"), isHead: false }, null));
  const entry = entries.find((a) => a.id === "ref.newWorktree")!;
  expect(entry.label).toBe("Open free in a new worktree…");
  entry.run();
  expect(bench.openDialog).toHaveBeenCalledWith({ kind: "NewWorktree", branch: "free" });
});

test("a double-click opens a worktree's tab, also through a branch checked out there; this tab's does nothing", async () => {
  commands.worktreeOpen.mockResolvedValue({ id: 9 });
  switchOnDoubleClick(bench, worktreeTarget(FEAT));
  switchOnDoubleClick(bench, { kind: "Local", name: "feat", oid: oid("b"), isHead: false });
  switchOnDoubleClick(bench, worktreeTarget(MAIN));
  await settle();
  expect(commands.worktreeOpen.mock.calls).toEqual([
    [1, "/r/app-feat"],
    [1, "/r/app-feat"],
  ]);
  expect(commands.branchSwitch).not.toHaveBeenCalled();
});

test("the suggested folder sits beside the repository's, the branch's slashes as dashes; a folder inside is refused by text", () => {
  expect(suggestedFolder(REFS, "fix/login")).toBe("/r/app-fix-login");
  expect(insideRepository(REFS, "/r/app/sub")).toBe(true);
  expect(insideRepository(REFS, "/r/app-feat/")).toBe(true);
  expect(insideRepository(REFS, "/r/app-other")).toBe(false);
});

test("New worktree: a new branch from the current one, the folder follows the name, Add sends it and opens the tab", async () => {
  commands.worktreeAdd.mockResolvedValue("/r/app-fix-a");
  commands.worktreeOpen.mockResolvedValue({ id: 4 });
  const onClose = vi.fn();
  render(<NewWorktreeDialog bench={bench} onClose={onClose} />);
  fireEvent.change(screen.getByRole("textbox", { name: "Branch name" }), { target: { value: "fix/a" } });
  const folder = screen.getByRole("textbox", { name: "Folder" }) as HTMLInputElement;
  expect(folder.value).toBe("/r/app-fix-a");
  fireEvent.click(screen.getByRole("button", { name: "Add worktree" }));
  await settle();
  await settle();
  expect(commands.worktreeAdd).toHaveBeenCalledWith(1, "/r/app-fix-a", "fix/a", "refs/heads/main", expect.any(String));
  expect(onClose).toHaveBeenCalled();
  expect(app.activateTab).toHaveBeenCalledWith(4);
});

test("New worktree: a folder inside the repository and a taken name are refused under their fields; only free branches are offered", async () => {
  render(<NewWorktreeDialog bench={bench} branch="free" onClose={() => {}} />);
  const options = within(screen.getByRole("combobox", { name: "Existing branch" })).getAllByRole("option").map((o) => o.textContent);
  expect(options).toEqual(["free"]);
  fireEvent.change(screen.getByRole("textbox", { name: "Folder" }), { target: { value: "/r/app/inner" } });
  expect(screen.getByText("Choose a folder outside the repository.")).toBeTruthy();
  expect((screen.getByRole("button", { name: "Add worktree" }) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByRole("radio", { name: "A new branch" }));
  fireEvent.change(screen.getByRole("textbox", { name: "Branch name" }), { target: { value: "feat" } });
  expect(screen.getByText("A branch named feat exists.")).toBeTruthy();
});

test("New worktree: Choose… takes the picked folder; the core's refusal is shown in the dialog", async () => {
  commands.worktreePickFolder.mockResolvedValue("/elsewhere/x");
  commands.worktreeAdd.mockRejectedValue({ kind: "GitFailed", message: "/elsewhere/x exists and is not empty.", detail: null });
  const onClose = vi.fn();
  render(<NewWorktreeDialog bench={bench} branch="free" onClose={onClose} />);
  fireEvent.click(screen.getByRole("button", { name: "Choose…" }));
  await settle();
  expect((screen.getByRole("textbox", { name: "Folder" }) as HTMLInputElement).value).toBe("/elsewhere/x");
  fireEvent.click(screen.getByRole("button", { name: "Add worktree" }));
  await settle();
  await settle();
  expect(screen.getByRole("alert").textContent).toBe("/elsewhere/x exists and is not empty.");
  expect(onClose).not.toHaveBeenCalled();
  expect(commands.worktreeOpen).not.toHaveBeenCalled();
});

test("loss lines and button words", () => {
  expect(filesLine(3)).toBe("3 files in it have changes that are not committed. They are lost.");
  expect(commitsLine(2, false, "feat")).toBe("2 commits on feat are on no other branch. They will no longer be on any branch.");
  expect(removeButton("Worktree", 0, true)).toBe("Remove worktree and branch");
  expect(removeButton("Worktree", 0, false)).toBe("Remove worktree");
  expect(removeButton("Worktree", 4, true)).toBe("Remove and discard 4 files");
  expect(removeButton("Branch", 0, true)).toBe("Delete branch and worktree");
  expect(removeButton("Branch", 2, true)).toBe("Delete and discard 2 files");
});

test("Remove worktree: what goes and what is lost, Cancel first, the tick, then removal with the look and the tab closed", async () => {
  const look = { changed: 3, commits: 2, commits_more: false, head: oid("b"), branch: "feat", changes: "3:x", submodules: 0 };
  commands.worktreeLook.mockResolvedValue(look);
  commands.worktreeRemove.mockResolvedValue(null);
  app.tabs = [{ id: 5, path: "/r/app-feat" }];
  const onClose = vi.fn();
  render(<RemoveWorktreeDialog bench={bench} path="/r/app-feat" from="Worktree" onClose={onClose} />);
  await settle();
  const dialog = screen.getByRole("alertdialog", { name: "Remove the worktree app-feat?" });
  expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: "Cancel" }));
  expect(within(dialog).getByText("The folder /r/app-feat is deleted, with everything in it.")).toBeTruthy();
  expect(within(dialog).getByText("The branch feat is deleted.")).toBeTruthy();
  expect(document.getElementById(dialog.getAttribute("aria-describedby")!)!.classList).toContain("select-text");
  const lost = within(dialog).getByRole("list", { name: "What is lost" });
  expect(within(lost).getAllByRole("listitem").map((l) => l.textContent)).toEqual([filesLine(3), commitsLine(2, false, "feat")]);
  // Unticked: the branch stays, so its commits are not lost.
  fireEvent.click(within(dialog).getByRole("checkbox", { name: "Delete the branch too" }));
  expect(within(dialog).getByText("The branch feat is kept.")).toBeTruthy();
  expect(within(lost).getAllByRole("listitem")).toHaveLength(1);
  fireEvent.click(within(dialog).getByRole("checkbox", { name: "Delete the branch too" }));
  fireEvent.click(within(dialog).getByRole("button", { name: "Remove and discard 3 files" }));
  await settle();
  await settle();
  expect(commands.worktreeRemove).toHaveBeenCalledWith(1, "/r/app-feat", true, look, expect.any(String));
  expect(app.closeTab).toHaveBeenCalledWith(5);
  expect(onClose).toHaveBeenCalled();
});

test("Delete NAME from the branch's side: its own words, no tick, the branch always goes", async () => {
  commands.worktreeLook.mockResolvedValue({ changed: 0, commits: 0, commits_more: false, head: oid("b"), branch: "feat", changes: "", submodules: 0 });
  render(<RemoveWorktreeDialog bench={bench} path="/r/app-feat" from="Branch" onClose={() => {}} />);
  await settle();
  const dialog = screen.getByRole("alertdialog", { name: "Delete the branch feat?" });
  expect(within(dialog).getByText("feat is checked out in the worktree at /r/app-feat. That worktree is removed too.")).toBeTruthy();
  expect(within(dialog).getByText("The folder /r/app-feat is deleted, with everything in it.")).toBeTruthy();
  expect(within(dialog).queryByRole("checkbox")).toBeNull();
  expect(within(dialog).queryByRole("list")).toBeNull();
  fireEvent.click(within(dialog).getByRole("button", { name: "Delete branch and worktree" }));
  await settle();
  expect(commands.worktreeRemove).toHaveBeenCalledWith(1, "/r/app-feat", true, expect.anything(), expect.any(String));
});

test("a locked worktree's dialog says so and has nothing to press but Cancel", async () => {
  render(<RemoveWorktreeDialog bench={bench} path="/r/app-old" from="Worktree" onClose={() => {}} />);
  await settle();
  const dialog = screen.getByRole("alertdialog");
  expect(within(dialog).getByText("app-old is locked. Unlock it with git worktree unlock, then remove it.")).toBeTruthy();
  expect(within(dialog).getAllByRole("button").map((b) => b.textContent)).toEqual(["Cancel"]);
  expect(commands.worktreeLook).not.toHaveBeenCalled();
});

test("a worktree's pill shows its folder's name and makes room for its mark", () => {
  const label: RefLabel = { name: "/r/app-feat", kind: "Worktree" };
  expect(labelText(label)).toBe("app-feat");
  const row: GraphRow = { oid: oid("b"), lane: 0, color: 0, edges: [], is_merge: false, summary: "s", author: "a", time: 0, refs: [label] };
  const texts: { s: string; x: number }[] = [];
  const ctx = new Proxy(
    {},
    {
      get: (_t, name) => {
        if (name === "measureText") return (s: string) => ({ width: s.length * 7 });
        if (name === "fillText") return (s: string, x: number) => x < 360 && texts.push({ s, x });
        return () => {};
      },
      set: () => true,
    },
  ) as unknown as CanvasRenderingContext2D;
  drawGraph({
    ctx,
    width: 800,
    height: ROW_HEIGHT,
    dpr: 1,
    scrollTop: 0,
    rowCount: 1,
    row: () => row,
    selectedOid: null,
    run: null,
    theme: { bg: "", fg: "", muted: "", accent: "", selection: "", lanes: [""], font: "13px x" },
    lanes: 1,
    now: 0,
    text: new TextFitter(),
    ghost: null,
    refsWidth: 360,
    current: null,
    target: null,
  });
  expect(texts.map((t) => t.s)).toContain("app-feat");
  expect(hiddenLabels(row, 360, null, new TextFitter())).toBe(false);
});

// ----- the removal dialog, folder names and a missing worktree -----

const LOOK = { changed: 0, commits: 0, commits_more: false, head: oid("b"), branch: "feat", changes: "", submodules: 0 };

test("singular words: 1 file, 1 commit, 1 submodule", () => {
  expect(removeButton("Worktree", 1, true)).toBe("Remove and discard 1 file");
  expect(removeButton("Branch", 1, true)).toBe("Delete and discard 1 file");
  expect(filesLine(1)).toBe("1 file in it has changes that are not committed. It is lost.");
  expect(commitsLine(1, false, "feat")).toBe("1 commit on feat is on no other branch. It will no longer be on any branch.");
  expect(detachedLine(1, false)).toBe("1 commit in it is on no branch. It will no longer be reachable.");
  expect(detachedLine(3, false)).toBe("3 commits in it are on no branch. They will no longer be reachable.");
  expect(submodulesLine(1)).toBe("1 submodule checked out in it is deleted with it.");
  expect(submodulesLine(2)).toBe("2 submodules checked out in it are deleted with it.");
});

test("a detached worktree's dialog names the commits only its HEAD reaches, and its submodules", async () => {
  const detached = wt({ path: "/r/app-det", name: "app-det", branch: null, head: oid("d"), is_main: false, is_current: false });
  refsNow = { ...REFS, worktrees: [MAIN, detached] };
  commands.worktreeLook.mockResolvedValue({ ...LOOK, branch: null, head: oid("d"), commits: 2, submodules: 1 });
  render(<RemoveWorktreeDialog bench={bench} path="/r/app-det" from="Worktree" onClose={() => {}} />);
  await settle();
  const lost = screen.getByRole("list", { name: "What is lost" });
  expect(within(lost).getAllByRole("listitem").map((l) => l.textContent)).toEqual([
    "2 commits in it are on no branch. They will no longer be reachable.",
    "1 submodule checked out in it is deleted with it.",
  ]);
  expect(screen.queryByRole("checkbox")).toBeNull();
});

test("the removal sends back the look it showed, branch included", async () => {
  const look = { ...LOOK, changes: "1:abc", changed: 1 };
  commands.worktreeLook.mockResolvedValue(look);
  render(<RemoveWorktreeDialog bench={bench} path="/r/app-feat" from="Worktree" onClose={() => {}} />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Remove and discard 1 file" }));
  await settle();
  expect(commands.worktreeRemove).toHaveBeenCalledWith(1, "/r/app-feat", true, look, expect.any(String));
});

test("a folder name with direction or control characters is shown as code points on the line and on the pill", async () => {
  const odd = wt({ path: "/r/a\u202eb", name: "a\u202eb", branch: "b", is_main: false, is_current: false });
  commands.refsList.mockResolvedValue({ ...REFS, worktrees: [MAIN, odd] });
  render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} />);
  const group = await screen.findByRole("group", { name: "Worktrees (2)" });
  expect(within(group).getByText("a[U+202E]b")).toBeTruthy();
  expect(labelText({ name: "/r/a\u202eb", kind: "Worktree" })).toBe("a[U+202E]b");
});

test("a .. in a folder is decided on the normalised path", () => {
  expect(insideRepository(REFS, "/r/elsewhere/../app/sub")).toBe(true);
  expect(insideRepository(REFS, "/r/app/../app-new")).toBe(false);
  expect(insideRepository(REFS, "/r/./app")).toBe(true);
});

test("Open its worktree is disabled for a missing worktree, as Open in a tab is", () => {
  refsNow = { ...REFS, locals: [local("gone", { worktree: "/r/app-old" }), local("main", { is_head: true })] };
  const entries = actions(refMenuEntries(bench, { kind: "Local", name: "gone", oid: oid("a"), isHead: false }, null));
  expect(entries.find((a) => a.id === "ref.openWorktree")!.disabled).toBe("The folder /r/app-old is gone");
});

// ----- Delete NAME, and a branch whose worktree's folder is gone -----

test("Delete NAME deletes NAME or nothing: another branch or none there by the look says so, with only Close", async () => {
  for (const seen of ["other", null]) {
    commands.worktreeLook.mockResolvedValue({ ...LOOK, branch: seen });
    render(<RemoveWorktreeDialog bench={bench} path="/r/app-feat" from="Branch" branch="feat" onClose={() => {}} />);
    await settle();
    // No question is asked: the sentence is the heading.
    const dialog = screen.getByRole("alertdialog", { name: "feat is no longer checked out in that worktree." });
    expect(within(dialog).getAllByText("feat is no longer checked out in that worktree.")).toHaveLength(1);
    expect(dialog.textContent).not.toContain("?");
    expect(within(dialog).getAllByRole("button").map((b) => b.textContent)).toEqual(["Close"]);
    expect(dialog.textContent).not.toContain("other");
    cleanup();
  }
  expect(commands.worktreeRemove).not.toHaveBeenCalled();
});

test("Delete NAME sends NAME as the confirmed branch, and the menu asks about NAME", async () => {
  commands.worktreeLook.mockResolvedValue(LOOK);
  render(<RemoveWorktreeDialog bench={bench} path="/r/app-feat" from="Branch" branch="feat" onClose={() => {}} />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Delete branch and worktree" }));
  await settle();
  expect(commands.worktreeRemove).toHaveBeenCalledWith(1, "/r/app-feat", true, { ...LOOK, branch: "feat" }, expect.any(String));
  const entries = actions(refMenuEntries(bench, { kind: "Local", name: "feat", oid: oid("b"), isHead: false }, null));
  entries.find((a) => a.id === "ref.delete")!.run();
  expect(bench.openDialog).toHaveBeenLastCalledWith({ kind: "RemoveWorktree", path: "/r/app-feat", from: "Branch", branch: "feat" });
});

test("a double-click on a branch whose worktree's folder is gone opens nothing", async () => {
  refsNow = { ...REFS, locals: [local("gone", { worktree: "/r/app-old" }), local("main", { is_head: true })] };
  switchOnDoubleClick(bench, { kind: "Local", name: "gone", oid: oid("a"), isHead: false });
  await settle();
  expect(commands.worktreeOpen).not.toHaveBeenCalled();
  expect(commands.branchSwitch).not.toHaveBeenCalled();
});

test("a worktree's tip shows its path on one line, with hidden characters as code points: the tip holds the app's own lines only; a double-click asks for the worktree as listed", async () => {
  const main = wt({ path: "/r/a\u202Epp\nThe main worktree can be removed." });
  const feat = wt({ path: "/r/fe\u202Eat\n", name: "app-feat", branch: "feat", head: oid("b"), is_main: false, is_current: false });
  refsNow = { ...REFS, worktrees: [main, feat] };
  commands.refsList.mockResolvedValue(refsNow);
  const onSwitch = vi.fn();
  render(<RefsPanel repoId={1} onJump={() => {}} onAddRemote={() => {}} onSwitch={onSwitch} />);
  const group = await screen.findByRole("group", { name: "Worktrees (2)" });
  const line = (name: string) => within(group).getByText(name).closest<HTMLElement>("[title]")!;
  expect(line("app").getAttribute("title")).toBe("/r/a[U+202E]pp[U+000A]The main worktree can be removed.\nThe main worktree cannot be removed.");
  expect(line("app-feat").getAttribute("title")).toBe("/r/fe[U+202E]at[U+000A]");
  fireEvent.doubleClick(within(group).getByText("app-feat"));
  expect(onSwitch).toHaveBeenCalledWith(worktreeTarget(feat));
});
