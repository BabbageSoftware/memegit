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

export type FetchRows = (id: RepoId, start: number, end: number) => Promise<GraphRow[]>;

export type RowCacheOptions = {
  /** Called after a page arrives, so the owner can redraw. */
  onRows?: () => void;
  /** Called when a request fails. The page is asked for again by the next `ensure`. */
  onError?: (e: unknown) => void;
};

export type RowCache = {
  /** The row at `index`, if its page has arrived. */
  get(index: number): GraphRow | undefined;
  /** Makes sure rows `start..end` and one page either side are fetched or on their way. */
  ensure(start: number, end: number): void;
  /** Drops every page and every reply on its way, then fetches the last range ensured. */
  invalidate(): void;
  /**
   * Tells the cache how many rows the core knows. A page that arrived short, while the
   * core was still laying the graph out, is fetched again once more of it is known.
   */
  setKnown(known: number): void;
};

type Page = { rows: GraphRow[]; used: number };

export function createRowCache(id: RepoId, fetch: FetchRows, options: RowCacheOptions = {}): RowCache {
  const pages = new Map<number, Page>();
  const inFlight = new Set<number>();
  // Replies are tagged with the epoch they were asked in; `invalidate` moves to the next.
  let epoch = 0;
  let known = Infinity;
  let clock = 0;
  let wanted: { first: number; last: number } | null = null;
  let lastRange: [number, number] | null = null;

  function isComplete(page: number, p: Page) {
    return p.rows.length >= Math.min(PAGE_SIZE, known - page * PAGE_SIZE);
  }

  function request(page: number) {
    if (inFlight.has(page)) return;
    const have = pages.get(page);
    if (have && isComplete(page, have)) return;
    inFlight.add(page);
    const asked = epoch;
    const start = page * PAGE_SIZE;
    fetch(id, start, start + PAGE_SIZE).then(
      (rows) => {
        if (asked !== epoch) return;
        inFlight.delete(page);
        pages.set(page, { rows, used: ++clock });
        evict();
        options.onRows?.();
      },
      (e) => {
        if (asked !== epoch) return;
        inFlight.delete(page);
        options.onError?.(e);
      },
    );
  }

  /** Drops the least recently used pages outside the range last asked for. */
  function evict() {
    if (pages.size <= MAX_PAGES) return;
    const spare = [...pages.entries()]
      .filter(([page]) => !wanted || page < wanted.first || page > wanted.last)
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
      wanted = null;
      return;
    }
    const lastPage = Math.floor((known - 1) / PAGE_SIZE);
    const first = Math.max(0, Math.floor(start / PAGE_SIZE) - LOOK_AHEAD_PAGES);
    const last = Math.min(lastPage, Math.floor((end_ - 1) / PAGE_SIZE) + LOOK_AHEAD_PAGES);
    wanted = { first, last };
    for (let page = first; page <= last; page++) {
      const have = pages.get(page);
      if (have) have.used = ++clock;
      request(page);
    }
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
      if (lastRange) ensure(lastRange[0], lastRange[1]);
    },
    setKnown(n) {
      known = n;
    },
  };
}
