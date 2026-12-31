/**
 * Push with the offer to force it: the toolbar's Push, each branch's `Push NAME`, the
 * palette's, the `Push NAME` dialog and the drop menu's push run this. A branch whose upstream
 * is the remote branch of its own name is pushed there at once; any other (no upstream, a
 * local branch as upstream, or a remote branch with another name) is asked where
 * (`PushDialog`), as Git's `push.default = simple` would refuse to guess. A push the remote
 * rejects because its branch has commits this one does not (`PushRejected`) is told in a
 * notice whose "Force push…" button asks to push again with a lease; while the refused
 * repository's tab is the one shown, that question also opens at once, by itself. It is two
 * confirmations, one after the other: the first names `--force-with-lease` and the lease, the
 * second says it is the last question and that the app cannot undo a push. Only a yes to both
 * sends the forced push (see `Toolbar.tsx`).
 */
import { commands, type CoreError, type PushTo, type Refs_Serialize, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onRepoChanged, onRepoGone } from "../../ipc/events";
import { confirm } from "../confirm/confirm";
import { notifyBusy } from "../layout/gatedWrite";
import { writeInFlight } from "../layout/writeGate";
import { hasNoticeWith, notifyError, withdrawNotice, type NoticeAction } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { addNotification, notifications, runAction, shownRepo } from "../notify/store";
import { headName, headOid, short, type Workbench } from "../refs/actions";
import { pushRepo } from "./ops";
import { homeRemote, tracked } from "./upstream";

/** Said when a force offer no longer holds: the push would now go elsewhere, or what it replaces moved. */
export const REMOTE_MOVED = "The remote branch moved. Push again to see what a forced push does now.";

/** Says `REMOTE_MOVED`, under repository `repoId`. */
function movedNotice(repoId: RepoId): void {
  addNotification({ kind: "info", message: REMOTE_MOVED, detail: null, repoId });
}

/** Why a watch of the references ended: they no longer satisfy what it watched. */
const MOVED = "moved";

/**
 * What the core decides where a push of `branch` (null: the head branch) to `to` (null: its
 * upstream) goes from, as a references read carries it: HEAD (for the head branch) or the
 * branch's name, the branch's upstream as push follows it (`tracked`), and, only for a push
 * to no named place by a branch with no upstream on a remote, the active remote
 * (`homeRemote`). While it is the same, so is the push's destination; nothing here decides
 * that destination.
 */
function destinationInputs(refs: Refs_Serialize | null | undefined, branch: string | null, to: PushTo | null): string | null {
  if (!refs) return null;
  const up = tracked(refs, branch)?.upstream ?? null;
  return JSON.stringify([branch ?? refs.head, up, to === null ? homeRemote(refs, up) : null]);
}

/**
 * What Push of `branch` (null: the current branch) does, from the references held: with an
 * upstream on a remote under the branch's own name, it pushes there at once (`Upstream`), the
 * rule of Git's `push.default = simple`. Otherwise it asks where (`Ask`), every time: with no
 * upstream (`keeps` false, `elsewhere` null); with a local branch as upstream, which the push
 * keeps (`keeps` true); or with an upstream on a remote under another name (`elsewhere`, its
 * remote and branch), which the push replaces by the branch chosen. Before the references are
 * read, or with HEAD detached, the core decides and refuses in words (`Core`).
 */
export type PushPlan =
  | { kind: "Upstream"; local: string; remote: string; branch: string }
  | { kind: "Ask"; local: string; keeps: boolean; elsewhere: { remote: string; branch: string } | null }
  | { kind: "Core" };

/** The `PushPlan` of `branch` (null: the current branch) from references `refs`; asks the core nothing. */
export function pushPlan(refs: Refs_Serialize | null | undefined, branch: string | null = null): PushPlan {
  const t = tracked(refs, branch);
  if (t === null) return { kind: "Core" };
  const up = t.upstream;
  if (up?.kind === "Remote" && up.branch === t.name) return { kind: "Upstream", local: t.name, remote: up.remote, branch: up.branch };
  if (up?.kind === "Remote") return { kind: "Ask", local: t.name, keeps: false, elsewhere: { remote: up.remote, branch: up.branch } };
  return { kind: "Ask", local: t.name, keeps: up?.kind === "Local", elsewhere: null };
}

/**
 * Whether Push of `branch` (null: the current branch) opens the `Push NAME` dialog: it asks
 * where (`Ask`) and the branch has commits (one with none is refused by the core at once).
 */
export function asksWhere(refs: Refs_Serialize | null | undefined, branch: string | null = null): boolean {
  return pushPlan(refs, branch).kind === "Ask" && tracked(refs, branch)?.info != null;
}

/**
 * Push of `branch` (null: the current branch), run under `name`: at once to its upstream on
 * a remote under its own name, else through the `Push NAME` dialog, which asks where. A branch with no commits
 * yet has nothing to push: no dialog is asked first, the core refuses at once in its words.
 */
export function pushOrAsk(bench: Workbench, name: string, branch: string | null = null): Promise<void> {
  const refs = bench.refs();
  const plan = pushPlan(refs, branch);
  if (plan.kind === "Ask" && asksWhere(refs, branch)) {
    bench.openDialog({ kind: "Push", branch, local: plan.local, label: name });
    return Promise.resolve();
  }
  return pushWithForceOffer(bench, name, branch, null);
}

/**
 * Pushes `branch` (null: the current branch), running under `name` (the repository's name,
 * or for a named branch the branch's), to `to` (null: its upstream); when the remote rejects
 * it as behind, says so in a notice that offers force with a lease on the remote-tracking
 * commit the person is then shown. While the repository's tab is the one shown, the offer is
 * also taken at once, as a press of its button (`runAction`): the question opens by itself;
 * while another write of it runs, nothing opens and nothing is said, the notice keeps its
 * button. The notice is withdrawn once the push would go elsewhere than where it was refused
 * (the branch or its upstream changed).
 */
export function pushWithForceOffer(bench: Workbench, name: string, branch: string | null, to: PushTo | null): Promise<void> {
  const repoId = bench.repoId;
  // Named now: the workspace may be gone by the time the remote answers.
  const pushed = branch ?? headName(bench.refs()?.head);
  const refused = destinationInputs(bench.refs(), branch, to);
  return pushRepo(repoId, name, branch, to, null, (e) => {
    if (e.kind !== "PushRejected") return false;
    const offer: NoticeAction = { label: "Force push…", repoId, run: (dismiss) => offerForce(repoId, name, branch, to, e, refused, dismiss) };
    const what = branch === null ? `Pushing ${oneLine(pushed)} in ${oneLine(name)}` : `Pushing ${oneLine(pushed)}`;
    notifyError({ ...e, message: `${what} was refused. ${e.message}` }, offer);
    if (refused !== null) {
      // Watched while its card shows: once dismissed (kept in the inbox), no references read
      // is made for it; a press from the inbox checks where the push would go then.
      const shows = () => notifications().some((n) => n.action === offer && n.card);
      const watch = watchRefs(repoId, (now) => hasNoticeWith(offer) && destinationInputs(now, branch, to) === refused, shows);
      watch.signal.addEventListener("abort", () => {
        watch.stop();
        withdrawNotice(offer);
      });
    }
    // Asked at once only about the tab shown, and never just to say another write runs.
    if (shownRepo() === repoId && writeInFlight(repoId) === null) {
      const card = notifications().find((n) => n.action === offer || n.also === offer);
      if (card) runAction(card.id, card.action === offer ? "action" : "also");
    }
    return true;
  }).then(() => undefined);
}

/**
 * Aborted when a references read of `repoId` no longer satisfies `still`, or it goes. With
 * `wanted`, asked at each references change before any read: once false, the watch stops
 * without aborting.
 */
function watchRefs(repoId: RepoId, still: (r: Refs_Serialize) => boolean, wanted?: () => boolean): { signal: AbortSignal; stop: () => void } {
  const ctrl = new AbortController();
  let asked = 0;
  const stop = () => stops.forEach((s) => s());
  const stops = [
    onRepoChanged(repoId, (scopes) => {
      if (!scopes.includes("Refs")) return;
      if (wanted && !wanted()) {
        // A read on its way is not taken either.
        asked++;
        stop();
        return;
      }
      const n = ++asked;
      commands.refsList(repoId).then(
        (now) => n === asked && !still(now) && ctrl.abort(MOVED),
        (e) => {
          ctrl.abort();
          notifyError(toCoreError(e));
        },
      );
    }),
    onRepoGone(repoId, () => ctrl.abort()),
  ];
  return { signal: ctrl.signal, stop };
}

/**
 * `Force push…` on a rejected push's notice (pressed, or taken at once for the tab shown):
 * reads the references and the core's push target afresh, then asks through a confirmation
 * naming `--force-with-lease`, the branches and the lease commit, and after a yes through a
 * second, last one (`Replace REMOTE/BRANCH for good?`); both are withdrawn the moment what
 * they name moves (one watch, `watchRefs`). The forced push is sent only on a yes to both,
 * leased on the remote-tracking commit shown, from the source and commit the core planned; a
 * no, an Escape or a withdrawal at either sends nothing and leaves the card its offer. An offer that no longer holds (`refusedAt`
 * differs) goes with `REMOTE_MOVED`; with no remote-tracking copy to lease on, the person
 * is told to fetch first. While another write of the repository runs, nothing is asked and
 * the card keeps its offer (`notifyBusy`); the confirmation waits while one runs, and the
 * card goes only when the forced push is sent.
 */
function offerForce(
  repoId: RepoId,
  name: string,
  pushed: string | null,
  to: PushTo | null,
  refused: CoreError,
  refusedAt: string | null,
  dismiss: () => void,
): void {
  // While another write runs nothing is asked, and the card keeps its offer.
  if (writeInFlight(repoId) !== null) return notifyBusy(repoId);
  // A references change while the two reads run may not be in them, and the watch below
  // starts only once they answer: then they are made again.
  let moved = false;
  const early = onRepoChanged(repoId, (scopes) => {
    if (scopes.includes("Refs")) moved = true;
  });
  Promise.all([commands.refsList(repoId), commands.pushTarget(repoId, pushed, to)]).then(
    ([refs, target]) => {
      early();
      if (moved) {
        offerForce(repoId, name, pushed, to, refused, refusedAt, dismiss);
        return;
      }
      // The push would go elsewhere than where it was refused: the offer no longer holds.
      const inputs = destinationInputs(refs, pushed, to);
      if (refusedAt !== null && inputs !== refusedAt) {
        dismiss();
        movedNotice(repoId);
        return;
      }
      const lease = target.tracking_oid ?? null;
      if (lease === null) {
        notifyError({ ...refused, message: `${refused.message} There is no copy of ${oneLine(target.tracking)} to lease on: fetch first.` });
        return;
      }
      // What is pushed, as the core decides it: the push target's source and its commit.
      const local = target.source_oid;
      const branch = oneLine(target.source);
      const remoteBranch = oneLine(`${target.remote}/${target.branch}`);
      // The source's commit now: for the current branch, only while HEAD is still on it;
      // for a named branch, only while it is the branch the core planned.
      const tip = (now: Refs_Serialize) =>
        pushed === null
          ? headName(now.head) === target.source && "Branch" in now.head
            ? headOid(now)
            : null
          : target.source === pushed
            ? (now.locals.find((b) => b.name === pushed)?.oid ?? null)
            : null;
      // Withdrawn when the subject moves: HEAD is no longer on the source (for the current
      // branch), the source moved, or the remote-tracking branch moved; and when where the
      // push goes may have changed: the branch's upstream (remote or branch), and the active
      // remote only where it decides (no upstream on a remote, no place named).
      const still = (now: Refs_Serialize) =>
        tip(now) === local &&
        (now.remotes.find((r) => r.name === target.tracking)?.oid ?? null) === lease &&
        destinationInputs(now, pushed, to) === inputs;
      // The two reads disagree (HEAD or the branch moved between them): nothing is asked,
      // and the offer, which no longer holds, goes with words.
      if (!still(refs)) {
        dismiss();
        movedNotice(repoId);
        return;
      }
      const watch = watchRefs(repoId, still);
      const first = confirm({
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
        repoId,
      });
      // The last question, under the same watch: asked only after a yes to the first.
      const last = () =>
        confirm({
          title: `Replace ${remoteBranch} for good?`,
          body:
            `This is the last question. Once the push is sent, the commits on ${remoteBranch} that ${branch} does not ` +
            `contain are removed from the remote, for everyone.

` +
            `The app cannot undo a push. Those commits remain only in copies that already have them.`,
          action: "Yes, force push",
          danger: true,
          signal: watch.signal,
          repoId,
        });
      return first.then((yes) => (yes && !watch.signal.aborted ? last() : false)).then((yes) => {
        watch.stop();
        // Withdrawn because what it named moved: the offer goes with words. Withdrawn because
        // the repository went, or a read failed (told already): nothing more.
        if (watch.signal.aborted && watch.signal.reason === MOVED) {
          dismiss();
          movedNotice(repoId);
          return;
        }
        if (!yes || watch.signal.aborted) return;
        // The offer stays on its card unless the forced push is sent now.
        if (writeInFlight(repoId) !== null) return notifyBusy(repoId);
        dismiss();
        return pushRepo(repoId, name, pushed, to, { lease, remote: target.remote, branch: target.branch, source: target.source, source_oid: target.source_oid }).then(
          () => undefined,
        );
      });
    },
    (e) => {
      early();
      notifyError(toCoreError(e));
    },
  );
}
