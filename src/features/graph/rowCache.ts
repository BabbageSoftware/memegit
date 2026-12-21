/**
 * The interface's window onto a repository's commit graph: rows are fetched from the
 * core a page at a time, kept in a bounded set of pages, and served from memory.
 *
 * Rows are addressed by index. Indexes belong to one generation of the graph; when the
 * core replaces the graph the owner calls {@link RowCache.invalidate}, which drops every
 * page and discards any reply still on its way.
 */
import type { GraphRow, RepoId } from "../../ipc/bindings";

/** Rows per request. */
export const PAGE_SIZE = 500;
/** Pages fetched beyond each end of the range asked for. */
export const LOOK_AHEAD_PAGES = 1;
/**
 * Pages kept in memory: the at most four a viewport and its look-ahead need, plus two
 * just left behind. A page of the 100,000-commit fixture is 586 KB as JSON (29 lines
 * per row on average), so this bounds the cache to about 3,000 rows.
 */
export const MAX_PAGES = 6;
/**
 * Requests on their way at once. A fast jump crosses many pages; only the pages still
 * wanted when a slot frees are asked for, the visible ones first.
 */
export const MAX_IN_FLIGHT = 4;
/** After a page fails, it is not asked for again for this long. */
export const RETRY_MS = 1000;

export type FetchRows = (id: RepoId, start: number, end: number) => Promise<GraphRow[]>;

export type RowCacheOptions = {
  /** Called after a page arrives, or when a failed page may be retried, so the owner can redraw. */
  onRows?: () => void;
  /**
   * Called when a request fails: once, until a page arrives again. A failed page is
   * retried after {@link RETRY_MS}.
   */
  onError?: (e: unknown) => void;
};

export type RowCache = {
  /** The row at `index`, if its page has arrived. */
  get(index: number): GraphRow | undefined;
  /**
   * Plans rows `start..end` and one page either side: the visible pages first, then the
   * look-ahead. Pages planned earlier and no longer wanted are not asked for.
   */
  ensure(start: number, end: number): void;
  /** Drops every page and every reply on its way, then fetches the last range ensured. */
  invalidate(): void;
  /**
   * Tells the cache how many rows the core knows. A page that arrived short, while the
   * core was still laying the graph out, is fetched again once more of it is known.
   */
  setKnown(known: number): void;
  /** Stops retry timers; replies still on their way are dropped. */
  dispose(): void;
};

type Page = { rows: GraphRow[]; used: number };

export function createRowCache(id: RepoId, fetch: FetchRows, options: RowCacheOptions = {}): RowCache {
  const pages = new Map<number, Page>();
  const inFlight = new Set<number>();
  /** Pages that failed, until they may be asked for again. */
  const resting = new Map<number, ReturnType<typeof setTimeout>>();
  // Replies are tagged with the epoch they were asked in; `invalidate` moves to the next.
  let epoch = 0;
  let known = Infinity;
  let clock = 0;
  /** The pages wanted now, in the order to ask for them. */
  let plan: number[] = [];
  let lastRange: [number, number] | null = null;
  /** A failure has been reported and no page has arrived since. */
  let reported = false;

  function isComplete(page: number, p: Page) {
    return p.rows.length >= Math.min(PAGE_SIZE, known - page * PAGE_SIZE);
  }

  function needs(page: number) {
    if (inFlight.has(page) || resting.has(page)) return false;
    const have = pages.get(page);
    return !have || !isComplete(page, have);
  }

  /** Asks for planned pages while a slot is free. */
  function pump() {
    for (const page of plan) {
      if (inFlight.size >= MAX_IN_FLIGHT) return;
      if (needs(page)) request(page);
    }
  }

  function request(page: number) {
    inFlight.add(page);
    const asked = epoch;
    const start = page * PAGE_SIZE;
    fetch(id, start, start + PAGE_SIZE).then(
      (rows) => {
        if (asked !== epoch) return;
        inFlight.delete(page);
        reported = false;
        // A page the view has moved past is not worth a slot in a full cache.
        if (plan.includes(page) || pages.size < MAX_PAGES) {
          pages.set(page, { rows, used: ++clock });
          evict();
        }
        pump();
        options.onRows?.();
      },
      (e) => {
        if (asked !== epoch) return;
        inFlight.delete(page);
        resting.set(
          page,
          setTimeout(() => {
            resting.delete(page);
            pump();
            options.onRows?.();
          }, RETRY_MS),
        );
        if (!reported) {
          reported = true;
          options.onError?.(e);
        }
        pump();
      },
    );
  }

  /** Drops the least recently used pages outside the plan. */
  function evict() {
    if (pages.size <= MAX_PAGES) return;
    const spare = [...pages.entries()]
      .filter(([page]) => !plan.includes(page))
      .sort((a, b) => a[1].used - b[1].used);
    for (const [page] of spare) {
      if (pages.size <= MAX_PAGES) break;
      pages.delete(page);
    }
  }

  function ensure(start: number, end: number) {
    lastRange = [start, end];
    const end_ = Math.min(end, known);
    if (end_ <= start) {
      plan = [];
      return;
    }
    const lastPage = Math.floor((known - 1) / PAGE_SIZE);
    const first = Math.floor(start / PAGE_SIZE);
    const last = Math.floor((end_ - 1) / PAGE_SIZE);
    plan = [];
    for (let page = first; page <= last; page++) plan.push(page);
    for (let k = 1; k <= LOOK_AHEAD_PAGES; k++) {
      if (last + k <= lastPage) plan.push(last + k);
      if (first - k >= 0) plan.push(first - k);
    }
    for (const page of plan) {
      const have = pages.get(page);
      if (have) have.used = ++clock;
    }
    pump();
  }

  function clearResting() {
    for (const timer of resting.values()) clearTimeout(timer);
    resting.clear();
  }

  return {
    get(index) {
      const page = pages.get(Math.floor(index / PAGE_SIZE));
      return page?.rows[index % PAGE_SIZE];
    },
    ensure,
    invalidate() {
      epoch++;
      pages.clear();
      inFlight.clear();
      clearResting();
      reported = false;
      if (lastRange) ensure(lastRange[0], lastRange[1]);
    },
    setKnown(n) {
      known = n;
    },
    dispose() {
      epoch++;
      inFlight.clear();
      clearResting();
      plan = [];
    },
  };
}
