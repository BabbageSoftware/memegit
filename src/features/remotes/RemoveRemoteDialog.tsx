/**
 * Removing a remote: always asked first, saying what goes, from a look at the remote the
 * core takes when the dialog opens (`remote_look`). Mounted while open only.
 *
 * The look's numbers are what is confirmed: the core refuses, removing nothing, when the
 * remote's branches, the branches tracking it or the active remote changed since (the
 * refusal is the usual notice). Cancel has the focus when it opens; the danger button is
 * never the default (no Enter presses it). When the look says the removal cannot be undone
 * (a setting that may hold a password or is not text, a name outside the rule), its last
 * line before the buttons says so. Names are shown as text only.
 */
import { useEffect, useId, useRef, useState } from "react";
import { commands, type RemoteLook_Serialize as RemoteLook } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { shownName } from "./shownName";

/** How many branch names the tracking line names before `and N more`. */
const NAMED = 5;

/** `Its 4 branches leave the list. Nothing on the server is touched.` */
export function branchesLine(n: number): string {
  const its = n === 0 ? "It has no branches in the list." : n === 1 ? "Its 1 branch leaves the list." : `Its ${n} branches leave the list.`;
  return `${its} Nothing on the server is touched.`;
}

/** `2 local branches lose their upstream: main, feature/login.`; null with none. */
export function trackingLine(names: string[]): string | null {
  if (names.length === 0) return null;
  const shown = names.slice(0, NAMED).map(oneLine).join(", ");
  const list = names.length > NAMED ? `${shown} and ${names.length - NAMED} more` : shown;
  return names.length === 1 ? `1 local branch loses its upstream: ${list}.` : `${names.length} local branches lose their upstream: ${list}.`;
}

/** When it has branches and can be undone: what an undo does not bring back. */
export const REFLOGS = "An undo puts its branches back, but not their reflogs.";

/** When `remote.pushDefault` names the remote: `git remote remove` removes that setting too. */
export const PUSH_DEFAULT = "Pushes go to this remote by default (remote.pushDefault). Git removes that setting with it.";

/** The removal's last line when the core says it cannot be undone. */
export const FINAL = "This cannot be undone.";

/** What becomes of the active remote; null when the removed one is not it. */
export function activeLine(look: Pick<RemoteLook, "active" | "next_active">): string | null {
  if (!look.active) return null;
  return look.next_active ? `${oneLine(look.next_active)} becomes the active remote.` : "No remote is left. Push, Pull and Fetch will have nowhere to go.";
}

/** What the remove dialog is opened with, from a remote's menu. */
type Props = {
  /** The repository's workbench: its write gate. */
  bench: Workbench;
  /** The remote, byte for byte as the core lists it. */
  name: string;
  /** Closes the dialog: Cancel, Escape, a failed look, or the removal ended. */
  onClose: () => void;
};

/** The dialog for remote `name`: asks the core's look once, then sends it back with the removal. */
export function RemoveRemoteDialog({ bench, name, onClose }: Props) {
  const [look, setLook] = useState<RemoteLook | null>(null);
  const [sending, setSending] = useState(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const linesId = useId();
  const busy = busyText(useWriteInFlight(bench.repoId));
  const close = useRef(onClose);
  close.current = onClose;

  useEffect(() => {
    let live = true;
    commands.remoteLook(bench.repoId, name).then(
      (seen) => {
        if (live) setLook(seen);
      },
      (e) => {
        notifyError(toCoreError(e));
        if (live) close.current();
      },
    );
    return () => {
      live = false;
    };
  }, [bench.repoId, name]);

  function remove() {
    if (look === null || sending) return;
    setSending(true);
    const label = shownName(name) ? `Removing remote ${name}` : "Removing a remote";
    write(bench, label, (opId) => commands.remoteRemove(bench.repoId, name, look, opId)).then(() => {
      setSending(false);
      close.current();
    });
  }

  const lines =
    look === null ? [] : (
      [branchesLine(look.branches), trackingLine(look.tracking), activeLine(look), look.push_default ? PUSH_DEFAULT : null, look.undoable && look.branches > 0 ? REFLOGS : null].filter(
        (l): l is string => l !== null,
      )
    );

  return (
    <Modal rank="dialog" initialFocus={() => cancel.current} onEscape={onClose}>
      {() => (
        <div
          role="alertdialog"
          aria-modal="true"
          aria-labelledby={titleId}
          aria-describedby={linesId}
          className="flex max-h-full w-full max-w-lg flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold break-words">
            {`Remove the remote ${oneLine(name)}?`}
          </h2>
          <div id={linesId} className="flex select-text flex-col gap-2 break-words">
            {look === null ?
              <p className="text-fg-muted">Looking at the remote…</p>
            : <>
                {lines.map((l) => (
                  <p key={l}>{l}</p>
                ))}
                {!look.undoable && <p className="text-danger">{FINAL}</p>}
              </>
            }
          </div>
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
          <div className="flex justify-end gap-2">
            <button ref={cancel} type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={onClose}>
              Cancel
            </button>
            <button
              type="button"
              disabled={look === null || busy !== null || sending}
              className="rounded border border-danger px-3 py-1 font-medium text-danger hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
              onClick={remove}
            >
              Remove remote
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}
