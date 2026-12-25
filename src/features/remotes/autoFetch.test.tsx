/**
 * Auto fetch in the interface: the core runs the timer; the interface keeps each
 * repository's fetch status, raises one notification per failure streak (kept out of the
 * status bar's receipt), says when the window is hidden, and never sees a background
 * fetch as a write.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  fetchStatus: vi.fn((_id: number): Promise<unknown> => Promise.resolve({ failing: false, last_fetched_ms: null })),
  windowVisible: vi.fn((_visible: boolean) => Promise.resolve(null)),
  oplogList: vi.fn((): Promise<{ seq: number }[]> => Promise.resolve([])),
}));
type Listener = (e: { payload: unknown }) => void;
const listeners = vi.hoisted(() => ({ map: new Map<string, Listener[]>() }));
vi.mock("../../ipc/bindings", () => {
  const event = (name: string) => ({
    listen: (cb: Listener) => {
      listeners.map.set(name, [...(listeners.map.get(name) ?? []), cb]);
      return Promise.resolve(() => {});
    },
  });
  return { commands, events: { fetchStatusChanged: event("status"), autoFetchFailed: event("failed") } };
});

import { notifications, clearAll } from "../notify/store";
import { Card } from "../notify/Card";
import { bottomPanelState, resetBottomPanel } from "../layout/panelState";
import { useWriteInFlight, writeInFlight } from "../layout/writeGate";
import { autoFetchAfterFirstFrame, resetAutoFetchForTests, startAutoFetch, useFetchState, withLastFetched } from "./autoFetch";

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const emit = (name: string, payload: unknown) => act(() => (listeners.map.get(name) ?? []).forEach((l) => l({ payload })));

const FAILED = {
  id: 1,
  error: { kind: "GitFailed", message: 'Auto fetch failed for "memegit"', detail: "fatal: Authentication failed", log_entry: 12 },
};

function Shown({ id }: { id: number | null }) {
  const s = useFetchState(id);
  const busy = useWriteInFlight(1);
  return (
    <p>
      {String(s.failing)} {String(s.lastFetchedMs)} {String(busy)}
    </p>
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  listeners.map.clear();
  resetAutoFetchForTests();
  clearAll();
  resetBottomPanel();
});
afterEach(cleanup);

test("a failure streak raises one notification with Git's output and its log line, kept out of the status bar", async () => {
  const errors: unknown[] = [];
  startAutoFetch((e) => errors.push(e));
  await settle();
  emit("failed", FAILED);
  const [n] = notifications();
  expect(notifications()).toHaveLength(1);
  expect(n).toMatchObject({
    kind: "error",
    message: 'Auto fetch failed for "memegit"',
    detail: "fatal: Authentication failed",
    logEntry: 12,
    inStatusBar: false,
  });
  expect(errors).toEqual([]);
});

test("each repository's status is read once, then kept current by FetchStatusChanged; no write is ever in flight", async () => {
  startAutoFetch(() => {});
  commands.fetchStatus.mockResolvedValueOnce({ failing: true, last_fetched_ms: 5 });
  const r = render(<Shown id={1} />);
  await settle();
  expect(commands.fetchStatus).toHaveBeenCalledTimes(1);
  expect(screen.getByText("true 5 null")).toBeTruthy();
  emit("status", { id: 1, status: { failing: false, last_fetched_ms: 9 } });
  expect(screen.getByText("false 9 null")).toBeTruthy();
  r.rerender(<Shown id={1} />);
  await settle();
  expect(commands.fetchStatus).toHaveBeenCalledTimes(1);
  // A background fetch is not a write: nothing in flight, nothing disabled.
  emit("failed", FAILED);
  expect(writeInFlight(1)).toBeNull();
  expect(screen.getByText("false 9 null")).toBeTruthy();
});

test("before it starts nothing is asked and every status is the default", async () => {
  render(<Shown id={1} />);
  await settle();
  expect(commands.fetchStatus).not.toHaveBeenCalled();
  expect(screen.getByText("false null null")).toBeTruthy();
});

test("the window's visibility reaches the core's timer, first once the first frame is shown", async () => {
  let state: DocumentVisibilityState = "visible";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => state);
  startAutoFetch(() => {});
  // Nothing before the first frame: no fetch competes with the launch.
  expect(commands.windowVisible).not.toHaveBeenCalled();
  state = "hidden";
  document.dispatchEvent(new Event("visibilitychange"));
  state = "visible";
  expect(commands.windowVisible).not.toHaveBeenCalled();
  autoFetchAfterFirstFrame();
  // The timer fetches nothing until it hears this.
  expect(commands.windowVisible.mock.calls).toEqual([[true]]);
  autoFetchAfterFirstFrame();
  expect(commands.windowVisible.mock.calls).toEqual([[true]]);
  state = "hidden";
  document.dispatchEvent(new Event("visibilitychange"));
  state = "visible";
  document.dispatchEvent(new Event("visibilitychange"));
  expect(commands.windowVisible.mock.calls).toEqual([[true], [false], [true]]);
});

test("the streak's notification opens the streak's current line, after each failure replaced the last", async () => {
  startAutoFetch(() => {});
  await settle();
  emit("failed", FAILED);
  emit("status", { id: 1, status: { failing: true, last_fetched_ms: null, log_entry: 12 } });
  // The second and third failures replace the line before; only the status says so.
  emit("status", { id: 1, status: { failing: true, last_fetched_ms: null, log_entry: 13 } });
  emit("status", { id: 1, status: { failing: true, last_fetched_ms: null, log_entry: 14 } });
  expect(notifications()).toHaveLength(1);
  expect(notifications()[0]).toMatchObject({ logEntry: 14, count: 1 });
  commands.oplogList.mockResolvedValueOnce([{ seq: 14 }]);
  render(<Card n={notifications()[0]} live={false} look="row" onDismiss={() => {}} />);
  fireEvent.click(screen.getByRole("button", { name: "Show in operation log" }));
  await settle();
  expect(bottomPanelState()).toMatchObject({ target: 14 });
  expect(bottomPanelState().missing.size).toBe(0);
  // A streak ended: the notification keeps its last line.
  emit("status", { id: 1, status: { failing: false, last_fetched_ms: 9, log_entry: null } });
  expect(notifications()[0].logEntry).toBe(14);
});

test("the tip gains Last fetched HH:MM on a line of its own", () => {
  const at = new Date(2026, 11, 23, 9, 5).getTime();
  expect(withLastFetched("Fetch origin", at)).toBe("Fetch origin\nLast fetched 09:05");
  expect(withLastFetched("Fetch origin", null)).toBe("Fetch origin");
});
