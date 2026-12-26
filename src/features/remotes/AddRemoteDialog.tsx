/**
 * Adding a GitHub remote to the open repository, in two tabs: `URL` (a name and an address
 * typed) and `GitHub` (a repository chosen from the account's list). Mounted while open
 * only; loaded when first opened. It opens on `GitHub` when the account store already says
 * connected, else on `URL`, and reads the sign-in's status from the core once, the first
 * time `GitHub` is shown (`githubStatus`, through `GithubTab`: no request to GitHub, but
 * maybe the session's first read of the system store, so not while only `URL` is shown), which the
 * account store is told; the tab does not move when that answer comes. Left and Right move between the tabs. Each tab keeps what was
 * typed or chosen while the other is shown.
 *
 * `URL`. Whether the address is accepted is asked of the core (`githubRemoteCheck`) 150 ms
 * after the last change, so the rule lives in one place; only the answer for the address as
 * it is now counts (while it is awaited the hint is the neutral one), and `Add remote` waits
 * for it. Enter pressed before it has come is remembered and sent once the answer for the
 * same address is "accepted" (once another write that started meanwhile has ended); a change
 * of either field, the GitHub tab shown, or a refusal (then shown) drops it.
 *
 * `GitHub`: see `GithubTab`, which owns its status read, its choice, its name and the
 * fork box; the dialog gives it the write (`send`) both tabs share.
 *
 * In both tabs the add is the repository's one write (`Adding remote NAME`, or `Adding
 * remote` when the name is not letters, digits, `.`, `_` and `-`: it may be an address with
 * a token, pasted into the wrong field). A refusal keeps the dialog open and is shown under
 * what it is about, not as a notice: under the address (or the chosen repository) when it
 * is an address refusal (it starts with their prefix), otherwise under `Name` (the name is
 * not valid, or is taken). Any other failure is shown as the usual notice, and the dialog
 * stays open. Escape or Cancel closes it; focus returns to what had it before.
 *
 * Once added, the dialog closes and the remote is fetched straight away (`fetchAddedRemote`),
 * as `Fetch NAME` does.
 */
import { useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { commands, type CoreError, type GithubRepo } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { knownAccount } from "../github/account";
import { HostIcon } from "../icons/HostIcon";
import { LinkIcon } from "../icons/icons";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { write, type Workbench } from "../refs/actions";
import { fetchAddedRemote } from "./ops";
import { isRefusal } from "../actions/refusal";
import { originTaken } from "../github/remoteName";
import { onGithub } from "../github/sentences";
import { GithubTab, type Errors } from "./GithubTab";
import { shownName } from "./shownName";

/** How long the address must stay unchanged before it is checked. */
const CHECK_MS = 150;

/** The address hint while nothing is typed or the check has not answered: the rule, in short. */
const EMPTY_HINT = "Only GitHub addresses for now: https://github.com/… or git@github.com:…";

/** The prefix of every address refusal. */
const ADDRESS_REFUSAL = "This address cannot be added: ";

/** The core's answer for one address. */
type Check = { url: string; result: { ok: true; repo: GithubRepo } | { ok: false; message: string } };

/** The dialog's two tabs. */
type Tab = "URL" | "GitHub";

/** What `Add a remote` is opened with. */
type Props = {
  /** The repository's workbench: its write gate and references. */
  bench: Workbench;
  /** The names of the remotes the repository has. */
  taken: string[];
  /** Closes the dialog: Cancel, Escape, or the remote added. */
  onClose: () => void;
  /** Opens the fork dialog for GitHub remote `remote` (`Fork on GitHub…`). */
  onFork: (remote: string) => void;
};

/** The `URL` tab's text fields. */
const field = "rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent";
/** `Add remote`, the dialog's main button. */
const primary =
  "rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent";

/**
 * The dialog; see the header. The name and address typed are untrusted by the core, which
 * checks both again in `remote_add`.
 */
export function AddRemoteDialog({ bench, taken, onClose, onFork }: Props) {
  const prefilled = !originTaken(taken);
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

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  function show(next: Tab) {
    setTab(next);
    // Another tab shown: a remembered Enter of URL is dropped.
    if (next !== "URL") setQueued(null);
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
  else if (answer.ok) hint = { text: onGithub(answer.repo.owner, answer.repo.repo), danger: false };
  else hint = { text: answer.message, danger: true };

  // A remembered Enter: dropped when the address changed, sent or dropped once the
  // answer for its address has come; kept while another write runs, and sent when it ends.
  useEffect(() => {
    if (queued === null) return;
    if (queued !== url) setQueued(null);
    else if (answer !== null) {
      if (answer.ok && busy !== null) return;
      setQueued(null);
      if (!blocked) sendUrl();
    }
  });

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
      if (alive.current) {
        setSending(false);
        if (r?.ok) onClose();
      }
      // Added: fetched straight away, once the dialog has closed, as its own operation.
      if (r?.ok) void fetchAddedRemote(bench.repoId, remote);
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
                    // Changed since Enter was pressed: the remembered Enter is dropped.
                    setQueued(null);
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
                    setQueued(null);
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
          <GithubTab
            bench={bench}
            taken={taken}
            busy={busy}
            sending={sending}
            send={send}
            onClose={onClose}
            onFork={onFork}
            shown={githubShown}
            current={tab === "GitHub"}
            id={panelIds.GitHub}
            labelledBy={tabIds.GitHub}
            buttons={buttons}
          />
        </div>
      )}
    </Modal>
  );
}

export default AddRemoteDialog;
