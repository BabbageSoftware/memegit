/**
 * Adding a GitHub remote to the open repository: a name and an address. Mounted while
 * open only.
 *
 * Whether the address is accepted is asked of the core (`githubRemoteCheck`) 150 ms after
 * the last change, so the rule lives in one place; only the answer for the address as it
 * is now counts (while it is awaited the hint is the neutral one), and `Add remote` waits
 * for it. Enter pressed before it has come is remembered and sent once the answer for the
 * same address is "accepted"; a changed address or a refusal (then shown) drops it. The add is the repository's one write
 * (`Adding remote NAME`, or `Adding remote` when the name is not letters, digits, `.`, `_`
 * and `-`: it may be an address with a token, pasted into the wrong field). A refusal keeps the dialog open and is shown under the field it
 * is about, not as a notice: under the address when it is an address refusal (it starts
 * with their prefix), otherwise under `Name` (the name is not valid, or is taken).
 * `Choose from GitHub…` (when connected with the permission) fills the address as typing
 * would, and an empty name by the rule the dialog opens with (`origin` when free). Any
 * other failure is shown as the usual notice, and the dialog stays open. Escape or Cancel
 * closes it; focus returns to what had it before.
 */
import { useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { commands, type CoreError, type GithubRepo } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { ChooseFromGithub } from "../github/ChooseFromGithub";
import { hasGithubRemote } from "../github/githubActions";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { write, type Workbench } from "../refs/actions";
import { shownName } from "./shownName";

/** How long the address must stay unchanged before it is checked. */
const CHECK_MS = 150;

const EMPTY_HINT = "Only GitHub addresses for now: https://github.com/… or git@github.com:…";

/** The prefix of every address refusal. */
const ADDRESS_REFUSAL = "This address cannot be added: ";


/**
 * Whether a failure of `remoteAdd` is the core's refusal of the name or the address: made
 * before any Git command whose failure is logged, it is `GitFailed` with no log entry.
 */
function isRefusal(e: CoreError): boolean {
  return e.kind === "GitFailed" && e.log_entry == null;
}

/** The core's answer for one address. */
type Check = { url: string; result: { ok: true; repo: GithubRepo } | { ok: false; message: string } };

type Props = {
  bench: Workbench;
  /** The names of the remotes the repository has. */
  taken: string[];
  onClose: () => void;
};

export function AddRemoteDialog({ bench, taken, onClose }: Props) {
  const prefilled = !taken.some((n) => n.toLowerCase() === "origin");
  const [name, setName] = useState(prefilled ? "origin" : "");
  const [address, setAddress] = useState("");
  const [check, setCheck] = useState<Check | null>(null);
  const [nameError, setNameError] = useState<string | null>(null);
  const [addressError, setAddressError] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  // The address Enter was pressed for before its check had answered.
  const [queued, setQueued] = useState<string | null>(null);
  const busy = busyText(useWriteInFlight(bench.repoId));
  const nameInput = useRef<HTMLInputElement>(null);
  const addressInput = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  const titleId = useId();
  const hintId = useId();
  const nameErrorId = useId();

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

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
      if (!blocked) send();
    }
  });

  function refused(e: CoreError): boolean {
    // Anything else (an I/O error, a Git command that failed) is the usual notice, with
    // its link to the log; the dialog stays open. So is a refusal once the dialog has
    // gone: a write never ends in silence.
    if (!isRefusal(e) || !alive.current) return false;
    // Routed by the prefix alone, never by the reason after it.
    if (e.message.startsWith(ADDRESS_REFUSAL)) setAddressError(e.message);
    else setNameError(e.message);
    return true;
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    if (!blocked) send();
  }

  /** Enter in a field while only the check's answer is missing: remembered for this address. */
  function enter(e: KeyboardEvent) {
    if (e.key !== "Enter" || !(e.target instanceof HTMLInputElement) || !blocked || url === "" || answer !== null) return;
    if (busy !== null || sending || trimmedName === "") return;
    e.preventDefault();
    setQueued(url);
  }

  function send() {
    setSending(true);
    setNameError(null);
    setAddressError(null);
    const label = shownName(trimmedName) ? `Adding remote ${trimmedName}` : "Adding remote";
    write(bench, label, (opId) => commands.remoteAdd(bench.repoId, trimmedName, url, opId), refused).then((r) => {
      if (!alive.current) return;
      setSending(false);
      if (r?.ok) onClose();
    });
  }

  return (
    <Modal rank="dialog" initialFocus={() => (prefilled ? addressInput.current : nameInput.current)} onEscape={onClose}>
      {() => (
        <form
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          onSubmit={submit}
          onKeyDown={enter}
          className="flex max-h-full w-full max-w-md flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold">
            Add a remote
          </h2>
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
                className="rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent"
              />
            </label>
            {nameError && (
              <p id={nameErrorId} className="select-text text-xs text-danger">
                {nameError}
              </p>
            )}
          </div>
          <div className="flex flex-col gap-1">
            <div className="flex items-end gap-2">
            <label className="flex min-w-0 flex-1 flex-col gap-1">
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
                className="rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent"
              />
            </label>
            <ChooseFromGithub
              field={() => addressInput.current}
              related={hasGithubRemote(bench.refs()) ? bench.repoId : undefined}
              onPick={(picked) => {
                setAddress(picked);
                setAddressError(null);
                if (name.trim() === "" && prefilled) setName("origin");
              }}
            />
            </div>
            <p id={hintId} className={`select-text text-xs break-words ${hint.danger ? "text-danger" : "text-fg-muted"}`}>
              {hint.text}
            </p>
          </div>
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
          <div className="flex justify-end gap-2">
            <button type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={onClose}>
              Cancel
            </button>
            <button
              type="submit"
              disabled={blocked}
              className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
            >
              Add remote
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}
