/**
 * Tests of the graph's row cache (`rowCache.ts`) with a stand-in fetch: pages asked for once,
 * look-ahead, generations, slots and timeouts, retries, short pages and the bound on pages kept.
 */
import { expect, test, vi } from "vitest";
import type { GraphPage, GraphRow } from "../../ipc/bindings";
import { createRowCache, MAX_IN_FLIGHT, MAX_LEFT, MAX_PAGES, PAGE_SIZE, REQUEST_TIMEOUT_MS, RETRY_MS } from "./rowCache";

function row(index: number, tag = "a"): GraphRow {
  return {
    oid: `${tag}${index}`,
    lane: 0,
    color: 0,
    edges: [],
    is_merge: false,
    summary: `commit ${index}`,
    author: "me",
    time: 0,
    refs: [],
  };
}

const page = (rows: GraphRow[], generation = 0): GraphPage => ({ generation, rows });

/**
 * A fetch whose replies the test releases by hand. The graph that answers is the one
 * current when the reply is released: `current.generation`, rows tagged `current.tag`.
 */
function manualFetch(total = 100_000, current: { generation: number; tag: string; total?: number } = { generation: 0, tag: "a" }) {
  const pending: { start: number; end: number; resolve: () => void; reject: (e: unknown) => void }[] = [];
  const fetch = vi.fn((_id: number, start: number, end: number) => {
    return new Promise<GraphPage>((resolve, reject) => {
      pending.push({
        start,
        end,
        resolve: () => {
          const rows = [];
          for (let i = start; i < Math.min(end, current.total ?? total); i++) rows.push(row(i, current.tag));
          resolve(page(rows, current.generation));
        },
        reject,
      });
    });
  });
  const flush = async () => {
    while (pending.length) pending.shift()!.resolve();
    await new Promise((r) => setTimeout(r, 0));
  };
  return { fetch, pending, flush };
}

const ranges = (fetch: ReturnType<typeof vi.fn>) => fetch.mock.calls.map(([, s, e]) => [s, e]);

test("rowCache requests each page once and serves from memory after", async () => {
  const { fetch, flush } = manualFetch();
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  cache.ensure(0, 30);
  cache.ensure(0, 30); // still on its way: not asked again
  expect(cache.get(5)).toBeUndefined();
  await flush();
  const calls = fetch.mock.calls.length;
  cache.ensure(0, 30);
  cache.ensure(10, 40);
  expect(fetch.mock.calls.length).toBe(calls);
  expect(cache.get(5)?.oid).toBe("a5");
  expect(cache.get(PAGE_SIZE + 3)?.oid).toBe(`a${PAGE_SIZE + 3}`);
  expect(fetch).toHaveBeenCalledWith(1, 0, PAGE_SIZE);
});

test("rowCache.ensure prefetches one page either side", () => {
  const { fetch } = manualFetch();
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  cache.ensure(5 * PAGE_SIZE + 10, 5 * PAGE_SIZE + 40);
  expect(ranges(fetch).sort((a, b) => a[0] - b[0])).toEqual([
    [4 * PAGE_SIZE, 5 * PAGE_SIZE],
    [5 * PAGE_SIZE, 6 * PAGE_SIZE],
    [6 * PAGE_SIZE, 7 * PAGE_SIZE],
  ]);
});

test("rowCache never asks past the rows known", () => {
  const { fetch } = manualFetch();
  const cache = createRowCache(1, fetch);
  cache.setKnown(PAGE_SIZE + 1);
  cache.ensure(0, 40);
  expect(ranges(fetch)).toEqual([
    [0, PAGE_SIZE],
    [PAGE_SIZE, 2 * PAGE_SIZE],
  ]);
});

test("invalidate drops pages and refetches the visible range", async () => {
  const { fetch, flush } = manualFetch();
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  cache.ensure(0, 30);
  await flush();
  fetch.mockClear();
  cache.invalidate();
  expect(cache.get(3)).toBeUndefined();
  expect(ranges(fetch)).toEqual([
    [0, PAGE_SIZE],
    [PAGE_SIZE, 2 * PAGE_SIZE],
  ]);
  await flush();
  expect(cache.get(3)?.oid).toBe("a3");
});

test("a reply from an older generation is dropped; its page is asked for again at once, and after a second such reply only after the backoff", async () => {
  vi.useFakeTimers();
  try {
    const current = { generation: 4, tag: "old" };
    const { fetch, pending } = manualFetch(100_000, current);
    const onRows = vi.fn();
    const cache = createRowCache(1, fetch, { onRows });
    cache.setKnown(100_000);
    cache.setGeneration(5);
    cache.ensure(0, 30);
    const page0 = () => ranges(fetch).filter(([s]) => s === 0).length;
    expect(page0()).toBe(1);
    // The core answers from generation 4 (its progress came before the new graph was installed).
    pending.splice(0).forEach((p) => p.resolve());
    await vi.advanceTimersByTimeAsync(0);
    expect(cache.get(3)).toBeUndefined();
    expect(cache.view(0, 30).row(3)).toBeUndefined();
    // Asked again at once, with no `ensure`.
    expect(page0()).toBe(2);
    // The second answer is old too: now the page waits out the backoff.
    pending.splice(0).forEach((p) => p.resolve());
    await vi.advanceTimersByTimeAsync(RETRY_MS - 1);
    expect(page0()).toBe(2);
    current.generation = 5;
    current.tag = "new";
    await vi.advanceTimersByTimeAsync(1);
    expect(page0()).toBe(3);
    pending.splice(0).forEach((p) => p.resolve());
    await vi.advanceTimersByTimeAsync(0);
    expect(cache.get(3)?.oid).toBe("new3");
    expect(onRows).toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

test("a dropped reply from an older generation gives its slot to another page wanted", async () => {
  const current = { generation: 4, tag: "old" };
  const { fetch, pending } = manualFetch(100_000, current);
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  cache.setGeneration(5);
  // Six pages wanted: four asked for, two waiting for a slot.
  cache.ensure(PAGE_SIZE, 5 * PAGE_SIZE);
  expect(fetch).toHaveBeenCalledTimes(MAX_IN_FLIGHT);
  // Page 1 answered old: asked again at once; answered old again: it rests, and its slot goes
  // to page 5, which was waiting.
  pending.shift()!.resolve();
  await new Promise((r) => setTimeout(r, 0));
  expect(fetch).toHaveBeenCalledTimes(MAX_IN_FLIGHT + 1);
  expect(fetch).toHaveBeenLastCalledWith(1, PAGE_SIZE, 2 * PAGE_SIZE);
  pending.pop()!.resolve();
  await new Promise((r) => setTimeout(r, 0));
  expect(fetch).toHaveBeenCalledTimes(MAX_IN_FLIGHT + 2);
  expect(fetch).toHaveBeenLastCalledWith(1, 5 * PAGE_SIZE, 6 * PAGE_SIZE);
  cache.dispose();
});

test("a request with no answer for a while frees its slot: the other pages wanted are asked for, and it is asked again after the backoff", async () => {
  vi.useFakeTimers();
  try {
    const answers: ((p: GraphPage) => void)[] = [];
    const fetch = vi.fn((_id: number, start: number, end: number) =>
      start < MAX_IN_FLIGHT * PAGE_SIZE
        ? new Promise<GraphPage>((resolve) => answers.push(resolve))
        : Promise.resolve(page(Array.from({ length: end - start }, (_, i) => row(start + i)))),
    );
    const cache = createRowCache(1, fetch);
    cache.setKnown(100_000);
    cache.setGeneration(0);
    // Pages 0..5 wanted; the first four never answer.
    cache.ensure(0, 5 * PAGE_SIZE);
    expect(fetch).toHaveBeenCalledTimes(MAX_IN_FLIGHT);
    await vi.advanceTimersByTimeAsync(REQUEST_TIMEOUT_MS);
    expect(ranges(fetch)).toContainEqual([4 * PAGE_SIZE, 5 * PAGE_SIZE]);
    expect(cache.get(4 * PAGE_SIZE + 1)?.oid).toBe(`a${4 * PAGE_SIZE + 1}`);
    const before = ranges(fetch).filter(([s]) => s === 0).length;
    await vi.advanceTimersByTimeAsync(RETRY_MS);
    expect(ranges(fetch).filter(([s]) => s === 0).length).toBe(before + 1);
    // A late answer to the first request is still taken.
    answers[0](page(Array.from({ length: PAGE_SIZE }, (_, i) => row(i))));
    await vi.advanceTimersByTimeAsync(0);
    expect(cache.get(3)?.oid).toBe("a3");
  } finally {
    vi.useRealTimers();
  }
});

test("a new generation refetches the range in view and keeps the old rows until it is covered", async () => {
  const current = { generation: 0, tag: "old" };
  const { fetch, pending, flush } = manualFetch(100_000, current);
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  cache.setGeneration(0);
  cache.ensure(3 * PAGE_SIZE + 10, 3 * PAGE_SIZE + 40);
  await flush();
  expect(cache.view(3 * PAGE_SIZE + 10, 3 * PAGE_SIZE + 40).row(3 * PAGE_SIZE + 12)?.oid).toBe(`old${3 * PAGE_SIZE + 12}`);

  fetch.mockClear();
  current.generation = 1;
  current.tag = "new";
  cache.setGeneration(1);
  expect(cache.generation()).toBe(1);
  expect(cache.get(3 * PAGE_SIZE + 12)).toBeUndefined();
  expect(ranges(fetch)).toEqual([
    [3 * PAGE_SIZE, 4 * PAGE_SIZE],
    [4 * PAGE_SIZE, 5 * PAGE_SIZE],
    [2 * PAGE_SIZE, 3 * PAGE_SIZE],
  ]);
  // Until the new rows arrive, the old ones are drawn, all from the old generation.
  let v = cache.view(3 * PAGE_SIZE + 10, 3 * PAGE_SIZE + 40);
  expect(v.stale).toBe(true);
  expect(v.row(3 * PAGE_SIZE + 12)?.oid).toBe(`old${3 * PAGE_SIZE + 12}`);
  // Only a look-ahead page has arrived: the range in view is not covered yet.
  pending.splice(1, 1)[0].resolve();
  await new Promise((r) => setTimeout(r, 0));
  expect(cache.view(3 * PAGE_SIZE + 10, 3 * PAGE_SIZE + 40).stale).toBe(true);
  await flush();
  v = cache.view(3 * PAGE_SIZE + 10, 3 * PAGE_SIZE + 40);
  expect(v.stale).toBe(false);
  expect(v.row(3 * PAGE_SIZE + 12)?.oid).toBe(`new${3 * PAGE_SIZE + 12}`);
});

test("a reply from a newer generation moves the cache to it", async () => {
  const current = { generation: 0, tag: "old" };
  const { fetch, pending, flush } = manualFetch(100_000, current);
  const onNewerGeneration = vi.fn();
  const cache = createRowCache(1, fetch, { onNewerGeneration });
  cache.setKnown(100_000);
  cache.setGeneration(0);
  cache.ensure(0, 30);
  await flush();
  cache.ensure(10 * PAGE_SIZE, 10 * PAGE_SIZE + 30);
  current.generation = 2;
  current.tag = "new";
  pending.shift()!.resolve();
  await new Promise((r) => setTimeout(r, 0));
  expect(onNewerGeneration).toHaveBeenCalledWith(2);
  expect(cache.generation()).toBe(2);
  expect(cache.get(3)).toBeUndefined();
  await flush();
  expect(cache.get(10 * PAGE_SIZE + 3)?.oid).toBe(`new${10 * PAGE_SIZE + 3}`);
});

test("a page that arrived short is fetched again once more rows are known", async () => {
  let total = 100;
  const { fetch, flush } = manualFetch(Infinity);
  fetch.mockImplementation((_id, start, end) => {
    const rows = [];
    for (let i = start; i < Math.min(end, total); i++) rows.push(row(i));
    return Promise.resolve(page(rows));
  });
  const cache = createRowCache(1, fetch);
  cache.setKnown(100);
  cache.ensure(0, 30);
  await flush();
  expect(cache.get(99)).toBeDefined();
  cache.ensure(0, 30);
  expect(fetch).toHaveBeenCalledTimes(1);
  total = PAGE_SIZE + 200;
  cache.setKnown(total);
  cache.ensure(0, 30);
  await flush();
  expect(cache.get(PAGE_SIZE - 50)?.oid).toBe(`a${PAGE_SIZE - 50}`);
});

test("the cache keeps a bounded number of pages", async () => {
  const { fetch, flush } = manualFetch();
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  for (let page = 0; page < MAX_PAGES * 3; page++) {
    cache.ensure(page * PAGE_SIZE, page * PAGE_SIZE + 30);
    await flush();
  }
  let held = 0;
  for (let page = 0; page < MAX_PAGES * 3 + 1; page++) if (cache.get(page * PAGE_SIZE)) held++;
  expect(held).toBeLessThanOrEqual(MAX_PAGES);
  // The range last asked for is always kept.
  expect(cache.get((MAX_PAGES * 3 - 1) * PAGE_SIZE)).toBeDefined();
});

test("a fast sweep asks for few pages and serves the last window first", async () => {
  const { fetch, pending, flush } = manualFetch();
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  // Replies are held while the view crosses 50 pages, one per frame.
  for (let page = 0; page < 50; page++) cache.ensure(page * PAGE_SIZE + 10, page * PAGE_SIZE + 40);
  expect(fetch.mock.calls.length).toBeLessThanOrEqual(MAX_IN_FLIGHT + 3);
  // As the held replies come back, the next requests are the last window, visible page first.
  fetch.mockClear();
  const held = pending.splice(0);
  for (const p of held) p.resolve();
  await new Promise((r) => setTimeout(r, 0));
  expect(ranges(fetch)).toEqual([
    [49 * PAGE_SIZE, 50 * PAGE_SIZE],
    [50 * PAGE_SIZE, 51 * PAGE_SIZE],
    [48 * PAGE_SIZE, 49 * PAGE_SIZE],
  ]);
  await flush();
  expect(cache.get(49 * PAGE_SIZE + 20)).toBeDefined();
});

test("a page that keeps failing is reported once", async () => {
  vi.useFakeTimers();
  try {
    const onError = vi.fn();
    const fetch = vi.fn().mockRejectedValue({ kind: "Io", message: "gone" });
    const cache = createRowCache(1, fetch, { onError });
    cache.setKnown(100_000);
    for (let i = 0; i < 30; i++) {
      cache.ensure(0, 30);
      await vi.advanceTimersByTimeAsync(RETRY_MS / 3);
    }
    expect(onError).toHaveBeenCalledTimes(1);
    // Retried, but no faster than the backoff allows.
    expect(fetch.mock.calls.filter(([, s]) => s === 0).length).toBeLessThanOrEqual(11);
    expect(cache.get(0)).toBeUndefined();
  } finally {
    vi.useRealTimers();
  }
});

test("a failed page is retried after the backoff and the owner is asked to redraw", async () => {
  vi.useFakeTimers();
  try {
    const onError = vi.fn();
    const onRows = vi.fn();
    const fetch = vi.fn().mockRejectedValueOnce({ kind: "Internal", message: "x" }).mockResolvedValue(page([row(0)]));
    const cache = createRowCache(1, fetch, { onError, onRows });
    cache.setKnown(1);
    cache.ensure(0, 1);
    await vi.advanceTimersByTimeAsync(0);
    expect(onError).toHaveBeenCalledTimes(1);
    cache.ensure(0, 1);
    expect(fetch).toHaveBeenCalledTimes(1);
    // No further `ensure`: the backoff ends, the page is asked for again and arrives.
    await vi.advanceTimersByTimeAsync(RETRY_MS);
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(cache.get(0)?.oid).toBe("a0");
    expect(onRows).toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

test("dispose and invalidate stop pending retries", async () => {
  vi.useFakeTimers();
  try {
    const onRows = vi.fn();
    const fetch = vi.fn().mockRejectedValue({ kind: "Io", message: "gone" });
    const cache = createRowCache(1, fetch, { onRows, onError: () => {} });
    cache.setKnown(1);
    cache.ensure(0, 1);
    await vi.advanceTimersByTimeAsync(0);
    cache.dispose();
    await vi.advanceTimersByTimeAsync(RETRY_MS * 3);
    expect(onRows).not.toHaveBeenCalled();
    expect(fetch).toHaveBeenCalledTimes(1);

    const again = createRowCache(1, fetch, { onRows, onError: () => {} });
    again.setKnown(1);
    again.ensure(0, 1);
    await vi.advanceTimersByTimeAsync(0);
    fetch.mockClear();
    again.invalidate(); // asks again at once, with no timer left behind
    await vi.advanceTimersByTimeAsync(0);
    again.dispose();
    await vi.advanceTimersByTimeAsync(RETRY_MS * 3);
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(onRows).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

test("a new generation that knows few rows yet keeps the old rows that covered the view", async () => {
  const current: { generation: number; tag: string; total?: number } = { generation: 0, tag: "old" };
  const { fetch, flush } = manualFetch(100_000, current);
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  cache.setGeneration(0);
  cache.ensure(0, 26);
  await flush();
  // Generation 1 has laid out 5 rows: its first page arrives, short of the view.
  current.generation = 1;
  current.tag = "one";
  current.total = 5;
  cache.setKnown(5);
  cache.setGeneration(1);
  await flush();
  expect(cache.get(3)?.oid).toBe("one3");
  // Replaced again, still knowing no rows: generation 0's rows are still the ones to draw.
  cache.setKnown(0);
  cache.setGeneration(2);
  const v = cache.view(0, 26, 26);
  expect(v.stale).toBe(true);
  expect(v.row(12)?.oid).toBe("old12");
});

test("a view kept after the cache moves to a newer generation still answers with the rows it was made from", async () => {
  const current = { generation: 0, tag: "old" };
  const { fetch, flush } = manualFetch(100_000, current);
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  cache.setGeneration(0);
  cache.ensure(0, 30);
  await flush();
  const drawn = cache.view(0, 30);
  expect(drawn.row(3)?.oid).toBe("old3");
  current.generation = 1;
  current.tag = "new";
  cache.setGeneration(1);
  await flush();
  expect(cache.get(3)?.oid).toBe("new3");
  expect(drawn.row(3)?.oid).toBe("old3");
});

test("pages the view has left give their slots to the page in view: it is asked for at once, never twice (B268)", async () => {
  const { fetch, pending, flush } = manualFetch();
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  cache.setGeneration(0);
  // Every slot taken by pages 0..3, their replies held.
  cache.ensure(0, 3 * PAGE_SIZE);
  expect(fetch).toHaveBeenCalledTimes(MAX_IN_FLIGHT);
  fetch.mockClear();
  // A jump far away: the page in view goes out now, not after a reply of a page left behind.
  cache.ensure(50 * PAGE_SIZE + 10, 50 * PAGE_SIZE + 40);
  expect(ranges(fetch)).toEqual([[50 * PAGE_SIZE, 51 * PAGE_SIZE]]);
  // Back over a page left but still on its way: not asked again; its reply serves it.
  fetch.mockClear();
  cache.ensure(10, 40);
  expect(ranges(fetch).some(([s]) => s === 0)).toBe(false);
  await flush();
  expect(cache.get(20)).toBeDefined();
  expect(ranges(fetch)).toEqual([]);
  expect(pending).toHaveLength(0);
});

test("at most MAX_LEFT reads for pages left behind give up their slots: with that many out, the page in view waits for a slot (B268)", () => {
  const { fetch } = manualFetch();
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  cache.setGeneration(0);
  cache.ensure(0, 3 * PAGE_SIZE);
  expect(fetch).toHaveBeenCalledTimes(MAX_IN_FLIGHT);
  for (let jump = 1; jump <= MAX_LEFT; jump++) {
    fetch.mockClear();
    cache.ensure(jump * 50 * PAGE_SIZE + 10, jump * 50 * PAGE_SIZE + 40);
    expect(ranges(fetch)).toEqual([[jump * 50 * PAGE_SIZE, (jump * 50 + 1) * PAGE_SIZE]]);
  }
  // A third jump: MAX_LEFT reads are already out beside the slots.
  fetch.mockClear();
  const far = (MAX_LEFT + 1) * 50 * PAGE_SIZE;
  cache.ensure(far + 10, far + 40);
  expect(fetch).not.toHaveBeenCalled();
});

test("a reply frees only its own read's slot: a late reply of a left read that timed out leaves the new read of its page holding its slot (B268)", async () => {
  vi.useFakeTimers();
  try {
    const answers = new Map<number, ((p: GraphPage) => void)[]>();
    const fetch = vi.fn(
      (_id: number, start: number) =>
        new Promise<GraphPage>((resolve) => {
          const list = answers.get(start) ?? [];
          list.push(resolve);
          answers.set(start, list);
        }),
    );
    const answer = (p: number, k = 0) => answers.get(p * PAGE_SIZE)![k](page(Array.from({ length: PAGE_SIZE }, (_, i) => row(p * PAGE_SIZE + i))));
    const cache = createRowCache(1, fetch);
    cache.setKnown(100_000);
    cache.setGeneration(0);
    cache.ensure(0, 3 * PAGE_SIZE); // pages 0..3, every slot
    await vi.advanceTimersByTimeAsync(REQUEST_TIMEOUT_MS - 2000);
    cache.ensure(50 * PAGE_SIZE + 10, 50 * PAGE_SIZE + 40); // page 0 left; 50 asked
    for (const p of [1, 2, 3]) answer(p);
    await vi.advanceTimersByTimeAsync(0); // 51 and 49 asked: slots 50, 51, 49
    await vi.advanceTimersByTimeAsync(2000); // page 0's left read times out
    // A wide view: page 0 asked again (the 4th slot), 4 and 5 take the slots of 50 and 51.
    fetch.mockClear();
    cache.ensure(0, 6 * PAGE_SIZE);
    expect(ranges(fetch).map(([s]) => s / PAGE_SIZE)).toEqual([0, 4, 5]);
    fetch.mockClear();
    // The first read of page 0 answers late: it frees no slot, so the look-ahead page waits.
    answer(0, 0);
    await vi.advanceTimersByTimeAsync(0);
    expect(fetch).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});
