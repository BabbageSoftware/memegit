/**
 * The interface's window onto a repository's commit graph: rows are fetched from the
 * core a page at a time, kept in a bounded set of pages, and served from memory.
 *
 * Rows are addressed by index, and an index means something only within one generation
 * of the graph. Every reply says which generation answered it: an older one is dropped,
 * a newer one moves the cache to that generation. When the cache moves, the pages of the
 * generation on screen are kept aside, so the owner can keep drawing them until the new
 * generation's rows for the same range have arrived. The two are never mixed.
 */
import type { GraphPage, GraphRow, RepoId } from "../../ipc/bindings";

/** Rows per request. */
export const PAGE_SIZE = 200;
/** Pages fetched beyond each end of the range asked for. */
export const LOOK_AHEAD_PAGES = 1;
/**
 * Pages kept in memory: the at most four a viewport and its look-ahead need, plus two
 * just left behind. A page of the 100,000-commit fixture is about 234 KB as JSON (29
 * lines per row on average), so this bounds the cache to about 1,200 rows.
 */
export const MAX_PAGES = 6;
/**
 * Requests on their way at once. A fast jump crosses many pages; only the pages still
 * wanted when a slot frees are asked for, the visible ones first.
 */
export const MAX_IN_FLIGHT = 4;
/**
 * Requests for pages the view has left that may give up their slots to a page in view at
 * once: the core cannot stop a read on its way, so its answer still comes (and is taken if
 * the page is wanted again); this bounds how many such reads are out beside the slots.
 */
export const MAX_LEFT = 2;
/** After a page fails, it is not asked for again for this long. */
export const RETRY_MS = 1000;
/**
 * A request with no answer after this long gives its slot back, so slow answers never
 * block every slot; its page rests as a failed one does. A late answer is still taken.
 */
export const REQUEST_TIMEOUT_MS = 5000;

/** Asks the core for rows `start..end` of tab `id`'s graph (`graph_rows`); the answer says its generation. */
export type FetchRows = (id: RepoId, start: number, end: number) => Promise<GraphPage>;

/** What the owner hears from the cache; every callback is optional. */
export type RowCacheOptions = {
  /** Called after a page arrives, or when a failed page may be retried, so the owner can redraw. */
  onRows?: () => void;
  /**
   * Called when a request fails: once, until a page arrives again. A failed page is
   * retried after {@link RETRY_MS}.
   */
  onError?: (e: unknown) => void;
  /** A reply came from a generation newer than any seen; the cache has moved to it. */
  onNewerGeneration?: (generation: number) => void;
};

/** The rows to draw for a range: all from one generation, whatever the cache does after. */
export type RowView = {
  /** The row at an index, from the pages this view was made from; undefined where none arrived. */
  row: (index: number) => GraphRow | undefined;
  /** The rows are the previous generation's, kept until the current one's arrive. */
  stale: boolean;
  /** The current generation has every row of the range. */
  covered: boolean;
};

/**
 * One tab's pages of rows. A request goes out only for a planned page that is missing or
 * short, while one of `MAX_IN_FLIGHT` slots is free (requests that gave up their slot, timed
 * out or belong to an older epoch may still be out beside them), from `ensure`, a move of
 * generation, `invalidate`, or as answers and timers free a slot; `get` and `view` ask the core nothing, so a frame may call them freely.
 */
export type RowCache = {
  /** The row at `index` in the current generation, if its page has arrived. */
  get(index: number): GraphRow | undefined;
  /**
   * The rows to draw for `first..last`: the current generation's if it has every one of
   * them (up to `currentLast`, where the current generation ends), else the previous
   * generation's if those cover the range, else the current generation's with gaps.
   */
  view(first: number, last: number, currentLast?: number): RowView;
  /**
   * Plans rows `start..end` and one page either side: the visible pages first, then the
   * look-ahead. Pages planned earlier and no longer wanted are not asked for, and a request
   * still on its way for one gives its slot to a page in view (`MAX_LEFT`).
   */
  ensure(start: number, end: number): void;
  /** The newest generation seen; -1 before any. */
  generation(): number;
  /**
   * Moves to generation `g` if it is newer: the current pages are kept aside for drawing,
   * replies on their way are dropped unless they turn out to be of `g`, and the last
   * range planned is asked for again.
   */
  setGeneration(g: number): void;
  /** Drops the current generation's pages and requests on their way, then fetches the last range again. */
  invalidate(): void;
  /**
   * Tells the cache how many rows the core knows. A page that arrived short, while the
   * core was still laying the graph out, is fetched again once more of it is known.
   */
  setKnown(known: number): void;
  /** Stops retry timers; replies still on their way are dropped. */
  dispose(): void;
};

/** A page's rows (fewer than `PAGE_SIZE` when it arrived short or is the last), and when it was last planned or arrived (for eviction). */
type Page = { rows: GraphRow[]; used: number };

/** The row cache of tab `id`, fetching with `fetch` (the core's `graph_rows` in the app, a stand-in in tests). */
export function createRowCache(id: RepoId, fetch: FetchRows, options: RowCacheOptions = {}): RowCache {
  let pages = new Map<number, Page>();
  /** The previous generation's pages, while they may still be drawn. */
  let stale: Map<number, Page> | null = null;
  /** Pages whose request holds a slot, each with that request's own token. */
  const inFlight = new Map<number, object>();
  /** Pages the view left while their request was on its way, which gave up its slot (`MAX_LEFT`), with its token. */
  const left = new Map<number, object>();
  /** Pages asked for again at once in this epoch after an answer from an older graph. */
  const askedAgain = new Set<number>();
  /** Pages that failed, until they may be asked for again. */
  const resting = new Map<number, ReturnType<typeof setTimeout>>();
  /** The newest generation seen; the current pages are of it. */
  let generation = -1;
  // Requests are tagged with the epoch they were sent in; moving generation or
  // invalidating starts a new one, so the bookkeeping of older requests is ignored.
  let epoch = 0;
  /** Set by `dispose`: every answer and timer after it does nothing. */
  let disposed = false;
  /** Rows the core knows (`setKnown`); until told, pages are planned as if the graph had no end. */
  let known = Infinity;
  /** Counts plans and arrivals: a page's `used` is the clock when it was last wanted. */
  let clock = 0;
  /** The pages wanted now, in the order to ask for them. */
  let plan: number[] = [];
  /** How many of `plan`'s first pages are in view (the rest is the look-ahead). */
  let inView = 0;
  /** The range last planned: asked for again when the generation moves or the cache is invalidated. */
  let lastRange: [number, number] | null = null;
  /** A failure has been reported and no page has arrived since. */
  let reported = false;

  /** Whether page `page` holds every row the core knows for it. */
  function isComplete(page: number, p: Page) {
    return p.rows.length >= Math.min(PAGE_SIZE, known - page * PAGE_SIZE);
  }

  /** Whether page `page` is to be asked for: missing or short, and not on its way, left or resting. */
  function needs(page: number) {
    if (inFlight.has(page) || left.has(page) || resting.has(page)) return false;
    const have = pages.get(page);
    return !have || !isComplete(page, have);
  }

  /**
   * Asks for planned pages while a slot is free; a page in view may also take the slot of a
   * request for a page the view has left (at most `MAX_LEFT` such out at once).
   */
  function pump() {
    for (let k = 0; k < plan.length; k++) {
      const page = plan[k];
      if (!needs(page)) continue;
      if (inFlight.size >= MAX_IN_FLIGHT && !(k < inView && leaveOne())) return;
      request(page);
    }
  }

  /** Gives back the slot of one request whose page is no longer planned, if `MAX_LEFT` allows. */
  function leaveOne(): boolean {
    if (left.size >= MAX_LEFT) return false;
    for (const [page, read] of inFlight) {
      if (plan.includes(page)) continue;
      inFlight.delete(page);
      left.set(page, read);
      return true;
    }
    return false;
  }

  /** The page rests: not asked for again for {@link RETRY_MS}, then the owner may redraw. */
  function rest(page: number) {
    resting.set(
      page,
      setTimeout(() => {
        resting.delete(page);
        pump();
        options.onRows?.();
      }, RETRY_MS),
    );
  }

  /** Forgets the slot or the left place `read` holds for `page`, and only its own: a newer read of the page keeps its. */
  function done(page: number, read: object) {
    if (inFlight.get(page) === read) inFlight.delete(page);
    if (left.get(page) === read) left.delete(page);
  }

  function request(page: number) {
    // This read's own token: its reply or timeout frees what it holds, never a newer read's.
    const read = {};
    inFlight.set(page, read);
    const asked = epoch;
    const start = page * PAGE_SIZE;
    // One timer per request, none per frame: no answer in time gives the slot back.
    const late = setTimeout(() => {
      if (disposed || asked !== epoch) return;
      // A left request stops counting; its page may be asked for again.
      if (left.get(page) === read) {
        left.delete(page);
        return pump();
      }
      if (inFlight.get(page) !== read) return;
      inFlight.delete(page);
      if (!resting.has(page)) rest(page);
      pump();
    }, REQUEST_TIMEOUT_MS);
    fetch(id, start, start + PAGE_SIZE).then(
      (reply) => {
        clearTimeout(late);
        if (disposed) return;
        if (asked === epoch) done(page, read);
        // Rows of a replaced graph. A request sent before the cache moved held no slot of this
        // epoch, and the move asked for its page again. One sent after: the core answered from a
        // graph older than the one it said is in place (its progress came before the graph was
        // installed). The page is asked for again at once, once per generation; dropped again,
        // it rests as a failed one does, asked again after the backoff (the owner redraws then),
        // so this never loops.
        if (reply.generation < generation) {
          if (asked === epoch) {
            if (askedAgain.has(page)) {
              if (!resting.has(page)) rest(page);
            } else askedAgain.add(page);
            pump();
          }
          return;
        }
        if (reply.generation > generation) {
          moveTo(reply.generation);
          options.onNewerGeneration?.(reply.generation);
        }
        reported = false;
        // A page the view has moved past is not worth a slot in a full cache.
        if (plan.includes(page) || pages.size < MAX_PAGES) {
          pages.set(page, { rows: reply.rows, used: ++clock });
          evict();
        }
        pump();
        options.onRows?.();
      },
      (e) => {
        clearTimeout(late);
        if (disposed || asked !== epoch) return;
        done(page, read);
        if (!resting.has(page)) rest(page);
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

  /** Makes rows `start..end` (cut to `known`) the plan: their pages, then the look-ahead; marks the planned pages used. */
  function plan_(start: number, end: number) {
    lastRange = [start, end];
    const end_ = Math.min(end, known);
    plan = [];
    inView = 0;
    if (end_ <= start) return;
    const lastPage = Math.floor((known - 1) / PAGE_SIZE);
    const first = Math.floor(start / PAGE_SIZE);
    const last = Math.floor((end_ - 1) / PAGE_SIZE);
    for (let page = first; page <= last; page++) plan.push(page);
    inView = plan.length;
    for (let k = 1; k <= LOOK_AHEAD_PAGES; k++) {
      if (last + k <= lastPage) plan.push(last + k);
      if (first - k >= 0) plan.push(first - k);
    }
    for (const page of plan) {
      const have = pages.get(page);
      if (have) have.used = ++clock;
    }
  }

  function ensure(start: number, end: number) {
    plan_(start, end);
    pump();
  }

  function rowIn(set: Map<number, Page>, index: number) {
    return set.get(Math.floor(index / PAGE_SIZE))?.rows[index % PAGE_SIZE];
  }

  /** Whether the pages of `set` hold every row of `first..last`. */
  function covers(set: Map<number, Page>, first: number, last: number) {
    for (let i = first; i < last; i += PAGE_SIZE - (i % PAGE_SIZE)) {
      const page = set.get(Math.floor(i / PAGE_SIZE));
      const lastInPage = Math.min(last, (Math.floor(i / PAGE_SIZE) + 1) * PAGE_SIZE) - 1;
      if (!page || page.rows.length <= lastInPage % PAGE_SIZE) return false;
    }
    return true;
  }

  function clearResting() {
    for (const timer of resting.values()) clearTimeout(timer);
    resting.clear();
  }

  /** Starts a new epoch: requests on their way no longer hold slots or rest. */
  function restart() {
    epoch++;
    inFlight.clear();
    left.clear();
    askedAgain.clear();
    clearResting();
    reported = false;
  }

  /** Moves the cache to generation `g`: what is on screen is kept aside (`stale`) and a new epoch starts. */
  function moveTo(g: number) {
    // Keep what is on screen: the current pages if they cover the range in view, or the
    // older pages already kept aside if the current ones never did.
    // Checked against the whole range in view, not cut to the current generation's
    // length, which may still be 0 for a graph just started.
    const range = lastRange;
    if (pages.size > 0 && (!stale || (range && covers(pages, range[0], range[1])))) {
      stale = pages;
    }
    pages = new Map();
    generation = g;
    restart();
  }

  return {
    get: (index) => rowIn(pages, index),
    view(first, last, currentLast = last) {
      const current = covers(pages, first, currentLast);
      if (stale && !current && covers(stale, first, last)) {
        const old = stale;
        return { row: (i) => rowIn(old, i), stale: true, covered: false };
      }
      // The current generation is drawn from now on: the old rows are no longer needed.
      if (current) stale = null;
      // Held as they are now: a view kept after the cache moves on still answers with the
      // rows it was made from, never with another generation's at the same number.
      const now = pages;
      return { row: (i) => rowIn(now, i), stale: false, covered: current };
    },
    ensure,
    generation: () => generation,
    setGeneration(g) {
      if (g <= generation) return;
      moveTo(g);
      if (lastRange) ensure(lastRange[0], lastRange[1]);
    },
    invalidate() {
      pages.clear();
      restart();
      if (lastRange) ensure(lastRange[0], lastRange[1]);
    },
    setKnown(n) {
      known = n;
    },
    dispose() {
      disposed = true;
      restart();
      plan = [];
      stale = null;
    },
  };
}
