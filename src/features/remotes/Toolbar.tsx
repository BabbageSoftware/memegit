/**
 * The repository toolbar. This task gives it Branch (a new branch at HEAD) and Stash
 * (save every change, untracked files included, with an optional message); the remote
 * actions join it later. Its dialogs are mounted only while open. Both buttons wait
 * while another write of the repository runs.
 */
import { commands, type Refs_Serialize } from "../../ipc/bindings";
import { headName, headOid, short, write, type Workbench } from "../refs/actions";
import { NameDialog } from "../refs/BranchDialog";
import { useBusyTitle } from "../refs/RefMenu";

type Props = {
  bench: Workbench;
  refs: Refs_Serialize | null;
};

export function Toolbar({ bench, refs }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const at = headOid(refs);
  const button =
    "rounded px-2 py-0.5 text-xs text-fg-muted hover:bg-surface hover:text-fg disabled:opacity-50 disabled:hover:bg-transparent";
  return (
    <div role="toolbar" aria-label="Repository" className="flex h-8 shrink-0 items-center gap-1 border-b border-border px-2">
      <button
        className={button}
        disabled={busy !== null || !at}
        title={busy ?? (at ? `Create a branch at ${headName(refs?.head)}` : "There is no commit to branch from yet")}
        onClick={() => at && bench.openDialog({ kind: "CreateBranch", start: at, startLabel: `${headName(refs?.head)} (${short(at)})` })}
      >
        Branch
      </button>
      <button
        className={button}
        disabled={busy !== null}
        title={busy ?? "Save every change, untracked files included, and leave a clean working tree"}
        onClick={() => bench.openDialog({ kind: "Stash" })}
      >
        Stash
      </button>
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
        write(bench, "Stashing changes", () => commands.stashSave(bench.repoId, message === "" ? null : message)).then((r) => r?.ok === true)
      }
    />
  );
}
