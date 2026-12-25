/**
 * The undo dialog: what undoing the newest step of the active repository puts back, and
 * the commands it runs, as the core plans it (`undo_plan`). Cmd+Z, the operation log's
 * Undo button and the palette open it through `requestUndo`; a request for a repository
 * that is not the active one opens nothing, and a second one while a plan is being read
 * or the dialog is open does nothing.
 *
 * Focus starts on Undo, so Cmd+Z then Enter undoes. Enter anywhere in the dialog is taken
 * by the dialog (the focused button's own activation is prevented), so one Enter is one
 * undo; Enter on Cancel cancels. While the undo runs, another Enter or press does
 * nothing. When the core refuses, the dialog shows its sentence as given and only Close;
 * when the refusal is of a partly undone step whose finish cannot be checked
 * (`droppable`), also Drop step, which drops that step from what undo can do once a
 * confirmation that names what is given up (the saved changes not yet put back) is
 * answered.
 * Afterwards the dialog closes either way: success is announced as a notice ("Undone:
 * …"), a failure is the write's own notice, and an undone commit's message goes back to
 * an empty commit box.
 *
 * The dialog belongs to the repository it showed: when the active repository changes it
 * closes, and a plan that answers after the change is not shown.
 */
import { useEffect, useId, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { askChanges } from "../changes/requests";
import { confirm } from "../confirm/confirm";
import { gatedWrite } from "../layout/gatedWrite";
import { Modal } from "../layout/Modal";
import { notifyError, notifyInfo } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { isComposing } from "../palette/shortcut";
import { onUndoRequest, stepsOf, type UndoPlan } from "../steps/store";
import { refusalText } from "../steps/words";
import { closeTabOf } from "../worktrees/worktrees";

/** The core's refusal of a drop that would give up more than its confirmation named
 * (engine.rs DROP_CHANGED): the dialog then shows a fresh plan. */
const DROP_CHANGED = "This step changed while you were asked. Look again.";

/** How many paths a line names before "and n more". */
const PATHS_SHOWN = 5;

type Shown = { id: RepoId; plan: UndoPlan };

export function UndoDialog({ activeId }: { activeId: RepoId | null }) {
  const [shown, setShown] = useState<Shown | null>(null);
  const active = useRef(activeId);
  active.current = activeId;
  const open = useRef(shown);
  open.current = shown;
  // The number of the plan read whose answer may still open the dialog; null when none.
  const asking = useRef<number | null>(null);
  const reads = useRef(0);

  useEffect(
    () =>
      onUndoRequest((id) => {
        if (id !== active.current || asking.current !== null || open.current !== null) return;
        const n = ++reads.current;
        asking.current = n;
        commands.undoPlan(id).then(
          (plan) => {
            if (asking.current !== n) return;
            asking.current = null;
            if (active.current !== id) return;
            const next = { id, plan };
            open.current = next;
            setShown(next);
          },
          (e) => {
            if (asking.current === n) asking.current = null;
            notifyError(toCoreError(e));
          },
        );
      }),
    [],
  );

  // Another repository is active: what was shown or asked for is not its.
  useEffect(() => {
    asking.current = null;
    open.current = null;
    setShown(null);
  }, [activeId]);

  if (!shown) return null;
  const close = () =>
    setShown((now) => {
      if (now !== shown) return now;
      open.current = null;
      return null;
    });
  // A fresh plan in place of the shown one: a new dialog for it.
  const replan = (plan: UndoPlan) =>
    setShown((now) => {
      if (now !== shown) return now;
      reads.current++;
      const next = { id: shown.id, plan };
      open.current = next;
      return next;
    });
  return <Dialog key={reads.current} id={shown.id} plan={shown.plan} onClose={close} onReplan={replan} />;
}

/** The step's own title from the plan's (`Undo: <title>` or `Finish undo: <title>`). */
function stepTitle(planTitle: string | null): string {
  const title = planTitle ?? "";
  for (const prefix of ["Undo: ", "Finish undo: "]) if (title.startsWith(prefix)) return title.slice(prefix.length);
  return title;
}

/** What the undo runs as while it runs: `Finishing undo of <title>` for a partly undone step, else `Undoing <title>`. */
function runLabel(planTitle: string | null): string {
  const title = stepTitle(planTitle);
  return planTitle?.startsWith("Finish undo: ") ? `Finishing undo of ${title}` : `Undoing ${title}`;
}

/** A line's paths, cut after five: "a, b, c, d, e and 3 more". */
function pathsText(paths: string[]): string {
  const named = paths.slice(0, PATHS_SHOWN).map(oneLine).join(", ");
  return paths.length > PATHS_SHOWN ? `${named} and ${paths.length - PATHS_SHOWN} more` : named;
}

/** What dropping a stuck step gives up, as the core says: the saved changes it has not
 * put back, the saved staging area it has not put back, or nothing. */
function dropBody(givesUp: string[], staging: boolean): string {
  const lines: string[] = [];
  if (givesUp.length > 0) {
    const files = givesUp.length === 1 ? "1 file" : `${givesUp.length} files`;
    lines.push(`Dropping this step gives up the changes it had saved and not yet put back: ${files}.`, pathsText(givesUp));
  }
  if (staging) lines.push("It also gives up the staging area this step had saved: what was staged then cannot be put back.");
  if (lines.length === 0) return "This step can then no longer be undone. Nothing in the repository changes.";
  return lines.join("\n");
}

function Dialog({ id, plan, onClose, onReplan }: { id: RepoId; plan: UndoPlan; onClose: () => void; onReplan: (plan: UndoPlan) => void }) {
  const first = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const drop = useRef<HTMLButtonElement>(null);
  const running = useRef(false);
  const [dropping, setDropping] = useState(false);
  const titleId = useId();
  const step = plan.refusal === null ? plan.step : null;

  function undo() {
    if (step === null || running.current) return;
    running.current = true;
    gatedWrite(id, runLabel(plan.title), (opId) => commands.undoRun(id, step, opId)).then((r) => {
      const done = r?.ok ? r.value : null;
      if (done) {
        notifyInfo(`Undone: ${oneLine(done.title)}`);
        if (done.commit_message) askChanges(id, { kind: "undoneMessage", message: done.commit_message });
        // An undone `Add worktree` removed that worktree: its tab goes, as after a removal.
        if (done.removed_worktree) closeTabOf(done.removed_worktree);
      }
      onClose();
    });
  }

  /** Asks first, naming what a drop gives up; then through the write gate like every
   * write, and the button says so while it waits. A failure or a busy gate is reported by
   * the gate. Nothing in the repository changes, so the status is not read again. */
  function dropStep() {
    const stuck = plan.step;
    if (stuck === null || running.current) return;
    running.current = true;
    const title = stepTitle(plan.title);
    void confirm({ title: `Drop the step “${oneLine(title)}”?`, body: dropBody(plan.gives_up, plan.gives_up_staging), action: "Drop step", danger: true }).then((yes) => {
      if (!yes) {
        running.current = false;
        return;
      }
      setDropping(true);
      // Sent with exactly what the confirmation named: the core refuses when the drop
      // would now give up more, and the dialog then shows the plan as it is now.
      gatedWrite(id, `Dropping ${title}`, () => commands.undoDrop(id, stuck, plan.gives_up, plan.gives_up_staging), { refresh: false }).then((r) => {
        if (r?.ok) notifyInfo(`Dropped: ${oneLine(title)}. It can no longer be undone.`);
        if (r && !r.ok && r.error.message === DROP_CHANGED) {
          commands.undoPlan(id).then(onReplan, (e) => {
            notifyError(toCoreError(e));
            onClose();
          });
          return;
        }
        onClose();
      });
    });
  }

  function onKeyDown(e: ReactKeyboardEvent) {
    if (e.key !== "Enter" || isComposing(e.nativeEvent)) return;
    e.preventDefault();
    if (e.repeat) return;
    if (e.target === drop.current) dropStep();
    else if (step === null || e.target === cancel.current) onClose();
    else undo();
  }

  const button = "rounded border px-3 py-1 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent";
  return (
    <Modal rank="dialog" initialFocus={() => first.current} onEscape={onClose}>
      {({ top }) => (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          aria-busy={dropping || undefined}
          onKeyDown={onKeyDown}
          className="flex max-h-full w-full max-w-lg flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="max-h-24 shrink-0 overflow-y-auto font-semibold break-words">
            {oneLine(plan.title ?? "Undo")}
          </h2>
          {plan.lines.length > 0 && (
            <div className="flex min-h-0 flex-col gap-1 overflow-y-auto">
              {plan.lines.map((line, i) => (
                <div key={i}>
                  <p className="break-words">{oneLine(line.text)}</p>
                  {line.paths.length > 0 && <p className="pl-4 break-words text-fg-muted">{pathsText(line.paths)}</p>}
                </div>
              ))}
            </div>
          )}
          {plan.commands.length > 0 && (
            <ul aria-label="Commands" className="select-text flex max-h-40 min-h-0 flex-col gap-0.5 overflow-auto text-xs text-fg-muted">
              {plan.commands.map((command, i) => (
                <li key={i} className="font-mono whitespace-pre">
                  {oneLine(command)}
                </li>
              ))}
            </ul>
          )}
          {plan.refusal !== null && <p className="break-words">{oneLine(refusalText(plan.refusal, stepsOf(id)))}</p>}
          <div className="flex justify-end gap-2">
            {step === null ? (
              <>
                {plan.droppable && plan.step !== null && (
                  <button
                    ref={drop}
                    type="button"
                    aria-disabled={dropping || undefined}
                    className={`${button} border-border hover:bg-surface aria-disabled:opacity-60`}
                    onClick={() => top && dropStep()}
                  >
                    {dropping ? "Dropping…" : "Drop step"}
                  </button>
                )}
                <button ref={first} type="button" className={`${button} border-border hover:bg-surface`} onClick={() => top && onClose()}>
                  Close
                </button>
              </>
            ) : (
              <>
                <button ref={cancel} type="button" className={`${button} border-border hover:bg-surface`} onClick={() => top && onClose()}>
                  Cancel
                </button>
                <button
                  ref={first}
                  type="button"
                  className={`${button} border-accent bg-accent font-semibold text-bg hover:opacity-90`}
                  onClick={() => top && undo()}
                >
                  Undo
                </button>
              </>
            )}
          </div>
        </div>
      )}
    </Modal>
  );
}
