/**
 * Push with the offer to force it: the toolbar's Push and the palette's run this. A push
 * the remote rejects because its branch has commits this one does not (`PushRejected`)
 * is told in a notice whose "Force push…" button asks, through a confirmation naming
 * `--force-with-lease`, to push again with a lease (see `Toolbar.tsx`).
 */
import { commands, type CoreError, type Refs_Serialize, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onRepoChanged, onRepoGone } from "../../ipc/events";
import { confirm } from "../confirm/confirm";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { headName, headOid, short, type Workbench } from "../refs/actions";
import { pushRepo } from "./ops";

/**
 * Pushes; when the remote rejects it as behind, says so in a notice that offers force
 * with a lease on the remote-tracking commit the person is then shown.
 */
export function pushWithForceOffer(bench: Workbench, name: string): Promise<void> {
  const repoId = bench.repoId;
  // Named now: the workspace may be gone by the time the remote answers.
  const branch = headName(bench.refs()?.head);
  return pushRepo(repoId, name, null, (e) => {
    if (e.kind !== "PushRejected") return false;
    notifyError(
      { ...e, message: `Pushing ${branch} in ${name} was refused. ${e.message}` },
      { label: "Force push…", repoId, run: (dismiss) => offerForce(repoId, name, e, dismiss) },
    );
    return true;
  }).then(() => undefined);
}

/** Aborted when a references read of `repoId` no longer satisfies `still`, or it goes. */
function watchRefs(repoId: RepoId, still: (r: Refs_Serialize) => boolean): { signal: AbortSignal; stop: () => void } {
  const ctrl = new AbortController();
  let asked = 0;
  const stops = [
    onRepoChanged(repoId, (scopes) => {
      if (!scopes.includes("Refs")) return;
      const n = ++asked;
      commands.refsList(repoId).then(
        (now) => n === asked && !still(now) && ctrl.abort(),
        (e) => {
          ctrl.abort();
          notifyError(toCoreError(e));
        },
      );
    }),
    onRepoGone(repoId, () => ctrl.abort()),
  ];
  return { signal: ctrl.signal, stop: () => stops.forEach((s) => s()) };
}

function offerForce(repoId: RepoId, name: string, refused: CoreError, dismiss: () => void): void {
  Promise.all([commands.refsList(repoId), commands.pushTarget(repoId)]).then(
    ([refs, target]) => {
      const lease = target.tracking_oid ?? null;
      if (lease === null) {
        notifyError({ ...refused, message: `${refused.message} There is no copy of ${target.tracking} to lease on: fetch first.` });
        return;
      }
      const head = JSON.stringify(refs.head);
      const local = headOid(refs);
      const branch = oneLine(headName(refs.head));
      const remoteBranch = oneLine(`${target.remote}/${target.branch}`);
      // Withdrawn when the subject moves: HEAD, the branch, or the remote-tracking branch.
      const watch = watchRefs(
        repoId,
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
          `The lease: the push goes ahead only if ${remoteBranch} is still at ${short(lease)}, where ${oneLine(target.tracking)} ` +
          `shows it now. If anyone has pushed since, the push is refused and nothing is overwritten. It does not protect ` +
          `the commits at ${short(lease)} that ${branch} does not contain: look at ${oneLine(target.tracking)} in the graph first.`,
        action: "Force push",
        danger: true,
        signal: watch.signal,
      }).then((yes) => {
        watch.stop();
        if (!yes || watch.signal.aborted) return;
        dismiss();
        return pushRepo(repoId, name, lease).then(() => undefined);
      });
    },
    (e) => notifyError(toCoreError(e)),
  );
}
