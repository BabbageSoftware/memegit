/**
 * Tests of the tab bar and the app's tabs: restored tabs and the active one, the icons and
 * corner buttons, the keys of the tab list, closing a tab, a repository dropped at restore,
 * and the tabs and recent list the core returns.
 */
import { headOidFromRefs } from "../../test/headOid";
import { StrictMode } from "react";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { resetViews } from "../layout/viewState";
import type { RepoInfo_Serialize as RepoInfo, SessionState_Serialize as SessionState } from "../../ipc/bindings";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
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
  // The active tab's references, read for the header and the status bar; not answered here.
  refsList: vi.fn(() => new Promise(() => {})),
  // HEAD's id, as the references above say it (`useWorkingRow` asks for it when the tree goes clean).
  headOid: vi.fn(),
}));
vi.mock("../../ipc/bindings", () => ({
  commands,
  // The app follows the active tab's reference changes, for its header.
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    // The status bar listens for the receipt of the last Git command.
    opLogAdded: { listen: () => Promise.resolve(() => {}) },
    repoChanged: { listen: () => Promise.resolve(() => {}) },
    // The credential prompt layer is always listening.
    promptRequested: { listen: () => Promise.resolve(() => {}) },
    promptWithdrawn: { listen: () => Promise.resolve(() => {}) },
    githubSignInNeeded: { listen: () => Promise.resolve(() => {}) },
    githubSignInBlocked: { listen: () => Promise.resolve(() => {}) },
    githubSignInPushBlocked: { listen: () => Promise.resolve(() => {}) },
  },
}));
// The repository's panes have their own tests; these are about tabs. The stand-in shows
// the repository's name, as the workspace's toolbar does.
vi.mock("../layout/Workspace", () => ({ Workspace: ({ name }: { name?: string }) => <h1>{name}</h1> }));

import App from "../../App";
import { TabBar } from "./TabBar";

const tab = (id: number, name: string): RepoInfo => ({
  id,
  name,
  path: `/work/${name}`,
  head: { Branch: "main" },
});

const session = (s: Partial<SessionState>): SessionState => ({ tabs: [], active: 0, recent: [], dropped: [], notices: [], seq: 0, ...s });

function restoring(s: Partial<SessionState>) {
  commands.sessionRestore.mockResolvedValue(session(s));
}

afterEach(() => {
  cleanup();
  resetViews();
});

commands.headOid.mockImplementation(headOidFromRefs(commands.refsList));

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
      onClone={() => {}}
    />,
  );
  const tabs = screen.getAllByRole("tab");
  expect(tabs.map((t) => t.textContent)).toEqual(["alpha", "beta"]);
  expect(tabs.map((t) => t.getAttribute("aria-selected"))).toEqual(["false", "true"]);
});

test("each tab shows the repository icon before its name; the active one has the accent line on top", () => {
  render(
    <TabBar
      tabs={[tab(1, "alpha"), tab(2, "beta")]}
      activeId={2}
      onActivate={() => {}}
      onClose={() => {}}
      onOpen={() => {}}
      onInit={() => {}}
      onClone={() => {}}
    />,
  );
  const tabs = screen.getAllByRole("tab");
  // The icon adds no words: each tab still reads as the repository's name alone.
  expect(tabs.map((t) => t.textContent)).toEqual(["alpha", "beta"]);
  for (const t of tabs) {
    const icon = t.firstElementChild!;
    expect(icon.tagName.toLowerCase()).toBe("svg");
    expect(icon.getAttribute("aria-hidden")).toBe("true");
  }
  const [inactive, active] = tabs.map((t) => t.parentElement!);
  expect(active.className).toMatch(/\bborder-t-accent\b/);
  expect(active.className).toMatch(/\bborder-t-2\b/);
  expect(inactive.className).not.toMatch(/\bborder-t-accent\b/);
  expect(inactive.className).toMatch(/\bborder-t-2\b/);
  expect(inactive.className).toMatch(/\bborder-t-transparent\b/);
  // The active tab is raised, joining the toolbar under it; the others stay on the strip.
  expect(active.className).toMatch(/\bbg-raised\b/);
  expect(inactive.className).not.toMatch(/\bbg-/);
  expect(screen.getByRole("navigation").className).toMatch(/\bborder-line\b/);
});

test("the palette and settings buttons show 18 px icons; their names are unchanged", () => {
  render(
    <TabBar
      tabs={[tab(1, "alpha")]}
      activeId={1}
      onActivate={() => {}}
      onClose={() => {}}
      onOpen={() => {}}
      onInit={() => {}}
      onClone={() => {}}
      onSettings={() => {}}
      onPalette={() => {}}
    />,
  );
  const palette = screen.getByRole("button", { name: "Command palette" });
  expect(palette.querySelectorAll("svg")).toHaveLength(1);
  expect(palette.querySelector("svg")!.getAttribute("class")).toMatch(/\bsize-\[18px\]/);
  expect(palette.textContent).toBe("⌘K");
  // The key text sits in a kbd-like box at text-sm.
  const key = within(palette).getByText("⌘K");
  const keyCap = ["text-sm", "rounded-sm", "border", "border-border", "px-1", "leading-none"];
  for (const c of keyCap) expect(key.className.split(" ")).toContain(c);

  const settings = screen.getByRole("button", { name: "Settings" });
  expect(settings.querySelectorAll("svg")).toHaveLength(1);
  expect(settings.querySelector("svg")!.getAttribute("class")).toMatch(/\bsize-\[18px\]/);
  expect(settings.textContent).toBe("");
  expect(settings.getAttribute("title")).toBe("Settings");

  // Muted until hovered, with the tabs' accent focus outline.
  const corner = [
    "text-fg-muted",
    "hover:text-fg",
    "hover:bg-raised",
    "focus-visible:outline-2",
    "focus-visible:-outline-offset-2",
    "focus-visible:outline-accent",
  ];
  for (const b of [palette, settings]) {
    for (const c of corner) expect(b.className.split(" ")).toContain(c);
  }
});

test("the tab list holds only tabs; arrows move between them and Delete closes one", () => {
  const onActivate = vi.fn();
  const onClose = vi.fn();
  render(
    <TabBar
      tabs={[tab(1, "alpha"), tab(2, "beta"), tab(3, "gamma")]}
      activeId={2}
      onActivate={onActivate}
      onClose={onClose}
      onOpen={() => {}}
      onInit={() => {}}
      onClone={() => {}}
    />,
  );
  const list = screen.getByRole("tablist");
  // Everything the tab list holds, as assistive technology reads it: tabs only.
  const owned = [...list.querySelectorAll("*")].filter(
    (e) => !e.closest("[aria-hidden=true]") && (e.getAttribute("role") ?? (e.tagName === "BUTTON" ? "button" : null)) !== null && e.getAttribute("role") !== "presentation",
  );
  expect(owned.map((e) => e.getAttribute("role"))).toEqual(["tab", "tab", "tab"]);
  const tabs = screen.getAllByRole("tab");
  expect(tabs.map((t) => t.tabIndex)).toEqual([-1, 0, -1]);
  fireEvent.keyDown(tabs[1], { key: "ArrowRight" });
  expect(onActivate).toHaveBeenLastCalledWith(3);
  expect(document.activeElement).toBe(tabs[2]);
  fireEvent.keyDown(tabs[1], { key: "ArrowLeft" });
  expect(onActivate).toHaveBeenLastCalledWith(1);
  fireEvent.keyDown(tabs[0], { key: "ArrowLeft" });
  expect(onActivate).toHaveBeenLastCalledWith(3);
  fireEvent.keyDown(tabs[1], { key: "Home" });
  expect(onActivate).toHaveBeenLastCalledWith(1);
  fireEvent.keyDown(tabs[1], { key: "End" });
  expect(onActivate).toHaveBeenLastCalledWith(3);
  fireEvent.keyDown(tabs[1], { key: "Delete" });
  expect(onClose).toHaveBeenCalledWith(2);
  expect(tabs[1].getAttribute("aria-keyshortcuts")).toBe("Delete");
  // The pointer's close buttons are still there.
  fireEvent.click(screen.getByTitle("Close gamma"));
  expect(onClose).toHaveBeenLastCalledWith(3);
  // Its name is its title: the palette's row for the same close says the same words.
  expect(screen.getByTitle("Close gamma").getAttribute("aria-label")).toBe("Close gamma");
});

test("closing the active tab activates its neighbour", async () => {
  restoring({ tabs: [tab(1, "alpha"), tab(2, "beta"), tab(3, "gamma")], active: 1 });
  render(<App />);
  expect(await screen.findByRole("tab", { name: "beta", selected: true })).toBeTruthy();

  // The core owns the neighbour rule (tested in state.rs); the interface shows its answer.
  restoring({ tabs: [tab(1, "alpha"), tab(3, "gamma")], active: 1 });
  fireEvent.click(screen.getByTitle("Close beta"));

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

test("the dropped-tab notice survives StrictMode and later session reads", async () => {
  commands.sessionRestore
    .mockResolvedValueOnce(session({ tabs: [tab(1, "alpha")], dropped: ["/work/deleted"] }))
    .mockResolvedValue(session({ tabs: [tab(1, "alpha")] }));
  render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
  await waitFor(() => expect(commands.sessionRestore).toHaveBeenCalledTimes(2));
  expect((await screen.findByRole("status")).textContent).toContain("/work/deleted");

  fireEvent.click(screen.getByRole("tab", { name: "alpha" }));
  await waitFor(() => expect(commands.sessionRestore).toHaveBeenCalledTimes(3));
  expect(screen.getByRole("status").textContent).toContain("/work/deleted");
});

test("tabs and recent list are what the core returns after each change", async () => {
  restoring({ recent: ["/work/a", "/work/b"] });
  render(<App />);
  const recentB = await screen.findByRole("button", { name: "/work/b" });
  commands.repoOpenRecent.mockResolvedValue(tab(7, "b"));
  restoring({ tabs: [tab(7, "b")], recent: ["/work/b", "/work/a"] });
  fireEvent.click(recentB);
  expect(commands.repoOpenRecent).toHaveBeenCalledWith(1);
  expect(await screen.findByRole("tab", { name: "b", selected: true })).toBeTruthy();
});

test("a tab shows its name, path and close button's name on one line, with hidden characters as code points; it closes by its id", () => {
  const onClose = vi.fn();
  const hostile: RepoInfo = { id: 4, name: "ga\u202Emma\u200B\n", path: "/work/ga\u202Emma\u200B\n", head: { Branch: "main" } };
  render(
    <TabBar tabs={[hostile]} activeId={4} onActivate={() => {}} onClose={onClose} onOpen={() => {}} onInit={() => {}} onClone={() => {}} />,
  );
  const shownName = "ga[U+202E]mma[U+200B][U+000A]";
  const t = screen.getByRole("tab");
  expect(t.textContent).toBe(shownName);
  expect(t.title).toBe(`/work/${shownName}`);
  const close = screen.getByTitle(`Close ${shownName}`);
  expect(close.getAttribute("aria-label")).toBe(`Close ${shownName}`);
  fireEvent.click(close);
  expect(onClose).toHaveBeenCalledWith(4);
});
