import { expect, test, vi } from "vitest";
import type { GraphRow } from "../../ipc/bindings";
import { createRowCache, MAX_PAGES, PAGE_SIZE } from "./rowCache";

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

/** A fetch whose replies the test releases by hand. */
function manualFetch(total = 100_000, tag = () => "a") {
  const pending: { start: number; end: number; resolve: () => void; reject: (e: unknown) => void }[] = [];
  const fetch = vi.fn((_id: number, start: number, end: number) => {
    return new Promise<GraphRow[]>((resolve, reject) => {
      const t = tag();
      pending.push({
        start,
        end,
        resolve: () => {
          const rows = [];
          for (let i = start; i < Math.min(end, total); i++) rows.push(row(i, t));
          resolve(rows);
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
  let generation = "old";
  const { fetch, pending, flush } = manualFetch(100_000, () => generation);
  const cache = createRowCache(1, fetch);
  cache.setKnown(100_000);
  cache.ensure(0, 30);
  await flush();
  expect(cache.get(3)?.oid).toBe("old3");

  // A request of the old graph is still on its way when the graph is replaced.
  cache.ensure(3 * PAGE_SIZE, 3 * PAGE_SIZE + 30);
  const stale = pending.splice(0);
  generation = "new";
  fetch.mockClear();
  cache.invalidate();
  expect(cache.get(3)).toBeUndefined();
  expect(ranges(fetch).sort((a, b) => a[0] - b[0])).toEqual([
    [2 * PAGE_SIZE, 3 * PAGE_SIZE],
    [3 * PAGE_SIZE, 4 * PAGE_SIZE],
    [4 * PAGE_SIZE, 5 * PAGE_SIZE],
  ]);
  // The old reply arrives late and is dropped.
  stale.forEach((p) => p.resolve());
  await new Promise((r) => setTimeout(r, 0));
  expect(cache.get(3 * PAGE_SIZE + 1)).toBeUndefined();
  await flush();
  expect(cache.get(3 * PAGE_SIZE + 1)?.oid).toBe(`new${3 * PAGE_SIZE + 1}`);
});

test("a page that arrived short is fetched again once more rows are known", async () => {
  let total = 100;
  const { fetch, flush } = manualFetch(Infinity);
  fetch.mockImplementation((_id, start, end) => {
    const rows = [];
    for (let i = start; i < Math.min(end, total); i++) rows.push(row(i));
    return Promise.resolve(rows);
  });
  const cache = createRowCache(1, fetch);
  cache.setKnown(100);
  cache.ensure(0, 30);
  await flush();
  expect(cache.get(99)).toBeDefined();
  cache.ensure(0, 30);
  expect(fetch).toHaveBeenCalledTimes(1);
  total = 700;
  cache.setKnown(700);
  cache.ensure(0, 30);
  await flush();
  expect(cache.get(450)?.oid).toBe("a450");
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

test("a failed page is reported and asked for again", async () => {
  const onError = vi.fn();
  const fetch = vi.fn().mockRejectedValueOnce({ kind: "Internal", message: "x" }).mockResolvedValue([row(0)]);
  const cache = createRowCache(1, fetch, { onError });
  cache.setKnown(1);
  cache.ensure(0, 1);
  await new Promise((r) => setTimeout(r, 0));
  expect(onError).toHaveBeenCalledTimes(1);
  cache.ensure(0, 1);
  await new Promise((r) => setTimeout(r, 0));
  expect(cache.get(0)?.oid).toBe("a0");
});
