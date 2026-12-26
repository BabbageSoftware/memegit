/**
 * The `GitHub` tab of `Add a remote` (`AddRemoteDialog`): a repository chosen from the
 * account's list. Mounted with the dialog and hidden while `URL` is shown, so what was
 * chosen or typed here survives a change of tab; its content is made the first time the tab
 * is shown (`shown`), and kept.
 *
 * It reads the sign-in's status from the core once, the first time the tab is shown
 * (`githubStatus`: no request to GitHub), which the account store is told. Until that answer it shows
 * nothing; then, by the account store: not set up in this build, not connected (`Connect…`
 * opens the connect dialog), or connected without the permission to list (`Connect again`):
 * a sentence, and nothing is asked of GitHub. Connected: the shared repository list
 * (`RepoList`, choosing a line selects it); the chosen repository shown as `OWNER/REPO on
 * GitHub`; `Name`: `origin` when free, else the chosen repository owner's login when it is
 * a valid remote name, free, and shows as it is, else empty; a name typed is never replaced.
 * `Add remote` adds the address the app built for the chosen repository, through the
 * dialog's `send`. A listing that fails reads the status again (the sign-in may be gone), and
 * so does the account store saying connected when the status read said not (connected from
 * the connect dialog or Settings): until that answer the tab shows nothing.
 * The list gone (a disconnect, or no permission), nothing chosen from it stays.
 *
 * Under them, when a remote of the repository is on GitHub and none points at a repository
 * of the connected login (each GitHub remote's owner is asked of the core,
 * `githubRemoteCheck`, once this tab shows the list): `Fork and add remote…`, disabled while
 * a write runs, which closes the dialog and asks for the fork dialog (`onFork`) for the
 * active remote when it is on GitHub, else the first GitHub remote; one whose address names
 * no repository the core can read is passed over for the next.
 */
import { Suspense, lazy, useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from "react";
import { commands, type GithubRepo, type GithubStatus } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { tellAccount, useKnownAccount } from "../github/account";
import { hasGithubRemote, isGithubRemote } from "../github/githubActions";
import { CANNOT_LIST, NOT_SET_UP, onGithub } from "../github/sentences";
import { originTaken, remoteNameProblem } from "../github/remoteName";
import { RepoList, type Taken } from "../github/RepoList";
import { notifyError } from "../oplog/Notice";
import { oneLine, showsAsIs } from "../oplog/text";
import type { Workbench } from "../refs/actions";
import { isRefusal } from "../actions/refusal";

// The connect dialog is loaded when first opened, as everywhere.
const ConnectDialog = lazy(() => import("../github/ConnectDialog").then((m) => ({ default: m.ConnectDialog })));

/** Said with no account connected, beside `Connect…`. */
export const CONNECT_TO_CHOOSE = "Connect to GitHub to choose from your repositories.";

/** Where a refusal of the add is shown. */
export type Errors = { name: (m: string | null) => void; address: (m: string | null) => void };

/** What the tab shows: nothing until the status is read, then by the account. */
type View = "wait" | "notSetUp" | "connect" | "cannotList" | "list";

/** What `Add a remote` gives its `GitHub` tab. */
type Props = {
  /** The repository's workbench: its references (the GitHub remotes, the active one). */
  bench: Workbench;
  /** The names of the remotes the repository has. */
  taken: string[];
  /** The write running in the repository, as a sentence; null when none. */
  busy: string | null;
  /** The dialog's add is being sent. */
  sending: boolean;
  /** Adds remote `remote` at address `at`, showing a refusal through `errors`. */
  send: (remote: string, at: string, errors: Errors) => void;
  /** Closes `Add a remote` (before the fork dialog is asked for). */
  onClose: () => void;
  /** Asks for the fork dialog for GitHub remote `remote`. */
  onFork: (remote: string) => void;
  /** The tab has been shown: its content is made. */
  shown: boolean;
  /** The tab is the one shown now. */
  current: boolean;
  /** The tab panel's id, named by its tab. */
  id: string;
  /** The id of the tab that names this panel. */
  labelledBy: string;
  /** The Cancel and Add remote row, given whether Add remote is disabled. */
  buttons: (disabled: boolean) => ReactNode;
};

/** The tab's text field. */
const field = "rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent";
/** The tab's secondary buttons. */
const button =
  "rounded border border-border px-3 py-1 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent disabled:text-fg-muted disabled:hover:bg-transparent";

/**
 * The tab's panel; see the header. The address added is always the one the app built
 * from the chosen repository's two names, never typed.
 */
export function GithubTab({ bench, taken, busy, sending, send, onClose, onFork, shown, current, id, labelledBy, buttons }: Props) {
  const account = useKnownAccount();
  const [status, setStatus] = useState<GithubStatus | null>(null);
  const [answered, setAnswered] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [chosen, setChosen] = useState<Taken | null>(null);
  // The name typed in this tab; null while none was.
  const [typedName, setTypedName] = useState<string | null>(null);
  const [nameError, setNameError] = useState<string | null>(null);
  const [addressError, setAddressError] = useState<string | null>(null);
  // Each GitHub remote's repository, as the core reads its address; null when refused.
  const [owners, setOwners] = useState<ReadonlyMap<string, GithubRepo | null>>(new Map());
  const alive = useRef(true);
  const nameErrorId = useId();

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  // Read the first time the tab is shown, not when the dialog opens on the other tab: the
  // status read may be the session's first read of the system store (the Keychain on macOS).
  const asked = useRef(false);
  useEffect(() => {
    if (shown && !asked.current) {
      asked.current = true;
      readStatus();
    }
  }, [shown]);

  // Counts the status reads: only the answer of the one started last is taken here.
  const reads = useRef(0);

  function readStatus() {
    const read = ++reads.current;
    commands.githubStatus().then(
      (s) => {
        if (read !== reads.current) return;
        // What the dialog learned, the profile button shows too.
        if (s) tellAccount(s);
        if (!alive.current) return;
        setStatus(s ?? null);
        setAnswered(true);
      },
      (e) => {
        if (read !== reads.current) return;
        notifyError(toCoreError(e));
        if (!alive.current) return;
        // Not known: the list is shown as before a status was read, and a failed listing reads it again.
        setStatus(null);
        setAnswered(true);
      },
    );
  }

  // Connected since the status was read (the connect dialog, or Settings): until it is read
  // again, whether the account can list is not known, and nothing is shown or asked.
  const stale = answered && account?.connected === true && status !== null && !status.connected;
  useEffect(() => {
    if (stale) readStatus();
  }, [stale]);

  let view: View;
  if (!answered || stale) view = "wait";
  else if (account?.setUp === false) view = "notSetUp";
  else if (account?.connected !== true) view = "connect";
  else if (status?.connected === true && status.can_list === false) view = "cannotList";
  else view = "list";
  const listing = shown && view === "list";

  // The list gone (the account disconnected, or cannot list): nothing chosen from it stays.
  useEffect(() => {
    if (view === "list") return;
    setChosen(null);
    setAddressError(null);
  }, [view]);

  const refs = bench.refs();
  const githubRemotes = (refs?.remote_names ?? []).filter((n) => isGithubRemote(refs, n));
  const remoteAddresses = githubRemotes.map((n) => [n, refs?.remote_addresses?.find((a) => a.name === n)?.address ?? ""] as const);
  const addressesKey = JSON.stringify(remoteAddresses);
  useEffect(() => {
    if (!listing || remoteAddresses.length === 0) return;
    let live = true;
    setOwners(new Map());
    const answer = (remote: string, repo: GithubRepo | null) => live && setOwners((o) => new Map(o).set(remote, repo));
    for (const [remote, at] of remoteAddresses)
      commands.githubRemoteCheck(at).then(
        (repo) => answer(remote, repo),
        (e) => {
          // A refusal says this remote names no repository the app can fork; anything
          // else is a notice.
          const error = toCoreError(e);
          if (!isRefusal(error)) notifyError(error);
          answer(remote, null);
        },
      );
    return () => {
      live = false;
    };
  }, [listing, addressesKey]);

  // The fork box: for the active remote when it is on GitHub, else the first GitHub remote;
  // passing over one whose address names no repository the core can read.
  const login = account?.login ?? null;
  const active = refs?.active_remote ?? null;
  const forkOrder = active !== null && githubRemotes.includes(active) ? [active, ...githubRemotes.filter((n) => n !== active)] : githubRemotes;
  const forkRemote = forkOrder.find((n) => (owners.get(n) ?? null) !== null) ?? null;
  const forkRepo = forkRemote === null ? null : (owners.get(forkRemote) ?? null);
  const ownersKnown = githubRemotes.every((n) => owners.has(n));
  const ownsOne = login !== null && githubRemotes.some((n) => owners.get(n)?.owner.toLowerCase() === login.toLowerCase());
  const offerFork = view === "list" && login !== null && ownersKnown && !ownsOne;

  // Name: origin when free; else the chosen owner's login when it may be one, as it shows.
  let suggested = "";
  if (!originTaken(taken)) suggested = "origin";
  else if (chosen !== null) {
    const owner = chosen.repo.owner;
    if (showsAsIs(owner) && remoteNameProblem(owner, taken) === null) suggested = owner;
  }
  const name = typedName ?? suggested;
  const blocked = busy !== null || sending || view !== "list" || chosen === null || name.trim() === "";

  function submit(e: FormEvent) {
    e.preventDefault();
    if (!blocked && chosen !== null) send(name.trim(), chosen.address, { name: setNameError, address: setAddressError });
  }

  return (
    <form id={id} role="tabpanel" aria-labelledby={labelledBy} hidden={!current} onSubmit={submit} className="flex flex-col gap-3">
      {shown && (
        <>
          {view === "notSetUp" && <p className="text-xs text-fg-muted">{NOT_SET_UP}</p>}
          {view === "connect" && (
            <div className="flex items-center gap-2">
              <span className="flex-1 text-xs text-fg-muted">{CONNECT_TO_CHOOSE}</span>
              <button type="button" className={button} onClick={() => setConnecting(true)}>
                Connect…
              </button>
            </div>
          )}
          {view === "cannotList" && (
            <div className="flex items-center gap-2">
              <span className="flex-1 text-xs text-fg-muted">{CANNOT_LIST}</span>
              <button type="button" className={button} onClick={() => setConnecting(true)}>
                Connect again
              </button>
            </div>
          )}
          {view === "list" && (
            <>
              <div className="flex flex-col gap-2">
                <RepoList
                  take="select"
                  height="h-48"
                  related={hasGithubRemote(refs) ? bench.repoId : undefined}
                  onTake={(t) => {
                    setChosen(t);
                    setAddressError(null);
                  }}
                  onFailed={readStatus}
                  heading={(refresh) => (
                    <div className="flex items-center gap-2">
                      <span className="flex-1 text-xs text-fg-muted">Repository</span>
                      <button type="button" className={`${button} text-xs`} onClick={refresh}>
                        Refresh
                      </button>
                    </div>
                  )}
                />
                {chosen !== null && (
                  <p data-testid="github-chosen" className={`select-text text-xs break-words ${addressError ? "text-danger" : "text-fg-muted"}`}>
                    {addressError ?? onGithub(chosen.repo.owner, chosen.repo.name)}
                  </p>
                )}
              </div>
              <div className="flex flex-col gap-1">
                <label className="flex flex-col gap-1">
                  <span className="text-xs text-fg-muted">Name</span>
                  <input
                    value={name}
                    spellCheck={false}
                    autoCapitalize="off"
                    autoCorrect="off"
                    autoComplete="off"
                    aria-describedby={nameError ? nameErrorId : undefined}
                    onChange={(e) => {
                      setTypedName(e.target.value);
                      setNameError(null);
                    }}
                    className={field}
                  />
                </label>
                {nameError && (
                  <p id={nameErrorId} className="select-text text-xs text-danger">
                    {nameError}
                  </p>
                )}
              </div>
            </>
          )}
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
          {buttons(blocked)}
          {offerFork && forkRemote !== null && forkRepo !== null && (
            <div className="flex items-center gap-2 rounded border border-border p-2">
              <span className="flex-1 text-xs">{`Fork ${oneLine(`${forkRepo.owner}/${forkRepo.repo}`)} on GitHub and add your fork as a remote.`}</span>
              <button
                type="button"
                disabled={busy !== null}
                className={`${button} shrink-0 text-xs whitespace-nowrap`}
                onClick={() => {
                  onClose();
                  onFork(forkRemote);
                }}
              >
                Fork and add remote…
              </button>
            </div>
          )}
          {connecting && (
            <Suspense fallback={null}>
              <ConnectDialog
                onConnected={() => {
                  setConnecting(false);
                  readStatus();
                }}
                onClose={() => setConnecting(false)}
              />
            </Suspense>
          )}
        </>
      )}
    </form>
  );
}
