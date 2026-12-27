/**
 * One file's history, in the main panel where diffs open: a bar with the file's path,
 * `Show in graph` and `Close`; on the left the commits that changed the file, newest first
 * (subject; short id, author, relative date, and "renamed from" on the commit that renamed
 * it), on the right the chosen commit's diff of the file in the diff viewer.
 *
 * The list is read from the core 200 commits at a time (`file_history`, renames followed),
 * the next page asked for when the list is scrolled near its end, and it is windowed
 * (`FileList`): only the rows in view are in the document. Every page is of one walk: the
 * first page's starting commit is given back for the pages after it. A page request is
 * numbered (`ask`); a newer one replaces it in the core, and closing the view cancels the
 * one still out. The first commit is chosen when the first page arrives.
 *
 * Choosing a row reads that commit's diff of the file (at its path in that commit); a
 * double click or `Show in graph` selects the commit in the graph the graph's own way
 * (`onShowInGraph`), which says so when the commit is older than the commits it loaded.
 * Escape closes the view. Repository text (subjects, names, paths) goes through `oneLine`.
 */
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { commands, type FileDiff, type HistoryCommit_Serialize as Commit, type RepoId } from "../../ipc/bindings";
import { FileList } from "../changes/FileList";
import { closeOnEscape } from "../diff/DiffBar";
import { DiffView } from "../diff/DiffView";
import { nextReadAsk } from "../diff/blameStore";
import { relativeTime } from "../graph/draw";
import { FIRST_BAR } from "../layout/bars";
import { oneLine } from "../oplog/text";

/** Height of one row of the list: two lines. */
export const HISTORY_ROW_HEIGHT = 40;
/** The next page is asked for when fewer than this many rows are left below the view. */
const LOAD_AHEAD_ROWS = 20;

/** What the workspace hands the file history. */
type Props = {
  /** The repository the file is in. */
  repoId: RepoId;
  /** The file's repo-relative path, as the core gave it. */
  path: string;
  /** The commit the history is read as of (a full id); null: HEAD. */
  from: string | null;
  /** The view was closed (its button or Escape). */
  onClose: () => void;
  /** Selects commit `oid` in the graph (and closes the view). */
  onShowInGraph: (oid: string) => void;
  /** A read failed. */
  onError: (e: unknown) => void;
};

/** The commits read so far, and how to go on. */
type Listed = {
  /** The walk's first commit, for the next pages; null when HEAD has none. */
  start: string | null;
  /** Every commit read so far, newest first. */
  commits: Commit[];
  /** Older commits follow. */
  more: boolean;
  /** The core lists no more than its limit. */
  capped: boolean;
};

/** The chosen commit's diff of the file: null while read; `failed` when reading it failed. */
type Shown = { oid: string; diff: FileDiff | null; failed?: boolean };

/** Whether a rejection is the core's `Cancelled`: the request was replaced or given up. */
function cancelled(e: unknown): boolean {
  return typeof e === "object" && e !== null && "kind" in e && (e as { kind: unknown }).kind === "Cancelled";
}

/**
 * What to say when the history could not be read: the core's sentence (its own words, such as
 * a partial clone's history not being on this computer), else a plain one.
 */
function failureWords(e: unknown): string {
  const message = typeof e === "object" && e !== null && "message" in e ? (e as { message: unknown }).message : null;
  return typeof message === "string" && message !== "" ? oneLine(message) : "Could not read this file's history.";
}

/** The history of `path` (see the file's comment). */
export function FileHistory({ repoId, path, from, onClose, onShowInGraph, onError }: Props) {
  const [listed, setListed] = useState<Listed | null>(null);
  // Why the history could not be read (the core's own sentence); null while it can.
  const [failed, setFailed] = useState<string | null>(null);
  const [chosen, setChosen] = useState<number | null>(null);
  const [shown, setShown] = useState<Shown | null>(null);
  // The page request out, if any: its number, for the cancel when the view closes.
  const pending = useRef<number | null>(null);
  const listedNow = useRef(listed);
  listedNow.current = listed;
  const diffRequest = useRef(0);
  const scroller = useRef<HTMLDivElement>(null);
  const report = useRef(onError);
  report.current = onError;
  const now = Math.floor(Date.now() / 1000);

  /** Asks for the page after the commits listed (the first page when none are). */
  function loadMore() {
    const have = listedNow.current;
    if (pending.current !== null || failed || (have && !have.more)) return;
    const ask = nextReadAsk();
    pending.current = ask;
    const skip = have?.commits.length ?? 0;
    commands.fileHistory(repoId, path, have ? have.start : from, skip, ask).then(
      (page) => {
        if (pending.current !== ask) return;
        pending.current = null;
        const before = listedNow.current?.commits ?? [];
        const next = { start: page.start, commits: [...before, ...page.commits], more: page.more, capped: page.capped };
        listedNow.current = next;
        setListed(next);
        if (before.length === 0 && page.commits.length > 0) choose(0, next.commits);
      },
      (e) => {
        if (pending.current !== ask) return;
        pending.current = null;
        if (cancelled(e)) return;
        setFailed(failureWords(e));
        report.current(e);
      },
    );
  }

  useEffect(() => {
    loadMore();
    return () => {
      const ask = pending.current;
      pending.current = null;
      diffRequest.current++;
      if (ask !== null) commands.readCancel(repoId, "History", ask).catch(() => {});
    };
  }, []);

  // A page shorter than the view leaves nothing to scroll: the next one is asked for at once.
  useEffect(() => {
    if (listed?.more) nearEnd();
  }, [listed]);

  /** Asks for more when the list is scrolled near its end. */
  function nearEnd() {
    const box = scroller.current;
    if (!box) return;
    const left = box.scrollHeight - box.scrollTop - box.clientHeight;
    if (left < LOAD_AHEAD_ROWS * HISTORY_ROW_HEIGHT) loadMore();
  }

  /** Chooses row `index` of `commits` and reads its diff of the file. */
  function choose(index: number, commits: Commit[] = listedNow.current?.commits ?? []) {
    const commit = commits[index];
    if (!commit) return;
    setChosen(index);
    const request = ++diffRequest.current;
    setShown({ oid: commit.oid, diff: null });
    commands.diffCommitFile(repoId, commit.oid, commit.path).then(
      (diff) => request === diffRequest.current && setShown({ oid: commit.oid, diff }),
      (e) => {
        if (request !== diffRequest.current) return;
        setShown({ oid: commit.oid, diff: null, failed: true });
        report.current(e);
      },
    );
  }

  /** Up and Down move the choice through the list. */
  function onListKey(e: KeyboardEvent<HTMLDivElement>) {
    const count = listed?.commits.length ?? 0;
    if (count === 0 || (e.key !== "ArrowDown" && e.key !== "ArrowUp")) return;
    e.preventDefault();
    const next = Math.min(count - 1, Math.max(0, (chosen ?? -1) + (e.key === "ArrowDown" ? 1 : -1)));
    choose(next);
    scroller.current?.querySelector<HTMLElement>(`[data-history-row="${next}"]`)?.focus();
  }

  const commits = listed?.commits ?? [];
  // Each commit with its row number, so a row knows its place without a search.
  const rows = useMemo(() => (listed?.commits ?? []).map((c, index) => ({ c, index })), [listed]);
  const current = chosen !== null ? commits[chosen] : undefined;
  let status: string | null = null;
  if (failed) status = failed;
  else if (!listed) status = "Reading history…";
  else if (commits.length === 0) status = "No commit changed this file.";
  else if (listed.more) status = "Reading more as you scroll…";
  else if (listed.capped) status = `Only the newest ${commits.length.toLocaleString("en")} commits are listed.`;

  return (
    <section aria-label="File history" tabIndex={-1} className="flex h-full min-h-0 flex-col outline-none" onKeyDown={(e) => closeOnEscape(e, onClose)}>
      <div style={{ height: FIRST_BAR }} className="flex shrink-0 items-center gap-2 border-b border-line bg-surface pr-1 pl-3 text-xs whitespace-nowrap">
        <span className="shrink-0 text-fg-muted">History of</span>
        <span title={oneLine(path)} className="min-w-0 truncate text-fg">
          {oneLine(path)}
        </span>
        {from && <span className="shrink-0 text-fg-muted">as of {from.slice(0, 7)}</span>}
        <button
          className="ml-auto shrink-0 rounded border border-border px-2 py-px text-fg-muted hover:bg-raised hover:text-fg disabled:opacity-50 disabled:hover:bg-transparent"
          disabled={!current}
          onClick={() => current && onShowInGraph(current.oid)}
        >
          Show in graph
        </button>
        <button aria-label="Close file history" className="shrink-0 rounded px-1.5 text-fg-muted hover:bg-raised hover:text-fg" onClick={onClose}>
          ×
        </button>
      </div>
      <div className="flex min-h-0 flex-1">
        <div className="flex w-[22rem] min-w-[14rem] shrink-0 flex-col border-r border-line bg-surface">
          <div ref={scroller} data-file-scroller="" className="min-h-0 flex-1 overflow-y-auto" onScroll={nearEnd} onKeyDown={onListKey}>
            <FileList
              label="Commits that changed the file"
              items={rows}
              itemKey={(r) => r.c.oid}
              scroller={scroller}
              rowHeight={HISTORY_ROW_HEIGHT}
              row={({ c, index }) => {
                return (
                  <button
                    data-history-row={index}
                    aria-current={index === chosen ? "true" : undefined}
                    title={oneLine(c.summary)}
                    className="flex h-full w-full flex-col justify-center gap-px px-3 text-left text-xs hover:bg-raised aria-[current=true]:bg-raised"
                    onClick={() => choose(index)}
                    onDoubleClick={() => onShowInGraph(c.oid)}
                  >
                    <span className="w-full truncate text-fg">{oneLine(c.summary)}</span>
                    <span className="flex w-full gap-2 text-fg-muted">
                      <span className="shrink-0 font-mono">{c.oid.slice(0, 7)}</span>
                      <span className="min-w-0 truncate">{oneLine(c.author)}</span>
                      <span className="shrink-0">{relativeTime(c.time, now)}</span>
                      {c.renamed_from && <span className="min-w-0 truncate text-warn">renamed from {oneLine(c.renamed_from)}</span>}
                    </span>
                  </button>
                );
              }}
            />
          </div>
          {status && (
            <p role="status" className="shrink-0 border-t border-line px-3 py-1 text-xs text-fg-muted">
              {status}
            </p>
          )}
        </div>
        <div className="min-h-0 min-w-0 flex-1">
          {shown?.diff && <DiffView diff={shown.diff} />}
          {shown && !shown.diff && (
            <p role="note" className="px-3 py-1 text-xs text-fg-muted">
              {shown.failed ? "Could not read this diff." : "Loading diff…"}
            </p>
          )}
        </div>
      </div>
    </section>
  );
}
