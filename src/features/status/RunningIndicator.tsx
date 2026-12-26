/**
 * What is running, at the left end of the status bar: the one display of a run. It shows the
 * active repository's write in flight (the write gate's label) or its fetch, pull or push
 * with Git's phase and percentage (`remotes/ops.ts`), a small spinner, and Cancel; a run that
 * ended cancelled says so for `ENDED_SHOWN_MS` (`…: cancelled.`; a clone adds ` Nothing was
 * kept.`). What is not the active tab's (a clone, which has no tab; a write still running
 * in another tab) is shown too, so its Cancel is always reachable: the active tab's run
 * comes first, the others are one compact `+N` that opens a small list upward (each with
 * its label, phase and Cancel), closed by Escape and by a press outside it. With nothing
 * running in the active tab and one run elsewhere, that one is shown directly. Nothing is
 * drawn while nothing runs.
 *
 * Cancel is today's: `Cancel` then `Cancelling…`, disabled once asked; a fetch, pull or push
 * is stopped as its operation (`cancelOp`), any other write through its gate
 * (`cancelRunning`), which stops it only while the core can. Cancel is never disabled by a
 * running write: it is not a write.
 *
 * It sits above every modal layer: the status bar is in the app's root, which a dialog makes
 * inert, so the indicator is a portal in `document.body` marked `data-mg-above-layers`
 * (`layout/layers.ts` leaves it live), fixed over the bar's left end at the bar's height and
 * a fixed width; the bar keeps a place of that width in its line (`data-mg-indicator-place`),
 * so the branch moves right while something runs and nothing else moves. Every layer keeps
 * its box clear of the bar (`CLEAR_OF_STATUS_BAR` in `layout/bars.ts`), so a press meant for
 * a dialog never lands here; a press here while a dialog is open keeps the focus in it.
 *
 * A label may hold a branch or remote name: it is shown, titled, named and spoken through
 * `oneLine`, cut with an ellipsis when long, its whole text in `title`. What the indicator
 * says aloud is in one `role="status"` region of its own (the bar is not a live region),
 * there only while something runs or its last words are out, changing at most once a second,
 * while its visible text follows every report.
 */
import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import type { RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { topLayer } from "../layout/layers";
import { useRunningWrites, type RunningWrite } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { cancelOp, cancelRunning, useRemoteOps, type RemoteOp } from "../remotes/ops";

/** The indicator's width, as a class: the bar keeps a place of it (`INDICATOR_PLACE`). */
const INDICATOR_WIDTH = "w-72";
/** The bar's place for the indicator: its width less the bar's left padding (`px-3`). */
const INDICATOR_PLACE = "w-[16.5rem]";

/** One run as the indicator shows it. */
type Item = {
  /** Its operation id: a key, and what its Cancel stops. */
  key: string;
  /** The repository it runs in; null for a clone. */
  repoId: RepoId | null;
  /** What runs, on one line. */
  label: string;
  /** Git's phase and percentage of a remote operation (`Starting…` before the first); null for any other write. */
  phase: string | null;
  /** Cancel was asked and the run has not ended. */
  cancelling: boolean;
  /** The run ended cancelled: its short line, shown for a while. */
  ended: boolean;
  /** A clone: its cancelled line says nothing was kept. */
  clone: boolean;
  /** Asks the run to stop. */
  cancel: () => void;
};

/** A failure to ask the core to stop a write: shown as the core's error. */
const report = (e: unknown) => notifyError(toCoreError(e));

/** `op`'s phase as shown: `Receiving objects 42%`, or `Starting…` before Git's first. */
const phaseOf = (op: RemoteOp) => (op.phase ? `${op.phase}${op.percent !== null ? ` ${op.percent}%` : ""}` : "Starting…");

/** Every run: each repository's write in flight (with its remote operation, if it is one), then the clones and the cancelled lines. */
function itemsOf(writes: ReadonlyMap<RepoId, RunningWrite>, ops: readonly RemoteOp[]): Item[] {
  const items: Item[] = [];
  const shown = new Set<string>();
  for (const [repoId, w] of writes) {
    const op = ops.find((o) => o.opId === w.opId && o.ended === null);
    if (op) shown.add(op.opId);
    items.push({
      key: w.opId,
      repoId,
      label: oneLine(w.label),
      phase: op ? phaseOf(op) : null,
      cancelling: w.cancelling || (op?.cancelling ?? false),
      ended: false,
      clone: false,
      cancel: () => cancelRunning(repoId, report, w.opId),
    });
  }
  for (const op of ops) {
    if (shown.has(op.opId) || (op.ended === null && op.repoId !== null)) continue;
    items.push({
      key: op.opId,
      repoId: op.repoId,
      label: oneLine(op.label),
      phase: op.ended === null ? phaseOf(op) : null,
      cancelling: op.cancelling,
      ended: op.ended !== null,
      clone: op.kind === "Clone",
      cancel: () => cancelOp(op.opId),
    });
  }
  return items;
}

/** What `item` says, seen and heard: `label · phase`, the label alone, or its cancelled line. */
function lineOf(item: Item, sep: string): string {
  if (item.ended) return `${item.label}: cancelled.${item.clone ? " Nothing was kept." : ""}`;
  return item.phase === null ? item.label : `${item.label}${sep}${item.phase}`;
}

/**
 * The running indicator for the status bar of tab `repoId` (null: no repository): the bar's
 * place for it, and the indicator itself in `document.body` (see the file's header).
 */
export function RunningIndicator({ repoId }: { repoId: RepoId | null }) {
  const items = itemsOf(useRunningWrites(), useRemoteOps());
  const active = items.filter((i) => i.repoId !== null && i.repoId === repoId);
  const others = items.filter((i) => !active.includes(i));
  const first = active[0] ?? (others.length === 1 ? others[0] : null);
  const rest = [...active.slice(1), ...others].filter((i) => i !== first);
  const said = useAtMostEverySecond(items.map((i) => lineOf(i, ": ")).join(". "));
  return (
    <>
      {items.length > 0 && <span aria-hidden="true" data-mg-indicator-place="" className={`${INDICATOR_PLACE} shrink-0`} />}
      {createPortal(
        <div
          data-mg-indicator=""
          data-mg-above-layers=""
          // While a dialog is open a press here keeps the focus in the dialog.
          onMouseDown={(e) => topLayer() !== null && e.preventDefault()}
        >
          {/* Mounted empty with the first run (its words come a second later, so they are
              read), and gone once nothing runs and nothing is left to say. */}
          {(items.length > 0 || said !== "") && (
            <div role="status" className="sr-only">
              {said}
            </div>
          )}
          {items.length > 0 && (
            <div
              role="group"
              aria-label="Running operations"
              className={`fixed bottom-0 left-0 z-[70] flex h-6 ${INDICATOR_WIDTH} items-center gap-2 border-t border-line bg-surface px-3 text-xs whitespace-nowrap text-fg-muted`}
            >
              {first && <Run item={first} />}
              {rest.length > 0 && <More items={rest} />}
            </div>
          )}
        </div>,
        document.body,
      )}
    </>
  );
}

/** One run on the bar's line: the spinner, what runs (cut, titled), and Cancel; a cancelled run's line alone. */
function Run({ item }: { item: Item }) {
  const text = lineOf(item, " · ");
  return (
    <>
      {!item.ended && <span aria-hidden="true" className="mg-spinner shrink-0" />}
      <span title={text} className="min-w-0 flex-1 truncate">
        {text}
      </span>
      {!item.ended && <CancelButton item={item} />}
    </>
  );
}

/** `item`'s Cancel: `Cancel`, then `Cancelling…`, disabled, once asked. */
function CancelButton({ item }: { item: Item }) {
  return (
    <button
      type="button"
      aria-label={`Cancel ${item.label}`}
      className="shrink-0 rounded border border-border px-1.5 leading-4 text-fg hover:bg-raised disabled:opacity-50"
      disabled={item.cancelling}
      onClick={item.cancel}
    >
      {item.cancelling ? "Cancelling…" : "Cancel"}
    </button>
  );
}

/** The compact `+N` of the runs not shown first, opening their list upward. */
function More({ items }: { items: Item[] }) {
  const [open, setOpen] = useState(false);
  const toggle = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => {
    if (!open) return;
    const press = (e: Event) => {
      const t = e.target instanceof Node ? e.target : null;
      if (t && (list.current?.contains(t) || toggle.current?.contains(t))) return;
      setOpen(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // Only with focus in the list, on its button or on nothing: an Escape meant for a
      // dialog or a field goes there.
      const at = document.activeElement;
      if (!(at === null || at === document.body || list.current?.contains(at) || at === toggle.current)) return;
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      if (list.current?.contains(at)) toggle.current?.focus();
    };
    document.addEventListener("pointerdown", press, true);
    document.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("pointerdown", press, true);
      document.removeEventListener("keydown", key, true);
    };
  }, [open]);
  return (
    <>
      <button
        ref={toggle}
        type="button"
        aria-label={`${items.length} more running`}
        aria-haspopup="true"
        aria-expanded={open}
        className="shrink-0 rounded border border-border px-1.5 leading-4 text-fg hover:bg-raised"
        onClick={() => setOpen((o) => !o)}
      >
        +{items.length}
      </button>
      {open && (
        <ul
          ref={list}
          aria-label="Other running operations"
          className="absolute bottom-full left-2 mb-1 flex max-h-60 w-80 flex-col gap-1 overflow-y-auto rounded-md border border-border bg-surface p-1 shadow-lg"
        >
          {items.map((i) => (
            <Row key={i.key} item={i} />
          ))}
        </ul>
      )}
    </>
  );
}

/** One row of the `+N` list: what runs and its phase on one line, and its Cancel. */
function Row({ item }: { item: Item }): ReactNode {
  const text = lineOf(item, " · ");
  return (
    <li className="flex h-6 min-w-0 items-center gap-2 px-2">
      <span title={text} className="min-w-0 flex-1 truncate">
        {text}
      </span>
      {!item.ended && <CancelButton item={item} />}
    </li>
  );
}

/** The least time between two changes of what a screen reader is told. */
const SPEAK_EVERY_MS = 1000;

/** `value`, changing at most once every `SPEAK_EVERY_MS`: the latest value wins. */
function useAtMostEverySecond(value: string): string {
  const [shown, setShown] = useState(value);
  const last = useRef(0);
  useEffect(() => {
    if (value === shown) return;
    const wait = last.current + SPEAK_EVERY_MS - Date.now();
    const show = () => {
      last.current = Date.now();
      setShown(value);
    };
    if (last.current === 0) {
      // The first change waits a full second too.
      last.current = Date.now();
      const t = setTimeout(show, SPEAK_EVERY_MS);
      return () => clearTimeout(t);
    }
    if (wait <= 0) {
      show();
      return;
    }
    const t = setTimeout(show, wait);
    return () => clearTimeout(t);
  }, [value, shown]);
  return shown;
}
