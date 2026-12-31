/**
 * `Push NAME`: where a branch goes whose upstream is not the remote branch of its own name.
 * Two fields: `Remote` (the configured remotes, the active one chosen) and `Branch name` (the
 * branch's own name, as typed). `Push` (and Enter) pushes there: a branch with no upstream gets
 * that branch as its upstream; one whose upstream is a local branch keeps it, and is asked
 * again next time. One whose upstream is a remote branch with another name is told so under
 * the fields, and the branch chosen becomes its upstream; `Use REMOTE/OTHER` fills both fields
 * with that upstream (offered only when its remote is listed and its name shows as it is).
 * Mounted while open only, shown even with one remote and a free name, so the first push
 * says where it goes.
 *
 * The dialog closes as the push starts: the push is the repository's one write, with its
 * progress and Cancel in the progress display, and a refusal or a failure is the usual
 * notice (a rejection offers force, as every push does). The core checks the remote and
 * the name; nothing typed reaches Git unchecked. Names are shown as text only.
 */
import { useId, useRef, useState, type FormEvent } from "react";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { oneLine } from "../oplog/text";
import type { Workbench } from "../refs/actions";
import { pushPlan, pushWithForceOffer } from "./push";

/** What the `Push NAME` dialog is opened with, by `pushOrAsk`. */
type Props = {
  /** The repository's workbench: its remotes, its write gate. */
  bench: Workbench;
  /** The branch as the push takes it: null for the current branch. */
  branch: string | null;
  /** The local branch's name. */
  local: string;
  /** What the push runs under (the repository's name, or the branch's). */
  label: string;
  /** Closes the dialog: Cancel, Escape, or as the push starts. */
  onClose: () => void;
};

/** Under an empty name field whose name was not filled in because it would not show as it is. */
export const NAME_NOT_SHOWN = "The branch's name cannot be shown as it is, so it is not filled in. Type the name.";

/** The dialog's select and text field. */
const field = "rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent";

/** The dialog itself; the remotes and the upstream are read once, when it opens. */
export function PushDialog({ bench, branch, local, label, onClose }: Props) {
  // Read once, when opened: the remotes offered, whether the upstream is a local branch, and
  // the upstream on a remote under another name, if that is what it is.
  const [seen] = useState(() => {
    const refs = bench.refs();
    const remotes = refs?.remote_names ?? [];
    const chosen = refs?.active_remote ?? remotes[0] ?? "";
    const plan = pushPlan(refs, branch ?? local);
    const ask = plan.kind === "Ask" ? plan : null;
    return { remotes, chosen, keeps: ask?.keeps ?? false, elsewhere: ask?.elsewhere ?? null };
  });
  const elsewhere = seen.elsewhere;
  // Offered only when both fields can show the upstream as it is.
  const usable =
    elsewhere !== null &&
    seen.remotes.includes(elsewhere.remote) &&
    oneLine(elsewhere.remote) === elsewhere.remote &&
    oneLine(elsewhere.branch) === elsewhere.branch;
  const [remote, setRemote] = useState(seen.chosen);
  // A text field shows its value as it is: a name that would not show as it is is not filled in.
  const hidden = oneLine(local) !== local;
  const [name, setName] = useState(hidden ? "" : local);
  const busy = busyText(useWriteInFlight(bench.repoId));
  const input = useRef<HTMLInputElement>(null);
  const titleId = useId();
  const remoteId = useId();
  const nameId = useId();
  const noteId = useId();

  const trimmed = name.trim();
  const unshown = hidden && name === "";
  const blocked = busy !== null || remote === "" || trimmed === "";

  function submit(e: FormEvent) {
    e.preventDefault();
    if (blocked) return;
    onClose();
    void pushWithForceOffer(bench, label, branch, { remote, name: trimmed, set_upstream: !seen.keeps });
  }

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
            {`Push ${oneLine(local)}`}
          </h2>
          <div className="flex flex-col gap-1">
            <label htmlFor={remoteId} className="text-xs text-fg-muted">
              Remote
            </label>
            <select id={remoteId} value={remote} onChange={(e) => setRemote(e.target.value)} className={field}>
              {seen.remotes.map((r) => (
                <option key={r} value={r}>
                  {oneLine(r)}
                </option>
              ))}
            </select>
          </div>
          <div className="flex flex-col gap-1">
            <label htmlFor={nameId} className="text-xs text-fg-muted">
              Branch name
            </label>
            <input
              id={nameId}
              ref={input}
              value={name}
              spellCheck={false}
              autoCapitalize="off"
              autoCorrect="off"
              autoComplete="off"
              aria-describedby={unshown ? noteId : undefined}
              onChange={(e) => setName(e.target.value)}
              className={field}
            />
            {unshown && (
              <p id={noteId} className="text-xs text-fg-muted">
                {NAME_NOT_SHOWN}
              </p>
            )}
          </div>
          {elsewhere && (
            <div className="flex flex-col items-start gap-2">
              <p className="text-xs text-fg-muted break-words">
                {`${oneLine(local)}'s upstream is ${oneLine(elsewhere.remote)}/${oneLine(elsewhere.branch)}, a branch with another name. ` +
                  "Pushing makes the branch chosen here its upstream."}
              </p>
              {usable && (
                <button
                  type="button"
                  className="rounded border border-border px-2 py-0.5 text-xs hover:bg-surface"
                  onClick={() => {
                    setRemote(elsewhere.remote);
                    setName(elsewhere.branch);
                  }}
                >
                  {`Use ${elsewhere.remote}/${elsewhere.branch}`}
                </button>
              )}
            </div>
          )}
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
              Push
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}
