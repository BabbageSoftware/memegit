/**
 * The selected commit: its message, author, parents and changed files. Choosing a file
 * reads its diff and shows it, in `diffHost` when one is given (the workspace's bottom
 * panel), else below the files.
 *
 * Answers can arrive after the selection has moved on. Each answer is kept with the
 * commit (and file) it was asked for and shown only while that is still the selection,
 * and an answer that a newer request has replaced is dropped, so a newer selection
 * never shows an older commit's files or diff. Only the diff on screen is held.
 */
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { chooseMember } from "../layout/panelState";
import { saveView, viewOf } from "../layout/viewState";
import { commands, type ChangeKind, type CommitDetails as Details, type FileDiff, type RepoId } from "../../ipc/bindings";
import { FileList } from "../changes/FileList";
import { DiffView } from "../diff/DiffView";

type Props = {
  repoId: RepoId;
  oid: string;
  onError: (e: unknown) => void;
  /** Where the diff is shown; below the files when absent. */
  diffHost?: HTMLElement | null;
};

/** `details` is null when reading them failed. */
type Loaded = { oid: string; details: Details | null };
/** `diff` is null while it is read; `failed` when reading it failed. */
type Shown = { oid: string; path: string; diff: FileDiff | null; failed?: boolean };

export function CommitDetails({ repoId, oid, onError, diffHost }: Props) {
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [shown, setShown] = useState<Shown | null>(null);
  // Increases with every diff request and every change of commit: an answer is used
  // only if no request was made after it.
  const diffRequest = useRef(0);
  const report = useRef(onError);
  report.current = onError;

  useEffect(() => {
    let current = true;
    diffRequest.current++;
    setShown(null);
    commands.commitDetails(repoId, oid).then(
      (details) => {
        if (!current) return;
        setLoaded({ oid, details });
        // The file whose diff was open when this tab was last shown.
        const kept = viewOf(repoId).commitFile;
        if (kept?.oid === oid && details.files.some((f) => f.path === kept.path)) show(kept.path);
      },
      (e) => {
        if (!current) return;
        setLoaded({ oid, details: null });
        report.current(e);
      },
    );
    return () => {
      current = false;
      diffRequest.current++;
    };
  }, [repoId, oid]);

  /** The person chose `path`: its diff is read and the bottom panel shows the diff. */
  function open(path: string) {
    chooseMember("diff", repoId);
    show(path);
  }

  /** Reads and shows `path`'s diff, leaving the bottom panel's member as it is. */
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

  function close() {
    diffRequest.current++;
    saveView(repoId, { commitFile: null });
    setShown(null);
  }

  // Never another commit's: until this one's answer is in, nothing is shown.
  const ours = loaded?.oid === oid ? loaded : null;
  const details = ours?.details ?? null;
  const current = shown?.oid === oid ? shown : null;

  const diffPanel = current && (
    <section aria-label="Diff" className="flex h-full min-h-0 flex-col">
      <div className="flex h-7 shrink-0 items-center justify-between border-b border-border bg-surface pr-1 pl-3 text-xs text-fg-muted">
        <span>
          {current.failed
            ? current.path
            : !current.diff
              ? "Loading diff…"
              : details && details.parents.length === 0
                ? "Compared with an empty tree: this is the first commit"
                : "Compared with the first parent"}
        </span>
        <button
          aria-label="Close diff"
          data-diff-close=""
          className="rounded px-1.5 hover:bg-bg hover:text-fg"
          onClick={close}
        >
          ×
        </button>
      </div>
      <div className="min-h-0 flex-1">
        {current.diff && <DiffView diff={current.diff} />}
        {current.failed && (
          <p role="note" className="px-3 py-1 text-xs text-fg-muted">
            Could not read this diff.
          </p>
        )}
      </div>
    </section>
  );

  return (
    <div className="flex h-full min-h-0 flex-col text-sm">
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
                title={f.old_path ? `${f.old_path} → ${f.path}` : f.path}
                className="flex h-full w-full items-center gap-2 px-3 text-left hover:bg-raised aria-[current=true]:bg-raised aria-[current=true]:text-accent"
                onClick={() => open(f.path)}
              >
                <span aria-label={f.kind} className={KIND_LETTER_CLASS[f.kind]}>
                  {KIND_LETTER[f.kind]}
                </span>
                <span className="truncate">{f.path}</span>
              </button>
            )}
          />
        </>
      ) : (
        <p className="p-3 text-fg-muted">{ours ? "Could not read this commit." : "Loading commit…"}</p>
      )}
      {diffPanel && (diffHost ? createPortal(diffPanel, diffHost) : <div className="h-1/2 shrink-0 border-t border-line">{diffPanel}</div>)}
    </div>
  );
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

/** Message, author and commit ids. Everything from the repository is plain text. */
function Header({ details }: { details: Details }) {
  const newline = details.message.indexOf("\n");
  const summary = newline < 0 ? details.message : details.message.slice(0, newline);
  const body = newline < 0 ? "" : details.message.slice(newline + 1).trim();
  const { author, committer } = details;
  return (
    <header className="flex max-h-[45%] shrink-0 flex-col gap-1 overflow-y-auto border-b border-line bg-raised p-3">
      <p className="font-semibold break-words whitespace-pre-wrap text-fg">{summary}</p>
      {body && <p className="text-xs break-words whitespace-pre-wrap text-fg">{body}</p>}
      <p className="text-xs text-fg-muted">
        {author.name} &lt;{author.email}&gt; · {formatTime(details.time)}
      </p>
      {(committer.name !== author.name || committer.email !== author.email) && (
        <p className="text-xs text-fg-muted">
          committed by {committer.name} &lt;{committer.email}&gt;
        </p>
      )}
      <p className="font-mono text-xs text-fg-muted">
        {details.oid.slice(0, 10)}
        {details.parents.length > 0 && ` ← ${details.parents.map((p) => p.slice(0, 7)).join(", ")}`}
      </p>
    </header>
  );
}

function formatTime(seconds: number): string {
  return new Date(seconds * 1000).toLocaleString("en", { dateStyle: "medium", timeStyle: "short" });
}
