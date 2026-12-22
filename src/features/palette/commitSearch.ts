/**
 * The palette's Commits section: the core's search over the loaded commits
 * (`graph_search`), sent `SEARCH_PAUSE_MS` after typing stops for queries of three
 * characters or more, as the search box does. Only the newest query's answer is used,
 * and only from the newest graph generation seen (in answers and progress events); the
 * first matches' summaries are read as row pages of that same generation.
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

/**
 * The section's heading: the scope searched when it is not All, as the search count names
 * it, and the newest commits searched when the history was cut, in every scope (in a
 * narrow scope N is the limit the graph was built with).
 */
function commitsHeading(m: GraphMatches): string {
  const n = () => commitCount(m.limit);
  if (m.scope === "CurrentBranch") return m.truncated ? `Commits in the newest ${n()} commits of this branch` : "Commits in this branch";
  if (m.scope === "Mine") return m.truncated ? `Your commits among the newest ${n()}` : "Your commits";
  return m.truncated ? `Commits in the newest ${commitCount(m.searched)} commits` : "Commits";
}

type Found = { repoId: RepoId; query: string; generation: number; result: CommitSearch };

export function useCommitSearch(ws: WorkspaceContext | null, query: string): CommitSearch | null {
  const repoId = ws?.bench.repoId ?? null;
  const [found, setFound] = useState<Found | null>(null);
  // The number of the newest search; an answer to any other is dropped.
  const asked = useRef(0);
  // The newest graph generation heard of; answers from an older graph are dropped.
  const newest = useRef(-1);

  useEffect(() => {
    if (repoId === null) return;
    newest.current = -1;
    return onGraphProgress(repoId, (p) => {
      if (p.generation <= newest.current) return;
      newest.current = p.generation;
      // Matches are rows of the graph just replaced.
      setFound((f) => (f && f.generation < p.generation ? null : f));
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
        const pages = m.rows.slice(0, SHOWN).map((i) => commands.graphRows(repoId, i, i + 1));
        Promise.all(pages).then((answers) => {
          if (stale() || m.generation < newest.current) return;
          const rows = answers.flatMap((p) => (p.generation === m.generation && p.rows[0] ? [{ oid: p.rows[0].oid, summary: p.rows[0].summary }] : []));
          const heading = commitsHeading(m);
          setFound({ repoId, query, generation: m.generation, result: { heading, rows } });
        }, report);
      }, report);
    }, SEARCH_PAUSE_MS);
    return () => {
      clearTimeout(timer);
      asked.current++;
    };
  }, [repoId, query]);

  return found && found.repoId === repoId && found.query === query ? found.result : null;
}
