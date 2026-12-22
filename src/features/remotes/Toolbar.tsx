/**
 * The repository toolbar: Fetch, Pull and Push, then Branch (a new branch at HEAD) and
 * Stash (save every change, untracked files included, with an optional message). Its
 * dialogs are mounted only while open. Every button waits while another write of the
 * repository runs, a fetch, pull or push included (see `ops.ts`); that run's progress
 * and Cancel are in the progress display.
 *
 * A push the remote rejects because its branch has commits this one does not
 * (`PushRejected`) is always told in a notice naming the repository and the branch,
 * whichever tab is shown and whether or not this toolbar is still mounted. Force is
 * offered only as a button on that notice ("Force push…"), which the person presses;
 * nothing opens by itself. Pressed, it reads the references and the push target afresh
 * and asks through a confirmation that names `--force-with-lease` and leases on the
 * remote-tracking commit shown in it. The confirmation is withdrawn when the repository
 * goes away, or HEAD, the branch or the remote-tracking branch moves while it is open (a
 * references read of its own, not the workspace's). A forced push that fails is never
 * offered again as is.
 */
import { commands, type Refs_Serialize } from "../../ipc/bindings";
import { toolbarActions } from "../actions/repoActions";
import type { Action } from "../actions/types";
import { write, type Workbench } from "../refs/actions";
import { NameDialog } from "../refs/BranchDialog";
import { useBusyTitle } from "../refs/RefMenu";

export { pushWithForceOffer } from "./push";

type Props = {
  bench: Workbench;
  refs: Refs_Serialize | null;
  /** The repository's name, as its tab shows it. */
  name: string;
};

export function Toolbar({ bench, refs, name }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const [fetch, pull, push, branch, stash] = toolbarActions(bench, refs, name, busy);
  const button =
    "rounded px-2 py-0.5 text-xs text-fg-muted hover:bg-surface hover:text-fg disabled:opacity-50 disabled:hover:bg-transparent";
  const draw = (a: Action) => (
    <button className={button} disabled={a.disabled !== null} title={a.disabled ?? a.title} onClick={() => a.run()}>
      {a.short ?? a.label}
    </button>
  );
  return (
    <div role="toolbar" aria-label="Repository" className="flex h-8 shrink-0 items-center gap-1 border-b border-border px-2">
      {draw(fetch)}
      {draw(pull)}
      {draw(push)}
      <span aria-hidden="true" className="mx-1 h-4 w-px bg-border" />
      {draw(branch)}
      {draw(stash)}
    </div>
  );
}

type StashDialogProps = { bench: Workbench; onClose: () => void };

/** Asks for the stash's optional message, then stashes. */
export function StashDialog({ bench, onClose }: StashDialogProps) {
  const busy = useBusyTitle(bench.repoId);
  return (
    <NameDialog
      title="Stash all changes"
      label="Message (optional)"
      action="Stash"
      optional
      busy={busy}
      onClose={onClose}
      onSubmit={(message) =>
        write(bench, "Stashing changes", (opId) => commands.stashSave(bench.repoId, message === "" ? null : message, opId)).then((r) => r?.ok === true)
      }
    />
  );
}
