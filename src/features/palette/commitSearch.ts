/**
 * The palette's Commits section: the core's search over the loaded commits
 * (`graph_search`), sent `SEARCH_PAUSE_MS` after typing stops for queries of three
 * characters or more, as the search box does. Only the newest query's answer is used,
 * and only from the newest graph generation seen (in answers and progress events); the
 * first matches' summaries are read as row pages of that same generation. As the search
 * box does, the query is searched again when the graph is replaced, and when the walk
 * completes after an answer given while it was still running.
 */
import { useEffect, useRef, useState } from "react";
import { commands, type GraphMatches, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onGraphProgress } from "../../ipc/events";
import type { WorkspaceContext } from "../actions/context";
import { commitCount } from "../graph/limitText";
import { SEARCH_PAUSE_MS } from "../graph/SearchBox";
import { notifyError } from "../oplog/Notice";

export type CommitSearch = { heading: string; rows: { oid: string; summary: string }[] };

/** Matches whose summaries are read; the section shows no more. */
const SHOWN = 8;
const MIN_QUERY = 3;
/** The most rows one ask for the matches' summaries spans. */
const SPAN = 64;

/**
 * The row ranges `[start, end)` that hold `rows` (match indices): each starts at a match and
 * reaches the furthest match within `SPAN` rows of it, so close matches share one ask.
 */
function rangesOf(rows: readonly number[]): [number, number][] {
  const sorted = [...rows].sort((a, b) => a - b);
  const out: [number, number][] = [];
  for (const i of sorted) {
    const last = out.at(-1);
    if (last && i < last[0] + SPAN) last[1] = Math.max(last[1], i + 1);
    else out.push([i, i + 1]);
  }
  return out;
}

/**
 * The section's heading: the scope searched when it is not All, as the search count names
 * it, and the newest commits searched when the history was cut, in every scope (in a
 * narrow scope N is the limit the graph was built with).
 */
function commitsHeading(m: GraphMatches): string {
  const n = () => commitCount(m.limit);
  if (m.scope === "CurrentBranch") return m.truncated ? `Commits in the newest ${n()} commits of this branch` : "Commits in this branch";
  if (m.scope === "Mine") return m.truncated ? `Your commits among the newest ${n()}` : "Your commits";
  // Capped, `searched` is where the search stopped, not the commits the graph holds.
  return m.truncated && !m.capped ? `Commits in the newest ${commitCount(m.searched)} commits` : "Commits";
}

type Found = { repoId: RepoId; query: string; generation: number; complete: boolean; result: CommitSearch };

export function useCommitSearch(ws: WorkspaceContext | null, query: string): CommitSearch | null {
  const repoId = ws?.bench.repoId ?? null;
  const [found, setFound] = useState<Found | null>(null);
  // The number of the newest search; an answer to any other is dropped.
  const asked = useRef(0);
  // The newest graph generation heard of; answers from an older graph are dropped.
  const newest = useRef(-1);
  // Bumped when the graph is replaced or completes after an incomplete answer: search again.
  const [again, setAgain] = useState(0);
  const foundNow = useRef(found);
  foundNow.current = found;
  // The newest generation whose walk was reported complete: an incomplete answer of it that
  // lands later (asked while the walk ran) is searched again.
  const completed = useRef(-1);
  const retried = useRef(-1);

  useEffect(() => {
    if (repoId === null) return;
    newest.current = -1;
    completed.current = -1;
    return onGraphProgress(repoId, (p) => {
      if (p.complete && p.generation > completed.current) completed.current = p.generation;
      if (p.generation <= newest.current) {
        const f = foundNow.current;
        if (p.complete && f && f.generation === p.generation && !f.complete) setAgain((n) => n + 1);
        return;
      }
      newest.current = p.generation;
      // Matches are rows of the graph just replaced.
      setFound((f) => (f && f.generation < p.generation ? null : f));
      setAgain((n) => n + 1);
    });
  }, [repoId]);

  useEffect(() => {
    const n = ++asked.current;
    if (repoId === null || [...query.trim()].length < MIN_QUERY) return;
    const stale = () => n !== asked.current;
    const report = (e: unknown) => {
      if (!stale()) notifyError(toCoreError(e));
    };
    const timer = setTimeout(() => {
      commands.graphSearch(repoId, query).then((m) => {
        if (stale() || m.generation < newest.current) return;
        newest.current = m.generation;
        const matches = m.rows.slice(0, SHOWN);
        const ranges = rangesOf(matches);
        Promise.all(ranges.map(([start, end]) => commands.graphRows(repoId, start, end))).then((answers) => {
          if (stale() || m.generation < newest.current) return;
          // Each match's row, from the answer whose range holds it, in the order the core matched.
          const rows = matches.flatMap((i) => {
            const at = ranges.findIndex(([start, end]) => i >= start && i < end);
            const p = answers[at];
            const r = p.generation === m.generation ? p.rows[i - ranges[at][0]] : undefined;
            return r ? [{ oid: r.oid, summary: r.summary }] : [];
          });
          const heading = commitsHeading(m);
          setFound({ repoId, query, generation: m.generation, complete: m.complete, result: { heading, rows } });
          // Once per generation, so an answer that stays incomplete is not asked for forever.
          if (!m.complete && completed.current >= m.generation && retried.current !== m.generation) {
            retried.current = m.generation;
            setAgain((k) => k + 1);
          }
        }, report);
      }, report);
    }, SEARCH_PAUSE_MS);
    return () => {
      clearTimeout(timer);
      asked.current++;
    };
  }, [repoId, query, again]);

  return found && found.repoId === repoId && found.query === query ? found.result : null;
}
