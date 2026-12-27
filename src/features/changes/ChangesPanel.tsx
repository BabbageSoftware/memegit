/**
 * The working changes: unstaged, staged and conflicted files, staging and
 * unstaging whole files or chosen lines, discarding (always confirmed), and the commit
 * box. Choosing a file shows its diff in `diffHost` (the workspace's layer over the
 * History section), or below the lists when none is given. `onDiffOpen` hears whether a
 * diff (or the conflict editor) is shown there, with how to close it.
 *
 * The core owns all state; this panel only shows what it last read, except that the rows
 * of a whole-file stage or unstage move as soon as it succeeds, before the status read
 * that confirms or corrects them (`moveEarly` in `statusStore.ts`). The status comes
 * from the repository's status store (`statusStore.ts`), shared with the conflict
 * banner: read on every `RepoChanged` of this repository and after every write, never
 * two reads at once, so an older status never replaces a newer one. The chosen diff is
 * read again when a change includes the working tree or the index. A diff answer is
 * kept with the file it was asked for and used only if no diff was asked for after it,
 * so a late answer for a file that is no longer chosen, or from before a change, is
 * never shown.
 *
 * Writes go through the repository's write gate (`writeGate.ts`), shared with the
 * menus, the toolbar and the conflict banner and editor: while any write of the
 * repository runs, every action here that writes is disabled and ignored. After a line
 * operation (whether it succeeded or was refused) the file's diff and the status are
 * read again, and no further line operation is offered until that diff is in, because
 * the core accepts lines only against the diff they were chosen from (`stamp`).
 *
 * A conflicted file opens in the conflict editor, in the same place as a diff: one
 * editor at a time, so opening one closes the other. Unsaved edits there are kept as a
 * draft (see `ConflictEditor`), and the file's row says so. The editor is keyed by its
 * stop: the operation in progress and the stop number, so a new stop opens it afresh.
 *
 * The three lists are windowed (`FileList`): only the rows in view are in the document,
 * so a status of tens of thousands of files stays cheap to show and to update.
 *
 * A Discard confirmation is withdrawn, and nothing is discarded, when the panel closes,
 * when the repository goes away, or when a status read while it is open shows the file
 * is no longer the one the person was asked about (see `sameTarget`).
 */
import { createPortal } from "react-dom";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { commands, type FileChange, type FileDiff, type HeadState, type LineSelection, type RepoId, type Status } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onRepoChanged, onRepoGone } from "../../ipc/events";
import { stageIfMeasuring, stagedListPainted } from "../../measure/measure";
import { KIND_LETTER, KIND_LETTER_CLASS } from "../commit/CommitDetails";
import { confirm } from "../confirm/confirm";
import { askCover } from "../confirm/cover";
import { useAutoResolved } from "../conflicts/autoState";
import { dropDraft, getDraft, storedDraftPaths, useStopNumber } from "../conflicts/drafts";
import { closeOnEscape, DiffBar, type CentreShown, type OpenFile } from "../diff/DiffBar";
import { blameRefusal, DiffView } from "../diff/DiffView";
import { FileMenu, fileMenuEvents, type OpenFileMenu } from "../history/FileMenu";
import { FIRST_BAR, SECOND_BAR } from "../layout/bars";
import { saveView, viewOf } from "../layout/viewState";
import { gatedWrite } from "../layout/gatedWrite";
import { lazyDialog } from "../layout/lazyDialog";
import { useWriteInFlight, writeInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { stageAllAction, unstageAllAction, writeWholeFiles, type PanelHooks } from "../actions/repoActions";
import { busyText, type Action } from "../actions/types";
import { describeHead } from "../status/head";
import { CommitBox } from "./CommitBox";
import { FileList } from "./FileList";
import { onChangesRequest } from "./requests";
import { refreshStatus, subscribeStatus, type FileWrite } from "./statusStore";

// The conflict editor (with its view switch and merge tool button) in its own chunk, loaded in
// the background after the first frame (`lazyDialog.tsx`); its drafts stay in the launch chunk.
// A failed load is told in the editor's own words for its code not loading (`ConflictEditor.tsx`).
const ConflictEditor = lazyDialog(() => import("../conflicts/ConflictEditor").then((m) => m.ConflictEditor), {
  failed: "The editor could not be loaded.",
});

/** What the workspace gives the working changes. */
type Props = {
  /** The repository whose working changes are shown. */
  repoId: RepoId;
  /** Where the diff is shown; below the lists when absent. */
  diffHost?: HTMLElement | null;
  /** Told what the centre shows whenever that changes (see `CentreShown`). */
  onDiffOpen?: (shown: CentreShown) => void;
  /** HEAD as the workspace last read it, for the top line; null until it has. */
  head?: HeadState | null;
  /** Opens a file's history (from HEAD: `from` is null); no file menu when absent. */
  onFileHistory?: (path: string, from: string | null) => void;
  /** Selects commit `oid` in the graph: blame's `Show commit`. */
  onShowCommit?: (oid: string) => void;
  /** HEAD's commit as the workspace last read it: blame is read again when it moves. */
  headCommit?: string | null;
};

/** The list a file was chosen from, which decides which diff is read for it. */
type Side = "Unstaged" | "Staged";
/** The file chosen for its diff: its list and its repo-relative path. */
type Chosen = { side: Side; path: string };
/** `diff` is null while it is read, and for an untracked folder; `failed` when reading failed. */
type Shown = Chosen & { diff: FileDiff | null; failed?: boolean };

/** A Discard confirmation that is open or waiting: what it asked about, and its withdrawal. */
type PendingDiscard = { file: FileChange; staged: boolean; withdraw: AbortController };

/** An untracked folder entry: it has no diff of its own. */
const isFolder = (path: string) => path.endsWith("/");

/**
 * The panel: the top line (how many files changed, on which branch), the conflicted,
 * unstaged and staged lists with their row and heading actions, the commit box, and the
 * chosen diff or the conflict editor in `diffHost`. It reads the status from the status
 * store and diffs with `diff_worktree_file`; it writes through the write gate (staging and
 * unstaging whole files with `writeWholeFiles`, also Stage all and Unstage all; staging
 * and unstaging lines with `stage_lines` / `unstage_lines`; discarding with `discard`
 * after a confirmation; committing through the commit box). Paths are shown through
 * `oneLine`: in the rows, their tips, the buttons' names, the diff bar's path and its
 * tooltip (`DiffBar`), the note on an untracked folder, the two notices (a file changed
 * while a Discard was asked about, unsaved edits dropped) and the confirmations; the top
 * line's branch too. The write labels hold paths as they are and are shown through
 * `oneLine` (among them the disabled reasons, the running indicator and its Cancel button, the
 * busy notice and the merge tool button's tip).
 */
export function ChangesPanel({ repoId, diffHost, onDiffOpen, head = null, onFileHistory, onShowCommit, headCommit = null }: Props) {
  // A file's context menu, open at a point.
  const [fileMenu, setFileMenu] = useState<OpenFileMenu | null>(null);
  /**
   * The menu handlers of a file's row: none for an untracked folder, which is not a file. A
   * staged rename's history is its old path's: HEAD, where the history starts, has only that.
   */
  const menuFor = (path: string, kind: FileChange["kind"] | null, oldPath: string | null = null) =>
    onFileHistory && !isFolder(path)
      ? fileMenuEvents((x, y) =>
          setFileMenu({
            path: kind === "Renamed" && oldPath !== null ? oldPath : path,
            from: null,
            disabled: kind === "Untracked" || kind === "Added" ? "This file is in no commit yet" : null,
            x,
            y,
          }),
        )
      : {};
  const [status, setStatus] = useState<Status | null>(null);
  const [statusFailed, setStatusFailed] = useState(false);
  const running = useWriteInFlight(repoId);
  const writing = running !== null;
  // Why the write controls are disabled: the write gate's reason, their tip while it runs.
  const busy = busyText(running);
  const [shown, setShown] = useState<Shown | null>(null);
  // The conflicted file open in the conflict editor; never at the same time as a diff.
  const [conflict, setConflict] = useState<string | null>(null);
  // The conflicted files resolved automatically and not accepted: their rows say so.
  const auto = useAutoResolved(repoId);
  const autoPaths = useMemo(() => new Map(auto.map((f) => [f.path, f.check.length > 0])), [auto]);
  const statusNow = useRef<Status | null>(null);
  // Changes after every Continue, Skip or Abort: the conflict editor is per stop.
  const stop = useStopNumber(repoId);
  const [lineBusy, setLineBusy] = useState(false);
  // The paths whose Discard is asking the core whether it can be undone: that button shows
  // it is busy, and pressing it again asks nothing more.
  const [asking, setAsking] = useState<ReadonlySet<string>>(() => new Set());
  // Each path's question out now: its number (an answer to an older one is dropped) and when it was asked.
  const askingNow = useRef(new Map<string, { n: number; at: number }>());
  const asks = useRef(0);
  const scroller = useRef<HTMLDivElement>(null);
  // The file whose diff was open when this tab was last shown: opened again once listed.
  const restore = useRef(viewOf(repoId).changesFile);
  // Its path until the first status (or its failure) is in, or the restore is given up.
  const [restoring, setRestoring] = useState<string | null>(() => restore.current?.path ?? null);
  const tellOpen = useRef(onDiffOpen);
  tellOpen.current = onDiffOpen;

  const alive = useRef(true);
  // Aborted when the panel closes or the repository goes away: withdraws its confirmations.
  const lifetime = useRef<AbortController>(new AbortController());
  const pendingDiscards = useRef(new Set<PendingDiscard>());
  const chosen = useRef<Chosen | null>(null);
  // Increases with every diff request and every change of choice.
  const diffRequest = useRef(0);
  // The choice of file, counted: changed by every show and close; a diff read belongs to one.
  const choice = useRef(0);
  // The diff read that is out, for which choice, and whether it is asked for again.
  const diffRead = useRef<{ choice: number; again: boolean } | null>(null);
  // While a line operation runs: Infinity. After it returns: the diff request whose
  // answer allows the next one. Null when none is waiting.
  const lineGate = useRef<number | null>(null);

  /** Takes in a status the store read. */
  function applyStatus(s: Status) {
    if (!alive.current) return;
    statusNow.current = s;
    setStatus(s);
    setStatusFailed(false);
    for (const p of pendingDiscards.current) {
      if (sameTarget(p, s)) continue;
      pendingDiscards.current.delete(p);
      p.withdraw.abort();
      notifyError({
        kind: "Internal",
        message: `${oneLine(p.file.path)} changed while you were deciding, so nothing was discarded. Look at it again.`,
        detail: null,
      });
    }
    const c = chosen.current;
    if (c && !listed(s, c)) close();
    const kept = restore.current;
    restore.current = null;
    if (kept && !c && listed(s, kept)) show(kept);
    setRestoring(null);
    setConflict((open) => (open && !s.conflicted.includes(open) ? null : open));
    // Drafts of files no longer conflicted (resolved or ended elsewhere) cannot be used.
    for (const path of storedDraftPaths(repoId)) {
      if (s.conflicted.includes(path)) continue;
      dropDraft(repoId, path);
      notifyError({
        kind: "Internal",
        message: `Your unsaved edits to ${oneLine(path)} were dropped: it no longer has a conflict to resolve.`,
        detail: null,
      });
    }
  }

  /** Reads `c`'s diff; returns the request's number. */
  /**
   * Asks for `c`'s diff; returns the number of this ask. One read of the chosen file at a
   * time: an ask while it is out is answered by one more read once it ends, however many
   * changes came meanwhile. Another choice is read at once, and an answer for an earlier
   * choice is not shown.
   */
  function readDiff(c: Chosen): number {
    const request = ++diffRequest.current;
    const out = diffRead.current;
    if (out !== null && out.choice === choice.current) out.again = true;
    else startDiff(c);
    return request;
  }

  /** Reads `c`'s diff now, as ask `diffRequest` (and every one before it). */
  function startDiff(c: Chosen) {
    const request = diffRequest.current;
    const read = { choice: choice.current, again: false };
    diffRead.current = read;
    const current = () => alive.current && read.choice === choice.current;
    const ended = () => {
      if (diffRead.current !== read) return;
      diffRead.current = null;
      if (read.again && current()) startDiff(c);
    };
    const answered = () => {
      if (lineGate.current !== null && request >= lineGate.current) {
        lineGate.current = null;
        setLineBusy(false);
      }
    };
    commands.diffWorktreeFile(repoId, c.path, c.side).then(
      (diff) => {
        if (!current()) return;
        // The same content keeps the editor (and the person's selection) as it is.
        setShown((was) =>
          was && was.side === c.side && was.path === c.path && was.diff?.stamp === diff.stamp ? was : { ...c, diff },
        );
        answered();
      },
      (e) => {
        if (!current()) return;
        setShown({ ...c, diff: null, failed: true });
        answered();
        notifyError(toCoreError(e));
      },
    ).finally(ended);
  }

  /** Reads and shows `c`'s diff. */
  function show(c: Chosen) {
    setConflict(null);
    chosen.current = c;
    choice.current++;
    saveView(repoId, { changesFile: c });
    lineGate.current = null;
    setLineBusy(false);
    setShown({ ...c, diff: null });
    if (isFolder(c.path)) diffRequest.current++;
    else readDiff(c);
  }

  function close() {
    chosen.current = null;
    choice.current++;
    if (alive.current) saveView(repoId, { changesFile: null });
    diffRequest.current++;
    lineGate.current = null;
    setLineBusy(false);
    setShown(null);
  }

  /** The person closed the diff (its button or Escape): focus goes to the file's line. */
  function closeByPerson() {
    const line = scroller.current?.querySelector<HTMLElement>('button[aria-current="true"]') ?? null;
    close();
    line?.focus();
  }

  /** Opens conflicted `path` in the conflict editor, closing any diff. */
  function openConflict(path: string) {
    close();
    setConflict(path);
  }

  /** Re-reads what a change may have touched. */
  function refresh(): number | null {
    refreshStatus(repoId);
    const c = chosen.current;
    return c && !isFolder(c.path) ? readDiff(c) : null;
  }

  useEffect(() => {
    alive.current = true;
    const life = new AbortController();
    lifetime.current = life;
    // Nothing more is asked or written, and open confirmations are withdrawn.
    const end = () => {
      alive.current = false;
      life.abort();
      pendingDiscards.current.clear();
    };
    const stops = [
      subscribeStatus(repoId, {
        status: applyStatus,
        failed: () => {
          if (!alive.current) return;
          setStatusFailed(true);
          // Nothing to restore into: given up, so the centre is not left waiting.
          restore.current = null;
          setRestoring(null);
        },
      }),
      onRepoChanged(repoId, (scopes) => {
        const c = chosen.current;
        if (alive.current && c && !isFolder(c.path) && (scopes.includes("Worktree") || scopes.includes("Index"))) readDiff(c);
      }),
      onRepoGone(repoId, end),
      // The palette asked for a file's diff: as if the person chose it here.
      onChangesRequest(repoId, ["showFile"], (r) => {
        if (r.kind === "showFile" && alive.current) show({ side: r.side, path: r.path });
      }),
    ];
    return () => {
      end();
      stops.forEach((stop) => stop());
    };
  }, [repoId]);

  // Whether a diff or the conflict editor is shown: the workspace covers the graph with it.
  const covering =
    status !== null &&
    (conflict !== null || (shown !== null && shown.path === chosen.current?.path && shown.side === chosen.current.side));
  const closeShown = useRef(() => {});
  closeShown.current = () => {
    close();
    setConflict(null);
    // A restore not yet done is given up, and the file forgotten (`close` forgets it).
    restore.current = null;
    setRestoring(null);
  };
  // The one place the workspace hears what the centre shows, so no status can contradict
  // it. Before paint, so the graph is never shown covered without being inert, or the reverse.
  const openNow = useRef<OpenFile | null>(null);
  openNow.current = covering && conflict === null && shown && !isFolder(shown.path) ? { path: shown.path, from: null } : null;
  useLayoutEffect(() => {
    tellOpen.current?.(
      covering || restoring !== null ? { close: () => closeShown.current(), waiting: covering ? null : restoring, file: () => openNow.current } : null,
    );
  }, [covering, restoring]);
  useLayoutEffect(() => () => tellOpen.current?.(null), []);

  // Once per status, not per render: the different paths in the three lists.
  const changed = useMemo(() => (status ? countPaths(status) : 0), [status]);

  // Measurement mode only: the stage timing waits for the staged list's repaint.
  useEffect(() => {
    if (!status) return;
    stagedListPainted(status.staged.map((f) => f.path));
    if (status.unstaged.length > 0) stageIfMeasuring();
  }, [status]);

  /**
   * Runs `op` unless a write is under way (then a notice says which), then reads the
   * status and the chosen diff again, whatever the outcome. A failure is shown as a notice. Resolves whether `op`
   * ran and succeeded, and with the diff request made afterwards.
   */
  function runWrite(label: string, op: (opId: string) => Promise<unknown>): Promise<{ ok: boolean; diffRequest: number | null } | null> {
    if (!alive.current) return Promise.resolve(null);
    return gatedWrite(repoId, label, op, { refresh: false }).then((r) => {
      if (r === null) return null;
      if (!alive.current) return { ok: r.ok, diffRequest: null };
      return { ok: r.ok, diffRequest: refresh() };
    });
  }

  const write = (label: string, op: (opId: string) => Promise<unknown>) => runWrite(label, op).then((r) => r?.ok ?? false);

  // A whole-file stage or unstage started here re-reads this panel's chosen diff after it.
  const panel: PanelHooks = {
    alive: () => alive.current,
    after: () => {
      const c = chosen.current;
      if (c && !isFolder(c.path)) readDiff(c);
    },
  };

  /** Stages or unstages whole files `paths`; their rows move as soon as it succeeds. */
  function writeFiles(label: string, fileWrite: FileWrite, paths: string[]) {
    if (!alive.current) return;
    writeWholeFiles(repoId, label, fileWrite, paths, panel);
  }

  function applyLines(selection: LineSelection[]) {
    const c = chosen.current;
    const diff = shown?.diff;
    if (!c || !diff || shown.path !== c.path || shown.side !== c.side || lineGate.current !== null || writeInFlight(repoId) !== null) return;
    lineGate.current = Infinity;
    setLineBusy(true);
    const op =
      c.side === "Unstaged"
        ? (opId: string) => commands.stageLines(repoId, c.path, diff.stamp, selection, opId)
        : (opId: string) => commands.unstageLines(repoId, c.path, diff.stamp, selection, opId);
    runWrite(c.side === "Unstaged" ? `Staging lines of ${c.path}` : `Unstaging lines of ${c.path}`, op).then((r) => {
      if (lineGate.current !== Infinity) return; // the choice changed meanwhile
      if (r?.diffRequest != null) lineGate.current = r.diffRequest;
      else {
        lineGate.current = null;
        setLineBusy(false);
      }
    });
  }

  function discard(f: FileChange) {
    if (!status || !alive.current) return;
    // A question out for this file: a press waits for it, unless it has been out for
    // ASK_AGAIN_MS; then it is asked again and the older answer is dropped when it comes.
    const out = askingNow.current.get(f.path);
    if (out && Date.now() - out.at < ASK_AGAIN_MS) return;
    const life = lifetime.current;
    const withdraw = new AbortController();
    const pending: PendingDiscard = { file: f, staged: isStaged(status, f.path), withdraw };
    const stopFollowing = () => withdraw.abort();
    life.signal.addEventListener("abort", stopFollowing, { once: true });
    pendingDiscards.current.add(pending);
    // Whether it can be undone is asked now, for exactly the path the discard is given.
    const asked = status;
    const n = ++asks.current;
    askingNow.current.set(f.path, { n, at: Date.now() });
    setAsking(new Set(askingNow.current.keys()));
    askCover(repoId, { Discard: { paths: [f.path] } })
      .then((undo) => {
        // Asked again since: this answer opens nothing.
        if (askingNow.current.get(f.path)?.n !== n) return false;
        askingNow.current.delete(f.path);
        setAsking(new Set(askingNow.current.keys()));
        return confirm({ ...discardWording(f, asked, undo.kind === "undoable"), undo, signal: withdraw.signal, repoId });
      })
      .then((yes) => {
        life.signal.removeEventListener("abort", stopFollowing);
        pendingDiscards.current.delete(pending);
        // Answered for this file as it was asked about, in this live panel only.
        if (yes && alive.current && !life.signal.aborted && !withdraw.signal.aborted) {
          write(`Discarding ${f.path}`, (opId) => commands.discard(repoId, [f.path], opId));
        }
      });
  }

  if (!status) {
    return (
      <p className="p-3 text-sm text-fg-muted">{statusFailed ? "Could not read the working changes." : "Reading changes…"}</p>
    );
  }

  const current = shown && chosen.current && shown.path === chosen.current.path && shown.side === chosen.current.side ? shown : null;
  const diffPanel = current && (
    <section
      aria-label="Diff"
      tabIndex={-1}
      className="flex h-full min-h-0 flex-col outline-none"
      onKeyDown={(e) => closeOnEscape(e, closeByPerson)}
    >
      <DiffBar
        path={current.path}
        sentence={current.side === "Unstaged" ? "Not staged: the working tree compared with the index" : "Staged: the index compared with the last commit"}
        onClose={closeByPerson}
        blameRepo={isFolder(current.path) ? undefined : repoId}
        blameRefused={current.diff ? blameRefusal(current.diff) : current.failed ? "The diff could not be read" : "Loading diff…"}
        onFileHistory={
          onFileHistory && !isFolder(current.path)
            ? () => onFileHistory(current.diff?.kind === "Renamed" && current.diff.old_path ? current.diff.old_path : current.path, null)
            : undefined
        }
      />
      <div className="min-h-0 flex-1">
        {current.diff && (
          <DiffView
            diff={current.diff}
            mode={current.side === "Unstaged" ? "stage" : "unstage"}
            onApply={applyLines}
            busy={lineBusy || writing}
            why={busy}
            blame={{ repoId, of: { Worktree: current.side }, head: headCommit, onShowCommit, onFileHistory }}
          />
        )}
        {isFolder(current.path) && (
          <p role="note" className="px-3 py-1 text-xs text-fg-muted">
            {oneLine(current.path)} is an untracked folder. Stage it to add the files inside it that Git does not ignore.
          </p>
        )}
        {current.failed && (
          <p role="note" className="px-3 py-1 text-xs text-fg-muted">
            Could not read this diff.
          </p>
        )}
        {!current.diff && !current.failed && !isFolder(current.path) && (
          // Said by the panel's status region (below), which is there before the text.
          <p aria-hidden="true" className="px-3 py-1 text-xs text-fg-muted">
            Loading diff…
          </p>
        )}
      </div>
    </section>
  );

  const bottom =
    conflict !== null ? (
      <ConflictEditor
        key={`${conflict}\u0000${status.in_progress ?? ""}\u0000${stop}`}
        repoId={repoId}
        path={conflict}
        op={status.in_progress ?? null}
        onClose={() => setConflict(null)}
        isConflicted={() => statusNow.current?.conflicted.includes(conflict) ?? false}
      />
    ) : (
      diffPanel
    );

  const loadingDiff = conflict === null && current !== null && !current.diff && !current.failed && !isFolder(current.path);
  const stageAll = stageAllAction(repoId, status, busy, panel);
  const unstageAll = unstageAllAction(repoId, status, busy, { panel });
  return (
    <div className="flex h-full min-h-0 flex-col text-sm">
      {/* A live region there before its text, so a screen reader says the diff is loading. */}
      <p aria-live="polite" data-diff-loading="" className="sr-only">
        {loadingDiff ? "Loading diff…" : null}
      </p>
      <TopLine changed={changed} head={head} />
      {/* Scroll padding of a heading's height: a row brought into view (by focus) is never left under a sticky heading. */}
      <div ref={scroller} data-file-scroller="" style={{ scrollPaddingTop: SECOND_BAR }} className="min-h-0 flex-1 overflow-y-auto pb-2">
        {status.conflicted.length > 0 && (
          <>
            <ListHeading title="Conflicted" count={status.conflicted.length} />
            <p className="px-3 pt-1 pb-1 text-xs text-fg-muted">Choose a file to resolve it. Resolve them all before committing.</p>
            <FileList
              label="Conflicted files"
              items={status.conflicted}
              itemKey={(path) => path}
              scroller={scroller}
              rowClassName="flex items-center hover:bg-raised"
              row={(path) => (
                <button
                  data-conflict-row=""
                  aria-current={conflict === path ? "true" : undefined}
                  title={`Resolve ${oneLine(path)}`}
                  className="flex h-full min-w-0 flex-1 items-center gap-2 pr-3 pl-3 text-left aria-[current=true]:text-accent"
                  onClick={() => openConflict(path)}
                  {...menuFor(path, null)}
                >
                  <span aria-label="Conflicted" className={KIND_LETTER_CLASS.Conflicted}>
                    {KIND_LETTER.Conflicted}
                  </span>
                  <span className="truncate">{oneLine(path)}</span>
                  {conflict !== path && getDraft(repoId, path) ? (
                    <span className="ml-auto shrink-0 text-xs text-warn">unsaved edits</span>
                  ) : (
                    autoPaths.has(path) &&
                    (autoPaths.get(path) ? (
                      <span className="ml-auto shrink-0 text-xs text-warn">resolved automatically, check it</span>
                    ) : (
                      <span className="ml-auto shrink-0 text-xs text-fg-muted">resolved automatically, not accepted</span>
                    ))
                  )}
                </button>
              )}
            />
          </>
        )}
        <ListHeading
          title="Unstaged"
          count={status.unstaged.length}
          action={stageAll && <HeadingButton action={stageAll} filled />}
        />
        <FileList
          label="Unstaged changes"
          items={status.unstaged}
          itemKey={(f) => f.path}
          scroller={scroller}
          rowClassName="group flex items-center hover:bg-raised"
          row={(f) => (
            <FileRow
              file={f}
              intentToAdd={f.kind === "Added"}
              chosen={current?.side === "Unstaged" && current.path === f.path}
              onOpen={() => show({ side: "Unstaged", path: f.path })}
              menu={menuFor(f.path, f.kind)}
            >
              <RowButton label={`Discard ${oneLine(f.path)}`} disabled={busy} busy={asking.has(f.path) ? ASKING_COVER : null} onClick={() => discard(f)}>
                ↺
              </RowButton>
              <RowButton
                label={`Stage ${oneLine(f.path)}`}
                disabled={busy}
                stagePath={f.path}
                onClick={() => writeFiles(`Staging ${f.path}`, "stage", [f.path])}
              >
                +
              </RowButton>
            </FileRow>
          )}
        />
        <ListHeading
          title="Staged"
          count={status.staged.length}
          action={unstageAll && <HeadingButton action={unstageAll} />}
        />
        <FileList
          label="Staged changes"
          items={status.staged}
          itemKey={(f) => f.path}
          scroller={scroller}
          rowClassName="group flex items-center hover:bg-raised"
          row={(f) => (
            <FileRow
              file={f}
              chosen={current?.side === "Staged" && current.path === f.path}
              onOpen={() => show({ side: "Staged", path: f.path })}
              menu={menuFor(f.path, f.kind, f.old_path)}
            >
              <RowButton
                label={`Unstage ${oneLine(f.path)}`}
                disabled={busy}
                // A rename is unstaged whole: the new name leaves the index, the old one returns.
                onClick={() => writeFiles(`Unstaging ${f.path}`, "unstage", f.old_path ? [f.old_path, f.path] : [f.path])}
              >
                −
              </RowButton>
            </FileRow>
          )}
        />
      </div>
      <CommitBox repoId={repoId} hasStaged={status.staged.length > 0} busy={busy} write={(op) => write("Committing", op)} />
      {bottom && (diffHost ? createPortal(bottom, diffHost) : <div className="h-1/2 shrink-0 border-t border-line">{bottom}</div>)}
      {fileMenu && onFileHistory && <FileMenu menu={fileMenu} onFileHistory={onFileHistory} onClose={() => setFileMenu(null)} />}
    </div>
  );
}

/** Whether `path` is among the staged files of status `s`. */
const isStaged = (s: Status, path: string) => s.staged.some((g) => g.path === path);

/** How many different paths `s` lists: a file both staged and unstaged counts once. */
function countPaths(s: Status): number {
  if (s.conflicted.length === 0 && (s.staged.length === 0 || s.unstaged.length === 0)) return s.staged.length + s.unstaged.length;
  const seen = new Set<string>(s.conflicted);
  for (const f of s.staged) seen.add(f.path);
  let n = seen.size;
  for (const f of s.unstaged) if (!seen.has(f.path)) n++;
  return n;
}

/** How many files changed, and on which branch: a pill, or HEAD in words when it is not on one. */
function TopLine({ changed, head }: { changed: number; head: HeadState | null }) {
  const words = changed === 0 ? "No changes" : changed === 1 ? "1 changed file" : `${changed} changed files`;
  const branch = head && "Branch" in head && head.Branch !== undefined ? head.Branch : null;
  return (
    <p
      style={{ height: FIRST_BAR }}
      className="flex shrink-0 items-center gap-1.5 overflow-hidden border-b border-line bg-surface px-3 text-xs whitespace-nowrap text-fg"
    >
      <span className="shrink-0">{head ? `${words} on` : words}</span>
      {head &&
        (branch !== null ? (
          <span className="min-w-0 truncate rounded-sm bg-accent px-1.5 text-bg">{oneLine(branch)}</span>
        ) : (
          <span className="min-w-0 truncate text-fg-muted">{oneLine(describeHead(head))}</span>
        ))}
    </p>
  );
}

/**
 * Whether the file a Discard confirmation asked about is still that file in status `s`:
 * listed as unstaged under the same path with the same kind and former path, and still
 * staged (or still not staged), since that decides what the confirmation said is kept.
 */
function sameTarget(p: PendingDiscard, s: Status): boolean {
  const now = s.unstaged.find((g) => g.path === p.file.path);
  return (
    now !== undefined &&
    now.kind === p.file.kind &&
    (now.old_path ?? null) === (p.file.old_path ?? null) &&
    isStaged(s, p.file.path) === p.staged
  );
}

/** Whether `c` is still among the files `s` lists on its side. */
function listed(s: Status, c: Chosen): boolean {
  return (c.side === "Unstaged" ? s.unstaged : s.staged).some((f) => f.path === c.path);
}

/**
 * What discarding `f` throws away, as the core does it: a tracked file returns to its
 * staged content (its last committed content when nothing is staged); an untracked file
 * or folder is deleted; a file added with intent to add (`git add -N`) has an empty
 * entry in the index, so restoring it empties the file, which stays, still added.
 */
function discardWording(file: FileChange, s: Status, undoable: boolean) {
  const staged = isStaged(s, file.path);
  // Under the line that names the undo key ("You can undo this with …") nothing is called lost.
  const lost = undoable ? "removed" : "lost";
  // The path as shown in the sentences: it cannot add lines or reorder them.
  const f = { ...file, path: oneLine(file.path) };
  const base = { action: "Discard", danger: true as const };
  if (f.kind === "Untracked" && isFolder(f.path)) {
    return {
      ...base,
      title: `Delete the folder ${f.path}?`,
      body: `${f.path} is not tracked by Git. Discarding deletes it from disk with every file inside it that Git does not ignore.`,
    };
  }
  if (f.kind === "Untracked") {
    return { ...base, title: `Delete ${f.path}?`, body: `${f.path} is not tracked by Git. Discarding deletes it from disk.` };
  }
  if (f.kind === "Added") {
    return {
      ...base,
      title: `Discard the contents of ${f.path}?`,
      body:
        `${f.path} was added with intent to add: it is listed as added, but none of its content is staged. ` +
        `Discarding empties the file: all of its contents are ${lost}, and the empty file stays, still listed as added.`,
    };
  }
  if (f.kind === "Deleted") {
    return {
      ...base,
      title: `Restore ${f.path}?`,
      body: `${f.path} was deleted from the working tree. Discarding brings it back as it is ${staged ? "staged" : "in the last commit"}; nothing on disk is lost.`,
    };
  }
  return {
    ...base,
    title: `Discard changes to ${f.path}?`,
    body: staged
      ? `${f.path} returns to its staged content. Its changes that are not staged are ${lost}; what is staged stays staged.`
      : `${f.path} returns to its content in the last commit. All of its changes are ${lost}.`,
  };
}

/** The classes of a list heading's button: `filled` for Stage all, `outlined` for the others. */
const HEADING_BUTTON = {
  filled: "rounded-sm bg-ok px-2 text-xs font-medium text-bg hover:brightness-110 disabled:opacity-50 disabled:hover:brightness-100",
  outlined: "rounded-sm border border-border px-2 text-xs text-fg hover:bg-surface disabled:opacity-50 disabled:hover:bg-transparent",
};

/** A list's whole-list action, beside its heading: filled for Stage all, outlined otherwise. */
function HeadingButton({ action, filled = false }: { action: Action; filled?: boolean }) {
  return (
    <button
      disabled={action.disabled !== null}
      className={filled ? HEADING_BUTTON.filled : HEADING_BUTTON.outlined}
      onClick={() => action.run()}
    >
      {action.short ?? action.label}
    </button>
  );
}

/**
 * A `SECOND_BAR` (26 px) bar that stays at the top of the scroller while its list scrolls under it; a
 * later heading covers an earlier one. It is a sibling of its list, and a sticky element
 * keeps its place in the flow, so the lists' offsets (`FileList`) are not changed by it.
 */
function ListHeading({ title, count, action }: { title: string; count: number; action?: React.ReactNode }) {
  return (
    <div style={{ height: SECOND_BAR }} className="sticky top-0 z-10 flex items-center justify-between border-b border-line bg-raised px-3">
      <h2 className="text-xs font-semibold tracking-wider text-fg-muted uppercase">
        {title} <span className="font-normal tabular-nums">{count}</span>
      </h2>
      {action}
    </div>
  );
}

/** What one file's row shows and does. */
type FileRowProps = {
  /** The file as the status lists it. */
  file: FileChange;
  /** An unstaged addition: only `git add -N` makes one. */
  intentToAdd?: boolean;
  /** Whether its diff is the one chosen (`aria-current`). */
  chosen: boolean;
  /** Shows its diff. */
  onOpen: () => void;
  /** The handlers that open its context menu; none when it has no menu. */
  menu?: ReturnType<typeof fileMenuEvents> | Record<string, never>;
  /** Its buttons, at the end of the row. */
  children: React.ReactNode;
};

/** One file: choosing it shows its diff; its actions sit at the end of the row. */
function FileRow({ file, intentToAdd, chosen, onOpen, menu = {}, children }: FileRowProps) {
  const described = intentToAdd ? "Added with intent to add: none of its content is staged" : file.kind;
  return (
    <>
      <button
        aria-current={chosen ? "true" : undefined}
        title={file.old_path ? `${oneLine(file.old_path)} → ${oneLine(file.path)}` : oneLine(file.path)}
        className="flex h-full min-w-0 flex-1 items-center gap-2 pl-3 text-left aria-[current=true]:text-accent"
        onClick={onOpen}
        {...menu}
      >
        <span aria-label={described} title={described} className={KIND_LETTER_CLASS[file.kind]}>
          {KIND_LETTER[file.kind]}
        </span>
        {file.old_path && (
          <>
            <span className="truncate text-fg-muted">{oneLine(file.old_path)}</span>
            <span aria-hidden="true" className="text-fg-muted">
              →
            </span>
          </>
        )}
        <span className="truncate">{oneLine(file.path)}</span>
      </button>
      <span className="flex shrink-0 pr-1">{children}</span>
    </>
  );
}

/** How long a Discard's question may be out before a press asks it again (checked at the press; no timer). */
export const ASK_AGAIN_MS = 5000;

/** A Discard's tip while the core is asked whether it can be undone. */
const ASKING_COVER = "Checking whether this can be undone…";

/** One of a row's small buttons. */
type RowButtonProps = {
  /** Its accessible name, and its tip when neither disabled nor busy. */
  label: string;
  /** Why it is disabled (a write of the repository runs: the write gate's reason, its tip then), or null. */
  disabled: string | null;
  /** Why it is busy (its tip then), or null: busy, it stays focusable. */
  busy?: string | null;
  /** The press. */
  onClick: () => void;
  /** Marks the Stage button for the measurement script. */
  stagePath?: string;
  /** What the button shows: a one-character sign. */
  children: React.ReactNode;
};

/** A row's small action button; busy (`aria-busy`, `aria-disabled`) it stays focusable and pressable. */
function RowButton({ label, disabled, busy = null, onClick, stagePath, children }: RowButtonProps) {
  return (
    <button
      aria-label={label}
      title={disabled ?? busy ?? label}
      data-stage-path={stagePath}
      disabled={disabled !== null}
      aria-busy={busy !== null || undefined}
      aria-disabled={busy !== null || undefined}
      className="w-6 rounded font-mono text-fg-muted hover:bg-surface hover:text-fg disabled:opacity-40 disabled:hover:bg-transparent aria-busy:opacity-40"
      // Busy, a press still reaches `onClick`, which decides (a question out too long is asked again).
      onClick={onClick}
    >
      {children}
    </button>
  );
}
