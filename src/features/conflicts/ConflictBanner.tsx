/**
 * The banner shown while a merge, rebase, cherry-pick or revert is stopped, from the
 * status the core reports (`in_progress`), whatever stopped it: conflicts, an empty
 * commit, a failing hook, or a sequence interrupted earlier (a leftover `sequencer`).
 * It names the operation and what is left, says which side is which, and offers what
 * applies: Continue (once nothing is conflicted), Skip (rebase, cherry-pick, revert) and
 * Abort. Conflicts left with nothing in progress come from applying a stash: then it
 * says to resolve each file, and offers nothing Git would refuse.
 *
 * Skip and Abort throw work away, so each is confirmed; the confirmation is withdrawn
 * when the operation ends or changes meanwhile, or the banner goes. After an abort the
 * references are read again and the banner says where HEAD is now, since Git's abort
 * does not always return to where the person expects.
 *
 * While an operation is stopped with conflicts, automatic resolution's part is a line under
 * it (`autoResolve.tsx`, loaded then): how many files were resolved automatically,
 * `Accept all`, or `Resolve automatically`.
 *
 * While nothing is stopped, only its live region is rendered: empty, or holding the line on
 * where HEAD is after an abort.
 */
import { Suspense, useEffect, type ReactNode } from "react";
import type { OpKind, RepoId, Status } from "../../ipc/bindings";
import { finishActions } from "../actions/repoActions";
import { busyText } from "../actions/types";
import { useStatus } from "../changes/statusStore";
import { useWriteInFlight } from "../layout/writeGate";
import { LazyAutoBanner } from "./autoState";
import { attachFinish, conflictedFiles, followOp, setAfterAbort, SKIPPABLE, useAfterAbort } from "./finish";
import { conflictLabels, OP_NAME } from "./labels";

/** `repoId`: the repository whose status the banner follows. */
type Props = { repoId: RepoId };

/**
 * The banner of `repoId`, from its status (`useStatus`): the stop's sentence, the sides'
 * names, Continue, Skip and Abort (`finishActions`, disabled while a write runs, saying
 * which), automatic resolution's line, or, once nothing is stopped, the after-abort line
 * with `Dismiss`. That line holds the branch name as `refs_list` gave it, not cleaned.
 */
export function ConflictBanner({ repoId }: Props) {
  const status = useStatus(repoId);
  const running = useWriteInFlight(repoId);
  const afterAbort = useAfterAbort(repoId);

  // Confirmations and the line after an abort belong to this banner while it is shown.
  useEffect(() => attachFinish(repoId), [repoId]);

  // A confirmation about an operation that has ended or changed is withdrawn.
  useEffect(() => {
    followOp(repoId, status);
  }, [status]);

  const op = status?.in_progress ?? null;
  const conflicted = status?.conflicted.length ?? 0;

  // One polite live region, there while nothing is shown too, so a stop (or the word on
  // where HEAD is after an abort) is announced when it appears.
  const live = (content: ReactNode) => (
    <div aria-live="polite" className="shrink-0">
      {content}
    </div>
  );

  if (!status || (!op && conflicted === 0)) {
    if (!afterAbort) return live(null);
    return live(
      <div className="flex shrink-0 items-center gap-2 border-b border-line bg-surface px-3 py-1 text-sm">
        <span className="min-w-0 flex-1">{afterAbort}</span>
        <button aria-label="Dismiss" className="rounded px-1.5 hover:bg-bg" onClick={() => setAfterAbort(repoId, null)}>
          ×
        </button>
      </div>,
    );
  }

  const labels = conflictLabels(op);
  const actions = finishActions(repoId, status, busyText(running));
  const [cont, skip, abort] = ["op.continue", "op.skip", "op.abort"].map((id) => actions.find((a) => a.id === id));
  const button =
    "rounded border px-2.5 py-0.5 text-xs font-medium disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent";

  return live(
    <>
      <section
        aria-label="Operation in progress"
        data-conflict-banner=""
        className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-line bg-surface px-3 py-1.5 text-sm"
      >
        <span aria-hidden="true" className="text-warn">
          ⏸
        </span>
        <p className="min-w-0 flex-1">
          <span className="font-semibold">{op ? `The ${OP_NAME[op]} stopped.` : "Applying a stash left conflicts."}</span>{" "}
          {describe(status, op)}{" "}
          {op === "Rebase" && status.rebase_step && `Rebasing: commit ${status.rebase_step.number} of ${status.rebase_step.total}. `}
          {conflicted > 0 && (
            <span className="text-fg-muted">
              Sides: “{labels.ours}” and “{labels.theirs}”.
            </span>
          )}
        </p>
        {cont && abort && (
          <div className="flex shrink-0 gap-1.5">
            <button
              data-stop-next=""
              className={`${button} border-accent text-accent hover:bg-bg`}
              disabled={cont.disabled !== null}
              title={cont.disabled ?? cont.title}
              onClick={() => cont.run()}
            >
              {cont.short}
            </button>
            {skip && (
              <button
                className={`${button} border-border hover:bg-bg`}
                disabled={skip.disabled !== null}
                title={skip.disabled ?? skip.title}
                onClick={() => skip.run()}
              >
                {skip.short}
              </button>
            )}
            <button
              className={`${button} border-danger text-danger hover:bg-bg`}
              disabled={abort.disabled !== null}
              title={abort.disabled ?? abort.title}
              onClick={() => abort.run()}
            >
              {abort.short}
            </button>
          </div>
        )}
      </section>
      {op && conflicted > 0 && (
        <Suspense fallback={null}>
          <LazyAutoBanner repoId={repoId} status={status} op={op} />
        </Suspense>
      )}
    </>,
  );
}

/** The sentence after the banner's first words: what is left and what to do, by what the status shows. */
function describe(status: Status, op: OpKind | null): string {
  const n = status.conflicted.length;
  if (!op) return `Resolve ${n === 1 ? "the conflicted file" : `each of the ${n} conflicted files`} in the working changes; the stash was kept.`;
  const name = OP_NAME[op];
  if (n > 0) return `${conflictedFiles(n)} left: resolve each one in the working changes, then continue.`;
  if (status.rebase_step?.message_refused)
    return "A hook or signing refused the message you typed for this commit, which Git made with its old message: Continue to try the message again, Skip to keep the commit with its old message, or Abort to end the rebase.";
  if (status.rebase_step?.head_moved)
    return `Nothing is conflicted. A commit was made at this stop. Skip leaves out the commit the rebase stopped at, not yours. Continue to go on, or Abort to end the ${name}.`;
  const skip = SKIPPABLE.has(op) ? ", Skip to leave out the commit it stopped at," : "";
  return `Nothing is conflicted. Git may have stopped because the commit became empty or a hook failed: Continue to commit what is staged${skip} or Abort to end the ${name}.`;
}
