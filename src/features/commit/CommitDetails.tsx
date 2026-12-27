/**
 * The selected commit: its message, author, parents and changed files (their paths through
 * `oneLine`; the header's text as `Header` says). Choosing a file reads its diff and shows
 * it, in `diffHost` when one is given (the workspace's layer over the History section), else
 * below the files; `onDiffOpen` hears whether one is shown, with how to close it.
 *
 * A file's context menu offers its history as of this commit; the diff's bar offers Blame
 * (of the file in this commit) and, in its own context menu, the file's history.
 *
 * Answers can arrive after the selection has moved on. Each answer is kept with the
 * commit (and file) it was asked for and shown only while that is still the selection,
 * and an answer that a newer request has replaced is dropped, so a newer selection
 * never shows an older commit's files or diff. Only the diff on screen is held.
 */
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { saveView, viewOf } from "../layout/viewState";
import { commands, type ChangeKind, type CommitDetails as Details, type FileDiff, type RepoId } from "../../ipc/bindings";
import { FileList } from "../changes/FileList";
import { closeOnEscape, DiffBar, type CentreShown, type OpenFile } from "../diff/DiffBar";
import { blameRefusal, DiffView } from "../diff/DiffView";
import { FileMenu, fileMenuEvents, type OpenFileMenu } from "../history/FileMenu";
import { oneLine, visibleText } from "../oplog/text";

/** What the workspace hands the details of the selected commit. */
type Props = {
  /** The repository the commit is in. */
  repoId: RepoId;
  /** The selected commit's full id; a new one reads its details again, and drops the diff shown. */
  oid: string;
  /** Reading the details or a diff failed. */
  onError: (e: unknown) => void;
  /** Where the diff is shown; below the files when absent. */
  diffHost?: HTMLElement | null;
  /** Told what the centre shows whenever that changes (see `CentreShown`). */
  onDiffOpen?: (shown: CentreShown) => void;
  /** Opens a file's history as of commit `from` (null: HEAD); no file menu and no history entry when absent. */
  onFileHistory?: (path: string, from: string | null) => void;
  /** Selects commit `oid` in the graph: blame's `Show commit`. */
  onShowCommit?: (oid: string) => void;
};

/** `details` is null when reading them failed. */
type Loaded = { oid: string; details: Details | null };
/** `diff` is null while it is read; `failed` when reading it failed. */
type Shown = { oid: string; path: string; diff: FileDiff | null; failed?: boolean };

/**
 * The details of commit `oid` (see the file's header): its header, its changed files, and the
 * diff of the file chosen, reopened when this tab was last showing one of this commit's files.
 */
export function CommitDetails({ repoId, oid, onError, diffHost, onDiffOpen, onFileHistory, onShowCommit }: Props) {
  const [fileMenu, setFileMenu] = useState<OpenFileMenu | null>(null);
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  // A failed read is for that request only: once the selection moves, the commit chosen again
  // is read again, and says Loading until it answers (not the old failure).
  const [askedFor, setAskedFor] = useState(oid);
  if (askedFor !== oid) {
    setAskedFor(oid);
    if (loaded?.details === null) setLoaded(null);
  }
  const [shown, setShown] = useState<Shown | null>(null);
  // Increases with every diff request and every change of commit: an answer is used
  // only if no request was made after it.
  const diffRequest = useRef(0);
  const report = useRef(onError);
  report.current = onError;
  const tellOpen = useRef(onDiffOpen);
  tellOpen.current = onDiffOpen;
  const root = useRef<HTMLDivElement>(null);
  // The remembered file of this commit, until its details are in (or the restore is given up).
  const [restoring, setRestoring] = useState<string | null>(() => keptFor(repoId, oid));

  useEffect(() => {
    let current = true;
    diffRequest.current++;
    setShown(null);
    setRestoring(keptFor(repoId, oid));
    commands.commitDetails(repoId, oid).then(
      (details) => {
        if (!current) return;
        setLoaded({ oid, details });
        // The file whose diff was open when this tab was last shown.
        const kept = viewOf(repoId).commitFile;
        if (kept?.oid === oid && details.files.some((f) => f.path === kept.path)) show(kept.path);
        setRestoring(null);
      },
      (e) => {
        if (!current) return;
        setRestoring(null);
        setLoaded({ oid, details: null });
        report.current(e);
      },
    );
    return () => {
      current = false;
      diffRequest.current++;
    };
  }, [repoId, oid]);

  /** Reads and shows `path`'s diff. */
  function show(path: string) {
    saveView(repoId, { commitFile: { oid, path } });
    const request = ++diffRequest.current;
    setShown({ oid, path, diff: null });
    commands.diffCommitFile(repoId, oid, path).then(
      (diff) => request === diffRequest.current && setShown({ oid, path, diff }),
      (e) => {
        if (request !== diffRequest.current) return;
        setShown({ oid, path, diff: null, failed: true });
        report.current(e);
      },
    );
  }

  /** Closes the diff, or gives up a restore not yet done; the file is forgotten either way. */
  function close() {
    diffRequest.current++;
    saveView(repoId, { commitFile: null });
    setShown(null);
    setRestoring(null);
  }

  /** The person closed the diff (its button or Escape): focus goes to the file's line. */
  function closeByPerson() {
    const line = root.current?.querySelector<HTMLElement>('[data-diff-file][aria-current="true"]') ?? null;
    close();
    line?.focus();
  }

  // Never another commit's: until this one's answer is in, nothing is shown.
  const ours = loaded?.oid === oid ? loaded : null;
  const details = ours?.details ?? null;
  const current = shown?.oid === oid ? shown : null;

  const showing = current !== null;
  const closeNow = useRef(close);
  closeNow.current = close;
  // The one place the workspace hears what the centre shows. Before paint, so the graph
  // is never shown covered without being inert, or the reverse.
  const openNow = useRef<OpenFile | null>(null);
  openNow.current = current ? { path: current.path, from: oid } : null;
  useLayoutEffect(() => {
    tellOpen.current?.(
      showing || restoring !== null ? { close: () => closeNow.current(), waiting: showing ? null : restoring, file: () => openNow.current } : null,
    );
  }, [showing, restoring]);
  useLayoutEffect(() => () => tellOpen.current?.(null), []);

  const diffPanel = current && (
    <section
      aria-label="Diff"
      tabIndex={-1}
      className="flex h-full min-h-0 flex-col outline-none"
      onKeyDown={(e) => closeOnEscape(e, closeByPerson)}
    >
      {/* A failed read names only the path, which the bar already shows. */}
      <DiffBar
        path={current.path}
        sentence={
          current.failed
            ? undefined
            : !current.diff
              ? "Loading diff…"
              : details && details.parents.length === 0
                ? "Compared with an empty tree: this is the first commit"
                : "Compared with the first parent"
        }
        onClose={closeByPerson}
        blameRepo={repoId}
        blameRefused={current.diff ? blameRefusal(current.diff) : current.failed ? "The diff could not be read" : "Loading diff…"}
        onFileHistory={onFileHistory && (() => onFileHistory(current.path, oid))}
      />
      <div className="min-h-0 flex-1">
        {current.diff && (
          <DiffView diff={current.diff} blame={{ repoId, of: { Commit: oid }, onShowCommit, onFileHistory }} />
        )}
        {current.failed && (
          <p role="note" className="px-3 py-1 text-xs text-fg-muted">
            Could not read this diff.
          </p>
        )}
      </div>
    </section>
  );

  return (
    <div ref={root} className="flex h-full min-h-0 flex-col text-sm">
      {details ? (
        <>
          <Header details={details} />
          <h2 className="flex h-[26px] shrink-0 items-center border-b border-line bg-raised px-3 text-xs font-semibold tracking-wider text-fg-muted uppercase">
            Changed files <span className="font-normal tabular-nums">{details.files.length}</span>
          </h2>
          <FileList
            label="Changed files"
            items={details.files}
            itemKey={(f) => f.path}
            className="min-h-0 flex-1 overflow-y-auto pb-2"
            row={(f) => (
              <button
                data-diff-file={f.path}
                aria-current={current?.path === f.path ? "true" : undefined}
                title={f.old_path ? `${oneLine(f.old_path)} → ${oneLine(f.path)}` : oneLine(f.path)}
                className="flex h-full w-full items-center gap-2 px-3 text-left hover:bg-raised aria-[current=true]:bg-raised aria-[current=true]:text-accent"
                onClick={() => show(f.path)}
                {...(onFileHistory ? fileMenuEvents((x, y) => setFileMenu({ path: f.path, from: oid, disabled: null, x, y })) : {})}
              >
                <span aria-label={f.kind} className={KIND_LETTER_CLASS[f.kind]}>
                  {KIND_LETTER[f.kind]}
                </span>
                <span className="truncate">{oneLine(f.path)}</span>
              </button>
            )}
          />
        </>
      ) : (
        <p className="p-3 text-fg-muted">{ours ? "Could not read this commit." : "Loading commit…"}</p>
      )}
      {diffPanel && (diffHost ? createPortal(diffPanel, diffHost) : <div className="h-1/2 shrink-0 border-t border-line">{diffPanel}</div>)}
      {fileMenu && onFileHistory && <FileMenu menu={fileMenu} onFileHistory={onFileHistory} onClose={() => setFileMenu(null)} />}
    </div>
  );
}

/** The path of `oid`'s file that was open when this tab was last shown, if any. */
function keptFor(repoId: RepoId, oid: string): string | null {
  const kept = viewOf(repoId).commitFile;
  return kept?.oid === oid ? kept.path : null;
}

/** One letter per kind of change, as the file lists show it. */
export const KIND_LETTER: Record<ChangeKind, string> = {
  Added: "A",
  Modified: "M",
  Deleted: "D",
  Renamed: "R",
  TypeChanged: "T",
  Untracked: "?",
  Conflicted: "!",
};

/**
 * The kind letter's classes, colour included: added and untracked in the positive
 * colour, deleted and conflicted in the danger colour, the other changes in amber. The
 * letter stays, so the colour is never the only sign. Built once, not per row.
 */
export const KIND_LETTER_CLASS: Record<ChangeKind, string> = Object.fromEntries(
  (
    [
      ["Added", "text-ok"],
      ["Untracked", "text-ok"],
      ["Deleted", "text-danger"],
      ["Conflicted", "text-danger"],
      ["Modified", "text-warn"],
      ["Renamed", "text-warn"],
      ["TypeChanged", "text-warn"],
    ] as const
  ).map(([kind, colour]) => [kind, `w-3 shrink-0 text-center font-mono text-xs ${colour}`]),
) as Record<ChangeKind, string>;

/**
 * Message, author and commit ids. Everything from the repository is plain text: the message
 * through `visibleText` (line breaks kept), each name and email through `oneLine`; the ids
 * are hexadecimal.
 */
function Header({ details }: { details: Details }) {
  const newline = details.message.indexOf("\n");
  const summary = newline < 0 ? details.message : details.message.slice(0, newline);
  const body = newline < 0 ? "" : details.message.slice(newline + 1).trim();
  const { author, committer } = details;
  return (
    <header className="flex max-h-[45%] shrink-0 flex-col gap-1 overflow-y-auto border-b border-line bg-raised p-3">
      <p className="select-text font-semibold break-words whitespace-pre-wrap text-fg">{visibleText(summary)}</p>
      {body && <p className="select-text text-xs break-words whitespace-pre-wrap text-fg">{visibleText(body)}</p>}
      <p className="select-text text-xs text-fg-muted">
        {oneLine(author.name)} &lt;{oneLine(author.email)}&gt; · {formatTime(details.time)}
      </p>
      {(committer.name !== author.name || committer.email !== author.email) && (
        <p className="select-text text-xs text-fg-muted">
          committed by {oneLine(committer.name)} &lt;{oneLine(committer.email)}&gt;
        </p>
      )}
      <p className="select-text font-mono text-xs break-all text-fg-muted">
        {details.oid}
        {details.parents.length > 0 && ` ← ${details.parents.map((p) => p.slice(0, 7)).join(", ")}`}
      </p>
    </header>
  );
}

/** A commit's time as the details show it. */
export function formatTime(seconds: number): string {
  return new Date(seconds * 1000).toLocaleString("en", { dateStyle: "medium", timeStyle: "short" });
}
