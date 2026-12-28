// The app as a whole with the core mocked: the startup check and its failures, tabs (opening,
// switching, closing, and what a closed tab's stores forget), the session's notices, the
// question before closing a tab that would lose something, and the references read once per
// change for the workspace, the header and the status bar.
import { headOidFromRefs } from "./test/headOid";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import { resetViews } from "./features/layout/viewState";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("./test/steps")).stepsStandIns(),
  // The workspace reads the priority branches: none.
  priorityBranches: vi.fn(() => Promise.resolve([] as string[])),
  promptCurrent: vi.fn(() => Promise.resolve([])),
  shellEnvFallback: vi.fn(() => Promise.resolve(null)),
  promptHelperMissing: vi.fn(() => Promise.resolve(null)),
  // No new version of GitPerseus.
  updateCheck: vi.fn(() => Promise.resolve(null)),
  appVersion: vi.fn(),
  startupCheck: vi.fn(),
  sessionRestore: vi.fn(),
  repoOpenDialog: vi.fn(),
  repoOpenRecent: vi.fn(),
  repoInitDialog: vi.fn(),
  repoClose: vi.fn(),
  tabActivate: vi.fn(),
  refsList: vi.fn(),
  // HEAD's id, as the references above say it (`useWorkingRow` asks for it when the tree goes clean).
  headOid: vi.fn(),
  graphLen: vi.fn(),
  graphRows: vi.fn(),
  graphIndexOf: vi.fn(),
  repoGone: vi.fn(),
  measureMark: vi.fn(),
  measureConfig: vi.fn(),
  status: vi.fn(),
  fileRead: vi.fn(),
  mergeToolName: vi.fn(() => Promise.resolve(null)),
  // The conflict banner reads the files resolved automatically: none.
  conflictAutoResolved: vi.fn(() => Promise.resolve([])),
  // A finish's first step.
  branchSwitch: vi.fn(),
  // The chips after the branch's name: one open pull request.
  prRefresh: vi.fn(() => Promise.resolve({ account: "Ready", branch: "main", remote: "origin", open: [{ number: 12, draft: false, base: null }] })),
}));
const changed = vi.hoisted(() => ({ listeners: [] as ((e: { payload: unknown }) => void)[] }));
vi.mock("./ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    // The status bar listens for the receipt of the last Git command.
    opLogAdded: { listen: () => Promise.resolve(() => {}) },
    promptRequested: { listen: () => Promise.resolve(() => {}) },
    promptWithdrawn: { listen: () => Promise.resolve(() => {}) },
    githubSignInNeeded: { listen: () => Promise.resolve(() => {}) },
    githubSignInBlocked: { listen: () => Promise.resolve(() => {}) },
    githubSignInPushBlocked: { listen: () => Promise.resolve(() => {}) },
    graphProgress: { listen: () => Promise.resolve(() => {}) },
    repoChanged: {
      listen: (cb: (e: { payload: unknown }) => void) => {
        changed.listeners.push(cb);
        return Promise.resolve(() => (changed.listeners = changed.listeners.filter((l) => l !== cb)));
      },
    },
    repoGone: { listen: () => Promise.resolve(() => {}) },
  },
}));

const terminal = vi.hoisted(() => ({ running: new Set<number>(), closed: [] as number[] }));
vi.mock("./features/terminal/sessions", async (importOriginal) => {
  const real = await importOriginal<typeof import("./features/terminal/sessions")>();
  return {
    ...real,
    terminalRunning: (id: number) => terminal.running.has(id),
    closeTerminal: (id: number) => void terminal.closed.push(id),
  };
});

import App from "./App";
import { clearNotices, notifyError, notifyInfo } from "./features/oplog/Notice";
import { CommitBox } from "./features/changes/CommitBox";
import { clearDrafts, getDraft, setDraft } from "./features/conflicts/drafts";
import { runFinish } from "./features/flow/finish";
import { runWrite } from "./features/layout/writeGate";
import type { Workbench } from "./features/refs/actions";
import { priorityOf } from "./features/priority/priority";
import { foldsOf, toggleFold } from "./features/refs/folds";
import { heldPulls } from "./features/pulls/store";
import { passArming } from "./test/clock";
import { loadDialogs } from "./features/layout/lazyDialog";

afterEach(() => {
  resetViews();
  cleanup();
  vi.useRealTimers();
});

commands.headOid.mockImplementation(headOidFromRefs(commands.refsList));

// The palette and the conflict editor are each their own chunk (`lazyDialog`), loaded in the
// app after the first frame: in before any test, so a first open shows them at once.
beforeAll(() => loadDialogs());

beforeEach(() => {
  vi.clearAllMocks();
  changed.listeners = [];
  clearNotices();
  clearDrafts();
  terminal.running.clear();
  terminal.closed = [];
  commands.appVersion.mockResolvedValue("9.8.7");
  commands.startupCheck.mockResolvedValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [] });
  commands.refsList.mockResolvedValue({ head: { Unborn: "main" }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  commands.graphLen.mockResolvedValue({ generation: 0, known: 0, complete: true });
  commands.graphRows.mockResolvedValue({ generation: 0, rows: [] });
  commands.graphIndexOf.mockResolvedValue({ generation: 0, index: null });
  commands.repoGone.mockResolvedValue(false);
  commands.measureMark.mockResolvedValue(undefined);
  commands.measureConfig.mockResolvedValue({ active: false, scroll: false, stage: false });
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: [], in_progress: null });
  // jsdom has no canvas; the graph skips drawing without a context.
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});

test("App renders the app name and version from app_version()", async () => {
  render(<App />);
  expect(await screen.findByText("9.8.7")).toBeTruthy();
  expect(screen.getByText("GitPerseus")).toBeTruthy();
});

test("the window's right-click guard is on: no browser menu on the app's name, a Control-click on the Open button runs nothing", async () => {
  render(<App />);
  const name = await screen.findByText("GitPerseus");
  expect(fireEvent.contextMenu(name)).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: "Open…" }), { ctrlKey: true });
  expect(commands.repoOpenDialog).not.toHaveBeenCalled();
});

test("no notification mounts anything in the app's column: nothing between the tab bar and the workspace moves", async () => {
  const { container } = render(<App />);
  await screen.findByText("9.8.7");
  const root = container.firstElementChild!;
  const column = () => [...root.children].map((c) => c.tagName);
  const before = column();
  expect(root.querySelector("nav")!.nextElementSibling!.tagName).toBe("MAIN");
  act(() => notifyError({ kind: "Io", message: "disk full", detail: "ENOSPC" }));
  act(() => notifyInfo("Undone: Stage a"));
  expect(screen.getByRole("alert").textContent).toContain("disk full");
  expect(screen.getByRole("status").textContent).toContain("Undone: Stage a");
  expect(column()).toEqual(before);
  expect(root.querySelector("nav")!.nextElementSibling!.tagName).toBe("MAIN");
  // The cards are outside the app's column.
  expect(root.contains(screen.getByRole("alert"))).toBe(false);
  // The inbox too.
  fireEvent.click(screen.getByRole("button", { name: /^Notifications/ }));
  const inbox = screen.getByRole("dialog", { name: "Notifications" });
  expect(root.contains(inbox)).toBe(false);
  expect(column()).toEqual(before);
});

test("a failed startup check fills the window and names Git 2.35", async () => {
  commands.startupCheck.mockRejectedValue({ kind: "GitTooOld", message: "found 2.30.1.", detail: null });
  render(<App />);
  expect(await screen.findByText(/Git 2\.35 or newer/)).toBeTruthy();
  expect(screen.getByText("found 2.30.1.")).toBeTruthy();
  expect(screen.queryByRole("tablist")).toBeNull();
  expect(commands.sessionRestore).not.toHaveBeenCalled();
});

test("a failing command is shown, not swallowed", async () => {
  commands.repoOpenDialog.mockRejectedValue({
    kind: "BareRepo",
    message: "/x is a bare repository.",
    detail: null,
  });
  render(<App />);
  fireEvent.click(await screen.findByRole("button", { name: "Open…" }));
  expect((await screen.findByRole("alert")).textContent).toContain("/x is a bare repository.");
});

test("an opened repository appears as the active tab with its branch", async () => {
  commands.repoOpenDialog.mockResolvedValue({
    id: 4,
    name: "proj",
    path: "/work/proj",
    head: { Unborn: "main" },
  });
  render(<App />);
  const open = await screen.findByRole("button", { name: "Open…" });
  const proj = { id: 4, name: "proj", path: "/work/proj", head: { Unborn: "main" } };
  commands.sessionRestore.mockResolvedValue({ tabs: [proj], active: 0, recent: ["/work/proj"], dropped: [] });
  fireEvent.click(open);
  expect(await screen.findByRole("tab", { name: "proj", selected: true })).toBeTruthy();
  expect(screen.getByText("main (no commits yet)", { selector: "header p" })).toBeTruthy();
});

test("an open repository shows its references, graph and the working changes", async () => {
  const proj = { id: 4, name: "proj", path: "/work/proj", head: { Unborn: "main" } };
  commands.sessionRestore.mockResolvedValue({ tabs: [proj], active: 0, recent: [], dropped: [] });
  render(<App />);
  expect(await screen.findByRole("navigation", { name: "References" })).toBeTruthy();
  expect(screen.getByLabelText("Commit graph")).toBeTruthy();
  // The references pane's, the branch column's, the details pane's.
  expect(screen.getAllByRole("separator")).toHaveLength(3);
  expect(screen.getByRole("complementary", { name: "Working changes" })).toBeTruthy();
  expect(commands.status).toHaveBeenCalledWith(4);
  expect(commands.refsList).toHaveBeenCalledWith(4);
  expect(commands.graphLen).toHaveBeenCalledWith(4);
});

test("the header follows HEAD through the read-only references list, never by restoring the session", async () => {
  const proj = { id: 4, name: "proj", path: "/work/proj", head: { Branch: "main" } };
  commands.sessionRestore.mockResolvedValue({ tabs: [proj], active: 0, recent: [], dropped: [] });
  // The read made when the tab becomes active agrees with the session.
  commands.refsList.mockResolvedValue({ head: proj.head, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  render(<App />);
  expect(await screen.findByText("main", { selector: "header p" })).toBeTruthy();
  const restores = commands.sessionRestore.mock.calls.length;
  // Every references read from now on waits; the test answers them out of order.
  const pending: ((v: unknown) => void)[] = [];
  commands.refsList.mockImplementation(() => new Promise((r) => pending.push(r)));
  const emit = () => act(async () => changed.listeners.forEach((l) => l({ payload: { id: 4, scopes: ["Refs"] } })));
  await emit();
  const older = pending.length;
  await emit();
  const refs = (name: string) => ({ head: { Branch: name }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  await act(async () => pending.slice(older).forEach((r) => r(refs("feature"))));
  expect(screen.getByText("feature", { selector: "header p" })).toBeTruthy();
  // The older answers, arriving late, are dropped.
  await act(async () => pending.slice(0, older).forEach((r) => r(refs("stale"))));
  expect(screen.getByText("feature", { selector: "header p" })).toBeTruthy();
  expect(commands.sessionRestore.mock.calls.length).toBe(restores);
});

test("closing the active tab with the conflict editor open asks nothing more of its repository", async () => {
  const proj = { id: 4, name: "proj", path: "/work/proj", head: { Branch: "main" } };
  commands.sessionRestore.mockResolvedValue({ tabs: [proj], active: 0, recent: [], dropped: [] });
  commands.status.mockResolvedValue({ staged: [], unstaged: [], conflicted: ["a.txt"], in_progress: "Merge" });
  commands.fileRead.mockResolvedValue("x\n");
  render(<App />);
  fireEvent.click(await screen.findByTitle("Resolve a.txt"));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(commands.fileRead).toHaveBeenCalledWith(4, "a.txt");

  commands.repoClose.mockResolvedValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [] });
  const before = Object.values(commands).map((c) => c.mock.calls.length);
  fireEvent.click(screen.getByTitle("Close proj"));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  const after = Object.entries(commands).flatMap(([name, c], i) =>
    c.mock.calls.slice(before[i]).filter((args) => args[0] === 4 && name !== "repoClose").map(() => name),
  );
  expect(after).toEqual([]);
});

test("a tab that leaves the session is forgotten, also when its re-opened folder gets a new id", async () => {
  const old = { id: 4, name: "proj", path: "/work/proj", head: { Unborn: "main" } };
  commands.sessionRestore.mockResolvedValue({ tabs: [old], active: 0, recent: [], dropped: [] });
  render(<App />);
  fireEvent.change(await screen.findByRole("textbox", { name: "Commit summary" }), { target: { value: "Half written" } });
  setDraft(4, "a.txt", { base: "", text: "edited" });

  // The folder was gone and is back: opening it gives the tab a new id.
  const fresh = { ...old, id: 5 };
  commands.repoOpenDialog.mockResolvedValue(fresh);
  commands.sessionRestore.mockResolvedValue({ tabs: [fresh], active: 0, recent: [], dropped: [] });
  fireEvent.click(screen.getByRole("button", { name: "Open…" }));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(commands.status).toHaveBeenCalledWith(5);
  expect(getDraft(4, "a.txt")).toBeUndefined();
  cleanup();
  render(<CommitBox repoId={4} hasStaged busy={null} write={() => Promise.resolve(true)} />);
  expect((screen.getByRole("textbox", { name: "Commit summary" }) as HTMLInputElement).value).toBe("");
});

const proj = { id: 4, name: "proj", path: "/work/proj", head: { Branch: "main" } };
const tick = () => act(async () => new Promise((r) => setTimeout(r, 0)));

async function openProj() {
  commands.sessionRestore.mockResolvedValue({ tabs: [proj], active: 0, recent: [], dropped: [] });
  render(<App />);
  await screen.findByRole("tab", { name: "proj" });
  await tick();
  commands.repoClose.mockResolvedValue(null);
}

test("closing a tab that would lose nothing closes it at once, and its terminal only after the core closed it", async () => {
  await openProj();
  let closeRepo!: () => void;
  commands.repoClose.mockReturnValue(new Promise((r) => (closeRepo = () => r(null))));
  fireEvent.click(screen.getByTitle("Close proj"));
  await tick();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.repoClose).toHaveBeenCalledWith(4);
  expect(terminal.closed).toEqual([]);
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [] });
  await act(async () => closeRepo());
  await tick();
  expect(terminal.closed).toContain(4);
});

test("closing a tab forgets its priority branches", async () => {
  commands.priorityBranches.mockResolvedValue(["main"]);
  await openProj();
  await tick();
  expect(priorityOf(4)).toEqual(["main"]);
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [] });
  fireEvent.click(screen.getByTitle("Close proj"));
  await tick();
  await tick();
  expect(priorityOf(4)).toEqual([]);
  commands.priorityBranches.mockResolvedValue([]);
});

test("closing a tab forgets its folded folders", async () => {
  await openProj();
  await tick();
  act(() => toggleFold(4, "L:features"));
  expect(foldsOf(4).size).toBe(1);
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [] });
  fireEvent.click(screen.getByTitle("Close proj"));
  await tick();
  await tick();
  expect(foldsOf(4).size).toBe(0);
});

test("closing a tab drops its pull requests", async () => {
  commands.refsList.mockResolvedValue({
    head: { Branch: "main" },
    locals: [],
    remotes: [],
    tags: [],
    stashes: [],
    remote_names: ["origin"],
    active_remote: "origin",
    worktrees: [],
    remote_addresses: [{ name: "origin", address: "git@github.com:o/r.git", separate_push: false, holds_secret: false }],
  });
  await openProj();
  await tick();
  expect(heldPulls(4).pulls.map((p) => p.number)).toEqual([12]);
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [] });
  fireEvent.click(screen.getByTitle("Close proj"));
  await tick();
  await tick();
  expect(heldPulls(4)).toEqual({ key: null, pulls: [] });
});

test("a tab whose core close fails keeps its terminal", async () => {
  await openProj();
  commands.repoClose.mockRejectedValue({ kind: "Internal", message: "could not close", detail: null });
  fireEvent.click(screen.getByTitle("Close proj"));
  await tick();
  expect(terminal.closed).toEqual([]);
  expect(screen.getByRole("alert").textContent).toContain("could not close");
});

test("closing a tab with unsaved conflict edits, a live shell and a running write asks first and names each", async () => {
  await openProj();
  setDraft(4, "src/a.txt", { base: "", text: "edited" });
  terminal.running.add(4);
  let finish!: () => void;
  void runWrite(4, "Committing", () => new Promise<null>((r) => (finish = () => r(null))));
  await tick();
  fireEvent.click(screen.getByTitle("Close proj"));
  await tick();
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("Close proj?");
  expect(dialog.textContent).toContain("src/a.txt");
  expect(dialog.textContent).toContain("shell");
  expect(dialog.textContent).toContain("“Committing” has not finished; its result will not be shown");
  expect(dialog.textContent).not.toContain("The finish stops there.");
  // Cancelled: nothing is closed or forgotten.
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await tick();
  expect(commands.repoClose).not.toHaveBeenCalled();
  expect(getDraft(4, "src/a.txt")).toBeDefined();
  expect(terminal.closed).toEqual([]);

  fireEvent.click(screen.getByTitle("Close proj"));
  await tick();
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Close tab" }));
  await tick();
  expect(commands.repoClose).toHaveBeenCalledWith(4);
  await act(async () => finish());
});

test("closing a tab while a finish holds its gate says the finish stops there", async () => {
  await openProj();
  let switched!: () => void;
  commands.branchSwitch.mockReturnValue(new Promise<null>((r) => (switched = () => r(null))));
  const plan = {
    kind: "Release" as const,
    name: "1.4.0",
    branch: "release/1.4.0",
    production: "main",
    development: "develop",
    tag: "1.4.0",
    steps: [{ Switch: { branch: "main" } }, { Switch: { branch: "develop" } }],
    done: [],
    refusal: null,
    notes: [],
  };
  const finished = runFinish({ repoId: 4 } as Workbench, plan, "Release 1.4.0");
  await tick();
  fireEvent.click(screen.getByTitle("Close proj"));
  await tick();
  const dialog = screen.getByRole("alertdialog");
  expect(dialog.textContent).toContain("“Switching to main” has not finished; its result will not be shown. The finish stops there.");
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await tick();
  await act(async () => {
    switched();
    await finished;
  });
});

test("the header's repository name and HEAD are cut to their room", async () => {
  const long = { id: 4, name: "n".repeat(500), path: "/work/long", head: { Branch: "b".repeat(500) } };
  commands.sessionRestore.mockResolvedValue({ tabs: [long], active: 0, recent: [], dropped: [] });
  commands.refsList.mockResolvedValue({ head: long.head, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  render(<App />);
  const heading = await screen.findByRole("heading", { name: "n".repeat(500) });
  expect(heading.className).toContain("truncate");
  expect(screen.getByText("b".repeat(500), { selector: "header p" }).className).toContain("truncate");
});

test("a startup failure that is not about Git's version says what it is once, and Retry checks again", async () => {
  commands.startupCheck.mockRejectedValueOnce({ kind: "Io", message: "The settings folder cannot be created.", detail: "permission denied" });
  render(<App />);
  expect(await screen.findByRole("heading", { name: "GitPerseus could not start" })).toBeTruthy();
  expect(screen.queryByText(/Git 2\.35/)).toBeNull();
  expect(screen.getAllByText("The settings folder cannot be created.")).toHaveLength(1);
  expect(screen.getByText("permission denied")).toBeTruthy();
  commands.startupCheck.mockResolvedValueOnce(null);
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(await screen.findByRole("button", { name: "Open…" })).toBeTruthy();
  expect(commands.sessionRestore).toHaveBeenCalled();
});

test("a missing Git is named as missing, not as too old", async () => {
  commands.startupCheck.mockRejectedValue({ kind: "GitMissing", message: "git was not found on PATH.", detail: null });
  render(<App />);
  expect(await screen.findByRole("heading", { name: /GitPerseus cannot find Git/ })).toBeTruthy();
  expect(screen.queryByText(/2\.35 or newer/)).toBeNull();
});

test("a session answer older than the one applied is dropped, so a late read cannot take a just-opened tab away", async () => {
  commands.sessionRestore.mockResolvedValueOnce({ tabs: [], active: 0, recent: [], dropped: [], notices: [], seq: 1 });
  render(<App />);
  await screen.findByRole("button", { name: "Open…" });
  let older!: (s: unknown) => void;
  let newer!: (s: unknown) => void;
  commands.sessionRestore
    .mockReturnValueOnce(new Promise((r) => (older = r)))
    .mockReturnValueOnce(new Promise((r) => (newer = r)));
  commands.repoOpenDialog.mockResolvedValue({ id: 7, name: "alpha", path: "/work/alpha", head: { Branch: "main" } });
  fireEvent.click(screen.getByRole("button", { name: "Open…" }));
  await act(async () => {});
  fireEvent.click(screen.getByRole("button", { name: "Open…" }));
  await act(async () => {});
  const alpha = { id: 7, name: "alpha", path: "/work/alpha", head: { Branch: "main" } };
  const beta = { id: 8, name: "beta", path: "/work/beta", head: null };
  await act(async () => newer({ tabs: [alpha, beta], active: 1, recent: [], dropped: [], notices: [], seq: 3 }));
  expect(await screen.findByRole("tab", { name: "beta", selected: true })).toBeTruthy();
  await act(async () => older({ tabs: [alpha], active: 0, recent: [], dropped: [], notices: [], seq: 2 }));
  await act(async () => {});
  expect(screen.getByRole("tab", { name: "beta", selected: true })).toBeTruthy();
  expect(commands.repoClose).not.toHaveBeenCalled();
});

test("the first session answer's notices are shown", async () => {
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [], notices: ["The recent list could not be read; it starts empty."], seq: 1 });
  render(<App />);
  expect(await screen.findByText("The recent list could not be read; it starts empty.")).toBeTruthy();
});

test("an older session answer arriving late still has its notices shown, but not its tabs", async () => {
  let first!: (s: unknown) => void;
  commands.sessionRestore.mockReturnValueOnce(new Promise((r) => (first = r)));
  commands.repoOpenDialog.mockResolvedValue({ id: 7, name: "alpha", path: "/work/alpha", head: { Branch: "main" } });
  render(<App />);
  const alpha = { id: 7, name: "alpha", path: "/work/alpha", head: { Branch: "main" } };
  commands.sessionRestore.mockResolvedValueOnce({ tabs: [alpha], active: 0, recent: [], dropped: [], notices: [], seq: 2 });
  fireEvent.click(await screen.findByRole("button", { name: "Open…" }));
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await act(async () =>
    first({ tabs: [], active: 0, recent: [], dropped: ["/work/gone"], notices: ["The recent list could not be read; it starts empty."], seq: 1 }),
  );
  expect(await screen.findByText("The recent list could not be read; it starts empty.")).toBeTruthy();
  expect(screen.getByText("/work/gone is no longer a repository, so its tab was removed.")).toBeTruthy();
  expect(screen.getByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
});

test("tab switches show the tab once the core takes it; the session reads after them run one at a time, and a late one keeps the active tab (B252)", async () => {
  const tabs = [1, 2, 3].map((id) => ({ id, name: `t${id}`, path: `/work/t${id}`, head: { Branch: "main" } }));
  const session = (active: number, seq: number) => ({ tabs, active, recent: [], dropped: [], notices: [], seq });
  commands.sessionRestore.mockResolvedValueOnce(session(0, 1));
  commands.tabActivate.mockResolvedValue(null);
  render(<App />);
  expect(await screen.findByRole("tab", { name: "t1", selected: true })).toBeTruthy();
  const before = commands.sessionRestore.mock.calls.length;
  const reads: ((s: unknown) => void)[] = [];
  commands.sessionRestore.mockImplementation(() => new Promise((r) => reads.push(r)));
  // Three switches in a row, each taken by the core.
  for (const name of ["t2", "t3", "t2"]) {
    fireEvent.click(screen.getByRole("tab", { name }));
    await act(async () => {});
    // Shown at once, without waiting on a session read.
    expect(screen.getByRole("tab", { name, selected: true })).toBeTruthy();
  }
  // One read runs; one more waits for it (a gone tab is still found after the last switch).
  expect(commands.sessionRestore.mock.calls.length - before).toBe(1);
  // The first read answers as the core was after the first switch: t2 stays shown, not taken back.
  await act(async () => reads[0](session(1, 2)));
  await act(async () => {});
  expect(screen.getByRole("tab", { name: "t2", selected: true })).toBeTruthy();
  expect(commands.sessionRestore.mock.calls.length - before).toBe(2);
  await act(async () => reads[1](session(1, 3)));
  await act(async () => {});
  expect(screen.getByRole("tab", { name: "t2", selected: true })).toBeTruthy();
  expect(commands.sessionRestore.mock.calls.length - before).toBe(2);
  expect(commands.tabActivate.mock.calls.map((c) => c[0])).toEqual([2, 3, 2]);
});

test("the references are read once per change, for the workspace, the header and the status bar alike (B237)", async () => {
  const proj = { id: 4, name: "proj", path: "/work/proj", head: { Branch: "main" } };
  commands.sessionRestore.mockResolvedValue({ tabs: [proj], active: 0, recent: [], dropped: [] });
  const refs = (name: string) => ({ head: { Branch: name }, locals: [], remotes: [], tags: [], stashes: [], remote_names: [], active_remote: null, worktrees: [] });
  commands.refsList.mockResolvedValue(refs("main"));
  render(<App />);
  expect(await screen.findByText("main", { selector: "header p" })).toBeTruthy();
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  // Opening the tab: one read.
  expect(commands.refsList).toHaveBeenCalledTimes(1);
  commands.refsList.mockResolvedValue(refs("feature"));
  await act(async () => changed.listeners.forEach((l) => l({ payload: { id: 4, scopes: ["Refs"] } })));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  // A change: one read, shown in the header.
  expect(commands.refsList).toHaveBeenCalledTimes(2);
  expect(screen.getByText("feature", { selector: "header p" })).toBeTruthy();
});

test("the recent list and the dropped-tab notice show paths on one line, with hidden characters as code points; a recent one opens by its place", async () => {
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: ["/work/re\u202Ecent\u200B\n"], dropped: ["/work/go\u202Ene\n"], seq: 1 });
  commands.repoOpenRecent.mockResolvedValue({ id: 7, name: "recent", path: "/work/recent", head: { Branch: "main" } });
  render(<App />);
  const recent = within(await screen.findByRole("list", { name: "Recent repositories" })).getByRole("button");
  expect(recent.textContent).toBe("/work/re[U+202E]cent[U+200B][U+000A]");
  expect(screen.getByText("/work/go[U+202E]ne[U+000A] is no longer a repository, so its tab was removed.")).toBeTruthy();
  fireEvent.click(recent);
  await waitFor(() => expect(commands.repoOpenRecent).toHaveBeenCalledWith(0));
});

test("two dropped paths that look the same once cleaned are each announced", async () => {
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: ["/work/a\u202E", "/work/a[U+202E]"], seq: 1 });
  render(<App />);
  const { notifications } = await import("./features/notify/store");
  const said = () => notifications().find((n) => n.message === "/work/a[U+202E] is no longer a repository, so its tab was removed.");
  // The same words twice raise one notification with a count of 2 (`notify/store.ts`).
  await waitFor(() => expect(said()?.count).toBe(2));
});
