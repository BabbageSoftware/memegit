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
import { hasNoticeWith, notifyError, withdrawNotice, type NoticeAction } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { headName, headOid, short, type Workbench } from "../refs/actions";
import { pushRepo } from "./ops";

/**
 * What the core decides where a push goes from, as a references read carries it: HEAD,
 * the active remote, and the head branch's configured upstream remote and branch. While
 * it is the same, so is the push's destination; nothing here decides that destination.
 */
function destinationInputs(refs: Refs_Serialize | null | undefined): string | null {
  if (!refs) return null;
  const head = refs.head;
  const branch = "Branch" in head && head.Branch !== undefined ? refs.locals.find((b) => b.name === head.Branch) : undefined;
  return JSON.stringify([head, refs.active_remote, branch?.upstream_remote ?? null, branch?.upstream_branch ?? null]);
}

/**
 * Pushes; when the remote rejects it as behind, says so in a notice that offers force
 * with a lease on the remote-tracking commit the person is then shown. The notice is
 * withdrawn once the push would go elsewhere than where it was refused (the active
 * remote, the branch or its upstream changed).
 */
export function pushWithForceOffer(bench: Workbench, name: string): Promise<void> {
  const repoId = bench.repoId;
  // Named now: the workspace may be gone by the time the remote answers.
  const branch = headName(bench.refs()?.head);
  const refused = destinationInputs(bench.refs());
  return pushRepo(repoId, name, null, (e) => {
    if (e.kind !== "PushRejected") return false;
    const offer: NoticeAction = { label: "Force push…", repoId, run: (dismiss) => offerForce(repoId, name, e, refused, dismiss) };
    notifyError({ ...e, message: `Pushing ${branch} in ${name} was refused. ${e.message}` }, offer);
    if (refused !== null) {
      const watch = watchRefs(repoId, (now) => hasNoticeWith(offer) && destinationInputs(now) === refused);
      watch.signal.addEventListener("abort", () => {
        watch.stop();
        withdrawNotice(offer);
      });
    }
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

function offerForce(repoId: RepoId, name: string, refused: CoreError, refusedAt: string | null, dismiss: () => void): void {
  Promise.all([commands.refsList(repoId), commands.pushTarget(repoId)]).then(
    ([refs, target]) => {
      // The push would go elsewhere than where it was refused: the offer no longer holds.
      const inputs = destinationInputs(refs);
      if (refusedAt !== null && inputs !== refusedAt) {
        dismiss();
        return;
      }
      const lease = target.tracking_oid ?? null;
      if (lease === null) {
        notifyError({ ...refused, message: `${refused.message} There is no copy of ${target.tracking} to lease on: fetch first.` });
        return;
      }
      // What is pushed, as the core decides it: the push target's source and its commit.
      const local = target.source_oid;
      const branch = oneLine(target.source);
      const remoteBranch = oneLine(`${target.remote}/${target.branch}`);
      // Withdrawn when the subject moves: HEAD is no longer on the source, the source
      // moved, or the remote-tracking branch moved; and when where the push goes may have
      // changed: the active remote, or the head branch's configured upstream (remote or
      // branch).
      const still = (now: Refs_Serialize) =>
        headName(now.head) === target.source &&
        "Branch" in now.head &&
        headOid(now) === local &&
        (now.remotes.find((r) => r.name === target.tracking)?.oid ?? null) === lease &&
        now.active_remote === target.remote &&
        destinationInputs(now) === inputs;
      // The two reads disagree (HEAD or the branch moved between them): nothing is asked;
      // the notice stays until a read shows where the push would go now.
      if (!still(refs)) return;
      const watch = watchRefs(repoId, still);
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
        return pushRepo(repoId, name, { lease, remote: target.remote, branch: target.branch, source: target.source, source_oid: target.source_oid }).then(
          () => undefined,
        );
      });
    },
    (e) => notifyError(toCoreError(e)),
  );
}
