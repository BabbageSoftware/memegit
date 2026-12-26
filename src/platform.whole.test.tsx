/**
 * The whole app on Windows (injected), over the shared stand-in for the core: the main
 * surfaces (tab bar, palette, a menu, a confirmation, the undo dialog, the status bar)
 * print no ⌘ anywhere, in their text or their attributes, and the palette and undo keys
 * are Ctrl+K and Ctrl+Z.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";

vi.mock("./ipc/bindings", async () => (await import("./test/bindings")).bindingsModule);

import App from "./App";
import { confirm, resetConfirmsForTests } from "./features/confirm/confirm";
import { resetViews } from "./features/layout/viewState";
import { loadDialogs } from "./features/layout/lazyDialog";
import { clearNotices } from "./features/oplog/Notice";
import { setOsForTests } from "./platform";
import { commands, resetBindings } from "./test/bindings";

const alpha = { id: 1, name: "alpha", path: "/work/alpha", head: { Branch: "main" } };

async function settle() {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
}

/** Every ⌘ in the page, in text or in an attribute (titles, labels, key shortcuts). */
function commandMarks(): string[] {
  const found: string[] = [];
  for (const el of document.body.querySelectorAll("*")) {
    for (const a of el.attributes) if (a.value.includes("⌘")) found.push(`${el.tagName} ${a.name}="${a.value}"`);
    for (const n of el.childNodes) if (n.nodeType === Node.TEXT_NODE && n.textContent!.includes("⌘")) found.push(`${el.tagName}: ${n.textContent}`);
  }
  return found;
}

beforeAll(() => loadDialogs());

beforeEach(() => {
  resetBindings();
  resetConfirmsForTests();
  clearNotices();
  setOsForTests("windows");
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [alpha], active: 0, recent: [], dropped: [], notices: [], seq: 1 });
  commands.refsList.mockResolvedValue({
    head: { Branch: "main" },
    locals: [{ name: "main", oid: "a".repeat(40), upstream: "origin/main", upstream_remote: "origin", upstream_branch: "main", ahead: 1, behind: 0, is_head: true }],
    remotes: [],
    tags: [],
    stashes: [],
    remote_names: ["origin"],
    active_remote: "origin",
    worktrees: [],
  });
  commands.stepsList.mockResolvedValue({
    steps: [],
    target: { Step: { number: 5, title: "Stage a.txt", finish: false, first_command: "memegit puts the saved staging area in place" } },
  });
  commands.undoPlan.mockResolvedValue({
    step: 5,
    title: "Undo: Stage a.txt",
    lines: [{ text: "Puts the staging area back as it was.", paths: [] }],
    commands: ["memegit puts the saved staging area in place"],
    refusal: null,
  });
});

afterEach(() => {
  cleanup();
  resetViews();
  setOsForTests("macos");
});

test("on Windows the tab bar, the palette, a menu, a confirmation, the undo dialog and the status bar print no ⌘", async () => {
  const { container } = render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
  expect(container.firstElementChild!.lastElementChild!.textContent).toContain("main ↑1 ↓0");
  expect(screen.getByRole("button", { name: "Command palette" }).textContent).toBe("Ctrl+K");
  expect(commandMarks()).toEqual([]);

  // ⌘K does nothing; Ctrl+K opens the palette.
  fireEvent.keyDown(document.body, { key: "k", metaKey: true });
  expect(screen.queryByRole("combobox")).toBeNull();
  fireEvent.keyDown(document.body, { key: "k", ctrlKey: true });
  expect(screen.getByRole("combobox")).toBeTruthy();
  fireEvent.change(screen.getByRole("combobox"), { target: { value: "undo" } });
  await settle();
  expect(commandMarks()).toEqual([]);
  fireEvent.keyDown(screen.getByRole("combobox"), { key: "Escape" });
  await settle();

  // A branch's menu.
  const more = screen.getAllByRole("button").find((b) => b.getAttribute("aria-haspopup") === "menu" && b.textContent === "⋯")!;
  fireEvent.click(more);
  await settle();
  expect(screen.getByRole("menu")).toBeTruthy();
  expect(commandMarks()).toEqual([]);
  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  await settle();

  // A confirmation of a write that can be undone.
  act(() => void confirm({ title: "Drop it?", body: "b", action: "Drop", danger: true, undo: { kind: "undoable" } }));
  await settle();
  expect(screen.getByRole("alertdialog").textContent).toContain("You can undo this with Ctrl+Z.");
  expect(commandMarks()).toEqual([]);
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
  await settle();

  // ⌘Z does nothing; Ctrl+Z opens the undo dialog.
  fireEvent.keyDown(document.body, { key: "z", metaKey: true });
  await settle();
  expect(commands.undoPlan).not.toHaveBeenCalled();
  fireEvent.keyDown(document.body, { key: "z", ctrlKey: true });
  await settle();
  expect(commands.undoPlan).toHaveBeenCalledWith(alpha.id);
  expect(screen.getByRole("dialog", { name: "Undo: Stage a.txt" })).toBeTruthy();
  expect(commandMarks()).toEqual([]);
});

test("the scan finds ⌘ where it is printed: on macOS the tab bar names ⌘K", async () => {
  setOsForTests("macos");
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
  expect(commandMarks()).toContain('BUTTON title="Command palette (⌘K)"');
});

test("the app switches the web engine's reload key off on Windows only", async () => {
  const f5 = () => {
    const e = new KeyboardEvent("keydown", { key: "F5", bubbles: true, cancelable: true });
    document.body.dispatchEvent(e);
    return e.defaultPrevented;
  };
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  expect(f5()).toBe(true);
  cleanup();
  expect(f5()).toBe(false);
  setOsForTests("macos");
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  expect(f5()).toBe(false);
});
