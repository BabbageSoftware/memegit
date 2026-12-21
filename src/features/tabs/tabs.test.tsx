import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { RepoInfo, SessionState } from "../../ipc/bindings";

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
vi.mock("../../ipc/bindings", () => ({ commands }));

import App from "../../App";
import { TabBar } from "./TabBar";

const tab = (id: number, name: string): RepoInfo => ({
  id,
  name,
  path: `/work/${name}`,
  head: { Branch: "main" },
});

function restoring(session: Partial<SessionState>) {
  commands.sessionRestore.mockResolvedValue({ tabs: [], active: 0, recent: [], dropped: [], ...session });
}

afterEach(cleanup);

beforeEach(() => {
  vi.clearAllMocks();
  commands.appVersion.mockResolvedValue("0.1.0");
  commands.startupCheck.mockResolvedValue(null);
  commands.repoClose.mockResolvedValue(null);
  commands.tabActivate.mockResolvedValue(null);
});

test("TabBar shows restored tabs and marks the active one", () => {
  render(
    <TabBar
      tabs={[tab(1, "alpha"), tab(2, "beta")]}
      activeId={2}
      onActivate={() => {}}
      onClose={() => {}}
      onOpen={() => {}}
      onInit={() => {}}
    />,
  );
  const tabs = screen.getAllByRole("tab");
  expect(tabs.map((t) => t.textContent)).toEqual(["alpha", "beta"]);
  expect(tabs.map((t) => t.getAttribute("aria-selected"))).toEqual(["false", "true"]);
});

test("closing the active tab activates its neighbour", async () => {
  restoring({ tabs: [tab(1, "alpha"), tab(2, "beta"), tab(3, "gamma")], active: 1 });
  render(<App />);
  expect(await screen.findByRole("tab", { name: "beta", selected: true })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Close beta" }));

  expect(await screen.findByRole("tab", { name: "gamma", selected: true })).toBeTruthy();
  expect(commands.repoClose).toHaveBeenCalledWith(2);
  expect(screen.queryByRole("tab", { name: "beta" })).toBeNull();
  expect(within(screen.getByRole("main")).getByText("gamma")).toBeTruthy();
});

test("a deleted repository in session_restore is dropped with a notice, not an error", async () => {
  restoring({ tabs: [tab(1, "alpha")], active: 0, dropped: ["/work/deleted"] });
  render(<App />);
  const notice = await screen.findByRole("status");
  expect(notice.textContent).toContain("/work/deleted");
  expect(screen.getByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
});
