/**
 * Adding a GitHub remote to the open repository, in two tabs: `URL` (a name and an address
 * typed) and `GitHub` (a repository chosen from the account's list). Mounted while open
 * only; loaded when first opened. It opens on `GitHub` when the account store already says
 * connected, else on `URL`, and reads the sign-in's status from the core once when it opens
 * (`githubStatus`: no request to GitHub), which the account store is told; the tab does not
 * move when that answer comes. Left and Right move between the tabs. Each tab keeps what was
 * typed or chosen while the other is shown.
 *
 * `URL`. Whether the address is accepted is asked of the core (`githubRemoteCheck`) 150 ms
 * after the last change, so the rule lives in one place; only the answer for the address as
 * it is now counts (while it is awaited the hint is the neutral one), and `Add remote` waits
 * for it. Enter pressed before it has come is remembered and sent once the answer for the
 * same address is "accepted"; a changed address or a refusal (then shown) drops it.
 *
 * `GitHub`. Not set up in this build, not connected (`Connect…` opens the connect dialog),
 * or connected without the permission to list (`Connect again`): a sentence, and nothing is
 * asked of GitHub. Connected: the shared repository list (`RepoList`, choosing a line
 * selects it), asked of the core only once this tab has been shown; the chosen repository
 * shown as `OWNER/REPO on GitHub`; `Name`: `origin` when free, else the chosen repository
 * owner's login when it is a valid remote name, free, and shows as it is, else empty; a
 * name typed is never replaced. `Add remote` adds the address the app built for the chosen
 * repository. A listing that fails reads the status again (the sign-in may be gone). Under
 * them, when a remote of the repository is on GitHub and none points at a repository of the
 * connected login (each GitHub remote's owner is asked of the core, `githubRemoteCheck`,
 * once this tab shows the list): `Fork and add remote…`, which closes this dialog and asks
 * for the fork dialog (`onFork`) for the active remote when it is on GitHub, else the first
 * GitHub remote.
 *
 * In both tabs the add is the repository's one write (`Adding remote NAME`, or `Adding
 * remote` when the name is not letters, digits, `.`, `_` and `-`: it may be an address with
 * a token, pasted into the wrong field). A refusal keeps the dialog open and is shown under
 * what it is about, not as a notice: under the address (or the chosen repository) when it
 * is an address refusal (it starts with their prefix), otherwise under `Name` (the name is
 * not valid, or is taken). Any other failure is shown as the usual notice, and the dialog
 * stays open. Escape or Cancel closes it; focus returns to what had it before.
 */
import { Suspense, lazy, useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { commands, type CoreError, type GithubRepo, type GithubStatus } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { knownAccount, tellAccount, useKnownAccount } from "../github/account";
import { hasGithubRemote, isGithubRemote } from "../github/githubActions";
import { CANNOT_LIST, NOT_SET_UP } from "../github/GithubSection";
import { originTaken, remoteNameProblem } from "../github/NewRepositoryDialog";
import { RepoList, type Taken } from "../github/RepoList";
import { HostIcon } from "../icons/HostIcon";
import { LinkIcon } from "../icons/icons";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { shownName } from "./shownName";

// The connect dialog is loaded when first opened, as everywhere.
const ConnectDialog = lazy(() => import("../github/ConnectDialog").then((m) => ({ default: m.ConnectDialog })));

/** How long the address must stay unchanged before it is checked. */
const CHECK_MS = 150;

const EMPTY_HINT = "Only GitHub addresses for now: https://github.com/… or git@github.com:…";

/** The prefix of every address refusal. */
const ADDRESS_REFUSAL = "This address cannot be added: ";

export const CONNECT_TO_CHOOSE = "Connect to GitHub to choose from your repositories.";

/**
 * Whether a failure of `remoteAdd` is the core's refusal of the name or the address: made
 * before any Git command whose failure is logged, it is `GitFailed` with no log entry.
 */
function isRefusal(e: CoreError): boolean {
  return e.kind === "GitFailed" && e.log_entry == null;
}

/** The core's answer for one address. */
type Check = { url: string; result: { ok: true; repo: GithubRepo } | { ok: false; message: string } };

type Tab = "URL" | "GitHub";

/** What the GitHub tab shows: nothing until the status is read, then by the account. */
type View = "wait" | "notSetUp" | "connect" | "cannotList" | "list";

/** Where a refusal of the add is shown. */
type Errors = { name: (m: string | null) => void; address: (m: string | null) => void };

type Props = {
  bench: Workbench;
  /** The names of the remotes the repository has. */
  taken: string[];
  onClose: () => void;
  /** Opens the fork dialog for GitHub remote `remote` (`Fork on GitHub…`). */
  onFork: (remote: string) => void;
};

const field = "rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent";
const button = "rounded border border-border px-3 py-1 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent";
const primary =
  "rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent";

export function AddRemoteDialog({ bench, taken, onClose, onFork }: Props) {
  const prefilled = !taken.some((n) => n.toLowerCase() === "origin");
  const [tab, setTab] = useState<Tab>(() => (knownAccount()?.connected === true ? "GitHub" : "URL"));
  // The GitHub tab's content is made the first time it is shown, and kept.
  const [githubShown, setGithubShown] = useState(tab === "GitHub");
  const [sending, setSending] = useState(false);
  const busy = busyText(useWriteInFlight(bench.repoId));
  const alive = useRef(true);
  const titleId = useId();
  const tabIds = { URL: useId(), GitHub: useId() };
  const panelIds = { URL: useId(), GitHub: useId() };
  const tabButtons = { URL: useRef<HTMLButtonElement>(null), GitHub: useRef<HTMLButtonElement>(null) };

  // URL.
  const [name, setName] = useState(prefilled ? "origin" : "");
  const [address, setAddress] = useState("");
  const [check, setCheck] = useState<Check | null>(null);
  const [nameError, setNameError] = useState<string | null>(null);
  const [addressError, setAddressError] = useState<string | null>(null);
  // The address Enter was pressed for before its check had answered.
  const [queued, setQueued] = useState<string | null>(null);
  const nameInput = useRef<HTMLInputElement>(null);
  const addressInput = useRef<HTMLInputElement>(null);
  const hintId = useId();
  const nameErrorId = useId();

  // GitHub.
  const account = useKnownAccount();
  const [status, setStatus] = useState<GithubStatus | null>(null);
  const [answered, setAnswered] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [chosen, setChosen] = useState<Taken | null>(null);
  // The name typed in this tab; null while none was.
  const [typedName, setTypedName] = useState<string | null>(null);
  const [ghNameError, setGhNameError] = useState<string | null>(null);
  const [ghAddressError, setGhAddressError] = useState<string | null>(null);
  // Each GitHub remote's repository, as the core reads its address; null when refused.
  const [owners, setOwners] = useState<ReadonlyMap<string, GithubRepo | null>>(new Map());
  const ghNameErrorId = useId();

  useEffect(() => {
    alive.current = true;
    readStatus();
    return () => {
      alive.current = false;
    };
  }, []);

  function readStatus() {
    commands.githubStatus().then(
      (s) => {
        // What the dialog learned, the profile button shows too.
        if (s) tellAccount(s);
        if (!alive.current) return;
        setStatus(s ?? null);
        setAnswered(true);
      },
      (e) => {
        notifyError(toCoreError(e));
        if (alive.current) setAnswered(true);
      },
    );
  }

  function show(next: Tab) {
    setTab(next);
    if (next === "GitHub") setGithubShown(true);
  }

  function tabKey(e: KeyboardEvent) {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    // Two tabs: either key moves to the other one, coming round past either end.
    const next: Tab = tab === "URL" ? "GitHub" : "URL";
    show(next);
    tabButtons[next].current?.focus();
  }

  const url = address.trim();
  useEffect(() => {
    if (url === "") return;
    let current = true;
    const timer = setTimeout(() => {
      commands.githubRemoteCheck(url).then(
        (repo) => current && setCheck({ url, result: { ok: true, repo } }),
        (e) => current && setCheck({ url, result: { ok: false, message: toCoreError(e).message } }),
      );
    }, CHECK_MS);
    return () => {
      // A later address, or the dialog gone: this one's answer no longer counts.
      current = false;
      clearTimeout(timer);
    };
  }, [url]);

  const trimmedName = name.trim();
  const answer = check?.url === url ? check.result : null;
  const accepted = url !== "" && answer?.ok === true;
  const blocked = busy !== null || sending || trimmedName === "" || !accepted;

  // The line under the address: a refusal on sending, else the check's answer for the
  // address as it is now, else (none yet, or none awaited) the rule.
  let hint: { text: string; danger: boolean };
  if (url === "") hint = { text: EMPTY_HINT, danger: false };
  else if (addressError) hint = { text: addressError, danger: true };
  else if (answer === null) hint = { text: EMPTY_HINT, danger: false };
  else if (answer.ok) hint = { text: `${answer.repo.owner}/${answer.repo.repo} on GitHub`, danger: false };
  else hint = { text: answer.message, danger: true };

  // A remembered Enter: dropped when the address changed, sent or dropped once the
  // answer for its address has come.
  useEffect(() => {
    if (queued === null) return;
    if (queued !== url) setQueued(null);
    else if (answer !== null) {
      setQueued(null);
      if (!blocked) sendUrl();
    }
  });

  let view: View;
  if (!answered) view = "wait";
  else if (account?.setUp === false) view = "notSetUp";
  else if (account?.connected !== true) view = "connect";
  else if (status?.connected === true && status.can_list === false) view = "cannotList";
  else view = "list";
  const listing = githubShown && view === "list";

  // The list gone (the account disconnected, or cannot list): nothing chosen from it stays.
  useEffect(() => {
    if (view === "list") return;
    setChosen(null);
    setGhAddressError(null);
  }, [view]);

  const refs = bench.refs();
  const githubRemotes = (refs?.remote_names ?? []).filter((n) => isGithubRemote(refs, n));
  const remoteAddresses = githubRemotes.map((n) => [n, refs?.remote_addresses?.find((a) => a.name === n)?.address ?? ""] as const);
  const addressesKey = JSON.stringify(remoteAddresses);
  useEffect(() => {
    if (!listing || remoteAddresses.length === 0) return;
    let current = true;
    setOwners(new Map());
    const answer = (remote: string, repo: GithubRepo | null) => current && setOwners((o) => new Map(o).set(remote, repo));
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
      current = false;
    };
  }, [listing, addressesKey]);

  // The fork box: for the active remote when it is on GitHub, else the first GitHub remote.
  const login = account?.login ?? null;
  const active = refs?.active_remote ?? null;
  const forkRemote = active !== null && githubRemotes.includes(active) ? active : (githubRemotes[0] ?? null);
  const forkRepo = forkRemote === null ? null : (owners.get(forkRemote) ?? null);
  const ownersKnown = githubRemotes.every((n) => owners.has(n));
  const ownsOne = login !== null && githubRemotes.some((n) => owners.get(n)?.owner.toLowerCase() === login.toLowerCase());
  const offerFork = view === "list" && login !== null && ownersKnown && !ownsOne;

  // Name: origin when free; else the chosen owner's login when it may be one, as it shows.
  let suggested = "";
  if (!originTaken(taken)) suggested = "origin";
  else if (chosen !== null) {
    const owner = chosen.repo.owner;
    if (oneLine(owner) === owner && remoteNameProblem(owner, taken) === null) suggested = owner;
  }
  const ghName = typedName ?? suggested;
  const ghBlocked = busy !== null || sending || view !== "list" || chosen === null || ghName.trim() === "";

  function refused(e: CoreError, errors: Errors): boolean {
    // Anything else (an I/O error, a Git command that failed) is the usual notice, with
    // its link to the log; the dialog stays open. So is a refusal once the dialog has
    // gone: a write never ends in silence.
    if (!isRefusal(e) || !alive.current) return false;
    // Routed by the prefix alone, never by the reason after it.
    if (e.message.startsWith(ADDRESS_REFUSAL)) errors.address(e.message);
    else errors.name(e.message);
    return true;
  }

  function submitUrl(e: FormEvent) {
    e.preventDefault();
    if (!blocked) sendUrl();
  }

  function submitGithub(e: FormEvent) {
    e.preventDefault();
    if (!ghBlocked && chosen !== null) send(ghName.trim(), chosen.address, { name: setGhNameError, address: setGhAddressError });
  }

  /** Enter in a field while only the check's answer is missing: remembered for this address. */
  function enter(e: KeyboardEvent) {
    if (e.key !== "Enter" || !(e.target instanceof HTMLInputElement) || !blocked || url === "" || answer !== null) return;
    if (busy !== null || sending || trimmedName === "") return;
    e.preventDefault();
    setQueued(url);
  }

  function sendUrl() {
    send(trimmedName, url, { name: setNameError, address: setAddressError });
  }

  function send(remote: string, at: string, errors: Errors) {
    setSending(true);
    errors.name(null);
    errors.address(null);
    const label = shownName(remote) ? `Adding remote ${remote}` : "Adding remote";
    write(bench, label, (opId) => commands.remoteAdd(bench.repoId, remote, at, opId), (e) => refused(e, errors)).then((r) => {
      if (!alive.current) return;
      setSending(false);
      if (r?.ok) onClose();
    });
  }

  const buttons = (disabled: boolean) => (
    <div className="flex justify-end gap-2">
      <button type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={onClose}>
        Cancel
      </button>
      <button type="submit" disabled={disabled} className={primary}>
        Add remote
      </button>
    </div>
  );

  const tabButton = (which: Tab) => (
    <button
      ref={tabButtons[which]}
      id={tabIds[which]}
      type="button"
      role="tab"
      aria-selected={tab === which}
      aria-controls={panelIds[which]}
      tabIndex={tab === which ? 0 : -1}
      onClick={() => show(which)}
      className={`-mb-px flex items-center gap-1.5 border-b-2 px-3 py-1 focus-visible:outline-2 focus-visible:outline-accent ${
        tab === which ? "border-accent text-fg" : "border-transparent text-fg-muted hover:text-fg"
      }`}
    >
      {which === "URL" ? <LinkIcon className="size-4" /> : <HostIcon kind="github" className="size-4" />}
      {which}
    </button>
  );

  return (
    <Modal
      rank="dialog"
      initialFocus={() => (tab === "GitHub" ? tabButtons.GitHub.current : prefilled ? addressInput.current : nameInput.current)}
      onEscape={onClose}
    >
      {() => (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          className="flex max-h-full w-full max-w-md flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold">
            Add a remote
          </h2>
          <div role="tablist" aria-labelledby={titleId} onKeyDown={tabKey} className="flex gap-1 border-b border-line">
            {tabButton("URL")}
            {tabButton("GitHub")}
          </div>
          <form
            id={panelIds.URL}
            role="tabpanel"
            aria-labelledby={tabIds.URL}
            hidden={tab !== "URL"}
            onSubmit={submitUrl}
            onKeyDown={enter}
            className="flex flex-col gap-3"
          >
            <div className="flex flex-col gap-1">
              <label className="flex flex-col gap-1">
                <span className="text-xs text-fg-muted">Name</span>
                <input
                  ref={nameInput}
                  value={name}
                  spellCheck={false}
                  autoCapitalize="off"
                  autoCorrect="off"
                  autoComplete="off"
                  aria-describedby={nameError ? nameErrorId : undefined}
                  onChange={(e) => {
                    setName(e.target.value);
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
            <div className="flex flex-col gap-1">
              <label className="flex flex-col gap-1">
                <span className="text-xs text-fg-muted">GitHub address</span>
                <input
                  ref={addressInput}
                  value={address}
                  placeholder="https://github.com/owner/repository.git"
                  spellCheck={false}
                  autoCapitalize="off"
                  autoCorrect="off"
                  autoComplete="off"
                  aria-describedby={hintId}
                  onChange={(e) => {
                    setAddress(e.target.value);
                    setAddressError(null);
                  }}
                  className={field}
                />
              </label>
              <p id={hintId} className={`select-text text-xs break-words ${hint.danger ? "text-danger" : "text-fg-muted"}`}>
                {hint.text}
              </p>
            </div>
            {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
            {buttons(blocked)}
          </form>
          {githubShown && (
            <form
              id={panelIds.GitHub}
              role="tabpanel"
              aria-labelledby={tabIds.GitHub}
              hidden={tab !== "GitHub"}
              onSubmit={submitGithub}
              className="flex flex-col gap-3"
            >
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
                        setGhAddressError(null);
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
                      <p data-testid="github-chosen" className={`select-text text-xs break-words ${ghAddressError ? "text-danger" : "text-fg-muted"}`}>
                        {ghAddressError ?? `${oneLine(`${chosen.repo.owner}/${chosen.repo.name}`)} on GitHub`}
                      </p>
                    )}
                  </div>
                  <div className="flex flex-col gap-1">
                    <label className="flex flex-col gap-1">
                      <span className="text-xs text-fg-muted">Name</span>
                      <input
                        value={ghName}
                        spellCheck={false}
                        autoCapitalize="off"
                        autoCorrect="off"
                        autoComplete="off"
                        aria-describedby={ghNameError ? ghNameErrorId : undefined}
                        onChange={(e) => {
                          setTypedName(e.target.value);
                          setGhNameError(null);
                        }}
                        className={field}
                      />
                    </label>
                    {ghNameError && (
                      <p id={ghNameErrorId} className="select-text text-xs text-danger">
                        {ghNameError}
                      </p>
                    )}
                  </div>
                </>
              )}
              {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
              {buttons(ghBlocked)}
              {offerFork && forkRemote !== null && forkRepo !== null && (
                <div className="flex items-center gap-2 rounded border border-border p-2">
                  <span className="flex-1 text-xs">{`Fork ${oneLine(`${forkRepo.owner}/${forkRepo.repo}`)} on GitHub and add your fork as a remote.`}</span>
                  <button
                    type="button"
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
            </form>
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
        </div>
      )}
    </Modal>
  );
}

export default AddRemoteDialog;
