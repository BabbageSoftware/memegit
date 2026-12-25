/**
 * Renaming a remote, or changing its address: one field, filled with the current value.
 * Mounted while open only.
 *
 * The core decides: a refusal (an unchanged value, a name in use or outside the rule, an
 * address that is not GitHub's) keeps the dialog open and is shown under the field, in the
 * core's words; any other failure is the usual notice, and the dialog stays open. The
 * address shown and prefilled is the one the core gives, with any password or token cut out,
 * and any user name except the `git` of an SSH address; a separate push address is said in one line and left alone. `Choose from
 * GitHub…` (when connected with the permission) fills the address as typing would and
 * changes nothing else. Escape or Cancel
 * closes it; focus returns to what had it before.
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands, type CoreError } from "../../ipc/bindings";
import { busyText } from "../actions/types";
import { ChooseFromGithub } from "../github/ChooseFromGithub";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { oneLine, visibleText } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { shownName } from "./shownName";
import { isRefusal } from "../actions/refusal";

/** The write's label: names only inside the rule, else none. */
export function renameLabel(old: string, next: string): string {
  if (!shownName(old)) return "Renaming a remote";
  return shownName(next) ? `Renaming remote ${old} to ${next}` : `Renaming remote ${old}`;
}

/** The address change's write label: the remote's name only inside the rule (`shownName`), else none. */
export function addressLabel(name: string): string {
  return shownName(name) ? `Changing the address of ${name}` : "Changing a remote's address";
}

/** Said in the address dialog when the stored address holds a password or token. */
export const DROPS_SECRET = "The stored address holds a password. Saving removes it, and this cannot be undone.";
/** The field leaves out a sign-in name that is no secret (`deploy@host`); the core never gives the name. */
export const DROPS_USER = "The stored address has a sign-in name that is not shown here. Saving drops it.";

/** `NAME pushes to a different address. It is not changed.` */
export function pushLine(name: string): string {
  return `${oneLine(name)} pushes to a different address. It is not changed.`;
}

/** What the rename or address dialog is opened with, from a remote's menu. */
type Props = {
  /** The repository's workbench: its references (the address as the core gives it), its watch and write gate. */
  bench: Workbench;
  /** The remote, byte for byte as the core lists it. */
  name: string;
  /** `Rename`: its name; `Address`: where it points. */
  what: "Rename" | "Address";
  /** Closes the dialog: Cancel, Escape, or a change done. */
  onClose: () => void;
};

/**
 * The dialog for remote `name`. The name sent is the core's own listing, byte for byte; the
 * value typed is checked by the core. The address prefilled is the core's, from which the
 * core has already cut any password or token, and any user name except the `git` of an
 * SSH address (`cut`); `visibleText` only makes invisible characters visible.
 */
export function RemoteFieldDialog({ bench, name, what, onClose }: Props) {
  const [seen, setSeen] = useState(() => bench.refs()?.remote_addresses?.find((a) => a.name === name) ?? null);
  // Filled once, when opened; what is said about the stored address follows each references
  // read (a password written into it, or taken out, while the dialog is open).
  const [value, setValue] = useState(() => (what === "Rename" ? name : visibleText(seen?.address ?? "")));
  const [error, setError] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const busy = busyText(useWriteInFlight(bench.repoId));
  const input = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  const titleId = useId();
  const errorId = useId();

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  useEffect(() => {
    if (what !== "Address") return;
    // Asked on each references read the workspace makes anyway: no read of its own.
    const watch = bench.watch((r) => {
      setSeen(r.remote_addresses?.find((a) => a.name === name) ?? null);
      return true;
    });
    return watch.stop;
  }, [bench, name, what]);

  const trimmed = value.trim();
  const blocked = busy !== null || sending || trimmed === "";

  function refused(e: CoreError): boolean {
    // A refusal once the dialog has gone is the usual notice: a write never ends in silence.
    if (!isRefusal(e) || !alive.current) return false;
    setError(e.message);
    return true;
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    if (blocked) return;
    setSending(true);
    setError(null);
    const run =
      what === "Rename" ?
        write(bench, renameLabel(name, trimmed), (opId) => commands.remoteRename(bench.repoId, name, trimmed, opId), refused)
      : write(bench, addressLabel(name), (opId) => commands.remoteSetAddress(bench.repoId, name, trimmed, opId), refused);
    run.then((r) => {
      if (!alive.current) return;
      setSending(false);
      if (r?.ok) onClose();
    });
  }

  const shown = oneLine(name);
  return (
    <Modal rank="dialog" initialFocus={() => input.current} onEscape={onClose}>
      {() => (
        <form
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          onSubmit={submit}
          className="flex max-h-full w-full max-w-md flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold break-words">
            {what === "Rename" ? `Rename the remote ${shown}` : `Change the address of ${shown}`}
          </h2>
          <div className="flex flex-col gap-1">
            <div className="flex items-end gap-2">
            <label className="flex min-w-0 flex-1 flex-col gap-1">
              <span className="text-xs text-fg-muted">{what === "Rename" ? "Name" : "GitHub address"}</span>
              <input
                ref={input}
                value={value}
                placeholder={what === "Rename" ? undefined : "https://github.com/owner/repository.git"}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                autoComplete="off"
                aria-invalid={error ? true : undefined}
                aria-describedby={error ? errorId : undefined}
                onChange={(e) => {
                  setValue(e.target.value);
                  setError(null);
                }}
                className="rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent"
              />
            </label>
            {what === "Address" && (
              <ChooseFromGithub
                field={() => input.current}
                onPick={(picked) => {
                  setValue(picked);
                  setError(null);
                }}
              />
            )}
            </div>
            {error && (
              <p id={errorId} className="select-text text-xs break-words text-danger">
                {error}
              </p>
            )}
          </div>
          {what === "Address" && seen?.separate_push && <p className="text-xs break-words text-fg-muted">{pushLine(name)}</p>}
          {what === "Address" && seen?.holds_secret && <p className="text-xs break-words text-danger">{DROPS_SECRET}</p>}
          {what === "Address" && seen?.drops_user && <p className="text-xs break-words text-fg-muted">{DROPS_USER}</p>}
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
              {what === "Rename" ? "Rename remote" : "Change address"}
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}
