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
 *
 * With `blame` and blame turned on for the repository (`blameStore.ts`), the version shown
 * is blamed once its text is on screen: the gutter fills in when the answer arrives, never
 * holding the text back. A block's hover card names its commit in full; a click chooses
 * the block and shows a bar with `Show commit` and `File history`. Turning blame off, a new
 * diff, or the view closing cancels a blame still being read. Repository text in the card
 * and the bar goes through `oneLine`.
 */
import { Suspense, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { commands, type BlameAnswer, type BlameOf, type FileDiff, type LineSelection, type RepoId } from "../../ipc/bindings";
import { oneLine } from "../oplog/text";
import type { BlameView } from "./blameGutter";
import { layoutBlame, longDate, NOT_COMMITTED, shortId } from "./blameLayout";
import { nextReadAsk, useBlameOn } from "./blameStore";
import { LazyDiffEditor as DiffEditor, loadedEditor, loadEditor } from "./editorChunk";
import { selectionForHunk, selectionFromRange } from "./selection";
import { toDocument, type LineMeta } from "./toDocument";

/** What a diff offers: only showing it, or staging or unstaging its selected lines and hunks. */
export type DiffMode = "view" | "stage" | "unstage";

/** Where the version a diff shows can be blamed, and where a chosen block's buttons lead. */
export type BlameSource = {
  /** The repository the file is in. */
  repoId: RepoId;
  /** The version shown: a commit's, or the new side of a working-tree diff. */
  of: BlameOf;
  /**
   * HEAD's commit as the workspace last read it, for a working-tree version: a commit, an
   * amend or a reset changes which lines are committed without changing the file, so a new
   * HEAD reads the blame again. Unused for a commit's version.
   */
  head?: string | null;
  /** `Show commit`: selects commit `oid` in the graph. */
  onShowCommit?: (oid: string) => void;
  /** `File history`: opens the file's history as of commit `from`: the shown commit's, or null (HEAD) for a working-tree diff, whose path may be absent from an older commit a block names. */
  onFileHistory?: (path: string, from: string | null) => void;
};

/** Why a diff's version has no blame: no new side, or no text in it; null when it can be blamed. */
export function blameRefusal(diff: FileDiff): string | null {
  if (diff.kind === "Deleted") return "The file is deleted here: no lines to blame";
  if (diff.kind === "Conflicted") return "Resolve the conflict first";
  if (typeof diff.body === "string" || !("Text" in diff.body)) return "No text to blame";
  return null;
}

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
  /** Where the version shown can be blamed; no blame when absent. */
  blame?: BlameSource | null;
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
export function DiffView({ diff, mode = "view", onApply, busy = false, why = null, blame = null }: Props) {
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
  const blameView = useBlame(diff, doc.lineMeta, blame);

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
  if (!notice && blameView.note) notice = blameView.note;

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
      {blameView.bar}
      {hasLines && editor === "ready" && (
        <div className="min-h-0 flex-1">
          <Suspense fallback={null}>
            <DiffEditor
              text={doc.text}
              lineMeta={doc.lineMeta}
              label={`Diff of ${oneLine(diff.path)}`}
              blame={blameView.gutter}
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
      {blameView.card}
    </div>
  );
}

/** What blame adds to a diff: the gutter's input, a note, the chosen block's bar and the hover card. */
type BlameParts = { gutter: BlameView | null; note: string | null; bar: React.ReactNode; card: React.ReactNode };

/** The blame answer for one request, kept with what it was asked for (`key`); `answer` null when the read failed. */
type Blamed = { key: string; answer: BlameAnswer | null };

/**
 * Where `File history` starts for `diff` shown as `of`: the path in the commit shown, from that
 * commit; or, for a working-tree version, from HEAD, at the path HEAD has (a staged rename's old one).
 */
function historyOf(diff: FileDiff, of: BlameOf): [string, string | null] {
  if ("Commit" in of && of.Commit) return [diff.path, of.Commit];
  return [diff.kind === "Renamed" && diff.old_path ? diff.old_path : diff.path, null];
}

/** Words for why the core did not blame a file. */
function refusedWords(answer: BlameAnswer): string | null {
  if (!("Refused" in answer) || !answer.Refused) return null;
  const r = answer.Refused;
  if (r === "Binary") return "Blame is not shown: the file is binary.";
  if (r === "TooManyLines") return "Blame is not shown: the file has too many lines.";
  if (r === "NotAFile") return "Blame is not shown: this is not a file.";
  if (r === "Filtered") return "Blame is not shown for files that pass through a filter, such as Git LFS files.";
  if (r === "PartialClone") return "Blame is not shown: this repository is a partial clone, and the history of this file may not be on this computer.";
  if (r === "TooMuchOutput") return "Blame is not shown: Git's answer for this file is larger than GitPerseus reads.";
  return "Blame is not shown: the file is too large.";
}

/**
 * Blame for `diff` while it is on for `source`'s repository: read once the diff has lines
 * (cancelled when it is turned off, the diff changes or the view goes), laid over the
 * document, with the chosen block and the hovered one.
 */
function useBlame(diff: FileDiff, lineMeta: LineMeta[], source: BlameSource | null): BlameParts {
  const on = useBlameOn(source?.repoId ?? null);
  const wanted = on && source !== null && lineMeta.length > 0 && blameRefusal(diff) === null;
  const head = source && "Worktree" in source.of ? (source.head ?? "") : "";
  const key = source ? `${source.repoId}\u0000${JSON.stringify(source.of)}\u0000${diff.path}\u0000${diff.stamp}\u0000${head}` : "";
  const [blamed, setBlamed] = useState<Blamed | null>(null);
  const [selected, setSelected] = useState<{ key: string; block: number } | null>(null);
  const [hover, setHover] = useState<{ key: string; block: number; at: { x: number; y: number } } | null>(null);
  const sourceNow = useRef(source);
  sourceNow.current = source;

  useEffect(() => {
    const src = sourceNow.current;
    if (!wanted || !src) return;
    const ask = nextReadAsk();
    let current = true;
    let done = false;
    commands.blameFile(src.repoId, diff.path, src.of, ask).then(
      (answer) => {
        done = true;
        if (current) setBlamed({ key, answer });
      },
      (e) => {
        done = true;
        // A cancelled read was replaced or given up: nothing to say.
        if (current && !(typeof e === "object" && e !== null && "kind" in e && e.kind === "Cancelled")) setBlamed({ key, answer: null });
      },
    );
    return () => {
      current = false;
      if (!done) commands.readCancel(src.repoId, "Blame", ask).catch(() => {});
    };
  }, [wanted, key]);

  const answer = wanted && blamed?.key === key ? blamed.answer : undefined;
  const layout = useMemo(
    () => (answer && "Blamed" in answer && answer.Blamed ? layoutBlame(answer.Blamed, lineMeta) : null),
    [answer, lineMeta],
  );
  const chosen = layout && selected?.key === key && layout.blocks[selected.block] ? selected.block : null;
  const gutter = useMemo<BlameView | null>(
    () =>
      layout && {
        layout,
        selected: chosen,
        onHover: (block, at) => setHover(block === null || at === null ? null : { key, block, at }),
        onPick: (block) => setSelected((s) => (s?.key === key && s.block === block ? null : { key, block })),
      },
    [layout, chosen, key],
  );

  let note: string | null = null;
  if (answer === null) note = "Could not read blame for this file.";
  else if (answer) note = refusedWords(answer);

  const block = layout && chosen !== null ? layout.blocks[chosen] : null;
  const bar = block && source && (
    <div role="toolbar" aria-label="Chosen lines" className="flex h-7 shrink-0 items-center gap-2 border-b border-line bg-surface px-3 text-xs">
      {block.commit.uncommitted ? (
        <span className="min-w-0 flex-1 truncate text-fg-muted">{NOT_COMMITTED}</span>
      ) : (
        <>
          <span className="shrink-0 font-mono text-fg-muted">{shortId(block.commit.oid)}</span>
          <span className="min-w-0 flex-1 truncate">{oneLine(block.commit.summary)}</span>
        </>
      )}
      {source.onShowCommit && (
        <button
          className="shrink-0 rounded border border-border px-2 py-px hover:bg-raised disabled:opacity-50 disabled:hover:bg-transparent"
          disabled={block.commit.uncommitted}
          title={block.commit.uncommitted ? "These lines are not in a commit yet" : undefined}
          onClick={() => source.onShowCommit?.(block.commit.oid)}
        >
          Show commit
        </button>
      )}
      {source.onFileHistory && (
        <button
          className="shrink-0 rounded border border-border px-2 py-px hover:bg-raised"
          onClick={() => source.onFileHistory?.(...historyOf(diff, source.of))}
        >
          File history
        </button>
      )}
      <button aria-label="Unchoose these lines" className="shrink-0 rounded px-1.5 text-fg-muted hover:bg-raised hover:text-fg" onClick={() => setSelected(null)}>
        ×
      </button>
    </div>
  );

  const hovered = layout && hover?.key === key ? layout.blocks[hover.block] : null;
  const card = hovered && hover && (
    <HoverCard x={hover.at.x + 8} y={hover.at.y}>
      {hovered.commit.uncommitted ? (
        <p className="text-fg">{NOT_COMMITTED}</p>
      ) : (
        <>
          <p className="font-semibold break-words text-fg">{oneLine(hovered.commit.summary)}</p>
          <p className="text-fg-muted">
            {oneLine(hovered.commit.author)} &lt;{oneLine(hovered.commit.email)}&gt; · {longDate(hovered.commit.time)}
          </p>
          <p className="font-mono break-all text-fg-muted">{hovered.commit.oid}</p>
        </>
      )}
    </HoverCard>
  );
  return { gutter, note, bar: bar || null, card: card || null };
}

/** The room a hover card keeps from the window's edges, in pixels. */
const CARD_MARGIN = 8;

/**
 * A hover card at `x`, `y` (window pixels), moved left or up as far as it must be to stay
 * inside the window once its size is known.
 */
function HoverCard({ x, y, children }: { x: number; y: number; children: React.ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    el.style.left = `${Math.max(CARD_MARGIN, Math.min(x, window.innerWidth - width - CARD_MARGIN))}px`;
    el.style.top = `${Math.max(CARD_MARGIN, Math.min(y, window.innerHeight - height - CARD_MARGIN))}px`;
  }, [x, y]);
  return (
    <div
      ref={box}
      role="tooltip"
      style={{ position: "fixed", left: x, top: y }}
      className="pointer-events-none z-30 max-w-[28rem] rounded border border-border bg-raised px-3 py-2 text-xs shadow-lg"
    >
      {children}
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
