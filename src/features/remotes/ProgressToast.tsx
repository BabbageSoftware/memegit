/**
 * The progress of every running clone, fetch, pull and push, in one place at the
 * bottom of the window whichever tab is open (a clone has no tab yet). Each shows what
 * is running, Git's phase and percentage, and a Cancel button; a cancelled run says so
 * for a few seconds and then goes. Nothing is mounted while nothing runs.
 *
 * It sits above every modal layer (`layout/layers.ts` leaves it live), so Cancel stays
 * reachable by pointer while a dialog or a credential prompt is open; pressing it does
 * not take focus out of that dialog. So that a click meant for a dialog can never land on
 * it, while any layer is open it is docked in a band along the top edge of the window,
 * one line per row, 40 px high (`TOAST_BAND`); every layer keeps its box below that band
 * (`Modal`). With no layer it sits in the bottom-right corner, above the status bar: in
 * the corner's column under the notification cards (`notify/corner.ts`) when that column
 * is mounted, so the two never overlap.
 *
 * What it says aloud is held back: each entry's spoken progress changes at most once a
 * second, while its visible text follows every report.
 */
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { createPortal } from "react-dom";
import { subscribeLayers, topLayer } from "../layout/layers";
import { useCornerSlot } from "../notify/corner";
import { oneLine } from "../oplog/text";
import { cancelOp, useRemoteOps, type RemoteOp } from "./ops";

/** Whether any modal layer is open: the toast then docks in the top band. */
const layered = () => topLayer() !== null;

/** Every running operation (and one just cancelled), in the band, the corner's column or the corner; nothing while there is none. */
export function ProgressToast() {
  const ops = useRemoteOps();
  const band = useSyncExternalStore(subscribeLayers, layered);
  const slot = useCornerSlot();
  if (ops.length === 0) return null;
  const docked = !band && slot !== null;
  return createPortal(
    <ul
      aria-label="Running operations"
      data-mg-above-layers=""
      data-placement={band ? "top-band" : "corner"}
      onMouseDown={(e) => e.preventDefault()}
      className={
        band
          ? `fixed inset-x-0 top-0 z-[70] flex ${TOAST_BAND} items-stretch gap-2 overflow-x-auto overflow-y-hidden border-b border-line bg-surface px-2 py-1 text-xs text-fg shadow`
          : docked
            ? "flex flex-col gap-2 text-sm text-fg"
            : "fixed right-3 bottom-9 z-[70] flex w-80 flex-col gap-2 text-sm text-fg"
      }
    >
      {ops.map((op) =>
        op.ended === "Cancelled" ? <Cancelled key={op.opId} op={op} band={band} /> : <Running key={op.opId} op={op} band={band} />,
      )}
    </ul>,
    docked ? slot : document.body,
  );
}

/** The band's height; `Modal` keeps every layer's box below it (its `pt-14`). */
const TOAST_BAND = "h-10";

/** A run that ended cancelled: its label and `cancelled.`, shown briefly (`ENDED_SHOWN_MS`); `band`: docked in the top band. */
function Cancelled({ op, band }: { op: RemoteOp; band: boolean }) {
  // A label may hold a name from the repository: on one line wherever it is shown or spoken.
  const label = oneLine(op.label);
  return (
    <li
      role="status"
      className={
        band
          ? "flex shrink-0 items-center truncate rounded border border-border px-2 text-fg-muted"
          : "rounded-md border border-border bg-surface px-3 py-2 text-fg-muted shadow"
      }
    >
      {label}: cancelled.{op.kind === "Clone" && " Nothing was kept."}
    </li>
  );
}

/**
 * A running operation: its label (on one line), Git's phase and percentage, Cancel, and in
 * the corner a progress bar and the clone's ignored-password line; `band`: one line in the
 * top band.
 */
function Running({ op, band }: { op: RemoteOp; band: boolean }) {
  const label = oneLine(op.label);
  const phase = op.phase ? `${op.phase}${op.percent !== null ? ` ${op.percent}%` : ""}` : "Starting…";
  const spoken = useAtMostEverySecond(`${label}: ${phase}`);
  const cancel = (
    <button
      type="button"
      className="shrink-0 rounded border border-border px-2 py-0.5 text-xs hover:bg-bg disabled:opacity-50"
      disabled={op.cancelling}
      onClick={() => cancelOp(op.opId)}
    >
      {op.cancelling ? "Cancelling…" : "Cancel"}
    </button>
  );
  if (band) {
    // One line: what runs, its phase, Cancel. The rest shows again once no layer is open.
    return (
      <li aria-label={label} className="flex max-w-md min-w-0 shrink-0 items-center gap-2 rounded border border-border bg-bg px-2">
        <span role="status" className="sr-only">
          {spoken}
        </span>
        <span className="min-w-0 truncate font-medium" title={label}>
          {label}
        </span>
        <span className="shrink-0 text-fg-muted">{phase}</span>
        {cancel}
      </li>
    );
  }
  return (
    <li aria-label={label} className="flex flex-col gap-1 rounded-md border border-border bg-surface px-3 py-2 shadow">
      <span role="status" className="sr-only">
        {spoken}
      </span>
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate font-medium" title={label}>
          {label}
        </span>
        {cancel}
      </div>
      <p className="text-xs text-fg-muted">{phase}</p>
      <progress
        className="h-1 w-full accent-accent"
        aria-label={`${label} progress`}
        max={100}
        value={op.percent ?? undefined}
      />
      {op.passwordIgnored && (
        <p className="text-xs text-fg">
          The address held a password. It was not used and is not saved: Git asks for it instead.
        </p>
      )}
    </li>
  );
}

/** The least time between two changes of what a screen reader is told of one entry. */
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
      // The first change after the entry appears waits a full second too.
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
