/**
 * `Delete REMOTE/NAME…`: deleting a branch on the server, always asked first. It says
 * `Delete NAME on REMOTE? This removes the branch on the server for everyone. GitPerseus
 * cannot undo it.`, and when local branches track it, names them and says they are kept.
 * The button says exactly what it does: `Delete REMOTE/NAME`. Mounted while open only.
 *
 * What is confirmed is the commit the person was shown (`oid`, the remote-tracking branch's
 * commit when asked): the core deletes only while the branch is there on the server (a
 * lease), and refuses, deleting nothing, when it moved. The workspace withdraws the dialog
 * when a references read shows the branch gone or moved. Cancel has the focus when it
 * opens; the danger button is never the default (no Enter presses it). The dialog closes as
 * the deletion starts, which runs as an operation (progress and Cancel in the running indicator); a failure is
 * the usual notice. Names are shown as text only.
 */
import { useId, useRef } from "react";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { oneLine } from "../oplog/text";
import type { Workbench } from "../refs/actions";
import { deleteRemoteBranchRepo } from "./ops";
import { shownName } from "./shownName";
import { upstreamOfBranch } from "./upstream";

/** `Your local branch x tracks it. It is kept.`; null with none. */
export function keptLine(names: string[]): string | null {
  if (names.length === 0) return null;
  const list = names.map(oneLine).join(", ");
  return names.length === 1 ? `Your local branch ${list} tracks it. It is kept.` : `Your local branches ${list} track it. They are kept.`;
}

/** What the delete dialog is opened with, from a remote branch's menu. */
type Props = {
  /** The repository's workbench: its references (the branches tracking it) and write gate. */
  bench: Workbench;
  /** The remote, as the core lists it. */
  remote: string;
  /** The branch's name on the remote. */
  name: string;
  /** Its commit as shown when asked: what the deletion leases on. */
  oid: string;
  /** Closes the dialog: Cancel, Escape, or as the deletion starts. */
  onClose: () => void;
};

/** The dialog deleting `name` on `remote`, leased on `oid`. */
export function DeleteRemoteBranchDialog({ bench, remote, name, oid, onClose }: Props) {
  const cancel = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const linesId = useId();
  const busy = busyText(useWriteInFlight(bench.repoId));
  const refs = bench.refs();
  const tracking = (refs?.locals ?? [])
    .filter((b) => {
      const up = upstreamOfBranch(refs!, b);
      return up?.kind === "Remote" && up.remote === remote && up.branch === name;
    })
    .map((b) => b.name);
  const kept = keptLine(tracking);
  const full = `${remote}/${name}`;

  function remove() {
    onClose();
    const label = shownName(remote) ? `Deleting ${full}` : "Deleting a remote branch";
    void deleteRemoteBranchRepo(bench.repoId, label, remote, name, oid);
  }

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
            {`Delete ${oneLine(name)} on ${oneLine(remote)}?`}
          </h2>
          <div id={linesId} className="flex select-text flex-col gap-2 break-words">
            <p className="text-danger">This removes the branch on the server for everyone. GitPerseus cannot undo it.</p>
            {kept && <p>{kept}</p>}
          </div>
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
          <div className="flex justify-end gap-2">
            <button ref={cancel} type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={onClose}>
              Cancel
            </button>
            <button
              type="button"
              disabled={busy !== null}
              className="rounded border border-danger px-3 py-1 font-medium text-danger hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
              onClick={remove}
            >
              {`Delete ${oneLine(full)}`}
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}
