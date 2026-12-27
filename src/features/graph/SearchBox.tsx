/**
 * Commit search over the graph. The core searches messages, authors and ids;
 * this box sends the query {@link SEARCH_PAUSE_MS} after typing stops and keeps only
 * the matching row numbers of the graph that answered.
 *
 * Only the newest query's answer is used. An answer belongs to one generation of the
 * graph: when the core replaces the graph (a reference changed), the matches are dropped
 * and the search runs again; an answer from an older graph is asked again; an answer
 * given while the walk was still running is asked again once it completes.
 *
 * In the box, Enter and Shift+Enter select the next and previous match (wrapping at the
 * ends) and scroll it into view through the graph; Escape clears the query and returns
 * focus to the graph. Keys elsewhere are not touched.
 *
 * The query is kept per tab (`layout/viewState.ts`): a tab shown again has it in the box
 * and searches it again.
 *
 * Each key press supersedes the answer on its way. The same query searched again in the
 * same graph keeps the match reached. A count taken while the graph's walk
 * was still running is shown as a lower bound ("17+ matches", "3 of 17+"). A graph cut
 * at its commit limit holds only the newest commits, and the count says so ("3 matches
 * in the newest 1,000 commits"). A graph in a narrower scope names it ("3 of 12 in this
 * branch", "2 matches in your commits"), with the limit when the history was cut ("3 of
 * 12 in the newest 1,000 commits of this branch", "2 matches in your commits among the
 * newest 1,000").
 *
 * The bar holds what the owner puts before the field (the scope chips), in one row.
 *
 * When the graph was cut at its commit limit (and only then: a graph that holds every commit
 * has nothing more to find), the count is followed by Search all history, which ⌥↓ (Alt+Down
 * on Windows and Linux) in the field also runs; every Enter keeps its meaning above. It is a
 * search of the whole history of the graph's scope (`historySearch.tsx`), listed under the
 * bar; a text the core refuses (too long) is said there in its own sentence. While the list is shown the
 * field is its combobox: the arrow keys move through it and Enter on a row chosen so picks it;
 * a row is picked by a click too. A commit the graph has loaded is selected and scrolled to
 * (`reveal`). While the graph's walk is still going (a rebuild), the pick waits for it to end
 * and asks again; only a commit the finished graph does not hold is handed to the owner
 * (`onOlder`), which shows its details. Typing, Escape, another scope and leaving the tab end
 * a search of the whole history still running, and drop its results.
 */
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode, type Ref, type RefObject } from "react";
import { commands, type GraphMatches, type GraphScope, type HistoryHit, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onGraphProgress } from "../../ipc/events";
import { notifyError } from "../oplog/Notice";
import { BAR_FIELD, BAR_FIELD_CLASS, FIRST_BAR } from "../layout/bars";
import { saveView, viewOf } from "../layout/viewState";
import type { GraphHandle } from "./GraphCanvas";
import { HistoryResults, isSearchAllKey, moveActive, SEARCH_ALL, searchAllKey, useHistorySearch } from "./historySearch";
import { commitCount, searchWhere } from "./limitText";

/** How long typing must pause before the query is sent. */
export const SEARCH_PAUSE_MS = 150;

/** What the workspace hands the search bar. */
type Props = {
  /** The tab whose graph is searched. */
  repoId: RepoId;
  /** The graph a chosen match is shown in (`showRow`) and Escape gives the focus back to. */
  graph: RefObject<GraphHandle | null>;
  /** Receives the query box, for the palette's Search commits. */
  inputRef?: Ref<HTMLInputElement>;
  /** Shown in the bar before the query box. */
  before?: ReactNode;
  /**
   * A match of the whole history the graph has not loaded was picked: commit `oid`, older
   * than the newest `limit` commits the graph was built with. Without it such a pick does
   * nothing.
   */
  onOlder?: (oid: string, limit: number, scope: GraphScope) => void;
};

/** An answer taken: the core's matches, the query they answer, and the match reached (-1: none yet). */
type Found = GraphMatches & { query: string; at: number };

/** The search bar above the graph: `before`, the query box and the count, said in a live region. */
export function SearchBox({ repoId, graph, inputRef, before, onOlder }: Props) {
  const [query, setQueryState] = useState(() => viewOf(repoId).query);
  const setQuery = (q: string) => {
    saveView(repoId, { query: q });
    setQueryState(q);
  };
  const [found, setFound] = useState<Found | null>(null);
  // The query being searched for; answers to any other are dropped.
  const asked = useRef<{ query: string; n: number }>({ query: "", n: 0 });
  // The newest graph generation heard of, from answers and progress events.
  const newest = useRef(-1);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const alive = useRef(true);
  const foundNow = useRef<Found | null>(null);
  foundNow.current = found;
  const countId = useId();
  const listId = useId();
  const all = useHistorySearch(repoId);
  // The row of the whole history's results chosen with the arrow keys; -1 for none.
  const [active, setActive] = useState(-1);
  const older = useRef(onOlder);
  older.current = onOlder;
  // The newest pick, and how to stop its wait for the graph's walk.
  const picked = useRef(0);
  const waiting = useRef<(() => void) | null>(null);
  // A list cleared (another scope, Close) has no row chosen, and no pick of it still waits.
  useEffect(() => {
    if (all.history === null) {
      setActive(-1);
      endPick();
    }
  }, [all.history === null]);

  function search(q: string) {
    const n = ++asked.current.n;
    asked.current.query = q;
    commands.graphSearch(repoId, q).then(
      (m) => {
        if (!alive.current || n !== asked.current.n) return;
        if (m.generation < newest.current) return search(q);
        newest.current = m.generation;
        // The same query searched again in the same graph (its walk completed): row numbers mean
        // the same commits, so the match reached is kept ("3 of 17" stays, not "17 matches").
        const before = foundNow.current;
        const at = before && before.query === q && before.generation === m.generation && before.at >= 0 ? m.rows.indexOf(before.rows[before.at]) : -1;
        setFound({ ...m, query: q, at });
      },
      (e) => alive.current && n === asked.current.n && notifyError(toCoreError(e)),
    );
  }

  function clear() {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    asked.current = { query: "", n: asked.current.n + 1 };
    setFound(null);
    all.clear();
    endPick();
    setActive(-1);
  }

  /** Whether Search all history is offered: the count shown is of a graph cut at its limit, and its results are not listed. */
  const offered = found !== null && found.query === query && found.truncated && all.history?.query !== query;

  function searchAll() {
    if (!offered || !found) return;
    setActive(-1);
    all.start(query, found.scope, found.limit);
  }

  /** Ends the pick under way, if any: one still waiting, or its answer on the way, does nothing. */
  function endPick() {
    picked.current++;
    stopWaiting();
  }

  /** Stops waiting for the graph's walk for an earlier pick. */
  function stopWaiting() {
    waiting.current?.();
    waiting.current = null;
  }

  /**
   * Calls `then` once a graph after generation `after` (or `after` itself, when `same`) has
   * completed: told by its progress, or found so by asking right after listening.
   */
  function whenWalked(after: number, same: boolean, then: () => void) {
    stopWaiting();
    let done = false;
    const fire = (generation: number, complete: boolean) => {
      if (done || !complete || generation < after || (!same && generation === after)) return;
      done = true;
      stopWaiting();
      then();
    };
    const off = onGraphProgress(repoId, (p) => fire(p.generation, p.complete));
    waiting.current = () => {
      done = true;
      off();
    };
    commands.graphLen(repoId).then(
      (len) => fire(len.generation, len.complete),
      () => {},
    );
  }

  /** Shows `hit`: selected in the graph when loaded there, else handed to the owner once the graph's walk has ended without it. */
  function pick(hit: HistoryHit) {
    const n = ++picked.current;
    stopWaiting();
    const ask = () =>
      commands.graphIndexOf(repoId, hit.oid).then(
        (where) => {
          if (!alive.current || n !== picked.current) return;
          if (where.index !== null) return graph.current?.reveal(hit.oid);
          // A graph still walking may reach it; one being replaced by the exact walk may hold it.
          if (!where.complete) return whenWalked(where.generation, true, ask);
          if (where.needs_exact) return whenWalked(where.generation, false, ask);
          const h = all.history;
          if (h !== null) older.current?.(hit.oid, h.limit, h.scope);
        },
        (e) => alive.current && n === picked.current && notifyError(toCoreError(e)),
      );
    ask();
  }

  useEffect(() => {
    alive.current = true;
    // Kept from when this tab was last shown: asked again.
    if (asked.current.query === "" && query !== "") search(query);
    const stop = onGraphProgress(repoId, (p) => {
      const q = asked.current.query;
      const current = foundNow.current;
      if (p.generation > newest.current) {
        newest.current = p.generation;
        // The matches were rows of the graph just replaced.
        setFound(null);
        if (q) search(q);
      } else if (p.complete && current && current.generation === p.generation && !current.complete && q) {
        search(q);
      }
    });
    return () => {
      alive.current = false;
      stop();
      stopWaiting();
      if (timer.current) clearTimeout(timer.current);
    };
  }, [repoId]);

  function change(value: string) {
    setQuery(value);
    // Whatever was asked before is superseded now, not when the pause ends: an answer
    // arriving during the pause belongs to text no longer in the box.
    clear();
    if (value === "") return;
    timer.current = setTimeout(() => {
      timer.current = null;
      search(value);
    }, SEARCH_PAUSE_MS);
  }

  function onKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (e.key === "Escape") {
      e.preventDefault();
      setQuery("");
      clear();
      graph.current?.focus();
      return;
    }
    if (isSearchAllKey(e)) {
      if (!offered) return;
      e.preventDefault();
      return searchAll();
    }
    const results = all.history?.matches ?? [];
    const moved = moveActive(e, active, results.length);
    if (moved !== null) {
      e.preventDefault();
      setActive(moved);
      return;
    }
    if (e.key !== "Enter") return;
    e.preventDefault();
    if (active >= 0 && active < results.length) return pick(results[active]);
    if (!found || found.query !== query || found.rows.length === 0 || found.generation !== newest.current) return;
    const n = found.rows.length;
    const at = found.at < 0 ? (e.shiftKey ? n - 1 : 0) : (found.at + (e.shiftKey ? n - 1 : 1)) % n;
    setFound({ ...found, at });
    graph.current?.showRow(found.rows[at], found.generation);
  }

  const listed = !!all.history && all.history.matches.length > 0;

  return (
    <div className="flex shrink-0 flex-col">
      <div style={{ height: FIRST_BAR }} className="flex shrink-0 items-center gap-2 border-b border-line bg-surface px-2 text-xs">
        {before}
        <input
          ref={inputRef}
          type="search"
          // The combobox of the whole history's matches while they are listed, as the
          // palette's field is of its results; a search field otherwise.
          role={listed ? "combobox" : undefined}
          aria-expanded={listed ? true : undefined}
          aria-label="Search commits"
          aria-describedby={countId}
          aria-controls={listed ? listId : undefined}
          aria-activedescendant={listed && active >= 0 ? `${listId}-${active}` : undefined}
          placeholder="Search messages, authors, ids"
          value={query}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          onChange={(e) => change(e.target.value)}
          onKeyDown={onKeyDown}
          style={{ height: BAR_FIELD }}
          className={`min-w-0 flex-1 ${BAR_FIELD_CLASS}`}
        />
        <span id={countId} aria-live="polite" className="shrink-0 text-fg-muted">
          {found && found.query === query ? describe(found) : ""}
        </span>
        {offered && (
          <button
            type="button"
            title={`${SEARCH_ALL} (${searchAllKey()})`}
            aria-keyshortcuts="Alt+ArrowDown"
            className="shrink-0 rounded border border-border px-2 py-0.5 text-fg hover:bg-raised"
            onClick={searchAll}
          >
            {SEARCH_ALL}
          </button>
        )}
      </div>
      {all.history && (
        <HistoryResults
          history={all.history}
          active={active}
          id={listId}
          onPick={pick}
          onMore={all.more}
          onClose={() => {
            all.clear();
            endPick();
            setActive(-1);
          }}
        />
      )}
    </div>
  );
}

/**
 * The count; while the walk was incomplete, or when the core stopped at the most matches it
 * gives (`capped`), it is a lower bound, marked "+". It names the graph's scope when that is
 * not All; from a graph cut at its limit it says the commits searched were the newest ones,
 * in every scope, except when capped: `searched` is then where the search stopped, not the
 * commits the graph holds.
 */
function describe(f: Found): string {
  const count = counted(f);
  const where = searchWhere(f.scope, f.truncated, f.limit);
  if (where) return count + where;
  return f.truncated && !f.capped ? `${count} in the newest ${commitCount(f.searched)} commits` : count;
}

/** The number of matches, or which one is reached of how many, "+" when it is a lower bound. */
function counted(f: Found): string {
  const n = f.rows.length;
  const more = f.complete && !f.capped ? "" : "+";
  if (n === 0) return f.complete ? "No matches" : "No matches yet";
  if (f.at >= 0) return `${f.at + 1} of ${n}${more}`;
  return n === 1 && f.complete ? "1 match" : `${n}${more} matches`;
}
