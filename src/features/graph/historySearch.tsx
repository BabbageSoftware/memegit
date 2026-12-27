/**
 * The search of the whole history, offered by the search bar when the graph was cut at its
 * commit limit: the core walks every commit of the graph's scope (`graph_search_history`),
 * not only the loaded ones, and answers with the newest {@link HISTORY_PAGE} matches;
 * Show more asks for the next page, after the last match shown.
 *
 * Nothing starts it but the person (the bar's Search all history, or ⌥↓ / Alt+Down in
 * the field): typing stays the instant search of the loaded rows. Each search runs as an
 * operation of its own; typing, clearing the field, a new search, another scope and leaving
 * the tab end it at once (`op_cancel`), and its answer, if one still comes, is dropped.
 *
 * The results are listed under the bar, a virtual list of rows of fixed height: each row
 * shows the commit's subject and author (through `oneLine`), its date as the graph writes
 * it, its short id, and "Not loaded" when the graph has not loaded it. Each page reflects the
 * history when it was searched; a commit a later page repeats (the references moved) is
 * listed once. The marks and the limit they name follow the graph: each graph of the same
 * scope that completes (a reload, or the limit raised) marks the rows again
 * (`graph_indexes_of`).
 */
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { commands, type GraphScope, type HistoryHit, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onGraphProgress } from "../../ipc/events";
import { isMac } from "../../platform";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { relativeTime } from "./draw";
import { commitCount } from "./limitText";

/** The most matches one answer holds: the core's page. */
export const HISTORY_PAGE = 500;

/** The action that searches the whole history. */
export const SEARCH_ALL = "Search all history";

/**
 * The key that runs it from the search field: Option-↓ on macOS, Alt+Down elsewhere (the
 * combobox convention for opening a list). Every Enter of the field keeps the instant
 * search's meaning (the next or previous match).
 */
export const searchAllKey = () => (isMac() ? "⌥↓" : "Alt+Down");

/** Whether a key event is the key of {@link searchAllKey}. */
export function isSearchAllKey(e: { key: string; altKey?: boolean; metaKey?: boolean; ctrlKey?: boolean }): boolean {
  return e.key === "ArrowDown" && !!e.altKey && !e.metaKey && !e.ctrlKey;
}


/** Each result row's height, in pixels. */
export const RESULT_HEIGHT = 26;

/** The most rows the list shows at once; more scroll. */
const SHOWN_ROWS = 8;

/** Rows drawn beyond those in view, on each side. */
const OVERSCAN = 6;

/** What a search of the whole history has found so far, for the query it answers. */
export type History = {
  /** The text searched for. */
  query: string;
  /** The scope searched: the graph's when the search started. */
  scope: GraphScope;
  /** The graph's commit limit: a match with no row is older than its newest `limit` commits. */
  limit: number;
  /** The matches so far, newest first. */
  matches: HistoryHit[];
  /** Another page follows the matches shown. */
  more: boolean;
  /** Matches the pages so far held, repeats included: where the next page starts. */
  taken: number;
  /**
   * Why the core refused the text (one holding NUL, or longer than it takes), in its own
   * plain sentence, shown in the results line in place of a notice; null when it did not.
   */
  refused: string | null;
  /** A page is being searched for. */
  running: boolean;
};

/** What the search bar does with the search of the whole history. */
export type HistorySearch = {
  /** The search's state; null when none was asked for since the last clear. */
  history: History | null;
  /**
   * Searches the whole history of the graph in `scope`, built with commit limit `limit`, for
   * `query`, ending any search still running.
   */
  start(query: string, scope: GraphScope, limit: number): void;
  /** Asks for the next page of the search shown. */
  more(): void;
  /** Ends any search still running and forgets the results. */
  clear(): void;
};

/** The search of the whole history of tab `repoId`'s graph (see the file's header). */
export function useHistorySearch(repoId: RepoId): HistorySearch {
  const [history, setHistory] = useState<History | null>(null);
  const now = useRef<History | null>(null);
  now.current = history;
  // The operation running, by its id, and the number of the newest ask: answers to any
  // other are dropped.
  const op = useRef<string | null>(null);
  const asked = useRef(0);
  // The graph generation the rows' marks were read in, and a newer one that completed while
  // a page was searched (its marks are read once the page is in).
  const marked = useRef(-1);
  const due = useRef<{ generation: number; limit: number } | null>(null);

  /** Reads the marks of every row again in the graph now in place (generation `generation`), and its limit. */
  async function mark(generation: number, limit: number) {
    const h = now.current;
    if (h === null || h.matches.length === 0) return;
    marked.current = generation;
    const oids = h.matches.map((m) => m.oid);
    const rows: (number | null)[] = [];
    try {
      for (let at = 0; at < oids.length; at += 2 * HISTORY_PAGE) {
        const answer = await commands.graphIndexesOf(repoId, oids.slice(at, at + 2 * HISTORY_PAGE));
        if (answer.generation !== generation) return;
        rows.push(...answer.rows);
      }
    } catch {
      return; // The marks stay as they were; a pick asks afresh anyway.
    }
    // Only if the list is still the one read (no new search, no page added meanwhile).
    if (now.current !== h) return;
    setHistory({ ...h, limit, matches: h.matches.map((m, i) => ({ ...m, row: rows[i] ?? null })) });
  }

  /** Ends the operation running, if any; its answer will be dropped. */
  function stop() {
    asked.current++;
    if (op.current !== null) {
      void commands.opCancel(op.current).catch(() => {});
      op.current = null;
    }
  }

  function ask(base: History, skip: number) {
    stop();
    const n = asked.current;
    const opId = crypto.randomUUID();
    op.current = opId;
    setHistory({ ...base, running: true });
    commands.graphSearchHistory(repoId, base.query, skip, opId).then(
      (page) => {
        if (n !== asked.current) return;
        op.current = null;
        // A commit already listed (the references moved between pages) is listed once.
        const seen = new Set(skip === 0 ? [] : base.matches.map((m) => m.oid));
        const fresh = page.matches.filter((m) => !seen.has(m.oid) && (seen.add(m.oid), true));
        const matches = skip === 0 ? fresh : [...base.matches, ...fresh];
        const next = { query: base.query, scope: page.scope, limit: page.limit, matches, more: page.more, running: false, taken: skip + page.matches.length, refused: null };
        now.current = next;
        setHistory(next);
        markDue();
      },
      (e) => {
        if (n !== asked.current) return;
        op.current = null;
        const err = toCoreError(e);
        // The text refused before anything was read: said at the field, not as a notice.
        const refused = err.kind === "SearchTextRefused" ? err.message : null;
        const next = { ...base, running: false, refused };
        now.current = next;
        setHistory(next);
        if (err.kind !== "Cancelled" && refused === null) notifyError(err);
        markDue();
      },
    );
  }

  /** Reads the marks of a graph that completed while a page was searched, if one did. */
  function markDue() {
    const d = due.current;
    due.current = null;
    if (d !== null && d.generation > marked.current) void mark(d.generation, d.limit);
  }

  function clear() {
    stop();
    due.current = null;
    setHistory(null);
  }

  useEffect(() => {
    // Another scope makes another history: what was found is not of it.
    const off = onGraphProgress(repoId, (p) => {
      const h = now.current;
      if (h === null) return;
      if (p.scope !== h.scope) return clear();
      // Another graph of the same scope (reloaded, or loaded further): its marks and limit,
      // now, or once the page being searched is in.
      if (!p.complete || p.generation <= marked.current) return;
      if (h.running) due.current = { generation: p.generation, limit: p.limit };
      else void mark(p.generation, p.limit);
    });
    return () => {
      off();
      stop();
      setHistory(null);
    };
  }, [repoId]);

  return {
    history,
    start: (query, scope, limit) => ask({ query, scope, limit, matches: [], more: false, running: true, taken: 0, refused: null }, 0),
    more: () => {
      const h = now.current;
      if (h !== null && h.more && !h.running) ask(h, h.taken);
    },
    clear,
  };
}

/** The words after the count of matches: where they were searched. */
function whereSearched(scope: GraphScope): string {
  switch (scope) {
    case "CurrentBranch":
      return "in this branch's whole history";
    case "Mine":
      return "among all your commits";
    default:
      return "in all history";
  }
}

/** The line above the results: how many were found, and where. */
export function historyLine(h: History): string {
  if (h.refused !== null) return h.refused;
  const n = h.matches.length;
  if (h.running && n === 0) return "Searching all history…";
  const count = n === 0 ? "No matches" : n === 1 ? "1 match" : `${commitCount(n)}${h.more ? "+" : ""} matches`;
  return `${count} ${whereSearched(h.scope)}`;
}

/** The note on a row the graph has not loaded. */
export const NOT_LOADED = "Not loaded";

/** What the results list is handed. */
type ResultsProps = {
  /** The search shown. */
  history: History;
  /** The row chosen with the arrow keys, -1 for none. */
  active: number;
  /** The id of the list, for the field's `aria-controls`. */
  id: string;
  /** A row was chosen. */
  onPick: (hit: HistoryHit) => void;
  /** Show more was chosen. */
  onMore: () => void;
  /** The list asks to be closed (its Close button). */
  onClose: () => void;
};

/**
 * The results of a search of the whole history, under the search bar: a line with the count
 * and Close, then a virtual list of the matches, then, when a page was full, "Showing the
 * newest N matches" and Show more.
 */
export function HistoryResults({ history, active, id, onPick, onMore, onClose }: ResultsProps) {
  const [scrollTop, setScrollTop] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  const total = history.matches.length;
  const view = Math.min(total, SHOWN_ROWS) * RESULT_HEIGHT;
  const first = Math.max(0, Math.floor(scrollTop / RESULT_HEIGHT) - OVERSCAN);
  const last = Math.min(total, Math.ceil((scrollTop + view) / RESULT_HEIGHT) + OVERSCAN);
  const now = Date.now() / 1000;
  const optionId = (i: number) => `${id}-${i}`;

  // The row chosen with the arrow keys stays in view.
  useEffect(() => {
    const el = list.current;
    if (!el || active < 0) return;
    const top = active * RESULT_HEIGHT;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + RESULT_HEIGHT > el.scrollTop + el.clientHeight) el.scrollTop = top + RESULT_HEIGHT - el.clientHeight;
  }, [active]);

  return (
    <div className="flex shrink-0 flex-col border-b border-line bg-surface text-xs" aria-busy={history.running || undefined}>
      <div className="flex items-center gap-2 px-2 py-1 text-fg-muted">
        <span aria-live="polite" className="min-w-0 flex-1 truncate">
          {historyLine(history)}
        </span>
        <button type="button" className="shrink-0 rounded px-1 hover:bg-raised hover:text-fg" onClick={onClose}>
          Close
        </button>
      </div>
      {total > 0 && (
        <div
          ref={list}
          id={id}
          role="listbox"
          aria-label="All history matches"
          style={{ height: view }}
          className="overflow-x-hidden overflow-y-auto"
          onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
        >
          <div className="relative" style={{ height: total * RESULT_HEIGHT }}>
            {history.matches.slice(first, last).map((hit, i) => {
              const at = first + i;
              const outside = hit.row === null;
              return (
                <div
                  key={hit.oid}
                  id={optionId(at)}
                  role="option"
                  aria-selected={at === active}
                  style={{ top: at * RESULT_HEIGHT, height: RESULT_HEIGHT }}
                  className={`absolute inset-x-0 flex cursor-default items-center gap-3 px-3 hover:bg-raised ${at === active ? "bg-raised" : ""}`}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => onPick(hit)}
                >
                  <span className="min-w-0 flex-1 truncate text-fg">{oneLine(hit.summary)}</span>
                  {outside && (
                    <span className="shrink-0 text-fg-muted" title={`Older than the ${commitCount(history.limit)} commits the graph shows`}>
                      {NOT_LOADED}
                    </span>
                  )}
                  <span className="w-32 shrink-0 truncate text-fg-muted">{oneLine(hit.author)}</span>
                  <span className="w-20 shrink-0 text-right text-fg-muted">{relativeTime(hit.time, now)}</span>
                  <span className="w-16 shrink-0 font-mono text-fg-muted">{hit.oid.slice(0, 7)}</span>
                </div>
              );
            })}
          </div>
        </div>
      )}
      {total > 0 && history.more && (
        <div className="flex items-center gap-2 border-t border-line px-3 py-1 text-fg-muted">
          <span className="min-w-0 flex-1">Showing the newest {commitCount(total)} matches</span>
          <button
            type="button"
            disabled={history.running}
            className="shrink-0 rounded border border-border px-2 py-0.5 text-fg hover:bg-raised disabled:text-fg-muted"
            onClick={onMore}
          >
            {history.running ? "Searching…" : "Show more"}
          </button>
        </div>
      )}
    </div>
  );
}

/**
 * Moves the row chosen in the results with the arrow keys of the search field: `active`
 * after `e`, or null when the key is not one the list takes.
 */
export function moveActive(e: KeyboardEvent<HTMLInputElement>, active: number, total: number): number | null {
  if (total === 0) return null;
  if (e.key === "ArrowDown") return Math.min(total - 1, active + 1);
  if (e.key === "ArrowUp") return Math.max(-1, active - 1);
  return null;
}
