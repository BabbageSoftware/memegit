/**
 * The `Connect to GitHub` dialog: starts the core's device flow, then shows the code to
 * copy, a button that opens GitHub's device page (the core opens its one fixed address),
 * and `Waiting for GitHub…` until the core says how it ended.
 *
 * When this run's connect first has its code, the dialog asks the core once
 * (`githubConnectShow`, by the connect's id) to put the code on the clipboard and open the
 * device page, and says what happened in one sentence; neither failing is a notice. The
 * core does it once per connect, so a second ask (a dialog mounted twice) changes nothing.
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
import { commands, type ConnectShown, type ConnectStatus } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { keyLabel } from "../../platform";
import { Modal } from "../layout/Modal";
import { notifyError } from "../oplog/Notice";
import { refreshAllPulls } from "../pulls/store";
import { accountAsked, accountConnected, readAccount } from "./account";

/** How often the dialog asks the core how the connect is going. */
export const POLL_MS = 1000;

/** The ending when the core's connect stopped without one of its own endings. */
export const STOPPED = "Connecting to GitHub stopped before it finished. Connect again.";

/** What the dialog says once the core opened GitHub and copied the code. */
export const OPENED_COPIED = "GitHub opened in your browser. The code is copied: paste it there.";
/** Opened, but the code could not be copied. */
export const OPENED_NOT_COPIED = "GitHub opened in your browser. Copy this code and paste it there.";
/** The browser could not be opened. */
export const NOT_OPENED = "Could not open the browser. Copy the code, then open GitHub.";

/** The sentence for what the core did with the code. */
function told(shown: ConnectShown): string {
  if (!shown.opened) return NOT_OPENED;
  return shown.copied ? OPENED_COPIED : OPENED_NOT_COPIED;
}

/** What the dialog's opener is told. */
type Props = {
  /** The connect was approved: the section re-reads the core's status. */
  onConnected: () => void;
  /** Closed without a sign-in (cancelled, or after an ending's sentence). */
  onClose: () => void;
};

/**
 * What the dialog shows: asking for a code; the user code to copy (of the connect's codes,
 * the only one the interface is ever given; never the device code or the token); or an
 * ending's sentence, the core's or `STOPPED`.
 */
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

/**
 * The dialog, running one connect per mount; see the header. Only the short user code is
 * shown or copied (by the Copy button, or by the core on `githubConnectShow`).
 */
export function ConnectDialog({ onConnected, onClose }: Props) {
  const titleId = useId();
  const firstButton = useRef<HTMLButtonElement>(null);
  const [shown, setShown] = useState<Shown>({ kind: "starting" });
  const [copied, setCopied] = useState(false);
  /** What the core did when the code first arrived; null until it says. */
  const [said, setSaid] = useState<string | null>(null);
  const latest = useRef({ onConnected, onClose });
  latest.current = { onConnected, onClose };

  // Everything here belongs to one run of the effect: a dialog mounted twice (React's
  // StrictMode in development) starts a second connect, which replaces the first in the
  // core, and the first run's cleanup cancels only its own connect, by its id.
  useEffect(() => {
    // Connect was pressed: a failed read of the account is said again.
    accountAsked();
    let alive = true;
    /** This run's connect, once the core has answered; ended: approved or cancelled. */
    let connect: number | null = null;
    let ended = false;
    /** Whether the core was asked to open GitHub and copy this connect's code. */
    let showAsked = false;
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
      if (next.kind === "waiting" && !showAsked && connect !== null) {
        showAsked = true;
        // A refusal is said as the browser not opening: whether it did is not known.
        commands.githubConnectShow(connect).then(
          (shown) => {
            if (alive && shown) setSaid(told(shown));
          },
          () => {
            if (alive) setSaid(NOT_OPENED);
          },
        );
      }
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
      () => notifyError({ kind: "Internal", message: `Could not copy the code. Select it and press ${keyLabel("C")}.`, detail: null }),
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
              {said !== null && <p>{said}</p>}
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
