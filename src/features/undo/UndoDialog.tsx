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
 * A write of the repository that starts while the dialog is open (none can start it from
 * the dialog) blocks Undo, Enter and Drop step, which say why (`busyText`), until it ends.
 * Afterwards the dialog closes either way: success is announced as a notice ("Undone:
 * …"), a failure is the write's own notice, and an undone commit's message goes back to
 * an empty commit box.
 *
 * The dialog belongs to the repository it showed: when the active repository changes it
 * closes, and a plan that answers after the change is not shown.
 */
import { useId, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { askChanges } from "../changes/requests";
import { confirm } from "../confirm/confirm";
import { busyText } from "../actions/types";
import { gatedWrite } from "../layout/gatedWrite";
import { useWriteInFlight, writeInFlight } from "../layout/writeGate";
import { Modal } from "../layout/Modal";
import { notifyError, notifyInfo } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { isComposing } from "../palette/shortcut";
import { stepsOf } from "../steps/store";
import { refusalText } from "../steps/words";
import { closeTabOf } from "../worktrees/worktrees";
import { UndoRequests, type UndoViewProps } from "./undoRequests";

/** The core's refusal of a drop that would give up more than its confirmation named
 * (engine.rs DROP_CHANGED): the dialog then shows a fresh plan. */
const DROP_CHANGED = "This step changed while you were asked. Look again.";

/** How many paths a line names before "and n more". */
const PATHS_SHOWN = 5;

/**
 * The undo dialog with its view in this module: the listener (`undoRequests.tsx`) over
 * {@link UndoView}. The app mounts the listener with the view loaded on first use instead.
 */
export function UndoDialog({ activeId }: { activeId: RepoId | null }) {
  return <UndoRequests activeId={activeId} View={UndoView} />;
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

/**
 * The dialog itself, for one plan of repository `id`. Its writes, `undo_run` and
 * `undo_drop`, go through the write gate (`gatedWrite`); the plan's title, lines, paths,
 * commands and refusal are shown through `oneLine`.
 */
export function UndoView({ id, plan, onClose, onReplan }: UndoViewProps) {
  const first = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const drop = useRef<HTMLButtonElement>(null);
  const running = useRef(false);
  const [dropping, setDropping] = useState(false);
  const titleId = useId();
  const step = plan.refusal === null ? plan.step : null;
  // Another write of the repository runs (not this dialog's own): Undo and Drop step wait.
  const inFlight = useWriteInFlight(id);
  const busy = running.current ? null : busyText(inFlight);

  function undo() {
    if (step === null || running.current || writeInFlight(id) !== null) return;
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
    if (stuck === null || running.current || writeInFlight(id) !== null) return;
    running.current = true;
    const title = stepTitle(plan.title);
    void confirm({ title: `Drop the step “${oneLine(title)}”?`, body: dropBody(plan.gives_up, plan.gives_up_staging), action: "Drop step", danger: true, repoId: id }).then((yes) => {
      if (!yes) {
        running.current = false;
        return;
      }
      setDropping(true);
      // Sent with exactly what the confirmation named: the core refuses when the drop
      // would now give up more, and the dialog then shows the plan as it is now.
      gatedWrite(id, `Dropping ${title}`, (opId) => commands.undoDrop(id, stuck, plan.gives_up, plan.gives_up_staging, opId), { refresh: false }).then((r) => {
        // Refused (another write got in first, as the notice says): nothing was sent, and the
        // dialog stays for another try.
        if (r === null) {
          running.current = false;
          setDropping(false);
          return;
        }
        if (r.ok) notifyInfo(`Dropped: ${oneLine(title)}. It can no longer be undone.`);
        if (!r.ok && r.error.message === DROP_CHANGED) {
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
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
          <div className="flex justify-end gap-2">
            {step === null ? (
              <>
                {plan.droppable && plan.step !== null && (
                  <button
                    ref={drop}
                    type="button"
                    aria-disabled={dropping || busy !== null || undefined}
                    title={busy ?? undefined}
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
                  aria-disabled={busy !== null || undefined}
                  title={busy ?? undefined}
                  className={`${button} border-accent bg-accent font-semibold text-bg hover:opacity-90 aria-disabled:opacity-60`}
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
