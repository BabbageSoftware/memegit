/**
 * The `Connect to GitHub` dialog: starts the core's device flow, then shows the code to
 * copy, a button that opens GitHub's device page (the core opens its one fixed address),
 * and `Waiting for GitHub…` until the core says how it ended.
 *
 * The connect runs in the core. This dialog polls `githubConnectStatus` once a second;
 * it is only ever told the user code, never the token or the device code.
 *
 * Endings: approved, the dialog closes by itself (`onConnected`); the code expiring, the
 * person refusing, or no network each leave one plain sentence and a Close button;
 * Cancel and Escape stop the connect and close the dialog, nothing kept.
 */
import { useEffect, useId, useRef, useState } from "react";
import { commands, type ConnectStatus } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { Modal } from "../layout/Modal";
import { notifyError } from "../oplog/Notice";

/** How often the dialog asks the core how the connect is going. */
export const POLL_MS = 1000;

type Props = {
  /** The connect was approved: the section re-reads the core's status. */
  onConnected: () => void;
  /** Closed without a sign-in (cancelled, or after an ending's sentence). */
  onClose: () => void;
};

type Shown = { kind: "starting" } | { kind: "waiting"; code: string } | { kind: "failed"; message: string };

/** What the dialog shows for the core's status; `null`: approved, or nothing running. */
function shownFor(status: ConnectStatus): Shown | "connected" | null {
  if (status === "Starting") return { kind: "starting" };
  if (status === "Connected") return "connected";
  if (status === "Idle") return null;
  if (status.Waiting) return { kind: "waiting", code: status.Waiting.user_code };
  if (status.Failed) return { kind: "failed", message: status.Failed.message };
  return null;
}

export function ConnectDialog({ onConnected, onClose }: Props) {
  const titleId = useId();
  const firstButton = useRef<HTMLButtonElement>(null);
  const [shown, setShown] = useState<Shown>({ kind: "starting" });
  const [copied, setCopied] = useState(false);
  const done = useRef(false);
  const latest = useRef({ onConnected, onClose });
  latest.current = { onConnected, onClose };

  useEffect(() => {
    let timer: ReturnType<typeof setInterval> | null = null;
    const stop = () => {
      if (timer !== null) clearInterval(timer);
      timer = null;
    };
    const follow = (status: ConnectStatus) => {
      if (done.current) return;
      const next = shownFor(status);
      if (next === "connected") {
        done.current = true;
        stop();
        latest.current.onConnected();
      } else if (next !== null) {
        setShown(next);
        if (next.kind === "failed") stop();
      }
    };
    const poll = () =>
      commands.githubConnectStatus().then(follow, (e) => {
        stop();
        notifyError(toCoreError(e));
      });
    commands.githubConnectStart().then(
      () => {
        if (done.current) return;
        poll();
        timer = setInterval(poll, POLL_MS);
      },
      (e) => {
        if (done.current) return;
        setShown({ kind: "failed", message: toCoreError(e).message });
      },
    );
    return () => {
      stop();
      // Closed while running (Cancel, Escape, or the settings closing): nothing is kept.
      if (!done.current) {
        done.current = true;
        commands.githubConnectCancel().then(
          () => {},
          (e) => notifyError(toCoreError(e)),
        );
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
              <p role="alert" className="whitespace-pre-wrap break-words">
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
