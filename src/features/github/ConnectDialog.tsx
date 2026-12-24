/**
 * The `Connect to GitHub` dialog: starts the core's device flow, then shows the code to
 * copy, a button that opens GitHub's device page (the core opens its one fixed address),
 * and `Waiting for GitHub…` until the core says how it ended.
 *
 * The connect runs in the core. This dialog polls `githubConnectStatus` once a second;
 * it is only ever told the user code, never the token or the device code.
 *
 * Endings: approved, the dialog closes by itself (`onConnected`); the code expiring, the
 * person refusing, no network, or the core's connect stopping underneath (`Idle`) each
 * leave one plain sentence and a Close button; Cancel, Escape and unmounting (the
 * settings closing) stop this dialog's connect, by the id the core gave, nothing kept. The
 * app quitting stops it in the core.
 */
import { useEffect, useId, useRef, useState } from "react";
import { commands, type ConnectStatus } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { Modal } from "../layout/Modal";
import { notifyError } from "../oplog/Notice";
import { refreshAllPulls } from "../pulls/store";
import { accountConnected, readAccount } from "./account";

/** How often the dialog asks the core how the connect is going. */
export const POLL_MS = 1000;

/** The ending when the core's connect stopped without one of its own endings. */
export const STOPPED = "Connecting to GitHub stopped before it finished. Connect again.";

type Props = {
  /** The connect was approved: the section re-reads the core's status. */
  onConnected: () => void;
  /** Closed without a sign-in (cancelled, or after an ending's sentence). */
  onClose: () => void;
};

type Shown = { kind: "starting" } | { kind: "waiting"; code: string } | { kind: "failed"; message: string };

/** What the dialog shows for the core's status; `"connected"`: approved. */
function shownFor(status: ConnectStatus): Shown | "connected" {
  if (status === "Starting") return { kind: "starting" };
  if (status === "Connected") return "connected";
  if (status === "Idle") return { kind: "failed", message: STOPPED };
  if (status.Waiting) return { kind: "waiting", code: status.Waiting.user_code };
  if (status.Failed) return { kind: "failed", message: status.Failed.message };
  return { kind: "failed", message: STOPPED };
}

export function ConnectDialog({ onConnected, onClose }: Props) {
  const titleId = useId();
  const firstButton = useRef<HTMLButtonElement>(null);
  const [shown, setShown] = useState<Shown>({ kind: "starting" });
  const [copied, setCopied] = useState(false);
  const latest = useRef({ onConnected, onClose });
  latest.current = { onConnected, onClose };

  // Everything here belongs to one run of the effect: a dialog mounted twice (React's
  // StrictMode in development) starts a second connect, which replaces the first in the
  // core, and the first run's cleanup cancels only its own connect, by its id.
  useEffect(() => {
    let alive = true;
    /** This run's connect, once the core has answered; ended: approved or cancelled. */
    let connect: number | null = null;
    let ended = false;
    let timer: ReturnType<typeof setInterval> | null = null;
    const stop = () => {
      if (timer !== null) clearInterval(timer);
      timer = null;
    };
    const cancel = (id: number) =>
      commands.githubConnectCancel(id).then(
        () => {},
        (e) => notifyError(toCoreError(e)),
      );
    const follow = (status: ConnectStatus) => {
      if (!alive) return;
      const next = shownFor(status);
      if (next === "connected") {
        ended = true;
        stop();
        // An account signed in: the chips of every open repository are asked for again, and
        // the profile button shows it is connected, then its login once read.
        refreshAllPulls();
        accountConnected();
        void readAccount();
        latest.current.onConnected();
        return;
      }
      setShown(next);
      if (next.kind === "failed") stop();
    };
    const poll = () =>
      commands.githubConnectStatus().then(follow, (e) => {
        stop();
        notifyError(toCoreError(e));
      });
    commands.githubConnectStart().then(
      (id) => {
        connect = id;
        // Closed before the core answered: this connect is cancelled now.
        if (!alive) {
          ended = true;
          cancel(id);
          return;
        }
        poll();
        timer = setInterval(poll, POLL_MS);
      },
      (e) => {
        if (alive) setShown({ kind: "failed", message: toCoreError(e).message });
      },
    );
    return () => {
      alive = false;
      stop();
      // Closed while running (Cancel, Escape, the settings closing): nothing is kept. The
      // core cancels only if this is still its current connect.
      if (connect !== null && !ended) {
        ended = true;
        cancel(connect);
      }
    };
  }, []);

  const copy = (code: string) => {
    navigator.clipboard.writeText(code).then(
      () => setCopied(true),
      () => notifyError({ kind: "Internal", message: "Could not copy the code. Select it and press ⌘C.", detail: null }),
    );
  };

  const openGithub = () =>
    commands.githubOpenDevicePage().then(
      () => {},
      (e) => notifyError(toCoreError(e)),
    );

  const button =
    "rounded border border-border px-3 py-0.5 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent";

  return (
    <Modal rank="dialog" initialFocus={() => firstButton.current} onEscape={onClose}>
      {({ top }) => (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          className="flex w-full max-w-sm flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold">
            Connect to GitHub
          </h2>
          {shown.kind === "starting" && <p className="text-fg-muted">Asking GitHub for a code…</p>}
          {shown.kind === "waiting" && (
            <>
              <div className="flex items-center gap-2">
                <span className="flex-1">1. Copy this code:</span>
                <code data-testid="github-user-code" className="select-text font-mono text-base tracking-wider">
                  {shown.code}
                </code>
                <button type="button" ref={firstButton} className={button} onClick={() => top && copy(shown.code)}>
                  {copied ? "Copied" : "Copy"}
                </button>
              </div>
              <div className="flex items-center gap-2">
                <span className="flex-1">2. Enter it on GitHub:</span>
                <button type="button" className={button} onClick={() => top && openGithub()}>
                  Open GitHub
                </button>
              </div>
            </>
          )}
          {shown.kind === "failed" ? (
            <>
              <p role="alert" className="select-text whitespace-pre-wrap break-words">
                {shown.message}
              </p>
              <div className="flex justify-end">
                <button type="button" ref={firstButton} className={button} onClick={() => top && onClose()}>
                  Close
                </button>
              </div>
            </>
          ) : (
            <div className="flex items-center gap-2">
              <span className="flex-1 text-fg-muted" role="status">
                {shown.kind === "waiting" ? "Waiting for GitHub…" : ""}
              </span>
              <button
                type="button"
                ref={shown.kind === "starting" ? firstButton : undefined}
                className={button}
                onClick={() => top && onClose()}
              >
                Cancel
              </button>
            </div>
          )}
        </div>
      )}
    </Modal>
  );
}
