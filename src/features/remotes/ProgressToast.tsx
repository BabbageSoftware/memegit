/**
 * The progress of every running clone, fetch, pull and push, in one place at the
 * bottom of the window whichever tab is open (a clone has no tab yet). Each shows what
 * is running, Git's phase and percentage, and a Cancel button; a cancelled run says so
 * for a few seconds and then goes. Nothing is mounted while nothing runs.
 *
 * It sits above every modal layer (`layout/layers.ts` leaves it live), so Cancel stays
 * reachable by pointer while a dialog or a credential prompt is open; pressing it does
 * not take focus out of that dialog.
 *
 * What it says aloud is held back: each entry's spoken progress changes at most once a
 * second, while its visible text follows every report.
 */
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { cancelOp, useRemoteOps, type RemoteOp } from "./ops";

export function ProgressToast() {
  const ops = useRemoteOps();
  if (ops.length === 0) return null;
  return createPortal(
    <ul
      aria-label="Running operations"
      data-mg-above-layers=""
      onMouseDown={(e) => e.preventDefault()}
      className="fixed right-3 bottom-3 z-[70] flex w-80 flex-col gap-2 text-sm text-fg"
    >
      {ops.map((op) => (
        <Entry key={op.opId} op={op} />
      ))}
    </ul>,
    document.body,
  );
}

function Entry({ op }: { op: RemoteOp }) {
  if (op.ended === "Cancelled") {
    return (
      <li role="status" className="rounded-md border border-border bg-surface px-3 py-2 text-fg-muted shadow">
        {op.label}: cancelled.{op.kind === "Clone" && " Nothing was kept."}
      </li>
    );
  }
  const phase = op.phase ? `${op.phase}${op.percent !== null ? ` ${op.percent}%` : ""}` : "Starting…";
  const spoken = useAtMostEverySecond(`${op.label}: ${phase}`);
  return (
    <li aria-label={op.label} className="flex flex-col gap-1 rounded-md border border-border bg-surface px-3 py-2 shadow">
      <span role="status" className="sr-only">
        {spoken}
      </span>
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1 truncate font-medium" title={op.label}>
          {op.label}
        </span>
        <button
          type="button"
          className="shrink-0 rounded border border-border px-2 py-0.5 text-xs hover:bg-bg disabled:opacity-50"
          disabled={op.cancelling}
          onClick={() => cancelOp(op.opId)}
        >
          {op.cancelling ? "Cancelling…" : "Cancel"}
        </button>
      </div>
      <p className="text-xs text-fg-muted">{phase}</p>
      <progress
        className="h-1 w-full accent-accent"
        aria-label={`${op.label} progress`}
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
