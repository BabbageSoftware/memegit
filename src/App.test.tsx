import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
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
}));
vi.mock("./ipc/bindings", () => ({
  commands,
  events: {
    graphProgress: { listen: () => Promise.resolve(() => {}) },
    repoChanged: { listen: () => Promise.resolve(() => {}) },
    repoGone: { listen: () => Promise.resolve(() => {}) },
  },
}));

import App from "./App";
import { clearNotices } from "./features/oplog/Notice";

afterEach(cleanup);

beforeEach(() => {
  vi.clearAllMocks();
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
