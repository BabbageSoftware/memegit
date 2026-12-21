/**
 * The working changes (§7.6): unstaged, staged and conflicted files, staging and
 * unstaging whole files or chosen lines, discarding (always confirmed), and the commit
 * box. Choosing a file shows its diff in `diffHost` (the workspace's bottom panel), or
 * below the lists when none is given.
 *
 * The core owns all state; this panel only shows what it last read. Status is read
 * again when a `RepoChanged` for this repository includes the working tree or the
 * index, and after every write returns. Reads never overlap: one asked for while
 * another runs is made once that one ends, so answers arrive in order and an older
 * status never replaces a newer one. A diff answer is kept with the file it was asked
 * for and used only if no diff was asked for after it, so a late answer for a file
 * that is no longer chosen, or from before a change, is never shown.
 *
 * Writes never overlap either: while one runs, every action that writes is disabled
 * and ignored. After a line operation (whether it succeeded or was refused) the file's
 * diff and the status are read again, and no further line operation is offered until
 * that diff is in, because the core accepts lines only against the diff they were
 * chosen from (`stamp`).
 *
 * A Discard confirmation is withdrawn, and nothing is discarded, when the panel closes,
 * when the repository goes away, or when a status read while it is open shows the file
 * is no longer the one the person was asked about (see `sameTarget`).
 */
import { createPortal } from "react-dom";
import { useEffect, useRef, useState } from "react";
import { commands, type FileChange, type FileDiff, type LineSelection, type OpKind, type RepoId, type Status } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onRepoChanged, onRepoGone } from "../../ipc/events";
import { stageIfMeasuring, stagedListPainted } from "../../measure/measure";
import { KIND_LETTER } from "../commit/CommitDetails";
import { confirm } from "../confirm/confirm";
import { DiffView } from "../diff/DiffView";
import { notifyError } from "../oplog/Notice";
import { CommitBox } from "./CommitBox";

type Props = {
  repoId: RepoId;
  /** Where the diff is shown; below the lists when absent. */
  diffHost?: HTMLElement | null;
};

type Side = "Unstaged" | "Staged";
type Chosen = { side: Side; path: string };
/** `diff` is null while it is read, and for an untracked folder; `failed` when reading failed. */
type Shown = Chosen & { diff: FileDiff | null; failed?: boolean };

/** A Discard confirmation that is open or waiting: what it asked about, and its withdrawal. */
type PendingDiscard = { file: FileChange; staged: boolean; withdraw: AbortController };

/** An untracked folder entry: it has no diff of its own. */
const isFolder = (path: string) => path.endsWith("/");

export function ChangesPanel({ repoId, diffHost }: Props) {
  const [status, setStatus] = useState<Status | null>(null);
  const [statusFailed, setStatusFailed] = useState(false);
  const [writing, setWriting] = useState(false);
  const [shown, setShown] = useState<Shown | null>(null);
  const [lineBusy, setLineBusy] = useState(false);

  const alive = useRef(true);
  // Aborted when the panel closes or the repository goes away: withdraws its confirmations.
  const lifetime = useRef<AbortController>(new AbortController());
  const pendingDiscards = useRef(new Set<PendingDiscard>());
  const writingNow = useRef(false);
  const chosen = useRef<Chosen | null>(null);
  const statusRead = useRef({ running: false, again: false });
  // Increases with every diff request and every change of choice.
  const diffRequest = useRef(0);
  // While a line operation runs: Infinity. After it returns: the diff request whose
  // answer allows the next one. Null when none is waiting.
  const lineGate = useRef<number | null>(null);

  function readStatus() {
    const read = statusRead.current;
    if (read.running) {
      read.again = true;
      return;
    }
    read.running = true;
    commands
      .status(repoId)
      .then(
        (s) => {
          if (!alive.current) return;
          setStatus(s);
          setStatusFailed(false);
          for (const p of pendingDiscards.current) {
            if (sameTarget(p, s)) continue;
            pendingDiscards.current.delete(p);
            p.withdraw.abort();
            notifyError({
              kind: "Internal",
              message: `${p.file.path} changed while you were deciding, so nothing was discarded. Look at it again.`,
              detail: null,
            });
          }
          const c = chosen.current;
          if (c && !listed(s, c)) close();
        },
        (e) => {
          if (!alive.current) return;
          setStatusFailed(true);
          notifyError(toCoreError(e));
        },
      )
      .then(() => {
        read.running = false;
        if (alive.current && read.again) {
          read.again = false;
          readStatus();
        }
      });
  }

  /** Reads `c`'s diff; returns the request's number. */
  function readDiff(c: Chosen): number {
    const request = ++diffRequest.current;
    const current = () => alive.current && request === diffRequest.current;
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
    );
    return request;
  }

  function open(c: Chosen) {
    chosen.current = c;
    lineGate.current = null;
    setLineBusy(false);
    setShown({ ...c, diff: null });
    if (isFolder(c.path)) diffRequest.current++;
    else readDiff(c);
  }

  function close() {
    chosen.current = null;
    diffRequest.current++;
    lineGate.current = null;
    setLineBusy(false);
    setShown(null);
  }

  /** Re-reads what a change may have touched. */
  function refresh(): number | null {
    readStatus();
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
    readStatus();
    const stops = [
      onRepoChanged(repoId, (scopes) => {
        if (alive.current && (scopes.includes("Worktree") || scopes.includes("Index"))) refresh();
      }),
      onRepoGone(repoId, end),
    ];
    return () => {
      end();
      stops.forEach((stop) => stop());
    };
  }, [repoId]);

  // Measurement mode only: the stage timing waits for the staged list's repaint.
  useEffect(() => {
    if (!status) return;
    stagedListPainted(status.staged.map((f) => f.path));
    if (status.unstaged.length > 0) stageIfMeasuring();
  }, [status]);

  /**
   * Runs `op` unless a write is under way, then reads the status and the chosen diff
   * again, whatever the outcome. A failure is shown as a notice. Resolves whether `op`
   * ran and succeeded, and with the diff request made afterwards.
   */
  function runWrite(op: () => Promise<unknown>): Promise<{ ok: boolean; diffRequest: number | null } | null> {
    if (writingNow.current || !alive.current) return Promise.resolve(null);
    writingNow.current = true;
    setWriting(true);
    return op()
      .then(
        () => true,
        (e) => {
          notifyError(toCoreError(e));
          return false;
        },
      )
      .then((ok) => {
        writingNow.current = false;
        if (!alive.current) return { ok, diffRequest: null };
        setWriting(false);
        return { ok, diffRequest: refresh() };
      });
  }

  const write = (op: () => Promise<unknown>) => runWrite(op).then((r) => r?.ok ?? false);

  function applyLines(selection: LineSelection[]) {
    const c = chosen.current;
    const diff = shown?.diff;
    if (!c || !diff || shown.path !== c.path || shown.side !== c.side || lineGate.current !== null || writingNow.current) return;
    lineGate.current = Infinity;
    setLineBusy(true);
    const op =
      c.side === "Unstaged"
        ? () => commands.stageLines(repoId, c.path, diff.stamp, selection)
        : () => commands.unstageLines(repoId, c.path, diff.stamp, selection);
    runWrite(op).then((r) => {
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
    const life = lifetime.current;
    const withdraw = new AbortController();
    const pending: PendingDiscard = { file: f, staged: isStaged(status, f.path), withdraw };
    const stopFollowing = () => withdraw.abort();
    life.signal.addEventListener("abort", stopFollowing, { once: true });
    pendingDiscards.current.add(pending);
    confirm({ ...discardWording(f, status), signal: withdraw.signal }).then((yes) => {
      life.signal.removeEventListener("abort", stopFollowing);
      pendingDiscards.current.delete(pending);
      // Answered for this file as it was asked about, in this live panel only.
      if (yes && alive.current && !life.signal.aborted && !withdraw.signal.aborted) {
        write(() => commands.discard(repoId, [f.path]));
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
    <section aria-label="Diff" className="flex h-full min-h-0 flex-col">
      <div className="flex h-7 shrink-0 items-center justify-between border-b border-border bg-surface pr-1 pl-3 text-xs text-fg-muted">
        <span>
          {current.side === "Unstaged" ? "Not staged: the working tree compared with the index" : "Staged: the index compared with the last commit"}
        </span>
        <button aria-label="Close diff" data-diff-close="" className="rounded px-1.5 hover:bg-bg hover:text-fg" onClick={close}>
          ×
        </button>
      </div>
      <div className="min-h-0 flex-1">
        {current.diff && (
          <DiffView
            diff={current.diff}
            mode={current.side === "Unstaged" ? "stage" : "unstage"}
            onApply={applyLines}
            busy={lineBusy || writing}
          />
        )}
        {isFolder(current.path) && (
          <p role="note" className="px-3 py-1 text-xs text-fg-muted">
            {current.path} is an untracked folder. Stage it to add the files inside it that Git does not ignore.
          </p>
        )}
        {current.failed && (
          <p role="note" className="px-3 py-1 text-xs text-fg-muted">
            Could not read this diff.
          </p>
        )}
        {!current.diff && !current.failed && !isFolder(current.path) && (
          <p className="px-3 py-1 text-xs text-fg-muted">Loading diff…</p>
        )}
      </div>
    </section>
  );

  const stagedPaths = status.staged.flatMap((f) => (f.old_path ? [f.old_path, f.path] : [f.path]));
  return (
    <div className="flex h-full min-h-0 flex-col text-sm">
      <div className="min-h-0 flex-1 overflow-y-auto pb-2">
        {status.in_progress && <p className="border-b border-border px-3 py-1.5 text-xs">{IN_PROGRESS[status.in_progress]}</p>}
        {status.conflicted.length > 0 && (
          <>
            <ListHeading title="Conflicted" count={status.conflicted.length} />
            <p className="px-3 pb-1 text-xs text-fg-muted">Resolve these files before committing.</p>
            <ul aria-label="Conflicted files" className="pb-1">
              {status.conflicted.map((path) => (
                <li key={path} className="mg-file-row flex items-center gap-2 px-3 py-0.5">
                  <span aria-label="Conflicted" className="w-3 shrink-0 text-center font-mono text-xs text-accent">
                    {KIND_LETTER.Conflicted}
                  </span>
                  <span className="truncate" title={path}>
                    {path}
                  </span>
                </li>
              ))}
            </ul>
          </>
        )}
        <ListHeading
          title="Unstaged"
          count={status.unstaged.length}
          action={
            status.unstaged.length > 0 && (
              <button
                disabled={writing}
                className="rounded px-1.5 text-xs font-normal tracking-normal normal-case hover:bg-bg hover:text-fg disabled:opacity-50"
                onClick={() => write(() => commands.stage(repoId, status.unstaged.map((f) => f.path)))}
              >
                Stage all
              </button>
            )
          }
        />
        <ul aria-label="Unstaged changes">
          {status.unstaged.map((f) => (
            <FileRow
              key={f.path}
              file={f}
              intentToAdd={f.kind === "Added"}
              chosen={current?.side === "Unstaged" && current.path === f.path}
              onOpen={() => open({ side: "Unstaged", path: f.path })}
            >
              <RowButton label={`Discard ${f.path}`} disabled={writing} onClick={() => discard(f)}>
                ↺
              </RowButton>
              <RowButton
                label={`Stage ${f.path}`}
                disabled={writing}
                stagePath={f.path}
                onClick={() => write(() => commands.stage(repoId, [f.path]))}
              >
                +
              </RowButton>
            </FileRow>
          ))}
        </ul>
        <ListHeading
          title="Staged"
          count={status.staged.length}
          action={
            status.staged.length > 0 && (
              <button
                disabled={writing}
                className="rounded px-1.5 text-xs font-normal tracking-normal normal-case hover:bg-bg hover:text-fg disabled:opacity-50"
                onClick={() => write(() => commands.unstage(repoId, stagedPaths))}
              >
                Unstage all
              </button>
            )
          }
        />
        <ul aria-label="Staged changes">
          {status.staged.map((f) => (
            <FileRow
              key={f.path}
              file={f}
              chosen={current?.side === "Staged" && current.path === f.path}
              onOpen={() => open({ side: "Staged", path: f.path })}
            >
              <RowButton
                label={`Unstage ${f.path}`}
                disabled={writing}
                // A rename is unstaged whole: the new name leaves the index, the old one returns.
                onClick={() => write(() => commands.unstage(repoId, f.old_path ? [f.old_path, f.path] : [f.path]))}
              >
                −
              </RowButton>
            </FileRow>
          ))}
        </ul>
      </div>
      <CommitBox repoId={repoId} hasStaged={status.staged.length > 0} busy={writing} write={write} />
      {diffPanel && (diffHost ? createPortal(diffPanel, diffHost) : <div className="h-1/2 shrink-0 border-t border-border">{diffPanel}</div>)}
    </div>
  );
}

const IN_PROGRESS: Record<OpKind, string> = {
  Merge: "A merge is in progress.",
  Rebase: "A rebase is in progress.",
  CherryPick: "A cherry-pick is in progress.",
  Revert: "A revert is in progress.",
};

const isStaged = (s: Status, path: string) => s.staged.some((g) => g.path === path);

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
function discardWording(f: FileChange, s: Status) {
  const staged = isStaged(s, f.path);
  const base = { action: "Discard", danger: true as const };
  const never = "This cannot be undone.";
  if (f.kind === "Untracked" && isFolder(f.path)) {
    return {
      ...base,
      title: `Delete the folder ${f.path}?`,
      body: `${f.path} is not tracked by Git. Discarding deletes it from disk with every file inside it that Git does not ignore. ${never}`,
    };
  }
  if (f.kind === "Untracked") {
    return { ...base, title: `Delete ${f.path}?`, body: `${f.path} is not tracked by Git. Discarding deletes it from disk. ${never}` };
  }
  if (f.kind === "Added") {
    return {
      ...base,
      title: `Discard the contents of ${f.path}?`,
      body:
        `${f.path} was added with intent to add: it is listed as added, but none of its content is staged. ` +
        `Discarding empties the file: all of its contents are lost, and the empty file stays, still listed as added. ${never}`,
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
      ? `${f.path} returns to its staged content. Its changes that are not staged are lost; what is staged stays staged. ${never}`
      : `${f.path} returns to its content in the last commit. All of its changes are lost. ${never}`,
  };
}

function ListHeading({ title, count, action }: { title: string; count: number; action?: React.ReactNode }) {
  return (
    <div className="flex items-center justify-between px-3 pt-2 pb-1">
      <h2 className="text-xs font-semibold tracking-wider text-fg-muted uppercase">
        {title} <span className="font-normal tabular-nums">{count}</span>
      </h2>
      {action}
    </div>
  );
}

type FileRowProps = {
  file: FileChange;
  /** An unstaged addition: only `git add -N` makes one. */
  intentToAdd?: boolean;
  chosen: boolean;
  onOpen: () => void;
  children: React.ReactNode;
};

/** One file: choosing it shows its diff; its actions sit at the end of the row. */
function FileRow({ file, intentToAdd, chosen, onOpen, children }: FileRowProps) {
  const described = intentToAdd ? "Added with intent to add: none of its content is staged" : file.kind;
  return (
    <li className="mg-file-row group flex items-center hover:bg-bg">
      <button
        aria-current={chosen ? "true" : undefined}
        title={file.old_path ? `${file.old_path} → ${file.path}` : file.path}
        className="flex min-w-0 flex-1 items-center gap-2 py-0.5 pl-3 text-left aria-[current=true]:text-accent"
        onClick={onOpen}
      >
        <span aria-label={described} title={described} className="w-3 shrink-0 text-center font-mono text-xs text-fg-muted">
          {KIND_LETTER[file.kind]}
        </span>
        {file.old_path && (
          <>
            <span className="truncate text-fg-muted">{file.old_path}</span>
            <span aria-hidden="true" className="text-fg-muted">
              →
            </span>
          </>
        )}
        <span className="truncate">{file.path}</span>
      </button>
      <span className="flex shrink-0 pr-1">{children}</span>
    </li>
  );
}

type RowButtonProps = {
  label: string;
  disabled: boolean;
  onClick: () => void;
  /** Marks the Stage button for the measurement script. */
  stagePath?: string;
  children: React.ReactNode;
};

function RowButton({ label, disabled, onClick, stagePath, children }: RowButtonProps) {
  return (
    <button
      aria-label={label}
      title={label}
      data-stage-path={stagePath}
      disabled={disabled}
      className="w-6 rounded font-mono text-fg-muted hover:bg-surface hover:text-fg disabled:opacity-40 disabled:hover:bg-transparent"
      onClick={onClick}
    >
      {children}
    </button>
  );
}
