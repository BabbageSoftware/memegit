/**
 * The `GitHub` section of the settings: connecting to GitHub, and the app's own SSH key.
 *
 * - Not set up in this build (no client id): one sentence, nothing offered.
 * - Not connected: `Connect to GitHub`, which opens the connect dialog; a notice when
 *   GitHub stopped accepting the last sign-in.
 * - Connected: `Connected as LOGIN` and `Disconnect`, then `HTTPS to github.com uses this
 *   sign-in.` (design Part 2: a fetch, push or clone to `https://github.com/…` is answered
 *   by the sign-in); under them, when the sign-in
 *   cannot list repositories (connected before memegit asked for `repo`, or GitHub
 *   refused a listing for want of it), `memegit cannot list your repositories yet.` and
 *   `Connect again`, which runs the same connect: the old sign-in stays until the new one
 *   arrives, and cancelling keeps it. With no key, `Generate an SSH key
 *   and add it to GitHub`; with one, `SSH key added to GitHub`, its fingerprint and
 *   `Remove key`. The key stays (and is shown) after a disconnect.
 *
 * Everything shown comes from the core's `githubStatus`, re-read after each action: the
 * login name (only when it has a GitHub login's shape), whether there is a key and its
 * fingerprint. The token never reaches the interface.
 *
 * A status that says connected no more, after one that did (`Disconnect`, or a sign-in
 * GitHub refused, seen in the re-read after a failure), asks for the pull requests again,
 * so their chips go at once: the core answers none with no account.
 *
 * Each status shown is told to the account store (`account.ts`), which the profile
 * button shows. The profile button opens the settings at this section
 * (`askToShowGithubSection`): once its status is shown, the section is scrolled into view
 * and its first button has the focus.
 */
import { useEffect, useId, useRef, useState } from "react";
import { commands, type GithubStatus } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { refreshAllPulls } from "../pulls/store";
import { tellAccount } from "./account";
import { ConnectDialog } from "./ConnectDialog";

export const NOT_SET_UP = "GitHub sign-in is not set up in this build.";
export const CANNOT_LIST = "memegit cannot list your repositories yet.";
export const KEY_REMOVED = "The key is still listed on GitHub. Delete it there: github.com/settings/keys.";
export const HTTPS_LINE = "HTTPS to github.com uses this sign-in.";

/** The next settings opened show this section (the profile button asked). */
let showAsked = false;

/** Asks that the settings, opened next, show the GitHub section. */
export function askToShowGithubSection(): void {
  showAsked = true;
}

/** Whether showing the section is asked for and not done yet. */
export function githubSectionAsked(): boolean {
  return showAsked;
}

/** Tests only: nothing asked. */
export function resetGithubSectionAskForTests(): void {
  showAsked = false;
}

type Status = Pick<GithubStatus, "set_up" | "connected" | "login" | "key_fingerprint" | "notice" | "can_list">;

/** Only the fields the section shows, whatever else arrives. */
function pick(s: GithubStatus): Status {
  return {
    set_up: s.set_up,
    connected: s.connected,
    login: s.login ?? null,
    key_fingerprint: s.key_fingerprint ?? null,
    notice: s.notice ?? null,
    can_list: s.can_list === true,
  };
}

const button =
  "rounded border border-border px-3 py-0.5 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50";

export function GithubSection({ top }: { top: boolean }) {
  const headingId = useId();
  const [status, setStatus] = useState<Status | null>(null);
  const [connecting, setConnecting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [removed, setRemoved] = useState(false);
  const wasConnected = useRef(false);
  const box = useRef<HTMLElement>(null);
  // Read when mounted (no side effect in render): this section is the one asked to be shown.
  const [reveal, setReveal] = useState(() => showAsked);

  /** Shows `s`; a sign-in gone since the last status shown clears the chips. */
  const take = (s: GithubStatus) => {
    const now = pick(s);
    if (wasConnected.current && !now.connected) refreshAllPulls();
    wasConnected.current = now.connected;
    tellAccount(s);
    setStatus(now);
  };

  const read = () =>
    commands.githubStatus().then(take, (e) => notifyError(toCoreError(e)));

  useEffect(() => {
    read();
  }, []);

  // Shown once its status is: scrolled to, and its first button focused.
  useEffect(() => {
    if (!reveal || status === null) return;
    showAsked = false;
    setReveal(false);
    box.current?.scrollIntoView?.({ block: "nearest" });
    box.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
  }, [reveal, status]);

  /** Runs one action that answers with the new status. */
  const act = (run: () => Promise<GithubStatus>, after?: () => void) => {
    if (!top || busy) return;
    setBusy(true);
    run().then(
      (s) => {
        setBusy(false);
        take(s);
        after?.();
      },
      (e) => {
        setBusy(false);
        notifyError(toCoreError(e));
        // A failure can change the state (a refused sign-in is dropped): read it again.
        read();
      },
    );
  };

  return (
    <section ref={box} aria-labelledby={headingId} className="flex flex-col gap-1">
      <h3 id={headingId} className="text-xs text-fg-muted">
        GitHub
      </h3>
      {status === null ? null : !status.set_up ? (
        <p className="text-xs text-fg-muted">{NOT_SET_UP}</p>
      ) : (
        <>
          {status.notice && (
            <p role="alert" className="select-text text-xs text-danger">
              {status.notice}
            </p>
          )}
          {status.connected ? (
            <div className="flex items-center gap-2">
              <span className="flex-1 truncate">
                {status.login ? `Connected as ${status.login}` : "Connected to GitHub"}
              </span>
              <button type="button" className={button} disabled={busy} onClick={() => act(() => commands.githubDisconnect())}>
                Disconnect
              </button>
            </div>
          ) : (
            <div>
              <button type="button" className={button} onClick={() => top && setConnecting(true)}>
                Connect to GitHub
              </button>
            </div>
          )}
          {status.connected && <p className="text-xs text-fg-muted">{HTTPS_LINE}</p>}
          {status.connected && !status.can_list && (
            <div className="flex items-center gap-2">
              <span className="flex-1 text-xs text-fg-muted">{CANNOT_LIST}</span>
              <button type="button" className={button} disabled={busy} onClick={() => top && setConnecting(true)}>
                Connect again
              </button>
            </div>
          )}
          {status.key_fingerprint ? (
            <div className="flex flex-col gap-1">
              <div className="flex items-center gap-2">
                <span className="flex-1">SSH key added to GitHub</span>
                <button
                  type="button"
                  className={button}
                  disabled={busy}
                  onClick={() => act(() => commands.githubRemoveKey(), () => setRemoved(true))}
                >
                  Remove key
                </button>
              </div>
              <code className="select-text break-all font-mono text-xs text-fg-muted">{status.key_fingerprint}</code>
            </div>
          ) : (
            status.connected && (
              <div>
                <button
                  type="button"
                  className={button}
                  disabled={busy}
                  onClick={() => act(() => commands.githubGenerateKey(), () => setRemoved(false))}
                >
                  {busy ? "Adding the key to GitHub…" : "Generate an SSH key and add it to GitHub"}
                </button>
              </div>
            )
          )}
          {removed && !status.key_fingerprint && <p className="text-xs text-fg-muted">{KEY_REMOVED}</p>}
        </>
      )}
      {connecting && (
        <ConnectDialog
          onConnected={() => {
            setConnecting(false);
            read();
          }}
          onClose={() => setConnecting(false)}
        />
      )}
    </section>
  );
}
