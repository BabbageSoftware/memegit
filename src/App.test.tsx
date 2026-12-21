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
}));
vi.mock("./ipc/bindings", () => ({ commands }));

import App from "./App";

afterEach(cleanup);

beforeEach(() => {
  vi.clearAllMocks();
  commands.appVersion.mockResolvedValue("9.8.7");
  commands.startupCheck.mockResolvedValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [] });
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
