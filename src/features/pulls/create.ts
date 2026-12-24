/**
 * Sending a create (design Part 3) and what follows it, outside React: the dialog may be
 * gone (its tab switched or closed) before the core answers, and a pull request created
 * never ends in silence.
 *
 * With a push first, the push is the repository's one write (`runWrite`, labelled
 * `Pushing BRANCH`): its operation id is the one `prCreate` is given, so Cancel (the
 * dialog's, and the running band's) sends `op_cancel` for the push as any push's Cancel
 * does. The core does not say when the push inside `prCreate` ends and the requests to
 * GitHub begin; it does tell the references changed right after a push ends, done or not
 * (`after_push`). So the push phase, and the gate, end at the first references change of
 * the repository after the create was sent, or when the create settles, whichever is
 * first: no other write waits on GitHub. Without a push nothing holds the gate (the core's
 * fresh look takes the repository's turn by itself) and the phase is the requests' at once.
 *
 * After a pull request exists (`Created`, `OpenUnread`): a notification with `Open on
 * GitHub`; the chip is set at once with what is known (the number, `draft`, the target),
 * only while the store still holds the key the dialog was opened for, and asked again.
 * After a refusal as already open (or any other refusal GitHub gave, as Part 4 says) the
 * chip is asked again. Nothing typed (title, description) and no label's name reaches a
 * notification.
 */
import { commands, type PrInput, type PrOutcome, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onRepoChanged } from "../../ipc/events";
import { notifyBusy } from "../layout/gatedWrite";
import { runWrite } from "../layout/writeGate";
import { notifyError, notifyInfo, type NoticeAction } from "../oplog/Notice";
import { addNotification } from "../notify/store";
import { newOpId } from "../remotes/ops";
import { learnAccount } from "./entry";
import {
  alreadyOpen,
  created,
  createdButAll,
  createdButAssigneesAndLabels,
  createdButReviewers,
  OPEN_ON_GITHUB,
  openButUnreadable,
  REFUSED,
  SIGN_IN_AGAIN,
} from "./pullText";
import { heldPulls, refreshPulls, setPulls } from "./store";

export type Phase = "pushing" | "creating";

/** How a create ended for the dialog: it closes on `done`, stays otherwise. */
export type CreateEnd = { kind: "done" } | { kind: "cancelled" } | { kind: "refused"; message: string } | { kind: "busy" };

/** What the notification says for `outcome`. */
function sentence(outcome: PrOutcome): { n: number; message: string } {
  if ("OpenUnread" in outcome && outcome.OpenUnread !== undefined) {
    const n = outcome.OpenUnread.number;
    return { n, message: openButUnreadable(n) };
  }
  const { number: n, follow_up } = outcome.Created!;
  const message =
    follow_up === "Done" ? created(n)
    : follow_up === "AssigneesLabels" ? createdButAssigneesAndLabels(n)
    : follow_up === "Reviewers" ? createdButReviewers(n)
    : createdButAll(n);
  return { n, message };
}

function after(repoId: RepoId, input: PrInput, key: string | null, outcome: PrOutcome) {
  const { n, message } = sentence(outcome);
  const action: NoticeAction = {
    label: OPEN_ON_GITHUB,
    repoId,
    run: () => {
      commands.prOpen(repoId, n).then(
        () => {},
        (e) => notifyError(toCoreError(e)),
      );
    },
  };
  if ("Created" in outcome && outcome.Created?.follow_up === "Done") notifyInfo(message, action);
  // A pull request to finish on GitHub, or to check there: its notice stays.
  else addNotification({ kind: "info", message, detail: null, action, leaves: false });
  const held = heldPulls(repoId);
  if ("Created" in outcome && outcome.Created !== undefined && key !== null && held.key === key) {
    setPulls(repoId, [...held.pulls.filter((p) => p.number !== n), { number: n, draft: input.draft, base: input.target }]);
  }
  refreshPulls(repoId);
}

/**
 * Sends `input` for repository `repoId`, telling `onPhase` what the button reads; `key`
 * is the pull requests store's key when the dialog opened (`pullsKey`).
 */
export function createPull(repoId: RepoId, input: PrInput, key: string | null, onPhase: (p: Phase) => void): Promise<CreateEnd> {
  const settle = (call: Promise<PrOutcome>): Promise<CreateEnd> =>
    call.then(
      (outcome) => {
        after(repoId, input, key, outcome);
        return { kind: "done" } as const;
      },
      (e) => {
        const err = toCoreError(e);
        if (err.kind === "Cancelled") return { kind: "cancelled" } as const;
        if (err.message === alreadyOpen(input.branch, input.target) || err.message === REFUSED) refreshPulls(repoId);
        if (err.message === SIGN_IN_AGAIN) learnAccount("SignIn");
        return { kind: "refused", message: err.message } as const;
      },
    );

  if (!input.push) {
    onPhase("creating");
    return settle(commands.prCreate(repoId, input, newOpId()));
  }

  onPhase("pushing");
  let call: Promise<PrOutcome> | null = null;
  const gate = runWrite(repoId, `Pushing ${input.branch}`, (opId) => {
    let ended = false;
    let endPush = () => {};
    const pushEnded = new Promise<void>((r) => (endPush = r));
    const end = () => {
      if (ended) return;
      ended = true;
      stop();
      endPush();
      onPhase("creating");
    };
    const stop = onRepoChanged(repoId, (scopes) => {
      if (scopes.includes("Refs")) end();
    });
    call = commands.prCreate(repoId, input, opId);
    call.then(end, end);
    return pushEnded;
  });
  return gate.then((r) => {
    if (r === null || call === null) {
      notifyBusy(repoId);
      return { kind: "busy" } as const;
    }
    return settle(call);
  });
}
