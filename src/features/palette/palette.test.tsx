/**
 * Tests of the command palette, mounted in the app with a mocked core: the shortcut, the
 * sections and their limits, step two (pickers and reference menus), the Commits search,
 * the write gate, focus, screen-reader semantics, and repository text shown with its marks.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { StrictMode, useEffect } from "react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
// The matcher as it is, counted.
vi.mock("./match", async (original) => {
  const actual = await original<typeof import("./match")>();
  return { ...actual, rankItems: vi.fn(actual.rankItems), fuzzyMatch: vi.fn(actual.fuzzyMatch) };
});
// The palette's action list as it is, counted.
vi.mock("../actions/paletteActions", async (original) => {
  const actual = await original<typeof import("../actions/paletteActions")>();
  return { ...actual, paletteActions: vi.fn(actual.paletteActions) };
});
// A reference's menu entries as they are, counted.
vi.mock("../actions/refActions", async (original) => {
  const actual = await original<typeof import("../actions/refActions")>();
  return { ...actual, refMenuEntries: vi.fn(actual.refMenuEntries) };
});

import type { Refs_Serialize, Status } from "../../ipc/bindings";
import { commands, emit, resetBindings } from "../../test/bindings";
import { setOsForTests } from "../../platform";
import { passArming } from "../../test/clock";
import { appContext, useProvideApp, useProvideWorkspace, workspaceContext, type AppContext, type WorkspaceContext } from "../actions/context";
import { paletteActions } from "../actions/paletteActions";
import { refMenuEntries } from "../actions/refActions";
import { expansionsMade, forgetPriority, loadPriority } from "../priority/priority";
import { onChangesRequest } from "../changes/requests";
import { confirm, resetConfirmsForTests } from "../confirm/confirm";
import { ConfirmDialog } from "../confirm/ConfirmDialog";
import type { GraphHandle } from "../graph/GraphCanvas";
import { resetViews, saveView } from "../layout/viewState";
import { runWrite } from "../layout/writeGate";
import { Workspace } from "../layout/Workspace";
import { clearNotices } from "../oplog/Notice";
import type { Workbench } from "../refs/actions";
import { RefMenu } from "../refs/RefMenu";
import { TabBar } from "../tabs/TabBar";
import { Palette } from "./Palette";
import { loadPreviews, previewText, resetPreviewsForTests } from "./previews";
import { chooseFastForward, resetFastForwardForTests } from "../settings/fastForward";
import { fuzzyMatch, rankItems } from "./match";
import { installPaletteShortcut, isPaletteShortcut } from "./shortcut";
import { closePalette, openPalette } from "./store";
import { loadDialogs } from "../layout/lazyDialog";

const FETCH = "git -c protocol.ext.allow=never -c protocol.fd.allow=never fetch --all --prune --progress";
const oid = (c: string) => c.repeat(40);

const settle = async () => {
  for (let i = 0; i < 4; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
};

let refsNow: Refs_Serialize;
const REFS: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [
    { name: "feat", oid: oid("b"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
    { name: "main", oid: oid("a"), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", ahead: 0, behind: 0, is_head: true, worktree: null },
  ],
  remotes: [{ name: "origin/main", oid: oid("a") }],
  tags: [{ name: "v1", oid: oid("f") }],
  stashes: [{ index: 0, message: "WIP on main: tidy", oid: oid("c") }],
  remote_names: ["origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
};
const STATUS: Status = {
  staged: [{ path: "src/s.ts", old_path: null, kind: "Modified" }],
  unstaged: [{ path: "src/a.ts", old_path: null, kind: "Modified" }],
  conflicted: [],
  in_progress: null,
};

const bench: Workbench = {
  repoId: 1,
  refs: () => refsNow,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn(),
};

let graphHandle: GraphHandle;

function workspace(over: Partial<WorkspaceContext> = {}): WorkspaceContext {
  return {
    bench,
    name: "alpha",
    status: () => STATUS,
    selected: () => null,
    graph: () => graphHandle,
    showFileDiff: vi.fn(),
    focusCommitBox: vi.fn(),
    toggleAmend: vi.fn(),
    focusCommitSearch: vi.fn(),
    backToWorkingChanges: vi.fn(),
    cancelRunning: vi.fn(),
    ...over,
  };
}

function makeApp(over: Partial<AppContext> = {}): AppContext {
  return {
    tabs: [
      { id: 1, name: "alpha", path: "/r/alpha", head: { Branch: "main" } },
      { id: 2, name: "beta", path: "/r/beta", head: { Branch: "main" } },
    ],
    activeId: 1,
    recent: ["/r/gamma"],
    openRepo: vi.fn(),
    initRepo: vi.fn(),
    cloneRepo: vi.fn(),
    openSettings: vi.fn(),
    activateTab: vi.fn(),
    closeTab: vi.fn(),
    openRecent: vi.fn(),
    ...over,
  };
}

/** What the app mounts around the palette, with stand-in contexts. */
function Harness({ app, ws }: { app: AppContext; ws: WorkspaceContext | null }) {
  useProvideApp(app);
  useProvideWorkspace(ws);
  useEffect(() => installPaletteShortcut(), []);
  return (
    <>
      <TabBar
        tabs={app.tabs}
        activeId={app.activeId}
        onActivate={app.activateTab}
        onClose={app.closeTab}
        onOpen={app.openRepo}
        onInit={app.initRepo}
        onClone={app.cloneRepo}
        onSettings={app.openSettings}
        onPalette={openPalette}
      />
      <div tabIndex={0} aria-label="Commit graph" />
      <textarea aria-label="Commit message" />
      <ConfirmDialog />
      <Palette />
    </>
  );
}

const combobox = () => screen.getByRole("combobox");
const options = () => screen.queryAllByRole("option");
const labelOf = (o: HTMLElement) => o.firstElementChild!.textContent;
const labels = () => options().map(labelOf);
const optionNamed = (label: string) => options().find((o) => labelOf(o) === label);
const pressK = (el: Element = document.body) => fireEvent.keyDown(el, { key: "k", metaKey: true });
const type = (text: string) => fireEvent.change(combobox(), { target: { value: text } });
const key = (k: string) => fireEvent.keyDown(combobox(), { key: k });
const live = () => document.querySelector("[aria-live=polite]")!.textContent;
/** Moves the active row down to `row`; fails rather than looping when it is not reached. */
function moveTo(row: HTMLElement) {
  for (let i = 0; i < 60 && combobox().getAttribute("aria-activedescendant") !== row.id; i++) key("ArrowDown");
  expect(combobox().getAttribute("aria-activedescendant")).toBe(row.id);
}

let release: (() => void) | null = null;

// The palette and the conflict editor are each their own chunk (`lazyDialog`), loaded in the
// app after the first frame: in before any test, so a first open shows them at once.
beforeAll(() => loadDialogs());

beforeEach(() => {
  resetBindings();
  resetConfirmsForTests();
  clearNotices();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  commands.previewTemplates.mockResolvedValue([
    { key: "Merge", template: "git merge --no-ff --no-edit --end-of-options <branch>" },
    { key: "MergeFastForward", template: "git merge --ff --no-edit --end-of-options <branch>" },
    { key: "Fetch", template: FETCH },
  ]);
  loadPreviews(() => {});
  refsNow = REFS;
  graphHandle = { reveal: vi.fn(), showRow: vi.fn(), focus: vi.fn(), setScope: vi.fn() };
});

afterEach(async () => {
  vi.useRealTimers();
  resetFastForwardForTests();
  closePalette();
  cleanup();
  release?.();
  release = null;
  await settle();
  resetViews();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

test("Cmd+K opens the palette with focus in its input; the tab-bar button opens it too", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  expect(document.activeElement).toBe(combobox());
  expect(screen.getByRole("dialog", { name: "Command palette" })).toBeTruthy();
  fireEvent.keyDown(combobox(), { key: "Escape" });
  expect(screen.queryByRole("combobox")).toBeNull();

  const button = screen.getByRole("button", { name: "Command palette" });
  expect(button.textContent).toBe("⌘K");
  expect(button.getAttribute("aria-keyshortcuts")).toBe("Meta+K");
  expect(button.getAttribute("title")).toBe("Command palette (⌘K)");
  fireEvent.click(button);
  expect(document.activeElement).toBe(combobox());
});

test("Cmd+K does nothing while a dialog or confirmation is open", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  let answer: boolean | null = null;
  act(() => {
    confirm({ title: "Drop it?", body: "Gone for good.", action: "Drop", danger: true }).then((yes) => (answer = yes));
  });
  expect(screen.getByRole("alertdialog")).toBeTruthy();
  pressK();
  pressK(screen.getByRole("alertdialog"));
  expect(screen.queryByRole("combobox")).toBeNull();
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
  await settle();
  expect(answer).toBe(false);
});

test("Cmd+K opens from a text field and is not passed to the terminal", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  const message = screen.getByRole("textbox", { name: "Commit message" });
  message.focus();
  const event = pressK(message);
  expect(event).toBe(false); // default prevented: no character, no browser action
  expect(document.activeElement).toBe(combobox());
  expect(isPaletteShortcut({ key: "K", metaKey: true })).toBe(true);
  expect(isPaletteShortcut({ key: "k", ctrlKey: true })).toBe(false);
  expect(isPaletteShortcut({ key: "k", metaKey: true, altKey: true })).toBe(false);
  expect(isPaletteShortcut({ key: "k", metaKey: true, ctrlKey: true })).toBe(false);
});

test("opening and typing make no request to the core", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  const counts = () => Object.fromEntries(Object.entries(commands).map(([n, m]) => [n, m.mock.calls.length]));
  const before = counts();
  pressK();
  type("f");
  type("fe");
  await settle();
  expect(counts()).toEqual(before);
});

test("sections come in order, headed, at most 8 rows each and 50 in all", async () => {
  refsNow = {
    ...REFS,
    locals: Array.from({ length: 30 }, (_, i) => ({ name: `b${i}`, oid: oid("b"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: i === 0, worktree: null })),
  };
  const files: Status = {
    ...STATUS,
    staged: [],
    unstaged: Array.from({ length: 30 }, (_, i) => ({ path: `f${i}.txt`, old_path: null, kind: "Modified" as const })),
  };
  const tabs = Array.from({ length: 20 }, (_, i) => ({ id: i + 1, name: `t${i}`, path: `/r/t${i}`, head: { Branch: "main" } }));
  render(<Harness app={makeApp({ tabs })} ws={workspace({ status: () => files })} />);
  await settle();
  pressK();
  const groups = screen.getAllByRole("group");
  expect(groups.map((g) => g.getAttribute("aria-labelledby") && document.getElementById(g.getAttribute("aria-labelledby")!)!.textContent)).toEqual([
    "Actions",
    "Branches and tags",
    "Changed files",
    "Repositories",
  ]);
  for (const g of groups) expect(within(g).getAllByRole("option").length).toBeLessThanOrEqual(8);
  expect(options().length).toBeLessThanOrEqual(50);
  expect(within(groups[1]).getAllByRole("option").map(labelOf)[0]).toBe("b0");
});

test("empty query starts with the fixed actions", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  expect(labels().slice(0, 6)).toEqual(["Fetch", "Pull", "Push", "Commit…", "New branch…", "Stash changes…"]);
});

test("Add a remote… opens the add-remote dialog", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("add a remote");
  const row = optionNamed("Add a remote…")!;
  expect(row.getAttribute("aria-disabled")).toBe("false");
  fireEvent.click(row);
  await settle();
  expect(bench.openDialog).toHaveBeenLastCalledWith({ kind: "AddRemote" });
});

test("Priority branches… is in the palette and opens the dialog", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("priority branches");
  const row = optionNamed("Priority branches…")!;
  expect(row).toBeTruthy();
  expect(row.getAttribute("aria-disabled")).toBe("false");
  const entry = paletteActions(makeApp(), workspace()).find((a) => a.id === "branch.priority")!;
  expect(entry).toMatchObject({ kind: "run", label: "Priority branches…", disabled: null, preview: null });
  // After New worktree…, before the reference pickers.
  const ids = paletteActions(makeApp(), workspace()).map((a) => a.id);
  expect(ids.indexOf("branch.priority")).toBe(ids.indexOf("worktree.add") + 1);
  fireEvent.click(row);
  await settle();
  expect(bench.openDialog).toHaveBeenLastCalledWith({ kind: "PriorityBranches" });
});

test("Add a remote… is not disabled while a write runs: the dialog says so itself", async () => {
  let release: (() => void) | null = null;
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  act(() => {
    runWrite(1, "Pushing alpha", () => new Promise<void>((r) => (release = r)));
  });
  type("add a remote");
  const row = optionNamed("Add a remote…")!;
  expect(row.getAttribute("aria-disabled")).toBe("false");
  fireEvent.click(row);
  await settle();
  expect(bench.openDialog).toHaveBeenLastCalledWith({ kind: "AddRemote" });
  await act(async () => release!());
});

test("Set the active remote… lists the remotes; the active one says why it is disabled; another runs the menu's entry", async () => {
  refsNow = { ...REFS, remote_names: ["fork", "origin"], active_remote: "origin" };
  commands.remoteSetActive.mockResolvedValue(null);
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("set the active");
  const row = optionNamed("Set the active remote…")!;
  expect(row.getAttribute("aria-disabled")).toBe("false");
  moveTo(row);
  key("Enter");
  expect(live()).toBe("Set the active remote: choose a remote");
  expect(labels()).toEqual(["fork", "origin"]);
  const origin = optionNamed("origin")!;
  expect(origin.getAttribute("aria-disabled")).toBe("true");
  expect(origin.getAttribute("title")).toBe("origin is the active remote");
  moveTo(origin);
  key("Enter");
  await settle();
  expect(commands.remoteSetActive).not.toHaveBeenCalled();
  key("Home");
  moveTo(optionNamed("fork")!);
  key("Enter");
  await settle();
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(commands.remoteSetActive).toHaveBeenCalledExactlyOnceWith(1, "fork", expect.any(String));
});

test("remotes are rows of Set the active remote… only: not of the references, nor of another picker", async () => {
  refsNow = { ...REFS, remote_names: ["fork", "origin"], active_remote: "origin" };
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("fork");
  expect(labels()).not.toContain("fork");
  type("new branch from");
  key("Enter");
  expect(labels()).not.toContain("fork");
  expect(labels()).not.toContain("origin");
});

// Changed on purpose (remotes design): Fetch fetches every remote, so it is the palette's
// own entry for it; "Fetch all remotes" is gone.
test("Fetch runs fetch_all; with no remote it and Set the active remote… say to add one", async () => {
  commands.fetchAll.mockResolvedValue(null);
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("fetch");
  expect(optionNamed("Fetch all remotes")).toBeUndefined();
  fireEvent.click(optionNamed("Fetch")!);
  await settle();
  expect(commands.fetchAll).toHaveBeenCalledExactlyOnceWith(1, expect.any(String));
  cleanup();
  refsNow = { ...REFS, remotes: [], remote_names: [], active_remote: null };
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("remote");
  const row = optionNamed("Set the active remote…")!;
  expect(row.getAttribute("aria-disabled")).toBe("true");
  expect(row.getAttribute("title")).toBe("Add a remote first: the plus beside REMOTE");
  type("fetch");
  expect(optionNamed("Fetch")!.getAttribute("aria-disabled")).toBe("true");
  expect(optionNamed("Fetch")!.getAttribute("title")).toBe("Add a remote first: the plus beside REMOTE");
});

test("typing filters and marks the matched characters", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("reb");
  const actions = within(screen.getAllByRole("group")[0]).getAllByRole("option");
  expect(labelOf(actions[0])).toBe("Rebase main onto…");
  const marks = [...actions[0].querySelectorAll("mark")];
  expect(marks.map((m) => m.textContent).join("")).toBe("Reb");
  expect(marks[0].className).toBe("bg-transparent font-semibold text-accent");
});

test("action rows show the core's template", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  const fetch = optionNamed("Fetch")!;
  const mono = fetch.querySelector(".font-mono")!;
  expect(mono.textContent).toBe("git -c … fetch --all --prune --progress");
  expect(mono.getAttribute("title")).toBe(FETCH);
  type("settings");
  expect(optionNamed("Settings")!.querySelector(".font-mono")).toBeNull();
});

test("action rows follow the write gate while open", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  expect(optionNamed("Fetch")!.getAttribute("aria-disabled")).toBe("false");
  act(() => {
    runWrite(1, "Pushing alpha", () => new Promise<void>((r) => (release = r)));
  });
  const fetch = optionNamed("Fetch")!;
  expect(fetch.getAttribute("aria-disabled")).toBe("true");
  expect(fetch.getAttribute("title")).toBe("Wait for “Pushing alpha” to finish");
  expect(fetch.className).toContain("text-fg-muted");
  expect(combobox().getAttribute("aria-activedescendant")).toBe(fetch.id);
  key("Enter");
  await settle();
  expect(commands.fetchAll).not.toHaveBeenCalled();
  expect(screen.getByRole("combobox")).toBeTruthy();
  await act(async () => {
    release!();
    release = null;
  });
  await settle();
  expect(optionNamed("Fetch")!.getAttribute("aria-disabled")).toBe("false");
});

test("a picker opens step two and runs the menu's item", async () => {
  commands.merge.mockResolvedValue("Done");
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("merge into");
  expect(labels()[0]).toBe("Merge into main…");
  key("Enter");
  expect(live()).toBe("Merge into main: choose a branch");
  expect((combobox() as HTMLInputElement).value).toBe("");
  expect(labels()).toEqual(["feat", "origin/main", "v1"]);
  expect(optionNamed("feat")!.querySelector(".font-mono")!.textContent).toBe("git merge --no-ff --no-edit --end-of-options <branch>");
  key("Backspace");
  expect(labels()[0]).toBe("Merge into main…");
  key("Enter");
  expect(labels()).toEqual(["feat", "origin/main", "v1"]);
  // Step two follows the write gate too.
  act(() => {
    runWrite(1, "Pushing alpha", () => new Promise<void>((r) => (release = r)));
  });
  expect(optionNamed("feat")!.getAttribute("aria-disabled")).toBe("true");
  key("Enter");
  expect(commands.merge).not.toHaveBeenCalled();
  await act(async () => {
    release!();
    release = null;
  });
  await settle();
  expect(optionNamed("feat")!.getAttribute("aria-disabled")).toBe("false");
  key("Enter");
  await settle();
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(commands.merge).toHaveBeenCalledWith(1, "refs/heads/feat", expect.any(String));
});

test("a merge's preview shows the flag of the fast-forward setting", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  const mergePreview = () => {
    pressK();
    type("merge into");
    const own = optionNamed("Merge into main…")!.querySelector(".font-mono")?.textContent ?? null;
    key("Enter");
    const step = optionNamed("feat")!.querySelector(".font-mono")!.textContent;
    closePalette();
    return [own, step];
  };
  const NO_FF = "git merge --no-ff --no-edit --end-of-options <branch>";
  const FF = "git merge --ff --no-edit --end-of-options <branch>";
  expect(mergePreview()).toEqual([NO_FF, NO_FF]);
  chooseFastForward(true, () => {});
  await settle();
  expect(commands.settingsSetMergeFastForward).toHaveBeenCalledWith(true);
  expect(mergePreview()).toEqual([FF, FF]);
  // The merge itself carries no mode: the core reads its own setting.
  expect(commands.merge).not.toHaveBeenCalled();
  chooseFastForward(false, () => {});
  await settle();
  expect(mergePreview()).toEqual([NO_FF, NO_FF]);
});

test("Esc in step two goes back to step one; Esc in step one closes", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("merge into");
  key("Enter");
  expect(labels()).toEqual(["feat", "origin/main", "v1"]);
  key("Escape");
  expect(labels()[0]).toBe("Merge into main…");
  key("Escape");
  expect(screen.queryByRole("combobox")).toBeNull();
});

test("Tab on a reference row lists the same items as its context menu", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  const fromMenu = (target: Parameters<typeof RefMenu>[0]["target"]) => {
    const menu = render(<RefMenu bench={bench} target={target} x={0} y={0} onClose={() => {}} />);
    const shown = screen.getAllByRole("menuitem").map((m) => m.textContent);
    menu.unmount();
    return shown;
  };
  const cases: [string, string, Parameters<typeof RefMenu>[0]["target"]][] = [
    ["feat", "feat", { kind: "Local", name: "feat", oid: oid("b"), isHead: false }],
    ["origin/main", "origin/main", { kind: "Remote", name: "origin/main", oid: oid("a") }],
    ["v1", "v1", { kind: "Tag", name: "v1", oid: oid("f") }],
    ["tidy", "Stash 0: WIP on main: tidy", { kind: "Stash", index: 0, oid: oid("c"), message: "WIP on main: tidy" }],
  ];
  for (const [query, row, target] of cases) {
    const expected = fromMenu(target);
    pressK();
    type(query);
    const refRow = within(screen.getAllByRole("group").find((g) => g.textContent!.startsWith("Branches and tags"))!).getAllByRole("option")[0];
    expect(labelOf(refRow)).toBe(row);
    // Move to that row, then Tab.
    moveTo(refRow);
    const tab = fireEvent.keyDown(combobox(), { key: "Tab" });
    expect(tab).toBe(false);
    expect(live()).toBe(`${row}: choose an action`);
    expect(labels()).toEqual(expected);
    key("Escape");
    key("Escape");
  }
});

test("a right-click on a reference row opens its actions, as Tab does; on any other row or a heading, nothing", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("feat");
  const refRow = optionNamed("feat")!;
  const shown = fireEvent.contextMenu(refRow, { button: 2, clientX: 40, clientY: 50 });
  expect(shown).toBe(false);
  expect(live()).toBe("feat: choose an action");
  const fromTab = labels();
  key("Escape");
  moveTo(optionNamed("feat")!);
  fireEvent.keyDown(combobox(), { key: "Tab" });
  expect(labels()).toEqual(fromTab);
  // In the actions step a right-click runs and opens nothing.
  const first = screen.getAllByRole("option")[0];
  fireEvent.contextMenu(first, { button: 2 });
  expect(labels()).toEqual(fromTab);
  key("Escape");
  key("Escape");
  pressK();
  type("merge into");
  const before = labels();
  fireEvent.contextMenu(screen.getAllByRole("option")[0], { button: 2 });
  fireEvent.contextMenu(screen.getAllByRole("group")[0].firstElementChild!, { button: 2 });
  expect(labels()).toEqual(before);
  expect(screen.getByRole("combobox")).toBeTruthy();
});

test("Enter on a reference row: switch, reveal, or its actions", async () => {
  commands.branchSwitch.mockResolvedValue(null);
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  const enterOn = (query: string, label: string) => {
    pressK();
    type(query);
    const row = optionNamed(label)!;
    moveTo(row);
    key("Enter");
  };
  enterOn("feat", "feat");
  await settle();
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(commands.branchSwitch).toHaveBeenCalledWith(1, "feat", expect.any(String));

  enterOn("v1", "v1");
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(graphHandle.reveal).toHaveBeenCalledWith(oid("f"));

  enterOn("main", "main");
  expect(live()).toBe("main: choose an action");
  expect(labels()).toEqual(["Pull main", "Push main", "Set upstream…", "Remove upstream", "Create pull request…", "New branch from main…", "Rename main…", "Make main a priority branch", "Priority branches…"]);
  key("Escape");
  key("Escape");

  enterOn("tidy", "Stash 0: WIP on main: tidy");
  expect(labels()).toEqual(["Apply stash 0", "Pop stash 0", "Drop stash 0…"]);
});

test("commit actions need a selected commit", async () => {
  const { rerender } = render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("cherry");
  expect(labels().some((l) => l!.startsWith("Cherry-pick"))).toBe(false);
  closePalette();
  const selected = () => ({ oid: oid("a"), summary: "Start", isMerge: false });
  rerender(<Harness app={makeApp()} ws={workspace({ selected })} />);
  await settle();
  pressK();
  type("cherry");
  expect(labels()).toContain("Cherry-pick aaaaaaa");
});

test("file, repository and commit rows do what clicking them does", async () => {
  const ws = workspace();
  const app = makeApp();
  commands.graphSearch.mockResolvedValue({ generation: 0, complete: true, truncated: false, searched: 10, rows: [3] });
  commands.graphRows.mockResolvedValue({
    generation: 0,
    rows: [{ oid: oid("d"), lane: 0, color: 0, edges: [], is_merge: false, summary: "Fix the alpha bug", author: "a", time: 0, refs: [] }],
  });
  render(<Harness app={app} ws={ws} />);
  await settle();

  pressK();
  type("src/a");
  fireEvent.click(optionNamed("src/a.ts")!);
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(ws.showFileDiff).toHaveBeenCalledWith("Unstaged", "src/a.ts");

  pressK();
  type("beta");
  fireEvent.click(optionNamed("beta")!);
  expect(app.activateTab).toHaveBeenCalledWith(2);

  pressK();
  type("gamma");
  fireEvent.click(optionNamed("/r/gamma")!);
  expect(app.openRecent).toHaveBeenCalledWith(0);

  pressK();
  type("alpha bug");
  await act(async () => new Promise((r) => setTimeout(r, 200)));
  await settle();
  expect(commands.graphSearch).toHaveBeenCalledWith(1, "alpha bug");
  expect(commands.graphRows).toHaveBeenCalledWith(1, 3, 4);
  fireEvent.click(optionNamed("Fix the alpha bug")!);
  expect(graphHandle.reveal).toHaveBeenCalledWith(oid("d"));
});

test("commit search waits for the pause, needs three characters, and drops stale answers", async () => {
  vi.useFakeTimers();
  const answers: { query: string; resolve: (m: unknown) => void }[] = [];
  commands.graphSearch.mockImplementation((_id: number, query: string) => new Promise((resolve) => answers.push({ query, resolve })));
  commands.graphRows.mockImplementation((_id: number, start: number) =>
    Promise.resolve({
      generation: 4,
      rows: [{ oid: oid("e"), lane: 0, color: 0, edges: [], is_merge: false, summary: `commit ${start}`, author: "a", time: 0, refs: [] }],
    }),
  );
  render(<Harness app={makeApp()} ws={workspace()} />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  pressK();
  type("ab");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(200);
  });
  expect(commands.graphSearch).not.toHaveBeenCalled();
  type("abc");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(149);
  });
  expect(commands.graphSearch).not.toHaveBeenCalled();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(1);
  });
  expect(commands.graphSearch).toHaveBeenCalledTimes(1);
  type("abcd");
  await act(async () => {
    answers[0].resolve({ generation: 4, complete: true, truncated: false, searched: 50, rows: [1] });
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.queryByText("commit 1")).toBeNull();
  expect(screen.queryByText("Commits")).toBeNull();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  expect(commands.graphSearch).toHaveBeenCalledTimes(2);
  expect(answers[1].query).toBe("abcd");
  // An answer from a graph older than one already seen is dropped.
  await act(async () => {
    await emit("graphProgress", { id: 1, generation: 5, known: 10, complete: true, truncated: false });
  });
  await act(async () => {
    answers[1].resolve({ generation: 4, complete: true, truncated: false, searched: 50, rows: [2] });
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.queryByText("commit 2")).toBeNull();
  // A truncated answer says so in the heading; summaries of another generation are dropped.
  type("abcde");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  commands.graphRows.mockImplementation((_id: number, start: number) =>
    Promise.resolve({
      generation: start === 7 ? 6 : 5,
      rows: [{ oid: oid(String(start)), lane: 0, color: 0, edges: [], is_merge: false, summary: `commit ${start}`, author: "a", time: 0, refs: [] }],
    }),
  );
  await act(async () => {
    answers[2].resolve({ generation: 5, complete: true, truncated: true, searched: 1000, rows: [3, 7] });
    await vi.advanceTimersByTimeAsync(0);
  });
  const commits = screen.getAllByRole("group").at(-1)!;
  expect(document.getElementById(commits.getAttribute("aria-labelledby")!)!.textContent).toBe("Commits in the newest 1,000 commits");
  expect(within(commits).getAllByRole("option").map(labelOf)).toEqual(["commit 3"]);
  // Capped by the core, `searched` is where the search stopped: the heading names no count.
  type("abcdef");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  await act(async () => {
    answers[3].resolve({ generation: 5, complete: true, truncated: true, capped: true, searched: 10412, rows: [3] });
    await vi.advanceTimersByTimeAsync(0);
  });
  const capped = screen.getAllByRole("group").at(-1)!;
  expect(document.getElementById(capped.getAttribute("aria-labelledby")!)!.textContent).toBe("Commits");
});

/** Row `i` of a graph as the core's `graph_rows` answers it: every row from `start` to `end`. */
const rowsFrom = (generation: number) => (_id: number, start: number, end: number) =>
  Promise.resolve({
    generation,
    rows: Array.from({ length: end - start }, (_, k) => ({
      oid: oid(String(start + k)),
      lane: 0,
      color: 0,
      edges: [],
      is_merge: false,
      summary: `commit ${start + k}`,
      author: "a",
      time: 0,
      refs: [],
    })),
  });

test("the Commits section reads its matches' rows in a few asks, the same rows in the same order (UI-5)", async () => {
  vi.useFakeTimers();
  const answers: { query: string; resolve: (m: unknown) => void }[] = [];
  commands.graphSearch.mockImplementation((_id: number, query: string) => new Promise((resolve) => answers.push({ query, resolve })));
  commands.graphRows.mockImplementation(rowsFrom(4));
  render(<Harness app={makeApp()} ws={workspace()} />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  pressK();
  const search = async (query: string, rows: number[]) => {
    commands.graphRows.mockClear();
    type(query);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(150);
    });
    await act(async () => {
      answers.at(-1)!.resolve({ generation: 4, complete: true, truncated: false, searched: 10_000, rows });
      await vi.advanceTimersByTimeAsync(0);
    });
    const commits = screen.getAllByRole("group").at(-1)!;
    return within(commits).getAllByRole("option").map(labelOf);
  };
  // Eight matches close together: one ask. Only the first eight of more are read.
  expect(await search("abc", [3, 4, 10, 12, 40, 41, 42, 60, 61, 70])).toEqual([3, 4, 10, 12, 40, 41, 42, 60].map((i) => `commit ${i}`));
  expect(commands.graphRows).toHaveBeenCalledTimes(1);
  // Three clusters far apart: one ask each, none of more than 64 rows.
  expect(await search("abcd", [1, 2, 3, 500, 501, 9000, 9001, 9002])).toEqual([1, 2, 3, 500, 501, 9000, 9001, 9002].map((i) => `commit ${i}`));
  expect(commands.graphRows).toHaveBeenCalledTimes(3);
  expect(commands.graphRows.mock.calls.every(([, start, end]) => end - start <= 64)).toBe(true);
  // A match past the graph's end (no row answered) is left out, as before.
  commands.graphRows.mockImplementation((id: number, start: number, end: number) => rowsFrom(4)(id, start, Math.min(end, 9001)));
  expect(await search("abcde", [5, 9000, 9001])).toEqual(["commit 5", "commit 9000"]);
  // The rows of an ask answered from another graph are dropped; the others stay.
  commands.graphRows.mockImplementation((id: number, start: number, end: number) => rowsFrom(start >= 500 ? 5 : 4)(id, start, end));
  expect(await search("abcdef", [1, 2, 500, 3])).toEqual(["commit 1", "commit 2", "commit 3"]);
  expect(commands.graphRows.mock.calls.map(([, start, end]) => [start, end])).toEqual([
    [1, 4],
    [500, 501],
  ]);
});

test("the Commits section is searched again when the graph completes or is replaced, with no key (B110)", async () => {
  vi.useFakeTimers();
  const answers: { query: string; resolve: (m: unknown) => void }[] = [];
  commands.graphSearch.mockImplementation((_id: number, query: string) => new Promise((resolve) => answers.push({ query, resolve })));
  let generation = 4;
  commands.graphRows.mockImplementation((id: number, start: number, end: number) => rowsFrom(generation)(id, start, end));
  render(<Harness app={makeApp()} ws={workspace()} />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  pressK();
  type("abc");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  await act(async () => {
    answers[0].resolve({ generation: 4, complete: false, truncated: false, searched: 10, rows: [1] });
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText("commit 1")).toBeTruthy();
  // The walk completes: the rows it added are searched too.
  await act(async () => {
    await emit("graphProgress", { id: 1, generation: 4, known: 50, complete: true, truncated: false });
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  expect(answers).toHaveLength(2);
  expect(answers[1].query).toBe("abc");
  await act(async () => {
    answers[1].resolve({ generation: 4, complete: true, truncated: false, searched: 50, rows: [1, 40] });
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText("commit 40")).toBeTruthy();
  // A completed answer is not asked again on a later report of the same graph.
  await act(async () => {
    await emit("graphProgress", { id: 1, generation: 4, known: 50, complete: true, truncated: false });
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  expect(answers).toHaveLength(2);
  // The graph is replaced: searched again in the new one.
  generation = 5;
  await act(async () => {
    await emit("graphProgress", { id: 1, generation: 5, known: 10, complete: true, truncated: false });
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  expect(answers).toHaveLength(3);
  await act(async () => {
    answers[2].resolve({ generation: 5, complete: true, truncated: false, searched: 10, rows: [3] });
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(screen.getByText("commit 3")).toBeTruthy();
  expect(screen.queryByText("commit 40")).toBeNull();
});

test("a walk that completes while the search is on its way is searched again once its incomplete answer lands (B110)", async () => {
  vi.useFakeTimers();
  const answers: { query: string; resolve: (m: unknown) => void }[] = [];
  commands.graphSearch.mockImplementation((_id: number, query: string) => new Promise((resolve) => answers.push({ query, resolve })));
  commands.graphRows.mockImplementation((_id: number, start: number) =>
    Promise.resolve({
      generation: 4,
      rows: [{ oid: oid("e"), lane: 0, color: 0, edges: [], is_merge: false, summary: `commit ${start}`, author: "a", time: 0, refs: [] }],
    }),
  );
  render(<Harness app={makeApp()} ws={workspace()} />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(10);
  });
  pressK();
  await act(async () => {
    await emit("graphProgress", { id: 1, generation: 4, known: 10, complete: false, truncated: false });
  });
  type("abc");
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  expect(answers).toHaveLength(1);
  // The walk completes before the answer, given while it still ran, lands.
  await act(async () => {
    await emit("graphProgress", { id: 1, generation: 4, known: 50, complete: true, truncated: false });
  });
  await act(async () => {
    answers[0].resolve({ generation: 4, complete: false, truncated: false, searched: 10, rows: [1] });
    await vi.advanceTimersByTimeAsync(0);
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(150);
  });
  expect(answers).toHaveLength(2);
  expect(answers[1].query).toBe("abc");
});

test("the commit heading names the scope when it is not All, and where a cut history stopped in every scope", async () => {
  commands.graphRows.mockResolvedValue({
    generation: 0,
    rows: [{ oid: oid("d"), lane: 0, color: 0, edges: [], is_merge: false, summary: "Fix the alpha bug", author: "a", time: 0, refs: [] }],
  });
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  // In a narrow scope N is the limit the graph was built with, not the rows searched.
  const headingFor = async (scope: string, truncated: boolean) => {
    const limit = scope === "All" ? 1000 : 5000;
    commands.graphSearch.mockResolvedValue({ generation: 0, complete: true, truncated, searched: 1000, limit, rows: [3], scope });
    pressK();
    type(`alpha bug ${scope} ${truncated}`);
    await act(async () => new Promise((r) => setTimeout(r, 200)));
    await settle();
    const commits = screen.getAllByRole("group").at(-1)!;
    const heading = document.getElementById(commits.getAttribute("aria-labelledby")!)!.textContent;
    closePalette();
    await settle();
    return heading;
  };
  expect(await headingFor("CurrentBranch", false)).toBe("Commits in this branch");
  expect(await headingFor("CurrentBranch", true)).toBe("Commits in the newest 5,000 commits of this branch");
  expect(await headingFor("Mine", false)).toBe("Your commits");
  expect(await headingFor("Mine", true)).toBe("Your commits among the newest 5,000");
  expect(await headingFor("All", false)).toBe("Commits");
  expect(await headingFor("All", true)).toBe("Commits in the newest 1,000 commits");
});

test("a confirmed action closes the palette first; cancelling returns focus to where it was", async () => {
  const selected = () => ({ oid: oid("d"), summary: "Fix it", isMerge: false });
  render(<Harness app={makeApp()} ws={workspace({ selected })} />);
  await settle();
  const graph = screen.getByLabelText("Commit graph");
  graph.focus();
  pressK(graph);
  type("drop a stash");
  expect(labels()[0]).toBe("Drop a stash…");
  key("Enter");
  await settle();
  key("Enter");
  await settle();
  expect(screen.queryByRole("combobox")).toBeNull();
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("WIP on main: tidy");
  fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
  await settle();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(document.activeElement).toBe(graph);
  expect(commands.stashDrop).not.toHaveBeenCalled();
});

test("Esc returns focus to where it was before the palette", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  const message = screen.getByRole("textbox", { name: "Commit message" });
  message.focus();
  pressK(message);
  key("Escape");
  expect(document.activeElement).toBe(message);
});

test("Skip and Abort from the palette with no conflict banner ask nothing and run nothing", async () => {
  const stopped: Status = { ...STATUS, in_progress: "Rebase" };
  render(<Harness app={makeApp()} ws={workspace({ status: () => stopped })} />);
  await settle();
  for (const label of ["Abort the rebase…", "Skip this commit of the rebase…"]) {
    pressK();
    type(label.slice(0, 10));
    const row = optionNamed(label)!;
    moveTo(row);
    key("Enter");
    await settle();
    expect(screen.queryByRole("combobox")).toBeNull();
    expect(screen.queryByRole("alertdialog")).toBeNull();
  }
  passArming();
  await settle();
  expect(commands.opAbort).not.toHaveBeenCalled();
  expect(commands.opSkip).not.toHaveBeenCalled();
});

test("combobox semantics and a polite count", async () => {
  refsNow = { ...REFS, stashes: [] };
  render(<Harness app={makeApp({ tabs: [], activeId: null, recent: [] })} ws={workspace({ status: () => null })} />);
  await settle();
  pressK();
  const input = combobox();
  expect(input.getAttribute("aria-expanded")).toBe("true");
  expect(input.getAttribute("aria-autocomplete")).toBe("list");
  const list = screen.getByRole("listbox");
  expect(input.getAttribute("aria-controls")).toBe(list.id);
  const all = options();
  expect(all.length).toBe(12);
  expect(input.getAttribute("aria-activedescendant")).toBe(all[0].id);
  expect(all[0].getAttribute("aria-selected")).toBe("true");
  key("ArrowDown");
  expect(input.getAttribute("aria-activedescendant")).toBe(all[1].id);
  expect(options()[1].getAttribute("aria-selected")).toBe("true");
  expect(options()[0].getAttribute("aria-selected")).toBe("false");
  key("End");
  expect(input.getAttribute("aria-activedescendant")).toBe(all[11].id);
  key("ArrowDown");
  expect(input.getAttribute("aria-activedescendant")).toBe(all[11].id);
  key("Home");
  expect(input.getAttribute("aria-activedescendant")).toBe(all[0].id);
  key("ArrowUp");
  expect(input.getAttribute("aria-activedescendant")).toBe(all[0].id);
  for (const g of screen.getAllByRole("group")) expect(document.getElementById(g.getAttribute("aria-labelledby")!)).toBeTruthy();
  await act(async () => new Promise((r) => setTimeout(r, 450)));
  expect(live()).toBe("12 results");
  type("zzzzqqq");
  await act(async () => new Promise((r) => setTimeout(r, 450)));
  expect(live()).toBe("No results");
  type("v1");
  await act(async () => new Promise((r) => setTimeout(r, 450)));
  expect(live()).toBe("1 result");
});

test("with no repository open: open, new, clone, recent repositories and settings", async () => {
  render(<Harness app={makeApp({ tabs: [], activeId: null, recent: ["/r/one", "/r/two"] })} ws={null} />);
  await settle();
  pressK();
  const groups = screen.getAllByRole("group");
  expect(within(groups[0]).getAllByRole("option").map(labelOf)).toEqual([
    "Open a repository…",
    "New repository…",
    "Clone a repository…",
    "Settings",
    "Show notifications",
  ]);
  expect(groups[1].textContent!.startsWith("Repositories")).toBe(true);
  expect(within(groups[1]).getAllByRole("option").map(labelOf)).toEqual(["/r/one", "/r/two"]);
  expect(groups.length).toBe(2);
});

test("the palette closes when the active workspace changes", async () => {
  const app = makeApp();
  const { rerender } = render(<Harness app={app} ws={workspace()} />);
  await settle();
  pressK();
  expect(combobox()).toBeTruthy();
  // The app re-rendering (a new app context) leaves it open.
  rerender(<Harness app={{ ...app }} ws={workspaceContext()} />);
  await settle();
  expect(screen.getByRole("combobox")).toBeTruthy();
  rerender(<Harness app={app} ws={workspace({ name: "beta" })} />);
  await settle();
  expect(screen.queryByRole("combobox")).toBeNull();
});

test("a palette opened while the tab's workspace is checking stays open when its context arrives (B61)", async () => {
  const app = makeApp();
  const { rerender } = render(<Harness app={app} ws={null} />);
  await settle();
  pressK();
  expect(combobox()).toBeTruthy();
  rerender(<Harness app={app} ws={workspace()} />);
  await settle();
  expect(screen.getByRole("combobox")).toBeTruthy();
  // The rows are the workspace's now.
  type("feat");
  expect(labels()).toContain("feat");
  // Another tab's workspace arriving closes it.
  closePalette();
  rerender(<Harness app={app} ws={null} />);
  await settle();
  pressK();
  const beta = makeApp({ activeId: 2 });
  rerender(<Harness app={beta} ws={workspace({ bench: { ...bench, repoId: 2 }, name: "beta" })} />);
  await settle();
  expect(screen.queryByRole("combobox")).toBeNull();
});

test("rows follow references read while the palette is open: a branch deleted elsewhere is no longer offered (B60)", async () => {
  const stills: ((r: Refs_Serialize) => boolean)[] = [];
  const watching: Workbench = {
    ...bench,
    watch: (still) => {
      stills.push(still);
      return { signal: new AbortController().signal, stop: () => stills.splice(stills.indexOf(still), 1) };
    },
  };
  render(<Harness app={makeApp()} ws={workspace({ bench: watching })} />);
  await settle();
  pressK();
  type("feat");
  expect(labels()).toContain("feat");
  // Deleted in a terminal: the next references read no longer has it.
  act(() => {
    refsNow = { ...REFS, locals: REFS.locals.filter((b) => b.name !== "feat") };
    for (const still of [...stills]) still(refsNow);
  });
  expect(labels()).not.toContain("feat");
  closePalette();
  await settle();
  expect(stills).toHaveLength(0);
});

test("rows follow status reads while the palette is open, and opening it starts no read (B60)", async () => {
  const { currentStatus, subscribeStatus } = await import("../changes/statusStore");
  commands.status.mockResolvedValue(STATUS);
  // The working changes follow the status, as in the app.
  const stop = subscribeStatus(1, { status: () => {} });
  try {
    render(<Harness app={makeApp()} ws={workspace({ status: () => currentStatus(1) })} />);
    await settle();
    const reads = commands.status.mock.calls.length;
    pressK();
    type("a.ts");
    await settle();
    // Opening and typing read nothing: the palette follows what the working changes read.
    expect(commands.status.mock.calls.length).toBe(reads);
    expect(labels()).toContain("src/a.ts");
    // Committed in a terminal: the next status read no longer lists it.
    commands.status.mockResolvedValue({ ...STATUS, unstaged: [] });
    await emit("repoChanged", { id: 1, scopes: ["Worktree"] });
    await settle();
    expect(labels()).not.toContain("src/a.ts");
  } finally {
    closePalette();
    stop();
  }
});

test("repository text in rows is shown with its marks", async () => {
  refsNow = { ...REFS, locals: [...REFS.locals, { name: "evil\u202Eabc", oid: oid("9"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null }] };
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("evil");
  const row = options().find((o) => o.textContent!.startsWith("evil"))!;
  expect(row.textContent).toContain("[U+202E]");
  expect(row.textContent).not.toContain("\u202E");
});

test("StrictMode: one palette, one shortcut, and the shortcut goes with the app", async () => {
  const { unmount } = render(
    <StrictMode>
      <Harness app={makeApp()} ws={workspace()} />
    </StrictMode>,
  );
  await settle();
  pressK();
  expect(screen.getAllByRole("combobox").length).toBe(1);
  expect(document.activeElement).toBe(combobox());
  type("fetch");
  key("Enter");
  await settle();
  expect(commands.fetchAll).toHaveBeenCalledTimes(1);
  pressK();
  expect(screen.getAllByRole("combobox").length).toBe(1);
  key("Escape");
  unmount();
  pressK();
  expect(screen.queryByRole("combobox")).toBeNull();
});

test("previews are asked for once, however often they are loaded (StrictMode runs the startup effect twice)", async () => {
  resetPreviewsForTests();
  commands.previewTemplates.mockClear();
  expect(previewText("Fetch")).toBeNull();
  loadPreviews(() => {});
  loadPreviews(() => {});
  await settle();
  loadPreviews(() => {});
  expect(commands.previewTemplates).toHaveBeenCalledTimes(1);
  expect(previewText("Fetch")).toBe(FETCH);
  expect(previewText(null)).toBeNull();
});

test("a failed previews read is reported and asked again when the palette next opens", async () => {
  resetPreviewsForTests();
  commands.previewTemplates.mockRejectedValueOnce({ kind: "Internal", message: "no", detail: null });
  const report = vi.fn();
  loadPreviews(report);
  await settle();
  expect(report).toHaveBeenCalledWith({ kind: "Internal", message: "no", detail: null });
  expect(previewText("Fetch")).toBeNull();
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  await settle();
  expect(previewText("Fetch")).toBe(FETCH);
  expect(optionNamed("Fetch")!.querySelector(".font-mono")!.textContent).toBe("git -c … fetch --all --prune --progress");
});

// Workspace wiring the palette reaches.

const CHANGES: Status = { staged: [], unstaged: [{ path: "w.txt", old_path: null, kind: "Modified" }], conflicted: [], in_progress: null };

/** A repository with one commit on main, so Amend stays on once ticked. */
function withHistory() {
  commands.refsList.mockResolvedValue({
    head: { Branch: "main" },
    locals: [{ name: "main", oid: oid("a"), upstream: null, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true, worktree: null }],
    remotes: [],
    tags: [],
    stashes: [],
    remote_names: [],
    active_remote: null,
    worktrees: [],
  });
  commands.commitDetails.mockImplementation((_id: number, id: string) =>
    Promise.resolve({ oid: id, message: "last", author: { name: "a", email: "a@x" }, committer: { name: "a", email: "a@x" }, time: 0, parents: [], files: [] }),
  );
}

function WithWorkspace({ show = true }: { show?: boolean }) {
  useEffect(() => installPaletteShortcut(), []);
  return (
    <>
      {show && <Workspace repoId={1} name="alpha" onError={() => {}} />}
      <Palette />
    </>
  );
}

test("Back to working changes is offered whenever a commit is selected, as the pane's button shows it", async () => {
  commands.commitDetails.mockImplementation((_id: number, id: string) =>
    Promise.resolve({ oid: id, message: "old", author: { name: "a", email: "a@x" }, committer: { name: "a", email: "a@x" }, time: 0, parents: [], files: [] }),
  );
  // Selected, and in the graph at row 5,000, but outside the rows loaded: the graph has
  // not found its row.
  commands.graphLen.mockResolvedValue({ generation: 0, known: 10_000, complete: true, truncated: false });
  commands.graphIndexOf.mockResolvedValue({ generation: 0, index: 5_000, past_limit: false });
  saveView(1, { selectedOid: oid("9") });
  render(<WithWorkspace />);
  await settle();
  expect(screen.getByRole("button", { name: "← Working changes" })).toBeTruthy();
  expect(workspaceContext()!.selected()).toBeNull();
  expect(paletteActions(appContext(), workspaceContext()).map((a) => a.label)).toContain("Back to working changes");
  pressK();
  type("back to");
  expect(labels()[0]).toBe("Back to working changes");
  key("Enter");
  await settle();
  expect(screen.queryByRole("button", { name: "← Working changes" })).toBeNull();
  expect(screen.getByRole("complementary", { name: "Working changes" })).toBeTruthy();
  pressK();
  type("back to");
  expect(labels()).not.toContain("Back to working changes");
});

test("two quick Amend requests held for the commit box are one, not two that cancel out", async () => {
  withHistory();
  commands.status.mockRejectedValue({ kind: "Io", message: "cannot read", detail: null });
  render(<WithWorkspace />);
  await settle();
  expect(screen.getByText("Could not read the working changes.")).toBeTruthy();
  for (let i = 0; i < 2; i++) {
    pressK();
    type("amend");
    expect(labels()[0]).toBe("Amend last commit…");
    key("Enter");
  }
  commands.status.mockResolvedValue(CHANGES);
  await emit("repoChanged", { id: 1, scopes: ["Worktree"] });
  await settle();
  expect((screen.getByRole("checkbox", { name: "Amend last commit" }) as HTMLInputElement).checked).toBe(true);
});

test("a held request is dropped when its workspace goes", async () => {
  withHistory();
  commands.status.mockRejectedValue({ kind: "Io", message: "cannot read", detail: null });
  const { rerender } = render(<WithWorkspace />);
  await settle();
  workspaceContext()!.toggleAmend();
  // The tab is switched away: the workspace withdraws its context.
  rerender(<WithWorkspace show={false} />);
  await settle();
  expect(workspaceContext()).toBeNull();
  commands.status.mockResolvedValue(CHANGES);
  rerender(<WithWorkspace />);
  await settle();
  expect((screen.getByRole("checkbox", { name: "Amend last commit" }) as HTMLInputElement).checked).toBe(false);
});

test("a held request is dropped when its repository is gone", async () => {
  commands.status.mockRejectedValue({ kind: "Io", message: "cannot read", detail: null });
  render(<WithWorkspace />);
  await settle();
  workspaceContext()!.toggleAmend();
  await emit("repoGone", { id: 1 });
  await settle();
  expect(workspaceContext()).toBeNull();
  const taken = vi.fn();
  onChangesRequest(1, ["showFile", "amend", "focusMessage"], taken)();
  expect(taken).not.toHaveBeenCalled();
});

// Input method composition, and step two's title.

test("keys of an input method's composition are left to it: no row runs, the active row stays, the palette stays open", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  const first = options()[0];
  expect(labelOf(first)).toBe("Fetch");
  for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
    for (const k of ["Enter", "ArrowDown", "End", "Home", "Tab", "Escape"]) {
      fireEvent.keyDown(combobox(), { key: k, ...composing });
      expect(screen.getByRole("combobox")).toBeTruthy();
      expect(combobox().getAttribute("aria-activedescendant")).toBe(first.id);
    }
  }
  await settle();
  expect(commands.fetchAll).not.toHaveBeenCalled();
  // In step two, Backspace in the empty input during a composition stays there too.
  type("merge into");
  key("Enter");
  expect(labels()).toEqual(["feat", "origin/main", "v1"]);
  fireEvent.keyDown(combobox(), { key: "Backspace", isComposing: true });
  fireEvent.keyDown(combobox(), { key: "Backspace", keyCode: 229 });
  expect(labels()).toEqual(["feat", "origin/main", "v1"]);
  key("Escape");
  key("Escape");
  // Once the composition is over, Enter runs the active row as before.
  pressK();
  key("Enter");
  await settle();
  expect(commands.fetchAll).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("combobox")).toBeNull();
});

test("Cmd+K during an input method's composition does not open the palette", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  const message = screen.getByRole("textbox", { name: "Commit message" });
  fireEvent.keyDown(message, { key: "k", metaKey: true, isComposing: true });
  fireEvent.keyDown(message, { key: "k", metaKey: true, keyCode: 229 });
  expect(screen.queryByRole("combobox")).toBeNull();
});

test("step two's title shows repository text with its marks: heading, accessible name and live region", async () => {
  const evil = "evil\u202Eabc";
  refsNow = {
    ...REFS,
    head: { Branch: evil },
    locals: [
      { name: "feat", oid: oid("b"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: false, worktree: null },
      { name: evil, oid: oid("a"), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true, worktree: null },
    ],
  };
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("merge into");
  key("Enter");
  const title = "Merge into evil[U+202E]abc: choose a branch";
  const dialog = screen.getByRole("dialog", { name: "Command palette" });
  expect(dialog.querySelector("p")!.textContent).toBe(title);
  expect(combobox().getAttribute("aria-label")).toBe(title);
  expect(live()).toBe(title);
  const heading = document.getElementById(screen.getAllByRole("group")[0].getAttribute("aria-labelledby")!)!;
  expect(heading.textContent).toBe(title);
  expect(dialog.textContent).not.toContain("\u202E");
});

// More of the palette, among them its rows, keys, disabled rows and templates.

test("references with no commit get no row and are no picker's target, as in the sidebar", async () => {
  refsNow = {
    ...REFS,
    remotes: [...REFS.remotes, { name: "origin/unreadable", oid: null }],
    tags: [...REFS.tags, { name: "junio-gpg-pub", oid: null }],
  };
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("junio");
  expect(labels()).not.toContain("junio-gpg-pub");
  type("unreadable");
  expect(labels()).not.toContain("origin/unreadable");
  type("check out a tag");
  key("Enter");
  expect(labels()).toEqual(["v1"]);
  key("Escape");
  type("merge into");
  key("Enter");
  expect(labels()).toEqual(["feat", "origin/main", "v1"]);
});

test("a long label truncates inside its row, whose title is the whole text; the list never scrolls sideways", async () => {
  const long = `src/main/java/com/example/${"deeply/nested/".repeat(8)}TheFileThatMatters.java`;
  render(<Harness app={makeApp()} ws={workspace({ status: () => ({ ...STATUS, unstaged: [{ path: long, old_path: null, kind: "Modified" }] }) })} />);
  await settle();
  pressK();
  type("thefilethatmatters");
  const row = optionNamed(long)!;
  const label = row.firstElementChild!;
  expect(label.className.split(" ")).toEqual(expect.arrayContaining(["min-w-0", "truncate"]));
  expect(label.className.split(" ")).not.toContain("shrink-0");
  expect(label.getAttribute("title")).toBe(long);
  const right = row.lastElementChild!;
  expect(right.textContent).toBe("unstaged");
  expect(right.className.split(" ")).toEqual(expect.arrayContaining(["shrink-0", "max-w-[55%]", "truncate"]));
  expect(row.className.split(" ")).toContain("flex");
  expect(screen.getByRole("listbox").className.split(" ")).toEqual(expect.arrayContaining(["overflow-y-auto", "overflow-x-hidden"]));
});

test("a held Enter (key repeat) never runs a row, in step one or step two", async () => {
  commands.merge.mockResolvedValue("Done");
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  fireEvent.keyDown(combobox(), { key: "Enter", repeat: true });
  await settle();
  expect(commands.fetchAll).not.toHaveBeenCalled();
  type("merge into");
  key("Enter");
  expect(labels()).toEqual(["feat", "origin/main", "v1"]);
  const repeated = fireEvent.keyDown(combobox(), { key: "Enter", repeat: true });
  expect(repeated).toBe(false);
  await settle();
  expect(commands.merge).not.toHaveBeenCalled();
  expect(screen.getByRole("combobox")).toBeTruthy();
});

test("Cmd+K again closes the palette, from either step, and focus returns to where it was", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  const message = screen.getByRole("textbox", { name: "Commit message" });
  message.focus();
  pressK(message);
  expect(document.activeElement).toBe(combobox());
  const again = pressK(combobox());
  expect(again).toBe(false);
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(document.activeElement).toBe(message);
  pressK(message);
  type("merge into");
  key("Enter");
  expect(labels()).toEqual(["feat", "origin/main", "v1"]);
  pressK(combobox());
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(document.activeElement).toBe(message);
});

test("a held Cmd+K (key repeat) neither opens nor closes the palette", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  fireEvent.keyDown(document.body, { key: "k", metaKey: true, repeat: true });
  expect(screen.queryByRole("combobox")).toBeNull();
  pressK();
  fireEvent.keyDown(combobox(), { key: "k", metaKey: true, repeat: true });
  expect(screen.getByRole("combobox")).toBeTruthy();
});

test("Cmd+K during an input method's composition leaves the open palette open", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  fireEvent.keyDown(combobox(), { key: "k", metaKey: true, isComposing: true });
  fireEvent.keyDown(combobox(), { key: "k", metaKey: true, keyCode: 229 });
  expect(screen.getByRole("combobox")).toBeTruthy();
});

test("the active disabled row shows why at the right, and Enter on it says why", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  act(() => {
    runWrite(1, "Pushing alpha", () => new Promise<void>((r) => (release = r)));
  });
  const reason = "Wait for “Pushing alpha” to finish";
  const fetch = optionNamed("Fetch")!;
  expect(fetch.getAttribute("aria-selected")).toBe("true");
  expect(fetch.lastElementChild!.textContent).toBe(reason);
  expect(fetch.querySelector(".font-mono")).toBeNull();
  key("Enter");
  expect(live()).toBe(reason);
  // Not active: the command again.
  key("ArrowDown");
  expect(optionNamed("Fetch")!.querySelector(".font-mono")!.textContent).toBe("git -c … fetch --all --prune --progress");
});

test("Enter twice on the same disabled row says why twice: the live region changes each time (B205)", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  act(() => {
    runWrite(1, "Pushing alpha", () => new Promise<void>((r) => (release = r)));
  });
  const region = document.querySelector("[aria-live=polite]")!;
  key("Enter");
  expect(live()).toBe("Wait for “Pushing alpha” to finish");
  const seen: MutationRecord[] = [];
  const watcher = new MutationObserver((records) => seen.push(...records));
  watcher.observe(region, { childList: true, characterData: true, subtree: true });
  key("Enter");
  await act(async () => {});
  watcher.disconnect();
  // The text was taken out and put back.
  expect(seen.some((r) => r.removedNodes.length > 0 || r.type === "characterData")).toBe(true);
  expect(live()).toBe("Wait for “Pushing alpha” to finish");
});

test("the ranking is not run again for arrow keys, the pointer or the count announcement", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("e");
  const ranks = () => vi.mocked(rankItems).mock.calls.length;
  const after = ranks();
  expect(after).toBeGreaterThan(0);
  key("ArrowDown");
  key("ArrowDown");
  key("End");
  fireEvent.mouseMove(options()[1]);
  fireEvent.mouseMove(options()[2]);
  await act(async () => new Promise((r) => setTimeout(r, 450)));
  expect(live()).toMatch(/results?$/);
  expect(ranks()).toBe(after);
  type("ef");
  expect(ranks()).toBeGreaterThan(after);
});

test("commit rows carry no match marks", async () => {
  commands.graphSearch.mockResolvedValue({ generation: 0, complete: true, truncated: false, searched: 10, rows: [3] });
  commands.graphRows.mockResolvedValue({
    generation: 0,
    rows: [{ oid: oid("d"), lane: 0, color: 0, edges: [], is_merge: false, summary: "Fix the alpha bug", author: "alf", time: 0, refs: [] }],
  });
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  vi.mocked(fuzzyMatch).mockClear();
  type("alf");
  await act(async () => new Promise((r) => setTimeout(r, 200)));
  await settle();
  const row = optionNamed("Fix the alpha bug")!;
  expect(row.querySelectorAll("mark").length).toBe(0);
  expect(vi.mocked(fuzzyMatch).mock.calls.some(([, text]) => text === "Fix the alpha bug")).toBe(false);
});

test("opening the palette asks for the templates when none are held; rows show them on arrival without a key", async () => {
  resetPreviewsForTests();
  commands.previewTemplates.mockClear();
  let answer: (list: { key: string; template: string }[]) => void = () => {};
  commands.previewTemplates.mockReturnValueOnce(new Promise((r) => (answer = r)));
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  expect(commands.previewTemplates).toHaveBeenCalledTimes(1);
  expect(optionNamed("Fetch")!.querySelector(".font-mono")).toBeNull();
  await act(async () => answer([{ key: "Fetch", template: FETCH }]));
  expect(optionNamed("Fetch")!.querySelector(".font-mono")!.textContent).toBe("git -c … fetch --all --prune --progress");
  closePalette();
  pressK();
  expect(commands.previewTemplates).toHaveBeenCalledTimes(1);
});

test("the palette's Amend last commit… turns Amend on and never off", async () => {
  withHistory();
  commands.status.mockResolvedValue(CHANGES);
  render(<WithWorkspace />);
  await settle();
  const box = () => screen.getByRole("checkbox", { name: "Amend last commit" }) as HTMLInputElement;
  fireEvent.click(box());
  await settle();
  expect(box().checked).toBe(true);
  pressK();
  type("amend");
  expect(labels()[0]).toBe("Amend last commit…");
  key("Enter");
  await settle();
  expect(box().checked).toBe(true);
  // The checkbox itself still turns it off.
  fireEvent.click(box());
  expect(box().checked).toBe(false);
  pressK();
  type("amend");
  key("Enter");
  await settle();
  expect(box().checked).toBe(true);
});

/** Every section as shown: its heading, then each row's label, whether it is disabled, and its right side. */
function shownRows(): string[][] {
  return screen.queryAllByRole("group").map((g) => [
    document.getElementById(g.getAttribute("aria-labelledby")!)!.textContent!,
    ...within(g)
      .queryAllByRole("option")
      .map((o) => `${labelOf(o)} | ${o.getAttribute("aria-disabled")} | ${o.children[1]?.textContent ?? ""}`),
  ]);
}

/** The rows the palette shows for each query, pinned so that keeping its sections between renders changes none: label | disabled | right side. */
const ROWS_SHOWN: Record<string, string[][]> = {
  "": [
    [
      "Actions",
      "Fetch | false | git -c … fetch --all --prune --progress",
      "Pull | false | git -c … fetch --all --prune --progress",
      "Push | false | ",
      "Commit… | false | ",
      "New branch… | false | ",
      "Stash changes… | false | ",
      "Amend last commit… | false | ",
      "Stage all | false | ",
    ],
    [
      "Branches and tags",
      "feat | false | ",
      "main | false | ",
      "origin/main | false | ",
      "v1 | false | ",
      "Stash 0: WIP on main: tidy | false | ",
    ],
    [
      "Changed files",
      "src/s.ts | false | staged",
      "src/a.ts | false | unstaged",
    ],
    [
      "Repositories",
      "alpha | false | ",
      "beta | false | ",
      "/r/gamma | false | ",
    ],
  ],
  "e": [
    [
      "Actions",
      "Fetch | false | git -c … fetch --all --prune --progress",
      "New branch… | false | ",
      "Stash changes… | false | ",
      "Amend last commit… | false | ",
      "Stage all | false | ",
      "Unstage all | false | ",
      "Add a remote… | false | ",
      "Set upstream… | false | ",
    ],
    [
      "Branches and tags",
      "feat | false | ",
    ],
    [
      "Repositories",
      "beta | false | ",
    ],
  ],
  "merge": [
    [
      "Actions",
      "Merge into main… | false | ",
    ],
  ],
  "fe": [
    [
      "Actions",
      "Fetch | false | git -c … fetch --all --prune --progress",
      "Rebase interactively from here… | false | ",
      "Git flow: set up… | false | ",
    ],
    [
      "Branches and tags",
      "feat | false | ",
    ],
  ],
  "main": [
    [
      "Actions",
      "Merge into main… | false | ",
      "Rebase main onto… | false | ",
      "Rebase main interactively onto… | false | ",
      "Reset main to… | false | ",
      "Rebase main interactively from… | false | ",
      "Reset main here… | false | ",
      "Reset main here: soft | false | ",
      "Reset main here: mixed | false | ",
    ],
    [
      "Branches and tags",
      "main | false | ",
      "origin/main | false | ",
      "Stash 0: WIP on main: tidy | false | ",
    ],
  ],
  "push": [
    [
      "Actions",
      "Push | false | ",
      "Push a branch… | false | ",
      "Push a tag… | false | ",
      "Publish to GitHub… | false | ",
    ],
  ],
  "src": [
    [
      "Actions",
      "Search commits | false | ",
      "Push a branch… | false | ",
      "Rebase interactively from here… | false | ",
      "Graph: show current branch | true | ",
      "Rebase main interactively onto… | false | ",
      "Rebase main interactively from… | false | ",
    ],
    [
      "Changed files",
      "src/s.ts | false | staged",
      "src/a.ts | false | unstaged",
    ],
  ],
  "zzzz": [],
  "step:merge into": [
    [
      "Merge into main: choose a branch",
      "feat | false | ",
      "origin/main | false | ",
      "v1 | false | ",
    ],
  ],
  "step:merge into/f": [
    [
      "Merge into main: choose a branch",
      "feat | false | ",
    ],
  ],
  "menu:feat": [
    [
      "feat: choose an action",
      "Switch to feat | false | ",
      "Merge feat into main | false | ",
      "Rebase main onto feat | false | ",
      "Rebase interactively onto feat… | false | ",
      "Reset main to feat… | false | ",
      "Pull feat | true | ",
      "Push feat… | false | ",
      "Set upstream… | false | ",
      "New branch from feat… | false | ",
      "Open feat in a new worktree… | false | ",
      "Rename feat… | false | ",
      "Delete feat | false | ",
      "Make feat a priority branch | false | ",
      "Priority branches… | false | ",
    ],
  ],
};

test("the palette shows the same rows in the same order for each query, in step one, a picker's step two and a reference's menu (UI-4)", async () => {
  render(<Harness app={makeApp()} ws={workspace({ selected: () => ({ oid: oid("a"), summary: "Start", isMerge: false }) })} />);
  await settle();
  pressK();
  const out: Record<string, string[][]> = {};
  for (const q of ["", "e", "merge", "fe", "main", "push", "src", "zzzz"]) {
    type(q);
    out[q] = shownRows();
  }
  type("merge into");
  key("Enter");
  out["step:merge into"] = shownRows();
  type("f");
  out["step:merge into/f"] = shownRows();
  type("");
  key("Backspace");
  type("feat");
  fireEvent.keyDown(combobox(), { key: "Tab" });
  out["menu:feat"] = shownRows();
  expect(out).toEqual(ROWS_SHOWN);
});

test("moving the active row works out no row again: no action list or reference's menu is read per arrow key or pointer move (UI-4)", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  const reads = () => vi.mocked(refMenuEntries).mock.calls.length + vi.mocked(paletteActions).mock.calls.length;
  const clear = () => {
    vi.mocked(refMenuEntries).mockClear();
    vi.mocked(paletteActions).mockClear();
  };
  // Step one: the actions, and a menu for each reference row.
  type("e");
  clear();
  key("ArrowDown");
  key("ArrowDown");
  fireEvent.mouseMove(options()[3]);
  expect(reads()).toBe(0);
  // A picker's step two: the actions, twice.
  type("merge into");
  key("Enter");
  expect(labels()).toEqual(["feat", "origin/main", "v1"]);
  clear();
  key("ArrowDown");
  key("ArrowDown");
  key("Home");
  fireEvent.mouseMove(options()[2]);
  expect(reads()).toBe(0);
  // A reference's menu in step two: its entries.
  type("");
  key("Backspace");
  type("feat");
  fireEvent.keyDown(combobox(), { key: "Tab" });
  expect(labels()[0]).toBe("Switch to feat");
  clear();
  key("ArrowDown");
  key("ArrowDown");
  key("End");
  fireEvent.mouseMove(options()[1]);
  expect(reads()).toBe(0);
  // Typing still works the rows out again.
  type("p");
  expect(reads()).toBeGreaterThan(0);
});

test("a reference row says the write gate's reason in the words of the action rows", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("feat");
  expect(optionNamed("feat")!.getAttribute("aria-disabled")).toBe("false");
  act(() => {
    runWrite(1, "Pushing alpha", () => new Promise<void>((r) => (release = r)));
  });
  expect(optionNamed("feat")!.getAttribute("aria-disabled")).toBe("true");
  expect(optionNamed("feat")!.getAttribute("title")).toBe("Wait for “Pushing alpha” to finish");
  await act(async () => {
    release!();
    release = null;
  });
  await settle();
  expect(optionNamed("feat")!.getAttribute("aria-disabled")).toBe("false");
});

test("a write that starts while the palette is open disables its rows at once, with no key pressed (UI-4)", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  type("fetch");
  expect(optionNamed("Fetch")!.getAttribute("aria-disabled")).toBe("false");
  act(() => {
    runWrite(1, "Pushing alpha", () => new Promise<void>((r) => (release = r)));
  });
  expect(optionNamed("Fetch")!.getAttribute("aria-disabled")).toBe("true");
  await act(async () => {
    release!();
    release = null;
  });
  await settle();
  expect(optionNamed("Fetch")!.getAttribute("aria-disabled")).toBe("false");
});

test("on Windows and Linux the palette key is Ctrl+K (Shift or not); ⌘K does nothing", () => {
  for (const other of ["windows", "linux"] as const) {
    setOsForTests(other);
    expect(isPaletteShortcut({ key: "k", ctrlKey: true })).toBe(true);
    expect(isPaletteShortcut({ key: "K", ctrlKey: true, shiftKey: true })).toBe(true);
    expect(isPaletteShortcut({ key: "k", metaKey: true })).toBe(false);
    expect(isPaletteShortcut({ key: "k", ctrlKey: true, altKey: true })).toBe(false);
    expect(isPaletteShortcut({ key: "k", ctrlKey: true, metaKey: true })).toBe(false);
  }
});

test("on Windows Ctrl+K opens the palette from a text field, ⌘K does not, and the tab bar names Ctrl+K", async () => {
  setOsForTests("windows");
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  pressK();
  expect(screen.queryByRole("combobox")).toBeNull();
  const message = screen.getByRole("textbox", { name: "Commit message" });
  message.focus();
  expect(fireEvent.keyDown(message, { key: "k", ctrlKey: true })).toBe(false);
  expect(document.activeElement).toBe(combobox());
  // Ctrl+K in the open palette closes it, as ⌘K does on macOS.
  fireEvent.keyDown(combobox(), { key: "k", ctrlKey: true });
  expect(screen.queryByRole("combobox")).toBeNull();

  const button = screen.getByRole("button", { name: "Command palette" });
  expect(button.textContent).toBe("Ctrl+K");
  expect(button.getAttribute("aria-keyshortcuts")).toBe("Control+K");
  expect(button.getAttribute("title")).toBe("Command palette (Ctrl+K)");
});

test("on macOS Ctrl+K opens nothing", async () => {
  render(<Harness app={makeApp()} ws={workspace()} />);
  await settle();
  expect(fireEvent.keyDown(document.body, { key: "k", ctrlKey: true })).toBe(true);
  expect(screen.queryByRole("combobox")).toBeNull();
});

test("the palette's reference rows expand a priority list with a pattern once, not per row or keystroke", async () => {
  commands.priorityBranches.mockResolvedValue(["f*", "nothing/*"]);
  await act(async () => loadPriority(1));
  try {
    render(<Harness app={makeApp()} ws={workspace()} />);
    await settle();
    pressK();
    vi.mocked(refMenuEntries).mockClear();
    const before = expansionsMade();
    for (const text of ["f", "fe", "fea", "e", "a", "merge into"]) type(text);
    key("Enter");
    for (const text of ["f", "fe", "o"]) type(text);
    // Many menus were built, over one references read: one expansion at most.
    expect(vi.mocked(refMenuEntries).mock.calls.length).toBeGreaterThan(5);
    expect(expansionsMade() - before).toBeLessThanOrEqual(1);
  } finally {
    forgetPriority(1);
  }
});
