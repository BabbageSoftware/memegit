/**
 * The window's last line: at its left end what is running, with Cancel (the running
 * indicator, `RunningIndicator.tsx`, drawn first and only while something runs), then the
 * active branch with its ahead and behind counts, and on the right the newest result. One
 * line of fixed height; not a live region, so commands and failures are not announced here
 * (a failure is announced once, on its toast; the running indicator speaks through a
 * region of its own).
 *
 * The newest result is the receipt of the active repository's newest step (its main
 * command and its duration), or the newest unread error when that is newer: an error is
 * not always a step (a refusal runs no command). A receipt that succeeded opens its step
 * in the operation log. A failure carries the cross mark and the danger colour, its
 * background flashes once when it arrives (not under reduced motion: `theme.css`), and
 * pressing it opens its card upward (`notify/Popover.tsx`). A failed step's card is the
 * error that names its main command's log entry, else the error raised as it ended that
 * names another log entry (another of its commands failed); with none, it opens the log
 * as before.
 *
 * While the active repository's background fetches are failing, `Auto fetch failing`
 * stands before the result, in the danger colour. The notification of that failure is
 * never shown in place of the receipt: background fetches leave the receipt of the
 * person's last action where it is.
 */
import { useLayoutEffect, useRef, useState } from "react";
import { ErrorMarkIcon } from "../icons/icons";
import { showStep } from "../layout/panelState";
import { FailurePopover, POPOVER_TOGGLE } from "../notify/Popover";
import { useNotifications, type Notification } from "../notify/store";
import { useFetchState } from "../remotes/autoFetch";
import { oneLine, shortCommand, visibleText } from "../oplog/text";
import type { HeadState, RepoId, Refs_Serialize } from "../../ipc/bindings";
import { useSteps, type StepInfo } from "../steps/store";
import { useActiveRefs } from "./activeRefs";
import { RunningIndicator } from "./RunningIndicator";
import { branchSpoken, branchText } from "./head";
import { middleCut, RECEIPT_MAX_CHARS, stepReceipt } from "./receipt";

/** The status bar's fixed height, as a class: one line whatever it holds (`STATUS_BAR_PX`). */
export const STATUS_BAR_HEIGHT = "h-6";

/**
 * How long after a step ends the error it reported may be raised: the write's answer
 * arrives right after the step is recorded.
 */
const FAILURE_RAISED_MS = 2000;

/**
 * The error a failed step reported: the one linked to its main command's log entry; else,
 * when another of its commands failed, the newest error of this repository (or of none)
 * linked to a log entry, shown in the status bar (not a background fetch's), and raised as
 * the step ended.
 */
function failureOf(all: readonly Notification[], step: StepInfo, repoId: RepoId): Notification | null {
  if (step.ok) return null;
  const main = step.main_entry === null ? null : all.find((n) => n.kind === "error" && n.logEntry === step.main_entry);
  if (main) return main;
  const end = step.started_ms + step.duration_ms;
  return (
    all.find(
      (n) =>
        n.kind === "error" &&
        n.logEntry !== null &&
        // Not a background fetch's failure: never in place of the receipt.
        n.inStatusBar &&
        (n.repoId === null || n.repoId === repoId) &&
        n.at >= step.started_ms &&
        n.at <= end + FAILURE_RAISED_MS,
    ) ?? null
  );
}

/**
 * The status bar of the active tab: its references as the workspace last read them (see
 * `activeRefs.ts`), else `head` as the tab was listed. A read renders this alone.
 */
export function ActiveStatusBar({ repoId, head }: { repoId: RepoId | null; head: HeadState | null | undefined }) {
  const shown = useActiveRefs(repoId);
  return <StatusBar repoId={repoId} head={shown ? shown.refs.head : head} refs={shown?.refs ?? null} />;
}

/**
 * The status bar (see the file's header) for tab `repoId` (null: no repository), with `head`
 * and the references `refs` it was read with (null: not read). Text from Git, a step or an
 * error is shown through `oneLine` or `visibleText`.
 */
export function StatusBar({ repoId, head, refs }: { repoId: RepoId | null; head: HeadState | null | undefined; refs: Refs_Serialize | null }) {
  const steps = useSteps(repoId);
  const all = useNotifications();
  const autoFetch = useFetchState(repoId);
  const newest = repoId === null ? null : (steps?.steps[0] ?? null);
  const r = repoId === null ? null : stepReceipt(steps);
  const stepEnd = newest ? newest.started_ms + newest.duration_ms : -Infinity;
  // The list is newest first: the first unread error (of this repository, or of none).
  const unread = all.find((n) => n.kind === "error" && n.unread && n.inStatusBar && (n.repoId === null || n.repoId === repoId)) ?? null;
  const error = unread !== null && unread.at > stepEnd ? unread : null;
  const failure = error ?? (newest && r?.failed && repoId !== null ? failureOf(all, newest, repoId) : null);
  // What is shown as a failure, for the flash: a new one flashes.
  const failKey = error ? `e${error.id}:${error.count}` : r?.failed ? `s${repoId}:${r.step}` : null;
  const flashed = useFlash(repoId, steps !== null, failKey);
  // Two names for one animation: switching between them restarts it on the same button.
  const flash = flashed !== null && flashed.key === failKey ? (flashed.n % 2 === 1 ? " mg-flash-a" : " mg-flash-b") : "";

  const [openId, setOpenId] = useState<number | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  // The failure shown changed (read, replaced by a newer step): its card closes.
  if (openId !== null && failure?.id !== openId) setOpenId(null);

  // The command as logged, or, for a step that ran none, its title as one line.
  const shown = r === null ? "" : r.command === null ? oneLine(r.title) : visibleText(r.command);
  const spoken = branchSpoken(head, refs);
  const mark = <ErrorMarkIcon className="size-3.5 shrink-0" />;
  return (
    <footer
      aria-label="Status bar"
      className={`flex ${STATUS_BAR_HEIGHT} shrink-0 items-center gap-3 overflow-hidden border-t border-line bg-surface px-3 text-xs whitespace-nowrap`}
    >
      <RunningIndicator repoId={repoId} />
      <span className="min-w-0 truncate text-fg-muted">
        {spoken === null ? (
          branchText(head, refs)
        ) : (
          <>
            <span aria-hidden="true">{branchText(head, refs)}</span>
            <span className="sr-only">{spoken}</span>
          </>
        )}
      </span>
      {autoFetch.failing && <span className="ml-auto shrink-0 text-danger">Auto fetch failing</span>}
      {(error || (r && repoId !== null)) && (
        <button
          ref={button}
          type="button"
          {...(failure ? { [POPOVER_TOGGLE]: "", "aria-haspopup": "dialog" as const, "aria-expanded": openId === failure.id } : {})}
          className={`${autoFetch.failing ? "" : "ml-auto "}flex min-w-0 items-center gap-1 rounded-sm px-1 ${error ? "" : "font-mono "}${error || r?.failed ? "text-danger" : "text-fg-muted"}${flash}`}
          title={error ? oneLine(error.message) : `${shown} · ${r!.status}`}
          aria-label={
            error
              ? `Error: ${sentence(oneLine(error.message))} Show the failure.`
              : `Last step: ${oneLine(r!.title)}, ${r!.status}. ${failure ? "Show the failure." : "Show in the operation log."}`
          }
          onClick={() => {
            if (failure) setOpenId((o) => (o === failure.id ? null : failure.id));
            else if (r && repoId !== null) showStep(repoId, r.step);
          }}
        >
          {(error || r?.failed) && <span data-mark="error">{mark}</span>}
          {error ? (
            <bdi className="min-w-0 truncate">{middleCut(oneLine(error.message), RECEIPT_MAX_CHARS)}</bdi>
          ) : (
            <span className="min-w-0 truncate">
              <bdi>{r!.command === null ? middleCut(shown, RECEIPT_MAX_CHARS) : visibleText(middleCut(shortCommand(r!.command), RECEIPT_MAX_CHARS))}</bdi> · {r!.status}
            </span>
          )}
        </button>
      )}
      {openId !== null && (
        <FailurePopover id={openId} anchor={() => button.current} onClose={() => setOpenId(null)} />
      )}
    </footer>
  );
}

/** `text` ending as a sentence: a full stop added unless it ends with one already. */
function sentence(text: string): string {
  return /[.!?…]$/.test(text) ? text : `${text}.`;
}

/**
 * The failure to flash (`mg-flash-a` / `mg-flash-b` in `theme.css`), counted: `key` when
 * it became the one shown while the same repository stayed shown, and not when it was
 * already there (the bar first drawn, a tab shown, the steps first read).
 */
function useFlash(repoId: RepoId | null, stepsKnown: boolean, key: string | null): { key: string; n: number } | null {
  const prev = useRef<{ repo: RepoId | null; known: boolean; key: string | null } | null>(null);
  const [flashed, setFlashed] = useState<{ key: string; n: number } | null>(null);
  useLayoutEffect(() => {
    const p = prev.current;
    prev.current = { repo: repoId, known: stepsKnown, key };
    if (p === null || key === null || key === p.key || p.repo !== repoId) return;
    // A failed step first read is not a new one; an error is.
    if (key.startsWith("s") && !p.known) return;
    setFlashed((f) => ({ key, n: (f?.n ?? 0) + 1 }));
  }, [repoId, stepsKnown, key]);
  return flashed;
}
