/**
 * The one toolbar: the repository and its head at the left, then Undo, Fetch, Pull (and its
 * menu's arrow), Push,
 * Branch, Git flow, Stash, Pop and Terminal, each an icon over its caption.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { HeadState, Refs_Serialize } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  stashPop: vi.fn(() => Promise.resolve({ Done: null })),
  status: vi.fn(() => new Promise(() => {})),
  refsList: vi.fn(() => new Promise(() => {})),
  opCancel: vi.fn(() => new Promise(() => {})),
  fetchStatus: vi.fn((_id: number): Promise<unknown> => Promise.resolve({ failing: false, last_fetched_ms: null })),
  windowVisible: vi.fn(() => Promise.resolve(null)),
}));
type Listener = (e: { payload: unknown }) => void;
const statusListeners = vi.hoisted(() => ({ list: [] as Listener[] }));
vi.mock("../../ipc/bindings", () => {
  const quiet = { listen: () => Promise.resolve(() => {}) };
  const fetchStatusChanged = {
    listen: (cb: Listener) => {
      statusListeners.list.push(cb);
      return Promise.resolve(() => {});
    },
  };
  return {
    commands,
    events: { stepsChanged: quiet, repoChanged: quiet, repoGone: quiet, opProgress: quiet, fetchStatusChanged, autoFetchFailed: quiet },
  };
});

import { bottomPanelState, memberOf, resetBottomPanel, setCollapsed } from "../layout/panelState";
import { runWrite } from "../layout/writeGate";
import type { Workbench } from "../refs/actions";
import { onUndoRequest, resetStepsForTests, useSteps, type StepList } from "../steps/store";
import { Toolbar } from "./Toolbar";
import { resetAutoFetchForTests, startAutoFetch } from "./autoFetch";

const REFS: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [{ name: "main", oid: "a".repeat(40), upstream: "origin/main", upstream_configured: true, upstream_remote: "origin", upstream_branch: "main", ahead: 0, behind: 0, is_head: true, worktree: null }],
  remotes: [{ name: "origin/main", oid: "a".repeat(40) }],
  tags: [],
  stashes: [],
  remote_names: ["origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
};
const STASHED: Refs_Serialize = {
  ...REFS,
  stashes: [
    { index: 0, message: "On main: newest", oid: "s0" },
    { index: 1, message: "On main: older", oid: "s1" },
  ],
};

const bench = (refs: Refs_Serialize | null): Workbench => ({
  repoId: 1,
  refs: () => refs,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: () => {},
});

/** Reads the steps of repository 1, as the status bar does in the app. */
function Steps() {
  useSteps(1);
  return null;
}

function show(refs: Refs_Serialize | null, head: HeadState | null = { Branch: "main" }) {
  const r = render(
    <>
      <Steps />
      <Toolbar bench={bench(refs)} refs={refs} name="memegit" head={head} />
    </>,
  );
  return { ...r, toolbar: screen.getByRole("toolbar", { name: "Repository" }) };
}

const button = (toolbar: HTMLElement, text: string) =>
  [...toolbar.querySelectorAll("button")].find((b) => b.textContent === text) as HTMLButtonElement;

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

let release = () => {};
async function hold(label = "Pushing memegit") {
  const held = new Promise<void>((r) => (release = r));
  runWrite(1, label, () => held);
  await settle();
}

beforeEach(() => {
  vi.clearAllMocks();
  resetBottomPanel();
});
afterEach(async () => {
  cleanup();
  release();
  await settle();
  resetStepsForTests();
  resetAutoFetchForTests();
});

test("the toolbar holds the repository's name as the page's h1 and the head line as its p, inside a header", () => {
  const { toolbar, container } = show(REFS);
  expect(within(toolbar).getByRole("heading", { level: 1 }).textContent).toBe("memegit");
  expect(container.querySelector("header p")!.textContent).toBe("main");
  expect(within(toolbar).getByText("repository")).toBeTruthy();
  expect(within(toolbar).getByText("branch")).toBeTruthy();
});

test("its buttons, in order", () => {
  const { toolbar } = show(REFS);
  const buttons = [...toolbar.querySelectorAll("button")];
  // The arrow beside Pull has no caption: its name is spoken.
  expect(buttons.map((b) => b.textContent || b.getAttribute("aria-label"))).toEqual(["Undo", "Fetch", "Pull", "Pull options", "Push", "Branch", "Git flow", "Stash", "Pop", "Terminal", "Sign in"]);
  for (const b of buttons) expect(b.querySelectorAll('svg[aria-hidden="true"]')).toHaveLength(1);
});

test("Pop pops the newest stash", async () => {
  const { toolbar } = show(STASHED);
  const pop = button(toolbar, "Pop");
  expect(pop.disabled).toBe(false);
  fireEvent.click(pop);
  await settle();
  expect(commands.stashPop).toHaveBeenCalledTimes(1);
  expect(commands.stashPop).toHaveBeenCalledWith(1, 0, "s0", expect.any(String));
  cleanup();

  const none = button(show(REFS).toolbar, "Pop");
  expect(none.disabled).toBe(true);
  expect(none.title).toBe("No stash to pop");
  cleanup();

  const one = button(show({ ...REFS, stashes: [{ index: 0, message: "On main: wip", oid: "s0" }] }).toolbar, "Pop");
  expect(one.disabled).toBe(false);
  expect(one.title).toBe("Pop the newest stash");
});

test("Undo opens the undo dialog's request", async () => {
  const asked: number[] = [];
  const off = onUndoRequest((id) => asked.push(id));
  const { toolbar } = show(REFS);
  await settle();
  const undo = button(toolbar, "Undo");
  // Nothing to undo: disabled with the reason the palette's Undo shows.
  expect(undo.disabled).toBe(true);
  expect(undo.title).toBe("Nothing to undo in this repository.");
  off();
  cleanup();
  resetStepsForTests();

  const list: StepList = { steps: [], target: { Step: { number: 2, title: "Discard a.txt", finish: false, first_command: "git restore a.txt" } } };
  commands.stepsList.mockResolvedValue(list as never);
  const asked2: number[] = [];
  const off2 = onUndoRequest((id) => asked2.push(id));
  const again = show(REFS).toolbar;
  await settle();
  const ready = button(again, "Undo");
  expect(ready.textContent).toBe("Undo");
  expect(ready.disabled).toBe(false);
  expect(ready.title).toBe("Undo: Discard a.txt…");
  fireEvent.click(ready);
  expect(asked2).toEqual([1]);
  expect(asked).toEqual([]);
  off2();
});

test("Undo asks the core for nothing of its own: with nobody following the steps it shows Undo… and reads nothing", async () => {
  render(<Toolbar bench={bench(REFS)} refs={REFS} name="memegit" head={{ Branch: "main" }} />);
  await settle();
  const undo = button(screen.getByRole("toolbar"), "Undo");
  expect(undo.disabled).toBe(false);
  expect(undo.title).toBe("Undo…");
  expect(commands.stepsList).not.toHaveBeenCalled();
});

test("before the references arrive the head line shows the tab's own head", () => {
  const { container, rerender } = show(null, { Unborn: "trunk" });
  expect(container.querySelector("header p")!.textContent).toBe("trunk (no commits yet)");
  rerender(
    <>
      <Steps />
      <Toolbar bench={bench(REFS)} refs={REFS} name="memegit" head={{ Unborn: "trunk" }} />
    </>,
  );
  expect(container.querySelector("header p")!.textContent).toBe("main");
});

test("Terminal shows the terminal in the bottom panel, opening a collapsed panel, and is enabled while a write runs", async () => {
  setCollapsed(true);
  await hold();
  const { toolbar } = show(REFS);
  const terminal = button(toolbar, "Terminal");
  expect(terminal.disabled).toBe(false);
  expect(terminal.title).toBe("Show the terminal");
  fireEvent.click(terminal);
  const s = bottomPanelState();
  expect(s.collapsed).toBe(false);
  expect(memberOf(s, 1)).toBe("terminal");
});

test("every button but Terminal and the profile button waits while a write runs", async () => {
  await hold();
  const { toolbar } = show(STASHED);
  expect(toolbar.querySelectorAll("button")).toHaveLength(11);
  for (const b of toolbar.querySelectorAll("button")) {
    if (b.textContent === "Terminal" || b.textContent === "Sign in") continue;
    expect([b.textContent, b.disabled, b.title]).toEqual([b.textContent, true, "Wait for “Pushing memegit” to finish"]);
  }
});

test("the repository's name is larger than its caption, and the chevron stands on the names' line", () => {
  const { toolbar, container } = show(REFS);
  const name = within(toolbar).getByRole("heading", { level: 1 });
  expect(name.className.split(" ")).toEqual(expect.arrayContaining(["text-sm", "font-semibold"]));
  const head = container.querySelector("header p")!;
  expect(head.className.split(" ")).toContain("text-sm");
  // The header lines its blocks up at their bottoms; the chevron sits in a box as tall as a name's line.
  const header = container.querySelector("header")!;
  expect(header.className.split(" ")).toContain("items-end");
  const box = header.querySelector("svg")!.parentElement!;
  expect(box).not.toBe(header);
  expect(box.className.split(" ")).toEqual(expect.arrayContaining(["h-5", "items-center"]));
});

test("the Fetch button's tip gains Last fetched HH:MM, by hand or automatically", async () => {
  startAutoFetch(() => {});
  const at = new Date(2026, 11, 23, 14, 7).getTime();
  commands.fetchStatus.mockResolvedValueOnce({ failing: false, last_fetched_ms: at });
  const { toolbar } = show(REFS);
  const fetch = button(toolbar, "Fetch");
  expect(fetch.title).toBe("Fetch every remote and remove remote branches that are gone from it");
  await settle();
  expect(fetch.title).toBe("Fetch every remote and remove remote branches that are gone from it\nLast fetched 14:07");
  const later = new Date(2026, 11, 23, 14, 8).getTime();
  act(() => statusListeners.list.forEach((l) => l({ payload: { id: 1, status: { failing: true, last_fetched_ms: later } } })));
  expect(fetch.title).toBe("Fetch every remote and remove remote branches that are gone from it\nLast fetched 14:08");
  // Auto fetch never disables a button.
  expect(["Fetch", "Pull", "Push"].map((t) => button(toolbar, t).disabled)).toEqual([false, false, false]);
});

test("the profile button is at the far right end, after the space", () => {
  const { toolbar } = show(REFS);
  const end = toolbar.lastElementChild!;
  expect(end.getAttribute("role")).toBe("group");
  expect(end.getAttribute("aria-label")).toBe("GitHub account");
  expect(end.previousElementSibling!.className.split(" ")).toContain("flex-1");
  expect(within(end as HTMLElement).getByRole("button").textContent).toBe("Sign in");
});
