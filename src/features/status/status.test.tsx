/**
 * The status bar: the active branch with its ahead and behind counts, and the receipt of
 * the last Git command, which opens that command in the operation log.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { OpLogEntry } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoPlan: vi.fn(() => Promise.resolve({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })),
  undoRun: vi.fn(() => Promise.resolve(null)),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  clone: vi.fn(),
}));
type Listener = (e: { payload: unknown }) => void;
const listeners = vi.hoisted(() => ({ map: new Map<string, Listener[]>() }));
vi.mock("../../ipc/bindings", () => {
  const event = (name: string) => ({
    listen: (cb: Listener) => {
      listeners.map.set(name, [...(listeners.map.get(name) ?? []), cb]);
      return Promise.resolve(() => listeners.map.set(name, (listeners.map.get(name) ?? []).filter((l) => l !== cb)));
    },
  });
  return {
    commands,
    events: {
      stepsChanged: { listen: () => Promise.resolve(() => {}) },
      opLogAdded: event("opLogAdded"),
      opProgress: event("progress"),
      clonePasswordIgnored: event("passwordIgnored"),
      repoGone: event("repoGone"),
    },
  };
});
vi.mock("../layout/panelState", async (original) => ({
  ...(await original<typeof import("../layout/panelState")>()),
  showLogEntry: vi.fn(),
}));

import { showLogEntry } from "../layout/panelState";
import { shortCommand } from "../oplog/text";
import { ProgressToast } from "../remotes/ProgressToast";
import { cloneRepo, resetOpsForTests } from "../remotes/ops";
import { branchText } from "./head";
import { middleCut, useLastReceipt } from "./receipt";
import { StatusBar } from "./StatusBar";

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));

/** Sends `entry` to every `opLogAdded` listener, as the core would. */
async function fire(entry: OpLogEntry) {
  await settle();
  await act(async () => {
    for (const l of listeners.map.get("opLogAdded") ?? []) l({ payload: entry });
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  listeners.map = new Map();
});
afterEach(() => {
  cleanup();
  resetOpsForTests();
});

test("branch text: ahead and behind, no upstream, detached, unborn, none", () => {
  const refs = (upstream: string | null) => ({ head: { Branch: "main" }, locals: [{ name: "main", oid: "a".repeat(40), upstream, upstream_configured: upstream !== null, ahead: 2, behind: 0, is_head: true }], remotes: [], tags: [], stashes: [] });
  expect(branchText({ Branch: "main" }, refs("origin/main"))).toBe("main ↑2 ↓0");
  expect(branchText({ Branch: "main" }, refs(null))).toBe("main");
  expect(branchText({ Detached: "abcdef1234" + "0".repeat(30) }, null)).toBe("detached at abcdef1");
  expect(branchText({ Unborn: "main" }, null)).toBe("main (no commits yet)");
  expect(branchText(null, null)).toBe("");
});

test("shortCommand folds the leading -c options and nothing else", () => {
  expect(shortCommand("git -c protocol.ext.allow=never -c protocol.fd.allow=never fetch --all --prune --progress")).toBe("git -c … fetch --all --prune --progress");
  expect(shortCommand("git add --all")).toBe("git add --all");
  expect(shortCommand("git commit -c abc")).toBe("git commit -c abc");
  expect(shortCommand("(read login shell environment)")).toBe("(read login shell environment)");
});

test("middleCut keeps the start and the end", () => {
  expect(middleCut("abcdefghijkl", 7)).toBe("abcd…kl");
  expect(middleCut("short", 7)).toBe("short");
});

test("no receipt before the first command; then the newest git command with its time", async () => {
  render(<StatusBar head={{ Branch: "main" }} refs={null} />);
  expect(screen.queryByRole("button")).toBeNull();
  await fire({ seq: 4, command: "git add --all --pathspec-from-file=- --pathspec-file-nul --", started_ms: 0, duration_ms: 24, exit_code: 0, output: "", repo: null, step: null, main: false });
  const b = screen.getByRole("button", { name: "Last command: git add --all --pathspec-from-file=- --pathspec-file-nul --, 24 ms. Show in the operation log." });
  expect(b.textContent).toContain(" · 24 ms");
  fireEvent.click(b);
  expect(showLogEntry).toHaveBeenCalledWith(4);
});

test("receipts of odd entries", async () => {
  // Review Focus 4
  render(<StatusBar head={{ Branch: "evil\u202Eabc" }} refs={null} />);
  expect(screen.getByText(/evil\[U\+202E\]abc/)).toBeTruthy();
  await fire({ seq: 1, command: "(read login shell environment)", started_ms: 0, duration_ms: 0, exit_code: null, output: "", repo: null, step: null, main: false });
  expect(screen.queryByRole("button")).toBeNull();
  await fire({ seq: 2, command: "git fetch --all", started_ms: 0, duration_ms: 9, exit_code: null, output: "", repo: null, step: null, main: false });
  expect(screen.getByRole("button").textContent).toContain("did not finish");
  expect(screen.getByRole("button").outerHTML).toContain("text-danger");
  const long = "git push -- origin " + "x".repeat(300);
  await fire({ seq: 3, command: long, started_ms: 0, duration_ms: 812, exit_code: 1, output: "", repo: null, step: null, main: false });
  const b = screen.getByRole("button");
  expect(b.getAttribute("title")).toBe(`${long} · exit 1`);
  expect(b.textContent).toMatch(/^git push -- origin x+…x+ · exit 1$/);
  expect([...b.textContent!.split(" · ")[0]].length).toBe(72);
});

test("the bar is one line of fixed height and announces nothing", () => {
  const { container } = render(<StatusBar head={null} refs={null} />);
  const bar = container.firstElementChild!;
  expect(bar.className).toContain("h-6");
  expect(bar.querySelector("[aria-live],[role=status],[role=alert]")).toBeNull();
});

test("the progress toast's corner placement sits above the status bar", async () => {
  commands.clone.mockReturnValue(new Promise(() => {}));
  render(<ProgressToast />);
  act(() => void cloneRepo("https://git.example.com/team/app.git", "/tmp/dest"));
  await settle();
  const list = screen.getByRole("list", { name: "Running operations" });
  expect(list.dataset.placement).toBe("corner");
  expect(list.className).toContain("bottom-9");
  expect(list.className).not.toContain("bottom-3");
});

// Final fix wave.

test("the receipt keeps the entry's seq, command, time and exit code, not its output", async () => {
  let held: unknown = null;
  function Probe() {
    held = useLastReceipt();
    return null;
  }
  render(<Probe />);
  await fire({ seq: 7, command: "git fetch --all", started_ms: 5, duration_ms: 12, exit_code: 0, output: "x".repeat(65_536), repo: null, step: null, main: false });
  expect(held).toEqual({ seq: 7, command: "git fetch --all", duration_ms: 12, exit_code: 0 });
});

test("the counts are said in words to a screen reader; the visible text is unchanged", () => {
  const refs = { head: { Branch: "main" }, locals: [{ name: "main", oid: "a".repeat(40), upstream: "origin/main", upstream_configured: true, ahead: 2, behind: 0, is_head: true }], remotes: [], tags: [], stashes: [] };
  const { container } = render(<StatusBar head={{ Branch: "main" }} refs={refs} />);
  const visible = container.querySelector("[aria-hidden=true]")!;
  expect(visible.textContent).toBe("main ↑2 ↓0");
  const spoken = container.querySelector(".sr-only")!;
  expect(spoken.textContent).toBe("main, 2 ahead, 0 behind");
  cleanup();
  // Without an upstream there are no counts and nothing hidden.
  const plain = render(<StatusBar head={{ Branch: "main" }} refs={null} />);
  expect(plain.container.querySelector("[aria-hidden=true]")).toBeNull();
  expect(plain.container.querySelector(".sr-only")).toBeNull();
  expect(plain.container.textContent).toBe("main");
});
