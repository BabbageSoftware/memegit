/**
 * The rows of the `GitHub` section of the settings: `Account`, a card for connecting to
 * GitHub, and `SSH key`, the app's own key (shown once there is something to say about it).
 *
 * - Not set up in this build (no client id): one sentence, nothing offered.
 * - Not connected: `Connect to GitHub`, which opens the connect dialog; a notice when
 *   GitHub stopped accepting the last sign-in.
 * - Connected: `Connected as LOGIN` and `Disconnect`, then `HTTPS to github.com uses this
 *   sign-in.` (a fetch, push or clone to `https://github.com/…` can be answered by the
 *   sign-in when the core's conditions hold; otherwise the run uses the person's own
 *   credentials); under them, when the sign-in
 *   cannot list repositories (connected before GitPerseus asked for `repo`, or GitHub
 *   refused a listing for want of it), `GitPerseus cannot list your repositories yet.` and
 *   `Connect again`, which runs the same connect: the old sign-in stays until the new one
 *   arrives, and cancelling keeps it. With no key, `Generate an SSH key
 *   and add it to GitHub`; with one, `SSH key added to GitHub`, its fingerprint and
 *   `Remove key`. The key stays (and is shown) after a disconnect.
 *
 * Everything shown comes from the core's `githubStatus`, re-read after each action: the
 * login name (only when it has a GitHub login's shape, and shown through `oneLine`), whether there is a key and its
 * fingerprint. The token never reaches the interface.
 *
 * A status that says connected no more, after one that did (`Disconnect`, or a sign-in
 * GitHub refused, seen in the re-read after a failure), asks for the pull requests again,
 * so their chips go at once: the core answers none with no account.
 *
 * Each status shown is told to the account store (`account.ts`), which the profile
 * button shows. The profile button opens the settings at this section (`askSettingsAt`,
 * in `account.ts`); the settings screen chooses it.
 */
import { useEffect, useRef, useState } from "react";
import { commands, type GithubStatus } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { oneLine, visibleText } from "../oplog/text";
import { refreshAllPulls } from "../pulls/store";
import { Row } from "../settings/Row";
import { tellAccount } from "./account";
import { ConnectDialog } from "./ConnectDialog";
import { CANNOT_LIST, NOT_SET_UP } from "./sentences";

export { CANNOT_LIST, NOT_SET_UP } from "./sentences";
/** Said after `Remove key`: the core removes the app's key locally, and GitHub still lists it. */
export const KEY_REMOVED = "The key is still listed on GitHub. Delete it there: github.com/settings/keys.";
/** Under `Connected as LOGIN`. The core uses the sign-in for an HTTPS run to `github.com` only when its conditions hold; the sentence does not list them. */
export const HTTPS_LINE = "HTTPS to github.com uses this sign-in.";

/** The fields of the core's status the section shows; never a token, which the status does not carry. */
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

/** The section's buttons. */
const button =
  "rounded border border-border px-3 py-0.5 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50";

/**
 * The section's rows; `top`: the settings screen is the top layer, and its buttons act
 * only then.
 */
export function GithubSection({ top }: { top: boolean }) {
  const [status, setStatus] = useState<Status | null>(null);
  const [connecting, setConnecting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [removed, setRemoved] = useState(false);
  const wasConnected = useRef(false);

  /**
   * Shows `s`; a sign-in gone since the last status shown clears the chips, and the account
   * is known to have none (the create entry says so at once, with no repository asked).
   */
  const take = (s: GithubStatus) => {
    const now = pick(s);
    if (wasConnected.current && !now.connected) refreshAllPulls("SignIn");
    wasConnected.current = now.connected;
    tellAccount(s);
    setStatus(now);
  };

  const read = () =>
    commands.githubStatus().then(take, (e) => notifyError(toCoreError(e)));

  useEffect(() => {
    read();
  }, []);

  /** Runs one action that answers with the new status. */
  const act = (run: () => Promise<GithubStatus>, after?: () => void) => {
    if (!top || busy) return;
    setBusy(true);
    run().then(
      (s) => {
        setBusy(false);
        take(s);
        // Said once: the key is in place, and a file it made is left (the core names it).
        if (s.key_notice) notifyError({ kind: "Io", message: visibleText(s.key_notice), detail: null, log_entry: null });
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

  // The SSH key row, once there is something to say: a key, a key to make, or one removed.
  const keyRow = status !== null && status.set_up && (status.key_fingerprint !== null || status.connected || removed);
  return (
    <>
      {status !== null && (
        <Row label="Account">
          <div className="flex flex-col gap-2 rounded-md border border-border bg-surface p-3">
            {!status.set_up ? (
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
                    <span className="flex-1 truncate">{status.login ? `Connected as ${oneLine(status.login)}` : "Connected to GitHub"}</span>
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
              </>
            )}
          </div>
        </Row>
      )}
      {keyRow && (
        <Row label="SSH key">
          {status.key_fingerprint ? (
            <>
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
            </>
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
        </Row>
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
    </>
  );
}
