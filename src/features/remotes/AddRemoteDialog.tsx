/**
 * Adding a GitHub remote to the open repository: a name and an address. Mounted while
 * open only.
 *
 * Whether the address is accepted is asked of the core (`githubRemoteCheck`) 150 ms after
 * the last change, so the rule lives in one place; only the answer for the address as it
 * is now counts, and `Add remote` waits for it. The add is the repository's one write
 * (`Adding remote NAME`). A refusal keeps the dialog open and is shown under the field it
 * is about, not as a notice: under `Name` when it is about the name, otherwise under the
 * address. Escape or Cancel closes it; focus returns to what had it before.
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands, type CoreError, type GithubRepo } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { write, type Workbench } from "../refs/actions";

/** How long the address must stay unchanged before it is checked. */
const CHECK_MS = 150;

const EMPTY_HINT = "Only GitHub addresses for now: https://github.com/… or git@github.com:…";

/** The prefix of every address refusal. */
const ADDRESS_REFUSAL = "This address cannot be added: ";

/**
 * Whether a refusal of `remoteAdd` is about the name: the core's name sentences
 * (`check_remote_name`). An address refusal is never one: it starts with its own prefix.
 */
function isNameRefusal(message: string): boolean {
  if (message.startsWith(ADDRESS_REFUSAL)) return false;
  return (
    message.startsWith("A remote named ") ||
    message.startsWith("A remote name cannot be empty") ||
    message.startsWith("This remote name is too long") ||
    /^".*" is not a valid remote name/s.test(message)
  );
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

  // The line under the address: a refusal on sending, else the check's last answer
  // (kept while the next one is awaited), else the rule.
  const last = check?.result ?? null;
  let hint: { text: string; danger: boolean };
  if (url === "" || last === null) hint = { text: EMPTY_HINT, danger: false };
  else if (addressError) hint = { text: addressError, danger: true };
  else if (last.ok) hint = { text: `${last.repo.owner}/${last.repo.repo} on GitHub`, danger: false };
  else hint = { text: last.message, danger: true };

  function refused(e: CoreError): boolean {
    if (!alive.current) return true;
    if (isNameRefusal(e.message)) setNameError(e.message);
    else setAddressError(e.message);
    return true;
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    if (blocked) return;
    setSending(true);
    setNameError(null);
    setAddressError(null);
    const label = `Adding remote ${trimmedName}`;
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
              <p id={nameErrorId} className="text-xs text-danger">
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
                className="rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent"
              />
            </label>
            <p id={hintId} className={`text-xs break-words ${hint.danger ? "text-danger" : "text-fg-muted"}`}>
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
