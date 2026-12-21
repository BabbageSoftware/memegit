import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  promptCurrent: vi.fn(() => Promise.resolve([])),
  shellEnvFallback: vi.fn(() => Promise.resolve(null)),
  appVersion: vi.fn(),
  startupCheck: vi.fn(),
  sessionRestore: vi.fn(),
  repoOpenDialog: vi.fn(),
  repoOpenRecent: vi.fn(),
  repoInitDialog: vi.fn(),
  repoClose: vi.fn(),
  tabActivate: vi.fn(),
  refsList: vi.fn(),
  graphLen: vi.fn(),
  graphRows: vi.fn(),
  graphIndexOf: vi.fn(),
  repoGone: vi.fn(),
  measureMark: vi.fn(),
  measureConfig: vi.fn(),
  status: vi.fn(),
  fileRead: vi.fn(),
}));
const changed = vi.hoisted(() => ({ listeners: [] as ((e: { payload: unknown }) => void)[] }));
vi.mock("./ipc/bindings", () => ({
  commands,
  events: {
    promptRequested: { listen: () => Promise.resolve(() => {}) },
    promptWithdrawn: { listen: () => Promise.resolve(() => {}) },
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

import App from "./App";
import { clearNotices } from "./features/oplog/Notice";
import { CommitBox } from "./features/changes/CommitBox";
import { getDraft, setDraft } from "./features/conflicts/drafts";

afterEach(cleanup);

beforeEach(() => {
  vi.clearAllMocks();
  changed.listeners = [];
  clearNotices();
  commands.appVersion.mockResolvedValue("9.8.7");
  commands.startupCheck.mockResolvedValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [] });
  commands.refsList.mockResolvedValue({ head: { Unborn: "main" }, locals: [], remotes: [], tags: [], stashes: [] });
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
  expect(screen.getByText("memegit")).toBeTruthy();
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
  expect(screen.getByText("main (no commits yet)")).toBeTruthy();
});

test("an open repository shows its references, graph and the working changes", async () => {
  const proj = { id: 4, name: "proj", path: "/work/proj", head: { Unborn: "main" } };
  commands.sessionRestore.mockResolvedValue({ tabs: [proj], active: 0, recent: [], dropped: [] });
  render(<App />);
  expect(await screen.findByRole("navigation", { name: "References" })).toBeTruthy();
  expect(screen.getByLabelText("Commit graph")).toBeTruthy();
  expect(screen.getAllByRole("separator")).toHaveLength(2);
  expect(screen.getByRole("complementary", { name: "Working changes" })).toBeTruthy();
  expect(commands.status).toHaveBeenCalledWith(4);
  expect(commands.refsList).toHaveBeenCalledWith(4);
  expect(commands.graphLen).toHaveBeenCalledWith(4);
});

test("the header follows HEAD through the read-only references list, never by restoring the session", async () => {
  const proj = { id: 4, name: "proj", path: "/work/proj", head: { Branch: "main" } };
  commands.sessionRestore.mockResolvedValue({ tabs: [proj], active: 0, recent: [], dropped: [] });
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
  const refs = (name: string) => ({ head: { Branch: name }, locals: [], remotes: [], tags: [], stashes: [] });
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
  fireEvent.click(screen.getByRole("button", { name: "Close proj" }));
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
  fireEvent.change(await screen.findByRole("textbox", { name: "Commit message" }), { target: { value: "Half written" } });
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
  render(<CommitBox repoId={4} hasStaged busy={false} write={() => Promise.resolve(true)} />);
  expect((screen.getByRole("textbox", { name: "Commit message" }) as HTMLTextAreaElement).value).toBe("");
});
