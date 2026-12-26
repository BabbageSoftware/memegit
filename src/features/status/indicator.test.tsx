/**
 * The running indicator at the left end of the status bar: what runs (a write of the active
 * repository, its fetch, pull or push with Git's phase, a clone, another tab's write), its
 * Cancel, a cancelled run's short line, the `+N` list of the others, the one spoken region,
 * and its place above the modal layers.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, onTestFinished, test, vi } from "vitest";

const commands = await vi.hoisted(async () => ({
  ...(await import("../../test/steps")).stepsStandIns(),
  clone: vi.fn(),
  fetchAll: vi.fn(),
  opCancel: vi.fn(() => Promise.resolve(null)),
  fetchStatus: vi.fn((_id: number): Promise<unknown> => Promise.resolve({ failing: false, last_fetched_ms: null })),
  windowVisible: vi.fn(() => Promise.resolve(null)),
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
      fetchStatusChanged: event("fetchStatusChanged"),
      autoFetchFailed: event("autoFetchFailed"),
    },
  };
});

import { Modal } from "../layout/Modal";
import { runWrite } from "../layout/writeGate";
import { clearNotices } from "../oplog/Notice";
import { notifications } from "../notify/store";
import { cloneRepo, ENDED_SHOWN_MS, fetchRepo, PASSWORD_IGNORED, resetOpsForTests } from "../remotes/ops";
import { resetStepsForTests } from "../steps/store";
import { StatusBar } from "./StatusBar";

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const emit = (name: string, payload: unknown) => act(() => (listeners.map.get(name) ?? []).forEach((l) => l({ payload })));

/** A promise and the functions that settle it. */
function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => ((resolve = res), (reject = rej)));
  return { promise, resolve, reject };
}

/** The indicator's visible part, or null while nothing runs. */
const indicator = () => screen.queryByRole("group", { name: "Running operations" });
/** The one region the indicator speaks through. */
const spoken = () => document.querySelector<HTMLElement>("[data-mg-indicator] [role=status]")!;

/** Every write the test started, released when it ends. */
let releases: (() => void)[] = [];
/** Starts write `label` in repository `repoId`; it runs until the test ends (or `end` is called). */
function hold(repoId: number, label: string) {
  const run = deferred<null>();
  releases.push(() => run.resolve(null));
  let opId = "";
  act(() => void runWrite(repoId, label, (id) => ((opId = id), run.promise)));
  return { opId, end: () => act(async () => run.resolve(null)), fail: (e: unknown) => act(async () => run.reject(e)) };
}

beforeEach(() => {
  vi.clearAllMocks();
  clearNotices();
  listeners.map = new Map();
  resetStepsForTests();
});
afterEach(async () => {
  vi.useRealTimers();
  for (const r of releases) r();
  releases = [];
  await settle();
  cleanup();
  resetOpsForTests();
});

test("nothing is drawn while nothing runs: no indicator, no Cancel, nothing in the bar", () => {
  const { container } = render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  expect(indicator()).toBeNull();
  expect(screen.queryByRole("button", { name: /^Cancel/ })).toBeNull();
  expect(container.textContent).toBe("main");
});

test("a running write of the active repository shows its label and Cancel; Cancel asks the gate to stop that write", async () => {
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  const w = hold(1, "Rebasing onto main");
  await settle();
  const box = indicator()!;
  expect(box.textContent).toContain("Rebasing onto main");
  // It stands before the branch, at the bar's left end: the bar keeps a place for it.
  const bar = screen.getByRole("contentinfo", { name: "Status bar" });
  expect(bar.firstElementChild!.getAttribute("data-mg-indicator-place")).toBe("");
  const cancel = within(box).getByRole("button", { name: "Cancel Rebasing onto main" }) as HTMLButtonElement;
  expect(cancel.textContent).toBe("Cancel");
  fireEvent.click(cancel);
  expect(commands.opCancel).toHaveBeenCalledExactlyOnceWith(w.opId);
  expect(cancel.disabled).toBe(true);
  expect(cancel.textContent).toBe("Cancelling…");
  await w.end();
  await settle();
  expect(indicator()).toBeNull();
});

test("a fetch shows Git's phase and percentage; its Cancel stops the fetch's run", async () => {
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  const run = deferred<null>();
  commands.fetchAll.mockReturnValueOnce(run.promise);
  act(() => void fetchRepo(1, "origin"));
  await settle();
  const opId = commands.fetchAll.mock.calls[0][1] as string;
  expect(indicator()!.textContent).toContain("Fetching origin · Starting…");
  await emit("progress", { op_id: opId, phase: "Receiving objects", percent: 42 });
  expect(indicator()!.textContent).toContain("Fetching origin · Receiving objects 42%");
  fireEvent.click(within(indicator()!).getByRole("button", { name: "Cancel Fetching origin" }));
  expect(commands.opCancel).toHaveBeenCalledExactlyOnceWith(opId);
  await act(async () => run.resolve(null));
  await settle();
});

test("a run that ended cancelled says so for a while, then goes; a clone adds that nothing was kept", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  render(<StatusBar repoId={null} head={null} refs={null} />);
  const run = deferred<unknown>();
  commands.clone.mockReturnValueOnce(run.promise);
  act(() => void cloneRepo("https://git.example.com/team/app.git", "/r"));
  await settle();
  expect(indicator()!.textContent).toContain("Cloning into /r");
  await act(async () => run.reject({ kind: "Cancelled", message: "Cancelled.", detail: null }));
  await settle();
  expect(indicator()!.textContent).toContain("Cloning into /r: cancelled. Nothing was kept.");
  expect(within(indicator()!).queryByRole("button", { name: /^Cancel/ })).toBeNull();
  await act(async () => void vi.advanceTimersByTime(ENDED_SHOWN_MS));
  await settle();
  expect(indicator()).toBeNull();
});

test("another tab's write is the compact +N; its list cancels that write and no other", async () => {
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  const mine = hold(1, "Committing");
  const theirs = hold(2, "Merging feat");
  await settle();
  const box = indicator()!;
  expect(box.textContent).toContain("Committing");
  expect(box.textContent).not.toContain("Merging feat");
  const more = within(box).getByRole("button", { name: "1 more running" });
  expect(more.textContent).toBe("+1");
  fireEvent.click(more);
  const list = screen.getByRole("list", { name: "Other running operations" });
  expect(list.textContent).toContain("Merging feat");
  fireEvent.click(within(list).getByRole("button", { name: "Cancel Merging feat" }));
  expect(commands.opCancel).toHaveBeenCalledExactlyOnceWith(theirs.opId);
  expect(commands.opCancel).not.toHaveBeenCalledWith(mine.opId);
  // Escape closes the list.
  fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
  expect(screen.queryByRole("list", { name: "Other running operations" })).toBeNull();
  // A press outside it closes it too.
  fireEvent.click(more);
  fireEvent.pointerDown(document.body);
  expect(screen.queryByRole("list", { name: "Other running operations" })).toBeNull();
});

test("with nothing running in the active tab, another tab's one write is shown directly", async () => {
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  hold(2, "Merging feat");
  await settle();
  const box = indicator()!;
  expect(box.textContent).toContain("Merging feat");
  expect(within(box).queryByRole("button", { name: /more running/ })).toBeNull();
  expect(within(box).getByRole("button", { name: "Cancel Merging feat" })).toBeTruthy();
});

test("a label with a line break is shown, titled, named and spoken on one line", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  hold(1, "Switching to a\nb");
  await settle();
  const shown = "Switching to a[U+000A]b";
  const box = indicator()!;
  expect(box.textContent).toContain(shown);
  expect(box.innerHTML).not.toContain("\n");
  expect(within(box).getByTitle(shown)).toBeTruthy();
  expect(within(box).getByRole("button", { name: `Cancel ${shown}` })).toBeTruthy();
  await act(async () => void vi.advanceTimersByTime(1000));
  expect(spoken().textContent).toContain(shown);
  expect(spoken().textContent).not.toContain("\n");
});

test("what it says aloud changes at most once a second; the visible text follows every report", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: false });
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  const run = deferred<null>();
  commands.fetchAll.mockReturnValueOnce(run.promise);
  act(() => void fetchRepo(1, "origin"));
  await act(async () => void (await vi.advanceTimersByTimeAsync(0)));
  const opId = commands.fetchAll.mock.calls[0][1] as string;
  // The region is there, empty, from the run's start, so its first words are read.
  expect(spoken().textContent).toBe("");
  await act(async () => void vi.advanceTimersByTime(1000));
  expect(spoken().textContent).toBe("Fetching origin: Starting…");
  await emit("progress", { op_id: opId, phase: "Receiving objects", percent: 10 });
  await act(async () => void vi.advanceTimersByTime(1000));
  expect(spoken().textContent).toBe("Fetching origin: Receiving objects 10%");
  await emit("progress", { op_id: opId, phase: "Receiving objects", percent: 11 });
  await emit("progress", { op_id: opId, phase: "Receiving objects", percent: 12 });
  expect(indicator()!.textContent).toContain("Receiving objects 12%");
  await act(async () => void vi.advanceTimersByTime(500));
  expect(spoken().textContent).toBe("Fetching origin: Receiving objects 10%");
  await act(async () => void vi.advanceTimersByTime(500));
  expect(spoken().textContent).toBe("Fetching origin: Receiving objects 12%");
  // One region speaks: none in the bar (not a live region), one in the indicator.
  expect(screen.getByRole("contentinfo", { name: "Status bar" }).querySelector("[role=status]")).toBeNull();
  expect(document.querySelectorAll("[data-mg-indicator] [role=status]").length).toBe(1);
  await act(async () => run.resolve(null));
  // Once nothing runs and nothing is left to say, the region goes: the page's one status is
  // then whatever else speaks.
  await act(async () => void (await vi.advanceTimersByTimeAsync(1000)));
  expect(screen.queryByRole("status")).toBeNull();
});

test("every run's first words wait a second after the region appears, not only the session's first", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: false });
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  const first = hold(1, "Committing");
  await act(async () => void vi.advanceTimersByTime(1000));
  expect(spoken().textContent).toBe("Committing");
  await first.end();
  await act(async () => void (await vi.advanceTimersByTimeAsync(3000)));
  expect(screen.queryByRole("status")).toBeNull();
  hold(1, "Stashing changes");
  await act(async () => void (await vi.advanceTimersByTimeAsync(0)));
  // Mounted empty, then filled a second later.
  expect(spoken().textContent).toBe("");
  await act(async () => void vi.advanceTimersByTime(999));
  expect(spoken().textContent).toBe("");
  await act(async () => void vi.advanceTimersByTime(1));
  expect(spoken().textContent).toBe("Stashing changes");
});

test("reports every 100 ms do not hold back what it says: words after a second, then at most once a second, the last after they stop", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: false });
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  const run = deferred<null>();
  commands.fetchAll.mockReturnValueOnce(run.promise);
  act(() => void fetchRepo(1, "origin"));
  await act(async () => void (await vi.advanceTimersByTimeAsync(0)));
  const opId = commands.fetchAll.mock.calls[0][1] as string;
  // Ended whatever the outcome, so a failure here leaves no run for the tests after it.
  onTestFinished(() => run.resolve(null));
  const heard: { at: number; text: string }[] = [];
  let text = spoken().textContent;
  for (let t = 100; t <= 3000; t += 100) {
    await emit("progress", { op_id: opId, phase: "Receiving objects", percent: t / 100 });
    await act(async () => void vi.advanceTimersByTime(100));
    if (spoken().textContent !== text) heard.push({ at: t, text: (text = spoken().textContent) });
  }
  // The first words come about a second after the run starts.
  expect(heard[0].at).toBeLessThanOrEqual(1100);
  expect(heard[0].text).toContain("Fetching origin: ");
  // Then at most once a second.
  for (let i = 1; i < heard.length; i++) expect(heard[i].at - heard[i - 1].at).toBeGreaterThanOrEqual(1000);
  expect(heard.length).toBeGreaterThanOrEqual(2);
  // The last report is said once the reports stop.
  await act(async () => void vi.advanceTimersByTime(1000));
  expect(spoken().textContent).toBe("Fetching origin: Receiving objects 30%");
  await act(async () => run.resolve(null));
});

test("a wait for words still pending when the indicator goes is cleared", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: false });
  const { unmount } = render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  hold(1, "Committing");
  await act(async () => void (await vi.advanceTimersByTimeAsync(0)));
  const pending = vi.getTimerCount();
  unmount();
  expect(vi.getTimerCount()).toBe(pending - 1);
});

test("the +N button says it expands its list; Escape closes the list first, even with a dialog open", async () => {
  const onEscape = vi.fn();
  render(
    <>
      <StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />
      <Modal rank="dialog" onEscape={onEscape} initialFocus={() => document.getElementById("field")}>
        {() => (
          <div role="dialog" aria-label="A dialog">
            <input id="field" aria-label="Field" />
          </div>
        )}
      </Modal>
    </>,
  );
  hold(1, "Committing");
  hold(2, "Merging feat");
  await settle();
  const more = within(indicator()!).getByRole("button", { name: "1 more running" });
  // A plain list opens, not a menu.
  expect(more.hasAttribute("aria-haspopup")).toBe(false);
  expect(more.getAttribute("aria-expanded")).toBe("false");
  fireEvent.click(more);
  expect(more.getAttribute("aria-expanded")).toBe("true");
  const list = screen.getByRole("list", { name: "Other running operations" });
  expect(more.getAttribute("aria-controls")).toBe(list.id);
  const field = screen.getByRole("textbox", { name: "Field" });
  expect(document.activeElement).toBe(field);
  fireEvent.keyDown(field, { key: "Escape" });
  expect(screen.queryByRole("list", { name: "Other running operations" })).toBeNull();
  expect(onEscape).not.toHaveBeenCalled();
  fireEvent.keyDown(field, { key: "Escape" });
  expect(onEscape).toHaveBeenCalledOnce();
});

test("it stays live and pressable above a dialog; a press on it keeps the focus in the dialog; no band along the top", async () => {
  render(
    <>
      <StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />
      <Modal rank="dialog" initialFocus={() => document.getElementById("field")}>
        {() => (
          <div role="dialog" aria-label="A dialog">
            <input id="field" aria-label="Field" />
          </div>
        )}
      </Modal>
    </>,
  );
  const w = hold(1, "Pushing main");
  await settle();
  const root = document.querySelector<HTMLElement>("[data-mg-indicator]")!;
  expect(root.parentElement).toBe(document.body);
  expect(root.hasAttribute("data-mg-above-layers")).toBe(true);
  expect(root.closest("[inert]")).toBeNull();
  expect(document.querySelector("[data-placement=top-band]")).toBeNull();
  const field = screen.getByRole("textbox", { name: "Field" });
  expect(document.activeElement).toBe(field);
  const cancel = within(indicator()!).getByRole("button", { name: "Cancel Pushing main" });
  expect(fireEvent.mouseDown(cancel)).toBe(false);
  fireEvent.click(cancel);
  expect(commands.opCancel).toHaveBeenCalledExactlyOnceWith(w.opId);
  expect(document.activeElement).toBe(field);
});

test("the indicator has a fixed width at the bar's left end, its label cut with an ellipsis", async () => {
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  hold(1, "Committing");
  await settle();
  const box = indicator()!;
  expect(box.className).toMatch(/\bfixed\b/);
  expect(box.className).toMatch(/\bbottom-0\b/);
  expect(box.className).toMatch(/\bleft-0\b/);
  expect(box.className).toMatch(/\bh-6\b/);
  expect(box.className).toMatch(/\bw-96\b/);
  expect(within(box).getByText("Committing").className).toMatch(/\btruncate\b/);
  // The bar's place is the indicator's width less the bar's left padding and its gap.
  const place = screen.getByRole("contentinfo", { name: "Status bar" }).querySelector("[data-mg-indicator-place]")!;
  expect(place.className).toMatch(/w-\[22\.5rem\]/);
});

test("a long label is cut, never Git's phase and percentage, which stay whole after it", async () => {
  render(<StatusBar repoId={1} head={{ Branch: "main" }} refs={null} />);
  const long = "a-remote-whose-name-is-far-too-long-for-the-status-bar";
  const run = deferred<null>();
  commands.fetchAll.mockReturnValueOnce(run.promise);
  act(() => void fetchRepo(1, long));
  await settle();
  const opId = commands.fetchAll.mock.calls[0][1] as string;
  await emit("progress", { op_id: opId, phase: "Resolving deltas", percent: 100 });
  const box = indicator()!;
  const label = within(box).getByText(`Fetching ${long}`);
  expect(label.className).toMatch(/\btruncate\b/);
  const phase = within(box).getByText("· Resolving deltas 100%");
  expect(phase.className).toMatch(/\bshrink-0\b/);
  // Nothing around the phase cuts it.
  for (let e: HTMLElement | null = phase; e && e !== box; e = e.parentElement) expect(e.className).not.toMatch(/\btruncate\b|overflow-hidden/);
  expect(within(box).getByRole("button", { name: `Cancel Fetching ${long}` }).className).toMatch(/\bshrink-0\b/);
  // The whole line is the label's tip.
  expect(label.closest("[title]")!.getAttribute("title")).toBe(`Fetching ${long} · Resolving deltas 100%`);
  await act(async () => run.resolve(null));
  await settle();
});

test("a clone whose address held a password says so once, as information", async () => {
  render(<StatusBar repoId={null} head={null} refs={null} />);
  const run = deferred<unknown>();
  commands.clone.mockReturnValueOnce(run.promise);
  act(() => void cloneRepo("https://alice:s3cret@git.example.com/team/app.git", "/r"));
  await settle();
  const opId = commands.clone.mock.calls[0][2] as string;
  await emit("passwordIgnored", { op_id: "11111111-2222-4333-8444-555555555555" });
  expect(notifications().length).toBe(0);
  await emit("passwordIgnored", { op_id: opId });
  await emit("passwordIgnored", { op_id: opId });
  const said = notifications().filter((n) => n.message === PASSWORD_IGNORED);
  expect(said.length).toBe(1);
  expect(said[0].kind).toBe("info");
  expect(said[0].count).toBe(1);
  await act(async () => run.resolve(null));
});
