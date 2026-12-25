/**
 * `Set upstream…`: the branch a local branch pushes to and pulls from. Two fields: `Remote`
 * (the configured remotes; its current upstream's chosen, else the active one) and `Branch`
 * (offering the chosen remote's branches as the references read has them, the local
 * branch's own name first, only those whose name shows as it is; its current upstream's branch filled in, else its own name).
 * A name not offered may be typed: a plain line under the field then says the next push
 * makes it. Mounted while open only; Enter sets it.
 *
 * The core decides: a refusal (a remote not listed, a name outside the rule) keeps the
 * dialog open and is shown under the field, in the core's words; any other failure is the
 * usual notice. Setting an upstream is a step that can be undone. Nothing here asks the
 * core before `Set upstream`; names are shown as text only.
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands, type CoreError } from "../../ipc/bindings";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { oneLine, showsAsIs } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { remoteOf } from "../refs/remoteOf";
import { NAME_NOT_SHOWN } from "./PushDialog";
import { tracked } from "./upstream";
import { isRefusal } from "../actions/refusal";

/** `origin has no branch x yet. The next push of main makes it.` */
export function madeByPushLine(remote: string, name: string, local: string): string {
  return `${oneLine(remote)} has no branch ${oneLine(name)} yet. The next push of ${oneLine(local)} makes it.`;
}

/** What the upstream dialog is opened with, from a local branch's menu. */
type Props = {
  /** The repository's workbench: its references (read once) and write gate. */
  bench: Workbench;
  /** The local branch, as the core lists it. */
  branch: string;
  /** Closes the dialog: Cancel, Escape, or the upstream set. */
  onClose: () => void;
};

/** The dialog's select and text field. */
const field = "rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent";

/** The dialog for local branch `branch`; the names sent are checked again by the core. */
export function UpstreamDialog({ bench, branch, onClose }: Props) {
  // Read once, when opened.
  const [seen] = useState(() => {
    const refs = bench.refs();
    const remotes = refs?.remote_names ?? [];
    const up = tracked(refs, branch)?.upstream ?? null;
    const remote = up?.kind === "Remote" ? up.remote : (refs?.active_remote ?? remotes[0] ?? "");
    const name = up?.kind === "Remote" ? up.branch : branch;
    // A text field shows its value as it is: a name that would not show as it is is not filled in.
    const hidden = oneLine(name) !== name;
    return { refs, remotes, remote, name: hidden ? "" : name, hidden };
  });
  const [remote, setRemote] = useState(seen.remote);
  const [name, setName] = useState(seen.name);
  const [error, setError] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const busy = busyText(useWriteInFlight(bench.repoId));
  const input = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  const titleId = useId();
  const remoteId = useId();
  const nameId = useId();
  const listId = useId();
  const noteId = useId();
  const errorId = useId();
  const hiddenId = useId();

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  // The chosen remote's branches, the local branch's own name first. The suggestion list shows
  // a value as it is, so a name that would not show as it is (a direction mark, a control
  // character) is not offered; it can still be typed.
  const names = (seen.refs?.remotes ?? [])
    .filter((r) => remoteOf(r.name, seen.remotes) === remote)
    .map((r) => r.name.slice(remote.length + 1))
    .filter((n) => n !== "HEAD");
  const shown = names.filter(showsAsIs);
  const offered = [...shown.filter((n) => n === branch), ...shown.filter((n) => n !== branch)];
  const trimmed = name.trim();
  const made = trimmed !== "" && remote !== "" && !names.includes(trimmed);
  const blocked = busy !== null || sending || remote === "" || trimmed === "";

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
    write(bench, `Setting the upstream of ${branch}`, (opId) => commands.setUpstream(bench.repoId, branch, remote, trimmed, opId), refused).then((r) => {
      if (!alive.current) return;
      setSending(false);
      if (r?.ok) onClose();
    });
  }

  const unshown = seen.hidden && name === "";
  const described = [unshown ? hiddenId : null, made ? noteId : null, error ? errorId : null].filter((d) => d !== null).join(" ");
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
            {`Set the upstream of ${oneLine(branch)}`}
          </h2>
          <div className="flex flex-col gap-1">
            <label htmlFor={remoteId} className="text-xs text-fg-muted">
              Remote
            </label>
            <select
              id={remoteId}
              value={remote}
              onChange={(e) => {
                setRemote(e.target.value);
                setError(null);
              }}
              className={field}
            >
              {seen.remotes.map((r) => (
                <option key={r} value={r}>
                  {oneLine(r)}
                </option>
              ))}
            </select>
          </div>
          <div className="flex flex-col gap-1">
            <label htmlFor={nameId} className="text-xs text-fg-muted">
              Branch
            </label>
            <input
              id={nameId}
              ref={input}
              list={listId}
              value={name}
              spellCheck={false}
              autoCapitalize="off"
              autoCorrect="off"
              autoComplete="off"
              aria-invalid={error ? true : undefined}
              aria-describedby={described || undefined}
              onChange={(e) => {
                setName(e.target.value);
                setError(null);
              }}
              className={field}
            />
            <datalist id={listId}>
              {offered.map((n) => (
                <option key={n} value={n} />
              ))}
            </datalist>
            {unshown && (
              <p id={hiddenId} className="text-xs text-fg-muted">
                {NAME_NOT_SHOWN}
              </p>
            )}
            {made && (
              <p id={noteId} className="text-xs break-words text-fg-muted">
                {madeByPushLine(remote, trimmed, branch)}
              </p>
            )}
            {error && (
              <p id={errorId} className="select-text text-xs break-words text-danger">
                {error}
              </p>
            )}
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
              Set upstream
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}
