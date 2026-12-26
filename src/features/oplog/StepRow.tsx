/**
 * The rows of the operation log: one log entry (a command, its status, its output when
 * opened), and one step (its title, time, duration and state, with the Undo button when
 * Cmd+Z means it) that opens to show its entries.
 *
 * An entry row is memoized on its own props: an entry never changes once logged, so a
 * new entry, a toggle elsewhere or a new timeline renders no other entry again, and an
 * opened entry's output (up to 64 KiB) is turned into visible text only when it is drawn
 * for the first time. A step row is memoized too (`sameStepRow`): a new log entry renders
 * no step row again.
 */
import { memo, type RefObject } from "react";
import type { OpLogEntry, RepoId } from "../../ipc/bindings";
import { useBusyTitle } from "../actions/busyTitle";
import { requestUndo, type StepInfo } from "../steps/store";
import { failedText, stateText } from "../steps/words";
import { entryStatus, oneLine, visibleText } from "./text";

/** One entry row's props. */
type EntryProps = {
  /** The logged command. */
  entry: OpLogEntry;
  /** Its output is shown. */
  expanded: boolean;
  /** It is the entry a link was followed to: outlined, and `aria-current`. */
  marked: boolean;
  /** Receives the marked row's element. */
  markRef: RefObject<HTMLLIElement | null>;
  /** Its row was pressed: open or close its output. */
  onToggle: (seq: number) => void;
};

/**
 * One log entry: its start time, its command and its status, and when opened its output.
 * The command and the output, which may hold anything a remote or a hook printed, go
 * through `visibleText`.
 */
export const EntryRow = memo(function EntryRow({ entry: e, expanded, marked, markRef, onToggle }: EntryProps) {
  return (
    <li
      ref={marked ? markRef : undefined}
      aria-current={marked || undefined}
      className={`mg-log-row border-b border-line ${marked ? "bg-surface outline-2 -outline-offset-2 outline-accent" : ""}`}
    >
      <button
        aria-expanded={expanded}
        className="flex w-full items-baseline gap-3 px-3 py-0.5 text-left hover:bg-surface"
        onClick={() => onToggle(e.seq)}
      >
        <span className="shrink-0 text-fg-muted">{new Date(e.started_ms).toLocaleTimeString()}</span>
        <bdi data-command="" className="min-w-0 flex-1 truncate">
          {visibleText(e.command)}
        </bdi>
        {e.automatic && <span className="shrink-0 text-fg-muted">automatic</span>}
        <span className={`shrink-0 ${e.exit_code === 0 ? "text-fg-muted" : "text-danger"}`}>{entryStatus(e)}</span>
      </button>
      {expanded && (
        <pre className="mx-3 mb-1 max-h-60 overflow-auto rounded bg-surface p-2 break-words whitespace-pre-wrap select-text [unicode-bidi:isolate]">
          {`$ ${visibleText(e.command)}\n`}
          {e.output === "" ? "(no output)" : visibleText(e.output)}
        </pre>
      )}
    </li>
  );
});

/** One step row's props. */
type StepProps = {
  /** The repository whose undo the Undo button asks for. */
  repoId: RepoId;
  /** The step shown. */
  step: StepInfo;
  /** The step's log entries, oldest first. */
  entries: OpLogEntry[];
  /** `targetLabel` of the timeline's target when it is this step; null otherwise. */
  undoLabel: string | null;
  /** Cmd+Z finishes this step's undo. */
  finish: boolean;
  /** Its entries are listed. */
  expanded: boolean;
  /** It is the step a link was followed to. */
  marked: boolean;
  /** The entry `seq` marked, if any. */
  markedSeq: number | null;
  /** The entries opened. */
  open: ReadonlySet<number>;
  /** Receives the marked row's element. */
  markRef: RefObject<HTMLLIElement | null>;
  /** Its row was pressed: list or hide its entries. */
  onToggle: (step: number) => void;
  /** One of its entries was pressed. */
  onToggleEntry: (seq: number) => void;
};

/**
 * Whether a step row would draw the same: its entries by identity (an entry never changes
 * once logged), and which of them are opened or marked only while the step is open (a
 * closed step draws none of them). A new log entry elsewhere, or a toggle in another
 * step, renders no row again.
 */
function sameStepRow(a: StepProps, b: StepProps): boolean {
  if (
    a.repoId !== b.repoId ||
    a.step !== b.step ||
    a.undoLabel !== b.undoLabel ||
    a.finish !== b.finish ||
    a.expanded !== b.expanded ||
    a.marked !== b.marked ||
    a.markRef !== b.markRef ||
    a.onToggle !== b.onToggle ||
    a.onToggleEntry !== b.onToggleEntry ||
    a.entries.length !== b.entries.length ||
    a.entries.some((e, i) => e !== b.entries[i])
  ) {
    return false;
  }
  if (!a.expanded) return true;
  return a.entries.every((e) => a.open.has(e.seq) === b.open.has(e.seq) && (e.seq === a.markedSeq) === (e.seq === b.markedSeq));
}

/**
 * One step: its start time, its title (through `oneLine`, struck through once undone), its
 * duration, why it failed and its undo state, the Undo button when Cmd+Z means it (it asks
 * for the undo dialog, `requestUndo`; disabled, saying why, while a write of the repository
 * runs), and when opened its entries.
 */
export const StepRow = memo(function StepRow({ repoId, step, entries, undoLabel, finish, expanded, marked, markedSeq, open, markRef, onToggle, onToggleEntry }: StepProps) {
  const state = stateText(step);
  const failed = failedText(step);
  const cannot = typeof step.undo === "object" && "Cannot" in step.undo;
  return (
    <li
      ref={marked ? markRef : undefined}
      aria-current={marked || undefined}
      className={`border-b border-line ${marked ? "bg-surface outline-2 -outline-offset-2 outline-accent" : ""}`}
    >
      <div className="flex items-baseline">
        <button
          aria-expanded={expanded}
          className="flex min-w-0 flex-1 items-baseline gap-3 px-3 py-0.5 text-left hover:bg-surface"
          onClick={() => onToggle(step.number)}
        >
          <span className="shrink-0 text-fg-muted">{new Date(step.started_ms).toLocaleTimeString()}</span>
          <bdi data-title="" className={`min-w-0 flex-1 truncate font-sans ${step.undo === "Undone" ? "line-through" : ""}`}>
            {oneLine(step.title)}
          </bdi>
          <span className="shrink-0 text-fg-muted">{`${step.duration_ms} ms`}</span>
          {failed !== null && <span className="shrink-0 font-sans text-danger">{failed}</span>}
          {state !== "" && <span className={`shrink-0 font-sans ${cannot ? "text-danger" : "text-fg-muted"}`}>{state}</span>}
        </button>
        {undoLabel !== null && <UndoButton repoId={repoId} label={undoLabel} finish={finish} />}
      </div>
      {expanded && (
        <ul aria-label={`Commands of ${oneLine(step.title)}`} className="pl-4">
          {entries.map((e) => (
            <EntryRow key={e.seq} entry={e} expanded={open.has(e.seq)} marked={e.seq === markedSeq} markRef={markRef} onToggle={onToggleEntry} />
          ))}
        </ul>
      )}
    </li>
  );
}, sameStepRow);

/**
 * The Undo (or Finish undo) button of the step Cmd+Z means, named `label`: it asks for the
 * undo dialog; while a write of `repoId` runs it is disabled, the write gate's reason its tip.
 */
function UndoButton({ repoId, label, finish }: { repoId: RepoId; label: string; finish: boolean }) {
  const busy = useBusyTitle(repoId);
  return (
    <button
      aria-label={label}
      title={busy ?? undefined}
      disabled={busy !== null}
      className="mx-2 shrink-0 rounded border border-border px-2 font-sans hover:bg-surface disabled:opacity-50 disabled:hover:bg-transparent"
      onClick={() => requestUndo(repoId)}
    >
      {finish ? "Finish undo" : "Undo"}
    </button>
  );
}
