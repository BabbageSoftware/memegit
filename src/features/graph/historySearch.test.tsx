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
  graphLen: vi.fn(),
  graphIndexesOf: vi.fn(),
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
import { endLine } from "./limitText";
import { LOAD_UP_TO, NOT_IN_HISTORY, OlderCommit, tooOld } from "./OlderCommit";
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

/** Where a commit is: at row `index` (or none), in a graph whose walk is `complete` or not. */
function where(index: number | null, complete = true, generation = 1) {
  return { generation, index, past_limit: index === null, outside_scope: false, needs_exact: false, complete };
}

/** Tells every progress listener that graph `generation` in `scope` knows rows. */
function tell(generation: number, complete: boolean, scope: GraphProgress["scope"] = "All", limit = 1000) {
  return act(async () => {
    for (const l of progress.listeners) l({ payload: { id: 3, generation, known: 10, complete, truncated: true, scope, limit, email: null } as GraphProgress });
  });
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
  expect(button.getAttribute("title")).toBe("Search all history (⌥↓)");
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

test("⌥↓ in the field runs the search; ⌘↩ still steps to the next match; arrows and Enter pick a row", async () => {
  vi.useFakeTimers();
  const { input, handle } = renderBox();
  await type(input, "fix");
  // ⌘↩ keeps the instant search's meaning: the next loaded match.
  fireEvent.keyDown(input, { key: "Enter", metaKey: true });
  expect(handle.showRow).toHaveBeenCalledWith(2, 1);
  expect(asks).toHaveLength(0);
  fireEvent.keyDown(input, { key: "ArrowDown", altKey: true });
  expect(asks).toHaveLength(1);
  asks[0].resolve(page([hit(1, 4), hit(2, null)]));
  await settle();
  // While listed, the field is the list's combobox.
  const box = screen.getByRole("combobox", { name: "Search commits" });
  expect(box.getAttribute("aria-expanded")).toBe("true");
  expect(box.getAttribute("aria-controls")).toBe(screen.getByRole("listbox").id);
  commands.graphIndexOf.mockResolvedValue(where(4));
  fireEvent.keyDown(input, { key: "ArrowDown" });
  expect(screen.getAllByRole("option")[0].getAttribute("aria-selected")).toBe("true");
  expect(box.getAttribute("aria-activedescendant")).toBe(screen.getAllByRole("option")[0].id);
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
  commands.graphIndexOf.mockResolvedValueOnce(where(0));
  fireEvent.click(screen.getAllByRole("option")[0]);
  await settle();
  expect(handle.reveal).toHaveBeenCalledWith(hit(1, 0).oid);
  expect(older).not.toHaveBeenCalled();

  commands.graphIndexOf.mockResolvedValueOnce(where(null));
  fireEvent.click(screen.getAllByRole("option")[1]);
  await settle();
  expect(older).toHaveBeenCalledWith(hit(2, null).oid, 1000, "All");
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
  const told = (scope: GraphProgress["scope"], generation: number) => {
    // The instant search asks again in the new graph, which answers with its generation.
    commands.graphSearch.mockImplementation(() => Promise.resolve({ ...matches(true, scope), generation }));
    return tell(generation, false, scope);
  };
  await told("All", 2);
  expect(commands.opCancel).not.toHaveBeenCalled();
  await told("CurrentBranch", 3);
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
  commands.graphLoadTo.mockResolvedValue({ length: {}, outcome: "Loaded", most: 100000 });
  render(<OlderCommit repoId={3} oid={hit(9, null).oid} limit={1000} scope="All" onScopeChanged={vi.fn()} onLoaded={loaded} />);
  expect(screen.getByText("This commit is older than the 1,000 commits the graph shows.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: LOAD_UP_TO }));
  expect(commands.graphLoadTo).toHaveBeenCalledWith(3, hit(9, null).oid, expect.any(String));
  expect(screen.getByRole("button", { name: "Loading the graph…" })).toBeTruthy();
  await settle();
  expect(loaded).toHaveBeenCalledWith(hit(9, null).oid);
});

test("a commit past the largest limit stays in the details, and the line says why", async () => {
  const loaded = vi.fn();
  commands.graphLoadTo.mockResolvedValue({ length: {}, outcome: "TooOld", most: 100000 });
  render(<OlderCommit repoId={3} oid={hit(9, null).oid} limit={1000} scope="All" onScopeChanged={vi.fn()} onLoaded={loaded} />);
  fireEvent.click(screen.getByRole("button", { name: LOAD_UP_TO }));
  await settle();
  expect(screen.getByText(tooOld(100000))).toBeTruthy();
  expect(tooOld(100000)).toContain("100,000");
  expect(screen.queryByRole("button", { name: LOAD_UP_TO })).toBeNull();
  expect(loaded).not.toHaveBeenCalled();
});

test("leaving an older commit while it loads cancels the load", async () => {
  commands.graphLoadTo.mockImplementation(() => new Promise(() => {}));
  const { unmount } = render(<OlderCommit repoId={3} oid={hit(9, null).oid} limit={1000} scope="All" onScopeChanged={vi.fn()} onLoaded={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: LOAD_UP_TO }));
  const opId = commands.graphLoadTo.mock.calls[0][2];
  unmount();
  expect(commands.opCancel).toHaveBeenCalledWith(opId);
});

test("a commit picked while the graph is being rebuilt waits for the walk, then is selected there", async () => {
  vi.useFakeTimers();
  const { input, handle, older } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  asks[0].resolve(page([hit(1, 0)]));
  await settle();
  // A rebuild: generation 2 walks and has not reached the commit yet.
  commands.graphIndexOf.mockResolvedValueOnce(where(null, false, 2));
  commands.graphLen.mockResolvedValue({ generation: 2, known: 5, complete: false });
  fireEvent.click(screen.getByRole("option"));
  await settle();
  expect(older).not.toHaveBeenCalled();
  expect(handle.reveal).not.toHaveBeenCalled();
  commands.graphIndexOf.mockResolvedValueOnce(where(0, true, 2));
  commands.graphSearch.mockImplementation(() => Promise.resolve({ ...matches(true), generation: 2 }));
  await tell(2, true);
  await settle();
  expect(handle.reveal).toHaveBeenCalledWith(hit(1, 0).oid);
  expect(older).not.toHaveBeenCalled();
});

test("a commit the finished graph does not hold, after a rebuild, opens its details", async () => {
  vi.useFakeTimers();
  const { input, handle, older } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  asks[0].resolve(page([hit(1, null)]));
  await settle();
  commands.graphIndexOf.mockResolvedValueOnce(where(null, false, 1)).mockResolvedValueOnce(where(null, true, 1));
  // The walk has ended by the time the box listens: found so by asking.
  commands.graphLen.mockResolvedValue({ generation: 1, known: 10, complete: true });
  fireEvent.click(screen.getByRole("option"));
  await settle();
  await settle();
  expect(older).toHaveBeenCalledWith(hit(1, null).oid, 1000, "All");
  expect(handle.reveal).not.toHaveBeenCalled();
});

test("the marks and the limit follow the graph of the same scope", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  asks[0].resolve(page([hit(1, null), hit(2, null)]));
  await settle();
  expect(screen.getAllByRole("option")[0].textContent).toContain(NOT_LOADED);
  // The limit raised to 5,000: commit 1 is loaded now.
  commands.graphIndexesOf.mockResolvedValue({ generation: 2, complete: true, rows: [700, null] });
  commands.graphSearch.mockImplementation(() => Promise.resolve({ ...matches(true), generation: 2, limit: 5000 }));
  await tell(2, true, "All", 5000);
  await settle();
  expect(commands.graphIndexesOf).toHaveBeenCalledWith(3, [hit(1, null).oid, hit(2, null).oid]);
  const options = screen.getAllByRole("option");
  expect(options[0].textContent).not.toContain(NOT_LOADED);
  expect(options[1].querySelector("[title]")?.getAttribute("title")).toBe("Older than the 5,000 commits the graph shows");
});

test("a commit a later page repeats is listed once", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  asks[0].resolve(page([hit(1, null), hit(2, null)], true));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Show more" }));
  asks[1].resolve(page([hit(2, null), hit(3, null)], true));
  await settle();
  expect(screen.getAllByRole("option").map((o) => o.textContent?.slice(0, 5))).toEqual(["fix 1", "fix 2", "fix 3"]);
  // The next page starts after every match the pages held, the repeat included.
  fireEvent.click(screen.getByRole("button", { name: "Show more" }));
  expect(asks[2].args[2]).toBe(4);
});

test("a text the core refuses is said under the field in its sentence, not as a notice", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "é".repeat(513));
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  const sentence = "Search all history takes at most 1,024 bytes of text.";
  asks[0].reject({ kind: "SearchTextRefused", message: sentence, detail: null });
  await settle();
  expect(screen.getByText(sentence)).toBeTruthy();
  expect(notices.errors).toEqual([]);
});

test("any other error of the first page is a notice, not a line under the field", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  const sentence = "A repository read stopped unexpectedly.";
  asks[0].reject({ kind: "Internal", message: sentence, detail: null });
  await settle();
  expect(notices.errors).toHaveLength(1);
  expect(screen.queryByText(sentence)).toBeNull();
});

test("a commit no longer in the history is said to be so", async () => {
  commands.graphLoadTo.mockResolvedValue({ length: {}, outcome: "NotInHistory", most: 100000 });
  render(<OlderCommit repoId={3} oid={hit(9, null).oid} limit={1000} scope="All" onScopeChanged={vi.fn()} onLoaded={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: LOAD_UP_TO }));
  await settle();
  expect(screen.getByText(NOT_IN_HISTORY)).toBeTruthy();
  expect(screen.queryByRole("button", { name: LOAD_UP_TO })).toBeNull();
});

test("a load that fails is told as a failed command is", async () => {
  commands.graphLoadTo.mockRejectedValue({ kind: "Io", message: "Commit abc is missing from the repository.", detail: null });
  render(<OlderCommit repoId={3} oid={hit(9, null).oid} limit={1000} scope="All" onScopeChanged={vi.fn()} onLoaded={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: LOAD_UP_TO }));
  await settle();
  expect(notices.errors).toHaveLength(1);
  expect(screen.getByRole("button", { name: LOAD_UP_TO })).toBeTruthy();
});

test("the end line says when the limit is raised for this tab", () => {
  expect(endLine("All", 5000, true)).toBe("Showing the newest 5,000 commits, loaded for this tab. Change the limit in Settings.");
  expect(endLine("CurrentBranch", 5000, true)).toBe("Showing the newest 5,000 commits of this branch, loaded for this tab. Change the limit in Settings.");
  expect(endLine("Mine", 5000, true)).toBe("Showing your commits among the newest 5,000, loaded for this tab. Change the limit in Settings.");
  expect(endLine("All", 1000)).toBe("Showing the newest 1,000 commits. Change the limit in Settings.");
});

/** Lists one match not loaded, then picks it while generation 2 of the graph is still walking. */
async function pickDuringRebuild() {
  const box = renderBox();
  await type(box.input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  asks[0].resolve(page([hit(1, null)]));
  await settle();
  commands.graphIndexOf.mockResolvedValue(where(0, false, 2));
  commands.graphIndexOf.mockResolvedValueOnce(where(null, false, 2));
  commands.graphLen.mockResolvedValue({ generation: 2, known: 5, complete: false });
  fireEvent.click(screen.getByRole("option"));
  await settle();
  return box;
}

/** Ends generation 2's walk with the commit at row 0, and checks nothing follows the pick. */
async function walkEndsWithoutAnEffect(box: { handle: GraphHandle; older: ReturnType<typeof vi.fn> }) {
  commands.graphSearch.mockImplementation(() => Promise.resolve({ ...matches(true), generation: 2 }));
  await tell(2, true);
  await settle();
  expect(box.handle.reveal).not.toHaveBeenCalled();
  expect(box.older).not.toHaveBeenCalled();
  expect(commands.graphIndexOf).toHaveBeenCalledTimes(1);
}

test("Escape ends a pick that waits for the graph's walk", async () => {
  vi.useFakeTimers();
  const box = await pickDuringRebuild();
  fireEvent.keyDown(box.input, { key: "Escape" });
  await walkEndsWithoutAnEffect(box);
});

test("typing ends a pick that waits for the graph's walk", async () => {
  vi.useFakeTimers();
  const box = await pickDuringRebuild();
  fireEvent.change(box.input, { target: { value: "fixes" } });
  await walkEndsWithoutAnEffect(box);
});

test("Close ends a pick that waits for the graph's walk", async () => {
  vi.useFakeTimers();
  const box = await pickDuringRebuild();
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await walkEndsWithoutAnEffect(box);
});

test("another scope ends a pick that waits for the graph's walk", async () => {
  vi.useFakeTimers();
  const box = await pickDuringRebuild();
  commands.graphSearch.mockImplementation(() => Promise.resolve({ ...matches(true, "CurrentBranch"), generation: 3 }));
  await tell(3, false, "CurrentBranch");
  await tell(3, true, "CurrentBranch");
  await settle();
  expect(box.handle.reveal).not.toHaveBeenCalled();
  expect(box.older).not.toHaveBeenCalled();
  expect(commands.graphIndexOf).toHaveBeenCalledTimes(1);
});

test("an older commit's line closes when the graph's scope changes", async () => {
  const onScopeChanged = vi.fn();
  render(<OlderCommit repoId={3} oid={hit(9, null).oid} limit={1000} scope="All" onScopeChanged={onScopeChanged} onLoaded={vi.fn()} />);
  await settle();
  await tell(2, false, "All");
  expect(onScopeChanged).not.toHaveBeenCalled();
  await tell(3, false, "Mine");
  expect(onScopeChanged).toHaveBeenCalledTimes(1);
});

test("a graph that completes during Show more has its marks read once the page is in", async () => {
  vi.useFakeTimers();
  const { input } = renderBox();
  await type(input, "fix");
  fireEvent.click(screen.getByRole("button", { name: SEARCH_ALL }));
  asks[0].resolve(page([hit(1, null)], true));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Show more" }));
  // The limit is raised to 5,000 while the page is searched.
  commands.graphSearch.mockImplementation(() => Promise.resolve({ ...matches(true), generation: 2, limit: 5000 }));
  await tell(2, true, "All", 5000);
  expect(commands.graphIndexesOf).not.toHaveBeenCalled();
  commands.graphIndexesOf.mockResolvedValue({ generation: 2, complete: true, rows: [700, null] });
  asks[1].resolve(page([hit(2, null)]));
  await settle();
  await settle();
  expect(commands.graphIndexesOf).toHaveBeenCalledWith(3, [hit(1, null).oid, hit(2, null).oid]);
  const options = screen.getAllByRole("option");
  expect(options[0].textContent).not.toContain(NOT_LOADED);
  expect(options[1].querySelector("[title]")?.getAttribute("title")).toBe("Older than the 5,000 commits the graph shows");
});
