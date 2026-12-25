/**
 * `Finish release 1.4.0` (feature, hotfix): what is left of finishing the branch, as the
 * core's plan says, as a numbered list of steps, the tag's message beside its step; what is
 * already done in one line; what is said without refusing; why it cannot run now. Mounted
 * while open only.
 *
 * The plan is asked for when the dialog opens and again on every references read and every
 * change of the status while it is open, so the list and its refusal are never older than
 * either; what was typed in the message stays. A failed read is said, and only Cancel is left. `Finish …` closes the dialog and
 * runs the steps shown (`runFinish`): each is checked again by the core as it runs.
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands, type FinishPlan, type Refs_Serialize, type Status } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { useStatus } from "../changes/statusStore";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { oneLine, visibleText } from "../oplog/text";
import type { Workbench } from "../refs/actions";
import { finishBlocked, runFinish, stepLabel } from "./finish";
import { KIND_WORD, flowOf, kindOf } from "./flow";

/** The finish dialog's props. */
type Props = {
  /** The repository. */
  bench: Workbench;
  /** The flow branch to finish, as the references name it. */
  branch: string;
  /** The references as last read: each new read asks for the plan again. */
  refs: Refs_Serialize | null;
  /** Closes the dialog: on Cancel, Escape, or just before the finish runs. */
  onClose: () => void;
};

/** The plan's read: on its way, in, or failed with the core's message. */
type Read = { kind: "reading" } | { kind: "plan"; plan: FinishPlan } | { kind: "failed"; message: string };

/**
 * The finish dialog for `branch`. It reads the plan (`flow_finish_plan`) and runs no write
 * itself: `Finish …` hands the plan to `runFinish`. Its title, steps, notes and refusals
 * pass through `visibleText`, with the names in the steps and in `Already done` through
 * `oneLine`; the tag message field's accessible name holds the tag's name through `oneLine`.
 */
export function FlowFinishDialog({ bench, branch, refs, onClose }: Props) {
  const [read, setRead] = useState<Read>({ kind: "reading" });
  // What the person typed; null until then, the default showing.
  const [typed, setTyped] = useState<string | null>(null);
  const status = useStatus(bench.repoId);
  const busy = busyText(useWriteInFlight(bench.repoId));
  const titleId = useId();
  const messageNoteId = useId();
  const cancelButton = useRef<HTMLButtonElement>(null);
  const finishButton = useRef<HTMLButtonElement>(null);
  const messageField = useRef<HTMLTextAreaElement>(null);
  const asked = useRef(0);
  // Counts the changes of the status after the first one seen: each asks for the plan again.
  const [seen, setSeen] = useState<{ status: Status | null; changes: number }>({ status: null, changes: 0 });
  if (status !== null && status !== seen.status) setSeen({ status, changes: seen.status === null ? seen.changes : seen.changes + 1 });

  useEffect(() => {
    const ask = ++asked.current;
    commands.flowFinishPlan(bench.repoId, branch).then(
      (plan) => ask === asked.current && setRead({ kind: "plan", plan }),
      (e) => ask === asked.current && setRead({ kind: "failed", message: toCoreError(e).message }),
    );
    return () => {
      // An answer for a dialog that is gone, or a newer question, is not shown.
      if (asked.current === ask) asked.current++;
    };
  }, [bench.repoId, branch, refs, seen.changes]);

  // Once the first plan is in: focus goes to the message, else the button, if still on Cancel.
  const placed = useRef(false);
  useEffect(() => {
    if (read.kind !== "plan" || placed.current) return;
    placed.current = true;
    if (document.activeElement !== cancelButton.current) return;
    const next = messageField.current ?? finishButton.current;
    if (next && !(next instanceof HTMLButtonElement && next.disabled)) next.focus();
  }, [read]);

  const plan = read.kind === "plan" ? read.plan : null;
  const known = kindOf(flowOf(refs), branch);
  const what = plan ? { word: KIND_WORD[plan.kind], name: plan.name } : known ? { word: KIND_WORD[known.kind], name: known.name } : null;
  const title = what ? `Finish ${what.word} ${what.name}` : `Finish ${branch}`;
  const tagged = plan?.steps.some((s) => "Tag" in s && s.Tag) ?? false;
  const message = typed ?? (plan && plan.kind !== "Feature" ? `${plan.kind === "Release" ? "Release" : "Hotfix"} ${plan.name}` : "");
  const noMessage = tagged && message.trim() === "";
  const refusal = plan ? (plan.refusal ?? finishBlocked(refs, status)) : null;
  const blocked = plan === null || plan.steps.length === 0 || refusal !== null || noMessage || busy !== null;

  function submit(e: FormEvent) {
    e.preventDefault();
    if (blocked || plan === null) return;
    onClose();
    void runFinish(bench, plan, message);
  }

  const field = "min-w-0 flex-1 rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent";
  return (
    <Modal rank="dialog" initialFocus={() => messageField.current ?? (finishButton.current?.disabled ? null : finishButton.current) ?? cancelButton.current} onEscape={onClose}>
      {() => (
        <form
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          onSubmit={submit}
          className="flex max-h-full w-full max-w-lg flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold break-words">
            {visibleText(title)}
          </h2>
          {read.kind === "reading" && (
            <p role="status" className="text-xs text-fg-muted">
              Working out what is left…
            </p>
          )}
          {read.kind === "failed" && (
            <p role="alert" className="select-text text-xs break-words text-danger">
              {visibleText(read.message)}
            </p>
          )}
          {plan && (
            <>
              <ol className="flex list-decimal flex-col gap-1 pl-6">
                {plan.steps.map((step, i) => (
                  <li key={i}>
                    <div className="flex flex-wrap items-start gap-x-3 gap-y-1">
                      <span data-step="" className="break-words">
                        {visibleText(stepLabel(step))}
                      </span>
                      {"Tag" in step && step.Tag && (
                        <span className="flex min-w-48 flex-1 items-start gap-2">
                          <span aria-hidden="true" className="pt-1 text-xs text-fg-muted">
                            Message
                          </span>
                          <textarea
                            ref={messageField}
                            rows={2}
                            aria-label={`Message for tag ${oneLine(step.Tag.name)}`}
                            aria-invalid={noMessage || undefined}
                            aria-describedby={noMessage ? messageNoteId : undefined}
                            value={message}
                            spellCheck={false}
                            onChange={(e) => setTyped(e.target.value)}
                            className={field}
                          />
                        </span>
                      )}
                    </div>
                    {"Tag" in step && step.Tag && noMessage && (
                      <span id={messageNoteId} role="alert" className="select-text text-xs text-danger">
                        A tag needs a message.
                      </span>
                    )}
                  </li>
                ))}
              </ol>
              {plan.done.length > 0 && <p className="text-xs break-words text-fg-muted">{visibleText(`Already done: ${plan.done.map(oneLine).join("; ")}.`)}</p>}
              <p className="text-xs text-fg-muted">
                Each is a step of its own and can be undone on its own. Every merge here makes a merge commit. Nothing is pushed.
              </p>
              {plan.notes.map((n, i) => (
                <p key={i} className="text-xs break-words text-fg-muted">
                  {visibleText(n)}
                </p>
              ))}
              {refusal !== null && (
                <p role="alert" className="select-text text-xs break-words text-danger">
                  {visibleText(refusal)}
                </p>
              )}
              {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
            </>
          )}
          <div className="flex justify-end gap-2">
            <button ref={cancelButton} type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={onClose}>
              Cancel
            </button>
            {plan && (
              <button
                ref={finishButton}
                type="submit"
                disabled={blocked}
                className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
              >
                Finish {KIND_WORD[plan.kind]}
              </button>
            )}
          </div>
        </form>
      )}
    </Modal>
  );
}
