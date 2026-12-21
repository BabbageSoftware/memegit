/**
 * The repository toolbar: Fetch, Pull and Push, then Branch (a new branch at HEAD) and
 * Stash (save every change, untracked files included, with an optional message). Its
 * dialogs are mounted only while open. Every button waits while another write of the
 * repository runs, a fetch, pull or push included (see `ops.ts`); that run's progress
 * and Cancel are in the progress display.
 *
 * Push offers force only after the remote rejected a push because its branch has
 * commits this one does not (`PushRejected`), and only through a confirmation that
 * names `--force-with-lease` and leases on the remote-tracking commit shown in it. The
 * confirmation is withdrawn when the repository goes away, HEAD or the branch moves, or
 * the remote-tracking branch moves while it is open. A forced push that fails is never
 * offered again as is.
 */
import { commands, type CoreError, type Refs_Serialize } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { confirm } from "../confirm/confirm";
import { notifyError } from "../oplog/Notice";
import { headName, headOid, short, write, type Workbench } from "../refs/actions";
import { NameDialog } from "../refs/BranchDialog";
import { useBusyTitle } from "../refs/RefMenu";
import { fetchRepo, pullRepo, pushRepo } from "./ops";

type Props = {
  bench: Workbench;
  refs: Refs_Serialize | null;
  /** The repository's name, as its tab shows it. */
  name: string;
};

/** The current branch and its upstream, as the toolbar describes Push. */
function pushTitle(refs: Refs_Serialize | null): string {
  const head = refs?.head;
  if (!head || !("Branch" in head) || head.Branch === undefined) return "Push the current branch";
  const branch = refs?.locals.find((b) => b.name === head.Branch);
  if (branch?.upstream) return `Push ${head.Branch} to ${branch.upstream}`;
  return `Push ${head.Branch} and make the remote branch its upstream`;
}

/**
 * Pushes; when the remote rejects it as behind, asks whether to force it with a lease
 * on the remote-tracking commit the person is shown.
 */
export function pushWithForceOffer(bench: Workbench, name: string): Promise<void> {
  let rejection: CoreError | null = null;
  return pushRepo(bench.repoId, name, null, (e) => {
    if (e.kind !== "PushRejected") return false;
    rejection = e;
    return true;
  }).then((r) => {
    const refused: CoreError | null = rejection;
    if (!r || r.ok || !refused) return;
    return offerForce(bench, name, refused);
  });
}

function offerForce(bench: Workbench, name: string, refused: CoreError): Promise<void> {
  const refs = bench.refs();
  const head = JSON.stringify(refs?.head ?? null);
  const local = headOid(refs);
  return commands.pushTarget(bench.repoId).then(
    (target) => {
      const lease = target.tracking_oid ?? null;
      if (lease === null) {
        notifyError({ ...refused, message: `${refused.message} There is no copy of ${target.tracking} to lease on: fetch first.` });
        return;
      }
      const branch = headName(refs?.head);
      const remoteBranch = `${target.remote}/${target.branch}`;
      // Withdrawn when the subject moves: HEAD, the branch, or the remote-tracking branch.
      const watch = bench.watch(
        (now) =>
          JSON.stringify(now.head) === head &&
          headOid(now) === local &&
          (now.remotes.find((r) => r.name === target.tracking)?.oid ?? null) === lease,
      );
      return confirm({
        title: `Force push ${branch} to ${remoteBranch}?`,
        body:
          `${refused.message}

` +
          `Force pushing runs git push --force-with-lease. It replaces ${remoteBranch} on the remote with your ` +
          `${branch}${local ? ` (${short(local)})` : ""}. Commits on ${remoteBranch} that ${branch} does not contain ` +
          `are removed from it, including commits other people pushed there.

` +
          `The lease: the push goes ahead only if ${remoteBranch} is still at ${short(lease)}, where ${target.tracking} ` +
          `shows it now. If anyone has pushed since, the push is refused and nothing is overwritten. It does not protect ` +
          `the commits at ${short(lease)} that ${branch} does not contain: look at ${target.tracking} in the graph first.`,
        action: "Force push",
        danger: true,
        signal: watch.signal,
      }).then((yes) => {
        watch.stop();
        if (yes && !watch.signal.aborted) return pushRepo(bench.repoId, name, lease).then(() => undefined);
      });
    },
    (e) => notifyError(toCoreError(e)),
  );
}

export function Toolbar({ bench, refs, name }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const at = headOid(refs);
  const button =
    "rounded px-2 py-0.5 text-xs text-fg-muted hover:bg-surface hover:text-fg disabled:opacity-50 disabled:hover:bg-transparent";
  return (
    <div role="toolbar" aria-label="Repository" className="flex h-8 shrink-0 items-center gap-1 border-b border-border px-2">
      <button
        className={button}
        disabled={busy !== null}
        title={busy ?? "Fetch every remote and remove remote branches that are gone from it"}
        onClick={() => fetchRepo(bench.repoId, name)}
      >
        Fetch
      </button>
      <button
        className={button}
        disabled={busy !== null}
        title={busy ?? "Pull the upstream branch into the current branch, as your Git settings say (merge or rebase)"}
        onClick={() => pullRepo(bench.repoId, name)}
      >
        Pull
      </button>
      <button className={button} disabled={busy !== null} title={busy ?? pushTitle(refs)} onClick={() => pushWithForceOffer(bench, name)}>
        Push
      </button>
      <span aria-hidden="true" className="mx-1 h-4 w-px bg-border" />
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
        write(bench, "Stashing changes", () => commands.stashSave(bench.repoId, message === "" ? null : message, null)).then((r) => r?.ok === true)
      }
    />
  );
}
