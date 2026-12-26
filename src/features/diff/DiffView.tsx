/**
 * One file's diff: its path (through `oneLine`, also in the editor's name), a notice when
 * there is no text to show or only part of it, and the lines in a CodeMirror editor. The
 * editor's code is loaded the first time a diff with lines is shown, never before.
 *
 * In `stage` or `unstage` mode the lines can be selected, and a button hands the
 * selected changed lines to `onApply`, where line staging can take them: a whole,
 * untruncated text diff of a file that kept its name and type (and, to unstage, is not
 * staged for deletion), as the core requires. Otherwise it says to use the whole file.
 * Each hunk then has a header with a button that stages (or unstages) every changed line
 * of that hunk, through the same line staging.
 */
import { Suspense, useEffect, useMemo, useState } from "react";
import type { FileDiff, LineSelection } from "../../ipc/bindings";
import { oneLine } from "../oplog/text";
import { LazyDiffEditor as DiffEditor, loadedEditor, loadEditor } from "./editorChunk";
import { selectionForHunk, selectionFromRange } from "./selection";
import { toDocument } from "./toDocument";

/** What a diff offers: only showing it, or staging or unstaging its selected lines and hunks. */
export type DiffMode = "view" | "stage" | "unstage";

/** What a panel hands the diff of one file. */
type Props = {
  /** The file's diff, as the core read it. */
  diff: FileDiff;
  /** `view` (the default) only shows; `stage` and `unstage` offer the selected lines. */
  mode?: DiffMode;
  /** Called with the selected changed lines when the person stages or unstages them. */
  onApply?: (selection: LineSelection[]) => void;
  /** A line operation is under way or its result not yet read: the button waits. */
  busy?: boolean;
  /** Why the buttons wait when a write of the repository runs (the write gate's reason): their tip then. */
  why?: string | null;
};

/** Why line staging cannot take this diff in `mode`; null when it can. */
function lineStagingRefusal(diff: FileDiff, mode: DiffMode, lines: number): string | null {
  if (lines === 0) return ""; // no editor: the notice says why
  if (diff.truncated) return "Only part of this diff is shown, so lines cannot be chosen";
  if (diff.kind === "Renamed" || diff.kind === "TypeChanged") return "This file changed name or type";
  if (diff.kind === "Conflicted") return "This file has unresolved conflicts";
  if (mode === "unstage" && diff.kind === "Deleted") return "This file is staged for deletion";
  return null;
}

/**
 * The diff of one file: a header with its path (and old path when renamed), CRLF, and the
 * line staging button or why line staging cannot be used; a notice; then the editor, once its
 * code is loaded. A selection belongs to the diff it was made in: a new diff starts with none.
 */
export function DiffView({ diff, mode = "view", onApply, busy = false, why = null }: Props) {
  const doc = useMemo(() => toDocument(diff), [diff]);
  const hasLines = doc.lineMeta.length > 0;
  const [editor, setEditor] = useState<"loading" | "ready" | "failed">(loadedEditor() ? "ready" : "loading");
  // The selected document lines, for this diff only: a new diff starts with none.
  const [range, setRange] = useState<{ diff: FileDiff; from: number; to: number } | null>(null);
  const refusal = mode === "view" ? null : lineStagingRefusal(diff, mode, doc.lineMeta.length);
  const lineStaging = mode !== "view" && refusal === null;
  const selection = useMemo(
    () => (range && range.diff === diff ? selectionFromRange(doc.lineMeta, range.from, range.to) : []),
    [range, diff, doc],
  );

  const headers = useMemo(() => hunkHeaders(diff), [diff]);

  useEffect(() => {
    if (!hasLines || editor !== "loading") return;
    let current = true;
    loadEditor().then(
      () => current && setEditor("ready"),
      (e) => {
        console.error("could not load the diff editor", e);
        if (current) setEditor("failed");
      },
    );
    return () => {
      current = false;
    };
  }, [hasLines, editor]);

  const body = diff.body;
  let notice: string | null = null;
  if (body === "Binary") notice = "Binary file: no line changes to show.";
  else if ("TooLarge" in body && body.TooLarge) {
    notice = `This file is too large to compare (${formatBytes(body.TooLarge.bytes)}).`;
  } else if (doc.lineMeta.length === 0) notice = "No changes to the content.";
  else if (editor === "failed") notice = "The diff editor could not be loaded. Choose the file again to retry.";
  else if (diff.truncated) notice = `Only the first ${doc.lineMeta.length.toLocaleString("en")} lines of this diff are shown.`;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex h-7 shrink-0 items-center gap-2 border-b border-line px-3 text-xs">
        {diff.old_path && diff.old_path !== diff.path && (
          <>
            <span className="truncate text-fg-muted">{oneLine(diff.old_path)}</span>
            <span aria-hidden="true" className="text-fg-muted">
              →
            </span>
            <span className="sr-only"> renamed to </span>
          </>
        )}
        <span className="truncate font-medium">{oneLine(diff.path)}</span>
        {diff.crlf && <span className="shrink-0 text-fg-muted">CRLF</span>}
        {lineStaging && (
          <button
            className="ml-auto shrink-0 rounded border border-border px-2 py-px hover:bg-surface disabled:opacity-50 disabled:hover:bg-transparent"
            disabled={busy || selection.length === 0}
            title={busy && why ? why : selection.length === 0 ? "Select changed lines first" : undefined}
            onClick={() => onApply?.(selection)}
          >
            {mode === "stage" ? "Stage selected lines" : "Unstage selected lines"}
          </button>
        )}
        {refusal && <span className="ml-auto shrink-0 text-fg-muted">{refusal}: use the whole file.</span>}
      </header>
      {notice && (
        <p role="note" className="shrink-0 border-b border-line bg-surface px-3 py-1 text-xs text-fg-muted">
          {notice}
        </p>
      )}
      {hasLines && editor === "ready" && (
        <div className="min-h-0 flex-1">
          <Suspense fallback={null}>
            <DiffEditor
              text={doc.text}
              lineMeta={doc.lineMeta}
              label={`Diff of ${oneLine(diff.path)}`}
              onSelectionChange={lineStaging ? (from, to) => setRange({ diff, from, to }) : undefined}
              hunks={
                lineStaging
                  ? {
                      headers,
                      action: mode === "stage" ? "Stage hunk" : "Unstage hunk",
                      busy,
                      why,
                      onHunk: (h) => {
                        const lines = selectionForHunk(doc.lineMeta, h);
                        if (!busy && lines.length > 0) onApply?.(lines);
                      },
                    }
                  : undefined
              }
            />
          </Suspense>
        </div>
      )}
    </div>
  );
}

/** Each hunk's header: where it is in the old and new file, in words. */
function hunkHeaders(diff: FileDiff): string[] {
  const body = diff.body;
  if (typeof body === "string" || !("Text" in body) || !body.Text) return [];
  const span = (start: number, count: number) => (count === 0 ? "none" : count === 1 ? `line ${start}` : `lines ${start}–${start + count - 1}`);
  return body.Text.map(
    (h, i, all) => `Hunk ${i + 1} of ${all.length} · was ${span(h.old_start, h.old_lines)}, now ${span(h.new_start, h.new_lines)}`,
  );
}

/** Bytes as people read them, in decimal units. */
function formatBytes(bytes: number): string {
  if (bytes >= 1_000_000) return `${(bytes / 1_000_000).toFixed(1)} MB`;
  if (bytes >= 1_000) return `${(bytes / 1_000).toFixed(1)} kB`;
  return `${bytes} bytes`;
}
