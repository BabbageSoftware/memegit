/**
 * Tests of the search of the whole history from the search bar (`historySearch.tsx`,
 * `SearchBox.tsx`) and of the line above an older commit's details (`OlderCommit.tsx`),
 * against stand-in core commands: when the action is offered, the running state, the rows,
 * picking a row inside and outside the graph, Show more, and the cancels.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { resetViews } from "../layout/viewState";
import type { GraphHistory, GraphMatches, GraphProgress, HistoryHit } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  graphSearch: vi.fn(),
  graphSearchHistory: vi.fn(),
  graphIndexOf: vi.fn(),
  graphLoadTo: vi.fn(),
  opCancel: vi.fn(() => Promise.resolve(null)),
}));
const progress = vi.hoisted(() => ({ listeners: [] as ((e: { payload: GraphProgress }) => void)[] }));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    graphProgress: {
      listen: (cb: (e: { payload: GraphProgress }) => void) => {
        progress.listeners.push(cb);
        return Promise.resolve(() => (progress.listeners = progress.listeners.filter((l) => l !== cb)));
      },
    },
  },
}));
const notices = vi.hoisted(() => ({ errors: [] as unknown[] }));
vi.mock("../oplog/Notice", () => ({ notifyError: (e: unknown) => notices.errors.push(e), notifyInfo: vi.fn() }));

import { createRef } from "react";
import type { GraphHandle } from "./GraphCanvas";
import { HISTORY_PAGE, NOT_LOADED, SEARCH_ALL } from "./historySearch";
import { LOAD_UP_TO, OlderCommit, TOO_OLD } from "./OlderCommit";
import { SEARCH_PAUSE_MS, SearchBox } from "./SearchBox";

/** The instant search's answer for a graph of generation 1, cut at 1,000 commits when `truncated`. */
function matches(truncated: boolean, scope: GraphMatches["scope"] = "All"): GraphMatches {
  return { generation: 1, complete: true, truncated, searched: 1000, rows: [2], scope, limit: 1000 };
}

/** A match of the whole history: commit `n`, loaded at row `row` or not loaded. */
function hit(n: number, row: number | null): HistoryHit {
  return { oid: String(n).padStart(40, "a"), summary: `fix ${n}`, author: "Zoë", time: 1_600_000_000, row };
}

/** A page of the whole history's search. */
function page(hits: HistoryHit[], more = false): GraphHistory {
  return { generation: 1, scope: "All", limit: 1000, matches: hits, more };
}

/** Each pending ask of `graph_search_history`: its arguments and how to answer it. */
let asks: { args: unknown[]; resolve: (p: GraphHistory) => void; reject: (e: unknown) => void }[] = [];

beforeEach(() => {
  vi.clearAllMocks();
  progress.listeners = [];
  notices.errors = [];
  asks = [];
  commands.graphSearch.mockImplementation(() => Promise.resolve(matches(true)));
  commands.graphSearchHistory.mockImplementation(
    (...args: unknown[]) => new Promise((resolve, reject) => asks.push({ args, resolve, reject })),
  );
});
afterEach(() => {
  resetViews();
  cleanup();
  vi.useRealTimers();
});

/** The search box over a stand-in graph; `older` hears picks the graph has not loaded. */
function renderBox() {
  const graph = createRef<GraphHandle>();
  const handle: GraphHandle = { reveal: vi.fn(), showRow: vi.fn(), focus: vi.fn(), setScope: vi.fn() };
  (graph as { current: GraphHandle | null }).current = handle;
  const older = vi.fn();
  render(<SearchBox repoId={3} graph={graph} onOlder={older} />);
  return { handle, older, input: screen.getByRole("searchbox", { name: "Search commits" }) };
}

/** Types `text` and lets the instant search answer. */
async function type(input: HTMLElement, text: string) {
  fireEvent.change(input, { target: { value: text } });
  await act(async () => void vi.advanceTimersByTime(SEARCH_PAUSE_MS));
  await act(async () => {});
}

/** Settles the promises answered so far. */
async function settle() {
  await act(async () => {});
}

test("Search all history is offered only when the graph was cut at its limit", async () => {
  vi.useFakeTimers();
  commands.graphSearch.mockImplementation(() => Promise.resolve(matches(false)));
  const { input } = renderBox();
  await type(input, "fix");
  expect(screen.queryByRole("button", { name: SEARCH_ALL })).toBeNull();
  // Nothing starts it by itself.
  expect(commands.graphSearchHistory).not.toHaveBeenCalled();

  commands.graphSearch.mockImplementation(() => Promise.resolve(matches(true)));
  await type(input, "fixe");
  const button = screen.getByRole("button", { name: SEARCH_ALL });
  expect(button.getAttribute("title")).toBe("Search all history (⌘↩)");
  expect(commands.graphSearchHistory).not.toHaveBeenCalled();
});

test("the search runs as an operation, says it is running, then lists the rows with the outside mark", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  expect(asks).toHaveLength(1);
  const [id, query, skip, opId] = asks[0].args;
  expect([id, query, skip]).toEqual([3, "fix", 0]);
  expect(opId).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/);
  expect(screen.getByText("Searching all history…")).toBeTruthy();
  // Typing is never held up: the field stays as it was.
  expect((input as HTMLInputElement).disabled).toBe(false);
  // Its results are listed: the action is not offered again for the same text.
  expect(screen.queryByRole("button", { name: SEARCH_ALL })).toBeNull();

  asks[0].resolve(page([hit(1, 0), hit(2, null)]));
  await settle();
  expect(screen.getByText("2 matches in all history")).toBeTruthy();
  const options = screen.getAllByRole("option");
  expect(options).toHaveLength(2);
  expect(options[0].textContent).toContain("fix 1");
  expect(options[0].textContent).toContain("Zoë");
  expect(options[0].textContent).toContain(String(1).padStart(40, "a").slice(0, 7));
  expect(options[0].textContent).not.toContain(NOT_LOADED);
  expect(options[1].textContent).toContain(NOT_LOADED);
});

test("repository text in a row is shown on one line", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  asks[0].resolve(page([{ ...hit(1, null), summary: "a\u202Eb", author: "x\ny" }]));
  await settle();
  const row = screen.getByRole("option").textContent ?? "";
  expect(row).toContain("a[U+202E]b");
  expect(row).toContain("x[U+000A]y");
});

test("⌘↩ in the field runs the search; arrows and Enter pick a row", async () => {
  vi.useFakeTimers();
  const { input, handle } = renderBox();
  await type(input, "fix");
  fireEvent.keyDown(input, { key: "Enter", metaKey: true });
  expect(asks).toHaveLength(1);
  asks[0].resolve(page([hit(1, 4), hit(2, null)]));
  await settle();
  commands.graphIndexOf.mockResolvedValue({ generation: 1, index: 4, past_limit: false, outside_scope: false, needs_exact: false });
  fireEvent.keyDown(input, { key: "ArrowDown" });
  expect(screen.getAllByRole("option")[0].getAttribute("aria-selected")).toBe("true");
  fireEvent.keyDown(input, { key: "Enter" });
  await settle();
  expect(commands.graphIndexOf).toHaveBeenCalledWith(3, hit(1, 4).oid);
  expect(handle.reveal).toHaveBeenCalledWith(hit(1, 4).oid);
});

test("a row the graph has loaded is selected there; any other is handed over for its details", async () => {
  vi.useFakeTimers();
  const { input, handle, older } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  asks[0].resolve(page([hit(1, 0), hit(2, null)]));
  await settle();
  commands.graphIndexOf.mockResolvedValueOnce({ generation: 1, index: 0, past_limit: false, outside_scope: false, needs_exact: false });
  fireEvent.click(screen.getAllByRole("option")[0]);
  await settle();
  expect(handle.reveal).toHaveBeenCalledWith(hit(1, 0).oid);
  expect(older).not.toHaveBeenCalled();

  commands.graphIndexOf.mockResolvedValueOnce({ generation: 1, index: null, past_limit: true, outside_scope: false, needs_exact: false });
  fireEvent.click(screen.getAllByRole("option")[1]);
  await settle();
  expect(older).toHaveBeenCalledWith(hit(2, null).oid, 1000);
  expect(handle.reveal).toHaveBeenCalledTimes(1);
});

test("a full page says so, and Show more asks for the next page after it", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  const first = Array.from({ length: HISTORY_PAGE }, (_, i) => hit(i, null));
  asks[0].resolve(page(first, true));
  await settle();
  expect(screen.getByText("500+ matches in all history")).toBeTruthy();
  expect(screen.getByText("Showing the newest 500 matches")).toBeTruthy();
  // The rows are virtual: far fewer than 500 are in the document.
  expect(screen.getAllByRole("option").length).toBeLessThan(40);

  fireEvent.click(screen.getByRole("button", { name: "Show more" }));
  expect(asks).toHaveLength(2);
  expect(asks[1].args.slice(0, 3)).toEqual([3, "fix", 500]);
  asks[1].resolve(page([hit(500, null), hit(501, null)]));
  await settle();
  expect(screen.getByText("502 matches in all history")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Show more" })).toBeNull();
});

test("typing again cancels the running search and drops its answer", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  const opId = asks[0].args[3];
  fireEvent.change(input, { target: { value: "fixe" } });
  expect(commands.opCancel).toHaveBeenCalledWith(opId);
  asks[0].resolve(page([hit(1, null)]));
  await settle();
  expect(screen.queryByRole("option")).toBeNull();
  expect(screen.queryByText(/in all history/)).toBeNull();
});

test("Escape cancels the running search, and a cancelled search tells nothing", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  const opId = asks[0].args[3];
  fireEvent.keyDown(input, { key: "Escape" });
  expect(commands.opCancel).toHaveBeenCalledWith(opId);
  expect((input as HTMLInputElement).value).toBe("");
  asks[0].reject({ kind: "Cancelled", message: "The search was cancelled.", detail: null });
  await settle();
  expect(notices.errors).toEqual([]);
  expect(screen.queryByText(/in all history/)).toBeNull();
});

test("another scope cancels the running search; a graph replaced in the same scope does not", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  const opId = asks[0].args[3];
  const tell = (scope: GraphProgress["scope"], generation: number) =>
    act(async () => {
      // The instant search asks again in the new graph, which answers with its generation.
      commands.graphSearch.mockImplementation(() => Promise.resolve({ ...matches(true, scope), generation }));
      for (const l of progress.listeners) l({ payload: { id: 3, generation, known: 0, complete: false, truncated: false, scope, limit: 1000, email: null } as GraphProgress });
    });
  await tell("All", 2);
  expect(commands.opCancel).not.toHaveBeenCalled();
  await tell("CurrentBranch", 3);
  expect(commands.opCancel).toHaveBeenCalledWith(opId);
});

test("leaving the tab cancels the running search", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  const opId = asks[0].args[3];
  cleanup();
  expect(commands.opCancel).toHaveBeenCalledWith(opId);
});

test("a failed search is told", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  asks[0].reject({ kind: "Io", message: "Could not open the repository.", detail: null });
  await settle();
  expect(notices.errors).toHaveLength(1);
});

test("an older commit's line offers to load the graph up to it, then hands it over", async () => {
  const loaded = vi.fn();
  commands.graphLoadTo.mockResolvedValue({ length: {}, too_old: false });
  render(<OlderCommit repoId={3} oid={hit(9, null).oid} limit={1000} onLoaded={loaded} />);
  expect(screen.getByText("This commit is older than the 1,000 commits the graph shows.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: LOAD_UP_TO }));
  expect(commands.graphLoadTo).toHaveBeenCalledWith(3, hit(9, null).oid, expect.any(String));
  expect(screen.getByRole("button", { name: "Loading the graph…" })).toBeTruthy();
  await settle();
  expect(loaded).toHaveBeenCalledWith(hit(9, null).oid);
});

test("a commit past the largest limit stays in the details, and the line says why", async () => {
  const loaded = vi.fn();
  commands.graphLoadTo.mockResolvedValue({ length: {}, too_old: true });
  render(<OlderCommit repoId={3} oid={hit(9, null).oid} limit={1000} onLoaded={loaded} />);
  fireEvent.click(screen.getByRole("button", { name: LOAD_UP_TO }));
  await settle();
  expect(screen.getByText(TOO_OLD)).toBeTruthy();
  expect(TOO_OLD).toContain("100,000");
  expect(screen.queryByRole("button", { name: LOAD_UP_TO })).toBeNull();
  expect(loaded).not.toHaveBeenCalled();
});

test("leaving an older commit while it loads cancels the load", async () => {
  commands.graphLoadTo.mockImplementation(() => new Promise(() => {}));
  const { unmount } = render(<OlderCommit repoId={3} oid={hit(9, null).oid} limit={1000} onLoaded={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: LOAD_UP_TO }));
  const opId = commands.graphLoadTo.mock.calls[0][2];
  unmount();
  expect(commands.opCancel).toHaveBeenCalledWith(opId);
});
