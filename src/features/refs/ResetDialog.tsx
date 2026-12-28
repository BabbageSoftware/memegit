/**
 * `Reset BRANCH to NAME?`: moves the current branch to a commit after asking what happens to
 * the work it would lose. Opened by the commit menu's `Reset BRANCH here…` and the reference
 * menu's `Reset BRANCH to NAME…`; mounted while open only, withdrawn by its owner when HEAD
 * leaves the branch or the commit it was at.
 *
 * When it opens it reads what it says from the core (`reset_look`): the commit's summary, the
 * commits that would leave the branch (counted up to a bound), the files with uncommitted
 * changes, the ignored files in the way of the commit's files, and what keeps the work from
 * being saved; and it asks whether a hard reset there could be undone (`askCover`), as the
 * hard reset's question does. A look that finds HEAD on another branch, or the branch at
 * another commit, than the question was opened for closes the dialog, as a references read
 * that shows it does. Three choices, in a labelled group, the first one enabled selected:
 * keep the commits on a new branch (the changes stashed), stash the changes, or discard
 * everything (the hard reset, said in that question's words). A choice that would do nothing
 * or cannot work now is disabled with its reason under it. When nothing would be lost (no
 * commit leaves, no change, no ignored file in the way) there is no choice, only
 * `Nothing is lost.`
 *
 * The new branch's name starts as `BRANCH-backup` (`-2`, `-3`, … while taken); a name a local
 * branch has is refused under the field before anything is sent, and the core's refusal of a
 * name is shown there too, announced; so is a name with a `/`-separated part longer than 250
 * bytes. The write is the
 * repository's one write (`reset_to`), sent the branch and its commit as the question showed
 * them, through the write gate; once it has run, a notice says where the work went. `Reset hard` is drawn in the danger style and acts only once the
 * dialog is armed, never on Enter from elsewhere. Every name and the summary go through
 * `oneLine`; the lines through `visibleText`.
 */
import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from "react";
import { commands, type ResetDone_Serialize as ResetDone, type ResetLook_Serialize as ResetLook, type ResetPlan } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { keyLabel } from "../../platform";
import { busyText } from "../actions/types";
import { isRefusal } from "../actions/refusal";
import { askCover } from "../confirm/cover";
import type { UndoNote } from "../confirm/confirm";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { notifyError, notifyInfo } from "../oplog/Notice";
import { oneLine, visibleText } from "../oplog/text";
import { hardResetLoss, short, write, type Workbench } from "./actions";

/** A new branch's name with a `/`-separated part longer than this many bytes is refused (`branch_ops.rs`). */
export const MAX_NAME_PART_BYTES = 250;
/** The core's refusal of a name with a part longer than `MAX_NAME_PART_BYTES`, also said at the field before sending. */
export const NAME_PART_TOO_LONG = "Each part of a branch name is at most 250 bytes long.";
/** The core's refusals of the new branch's name (`write/reset_ops.rs`), shown at the field. */
export const NAME_REFUSALS = [
  "That is not a valid branch name.",
  "A branch with that name already exists.",
  "A tag or a remote branch already has that name.",
  NAME_PART_TOO_LONG,
];
/**
 * Why keeping and stashing are disabled when more untracked files are where the target has
 * files than the look checked against the ignore rules: what to do (the core refuses as
 * `IN_THE_WAY_UNCOUNTED` should it be sent).
 */
export const IN_THE_WAY_UNCOUNTED = "Too many untracked files are where the target has files to check each one. Move them away first.";
/** Why keeping or stashing is disabled while the index holds a `git add -N` entry (the core's refusal). */
export const INTENT_TO_ADD = 'A file was added with "git add -N", which Git cannot stash. Stage or remove it first. Nothing was changed.';
/** The line when submodules have changes inside them. */
export const IN_SUBMODULES = "Changes inside submodules stay as they are.";

/** The group's label. */
export const GROUP = "What happens to your work";
/** The first choice's label: a new branch keeps the commits, a stash the changes. */
export const KEEP = "Keep my work on a new branch, then reset";
/** The second choice's label: a stash keeps the changes. */
export const STASH = "Stash my changes, then reset";
/** The third choice's label: the hard reset. */
export const DISCARD = "Discard everything, then reset";
/** What the stash takes. */
export const STASH_LINE = "Uncommitted changes go to a stash, untracked files too.";
/** Why the stash is disabled. */
export const NO_CHANGES = "There are no uncommitted changes.";
/** The one line when nothing would be lost. */
export const NOTHING_LOST = "Nothing is lost.";

/** `main moves to a1b2c3d: Fix the parser` */
export function movesLine(branch: string, id: string, subject: string): string {
  return `${oneLine(branch)} moves to ${id}: ${oneLine(subject)}`;
}

/** `3 commits leave main.`, `1 commit leaves main.`, `No commit leaves main.`, `More than 10000 commits leave main.` */
export function leavesLine(n: number, more: boolean, branch: string): string {
  const b = oneLine(branch);
  if (more) return `More than ${n} commits leave ${b}.`;
  if (n === 0) return `No commit leaves ${b}.`;
  return n === 1 ? `1 commit leaves ${b}.` : `${n} commits leave ${b}.`;
}

/** `Uncommitted changes in 3 files.`, `… in 1 file.`, `No uncommitted changes.` */
export function changedLine(n: number): string {
  if (n === 0) return "No uncommitted changes.";
  return n === 1 ? "Uncommitted changes in 1 file." : `Uncommitted changes in ${n} files.`;
}

/** Under the stash choice when commits leave: `The 3 commits leave main and stay on no branch.` */
export function strandedLine(n: number, more: boolean, branch: string): string {
  const b = oneLine(branch);
  if (more) return `More than ${n} commits leave ${b} and stay on no branch.`;
  return n === 1 ? `The commit leaves ${b} and stays on no branch.` : `The ${n} commits leave ${b} and stay on no branch.`;
}

/** `2 ignored files are in the way of files in a1b2c3d: the reset replaces them.` */
export function inTheWayLine(n: number, id: string): string {
  return n === 1 ?
      `1 ignored file is in the way of files in ${id}: the reset replaces it.`
    : `${n} ignored files are in the way of files in ${id}: the reset replaces them.`;
}

/** The names of the first ignored files in the way, then how many more: `a.cfg, b.cfg and 3 more`. */
export function inTheWayNames(names: readonly string[], n: number): string {
  const shown = names.map(oneLine).join(", ");
  return n > names.length ? `${shown} and ${n - names.length} more` : shown;
}

/** Why keeping and stashing are disabled when undo could not keep a copy of the ignored files in the way. */
export function inTheWayUnkept(id: string): string {
  return `Ignored files are in the way of files in ${id}, and undo cannot keep a copy of them. Move them away first.`;
}

/** Under keeping and stashing when ignored files are in the way and undo keeps a copy. */
export function inTheWayBack(): string {
  return `The ignored files in the way are replaced; ${keyLabel("Z")} brings them back.`;
}

/** Bytes of `text` in UTF-8, as the core bounds a name. */
function bytes(text: string): number {
  return new TextEncoder().encode(text).length;
}

/** Why keeping on a new branch is disabled. */
export function nothingToKeep(branch: string): string {
  return `No commit leaves ${oneLine(branch)}, so a new branch has nothing to keep.`;
}

/** `main-backup`, or `main-backup-2`, `-3`, … the first that no name in `taken` is. */
export function backupName(branch: string, taken: readonly string[]): string {
  const base = `${branch}-backup`;
  if (!taken.includes(base)) return base;
  for (let n = 2; ; n++) if (!taken.includes(`${base}-${n}`)) return `${base}-${n}`;
}

/** The choices. */
type Choice = "Keep" | "Stash" | "Discard";

/** The reset dialog's props. */
type Props = {
  /** The repository and its references as last read. */
  bench: Workbench;
  /** The commit the branch moves to: a full id, captured when the menu was built. */
  oid: string;
  /** How it is named: the reference's name, or the short id for a commit. */
  name: string;
  /** The current branch when asked. */
  branch: string;
  /** Its commit when asked: the look must find the branch there, and the core too. */
  at: string;
  /** Closes the dialog: Cancel, Escape, once the reset ran, or when the look fails. */
  onClose: () => void;
};

/** A core refusal of the name, kept with the name it was for: shown while the field still holds it. */
type Refusal = { name: string; text: string };

/** The reset dialog; see the module's comment. */
export function ResetDialog({ bench, oid, name, branch, at, onClose }: Props) {
  const [look, setLook] = useState<ResetLook | null>(null);
  const [undo, setUndo] = useState<UndoNote | null>(null);
  const [choice, setChoice] = useState<Choice | null>(null);
  // The name starts as BRANCH-backup; a branch name that would not show as it is is never put in a field.
  const [newName, setNewName] = useState(() =>
    oneLine(branch) === branch ? backupName(branch, (bench.refs()?.locals ?? []).map((b) => b.name)) : "",
  );
  const [refusal, setRefusal] = useState<Refusal | null>(null);
  const [sending, setSending] = useState(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const factsId = useId();
  const fieldId = useId();
  const keepId = useId();
  const stashId = useId();
  const discardId = useId();
  const busy = busyText(useWriteInFlight(bench.repoId));
  const close = useRef(onClose);
  close.current = onClose;
  const id = short(oid);

  useEffect(() => {
    let live = true;
    commands.resetLook(bench.repoId, oid).then(
      (seen) => {
        if (!live) return;
        // HEAD left the branch, or the branch moved, since the question was asked: what it
        // would say is about something else. Closed, as a references read showing it closes it.
        if (seen.branch !== branch || seen.head !== at) {
          close.current();
          return;
        }
        setLook(seen);
        // The first choice that would do something and can work now.
        const leaves = seen.leaves > 0 || seen.leaves_more;
        const saves = saveBlocked(seen, short(oid)) === null;
        setChoice(saves && leaves ? "Keep" : saves && seen.changed > 0 ? "Stash" : "Discard");
      },
      (e) => {
        notifyError(toCoreError(e));
        if (live) close.current();
      },
    );
    // As the hard reset's question asks it: whether that reset could be undone.
    askCover(bench.repoId, { ResetHard: { oid } }).then((note) => {
      if (live) setUndo(note);
    });
    return () => {
      live = false;
    };
  }, [bench.repoId, oid, branch, at]);

  // Once the facts are read, the selected choice takes the focus from Cancel (where it starts
  // while they are read), unless the focus has been moved since.
  const form = useRef<HTMLFormElement>(null);
  useEffect(() => {
    if (look === null || document.activeElement !== cancel.current) return;
    form.current?.querySelector<HTMLInputElement>('input[name="reset-choice"]:checked')?.focus();
  }, [look]);

  const leaves = look !== null && (look.leaves > 0 || look.leaves_more);
  const changed = look?.changed ?? 0;
  const inTheWay = look?.in_the_way ?? 0;
  // Why keeping and stashing cannot work now, if they cannot.
  const blockedSave = look === null ? null : saveBlocked(look, id);
  const nothingLost = look !== null && !leaves && changed === 0 && inTheWay === 0 && blockedSave === null;
  const trimmed = newName.trim();
  const taken = (bench.refs()?.locals ?? []).some((b) => b.name === trimmed);
  const fieldSaid =
    taken ? `A branch named ${oneLine(trimmed)} exists.`
    : trimmed.split("/").some((part) => bytes(part) > MAX_NAME_PART_BYTES) ? NAME_PART_TOO_LONG
    : refusal !== null && refusal.name === trimmed ? refusal.text
    : null;
  const danger = !nothingLost && choice === "Discard";
  const blocked =
    look === null ||
    busy !== null ||
    sending ||
    (!nothingLost && choice === null) ||
    (!nothingLost && choice === "Keep" && (trimmed === "" || fieldSaid !== null)) ||
    (danger && undo === null);

  function send(armed: boolean) {
    if (blocked || (danger && !armed)) return;
    const plan: ResetPlan = nothingLost ? "Stash" : choice === "Keep" ? { Keep: { name: trimmed } } : choice === "Stash" ? "Stash" : "Discard";
    setSending(true);
    setRefusal(null);
    const sent = trimmed;
    write(
      bench,
      `Resetting ${oneLine(branch)} to ${oneLine(name)}`,
      (opId) => commands.resetTo(bench.repoId, oid, plan, branch, at, opId),
      (e) => {
        if (choice !== "Keep" || !isRefusal(e) || !NAME_REFUSALS.includes(e.message)) return false;
        setRefusal({ name: sent, text: e.message });
        return true;
      },
    ).then((r) => {
      setSending(false);
      // A refused name keeps the dialog open to correct it; anything else closes it.
      if (r && !r.ok && refusalOfName(r.error.message)) return;
      if (r?.ok) notifyInfo(doneLine(branch, id, r.value));
      close.current();
    });
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    // Enter never resets hard: only a press on that button does.
    if (!danger) send(true);
  }

  const reason = (rid: string, text: string) => (
    <p id={rid} className="text-xs text-fg-muted">
      {visibleText(text)}
    </p>
  );
  const choiceRow = (value: Choice, label: string, disabledWhy: string | null, describedBy: string, extra?: ReactNode) => (
    <div className="flex flex-col gap-1">
      <label className={`flex items-center gap-1.5 ${value === "Discard" ? "text-danger" : ""}`}>
        <input
          type="radio"
          name="reset-choice"
          value={value}
          checked={choice === value}
          disabled={disabledWhy !== null}
          aria-describedby={describedBy}
          onChange={() => setChoice(value)}
          className="accent-accent"
        />
        {label}
      </label>
      <div id={describedBy} className="ml-5 flex flex-col gap-1 text-xs text-fg-muted">
        {disabledWhy !== null ? <p>{visibleText(disabledWhy)}</p> : extra}
      </div>
    </div>
  );

  return (
    <Modal rank="dialog" initialFocus={() => document.querySelector<HTMLInputElement>('input[name="reset-choice"]:checked') ?? cancel.current} onEscape={onClose}>
      {({ armed }) => (
        <form
          ref={form}
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          aria-describedby={factsId}
          onSubmit={submit}
          className="flex max-h-full w-full max-w-lg flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="max-h-24 shrink-0 overflow-y-auto font-semibold break-words">
            {`Reset ${oneLine(branch)} to ${oneLine(name)}?`}
          </h2>
          <div id={factsId} className="flex select-text flex-col gap-1 break-words">
            {look === null ?
              <p className="text-fg-muted">Looking at the branch…</p>
            : <>
                <p>{movesLine(branch, id, look.subject)}</p>
                <p>{leavesLine(look.leaves, look.leaves_more, branch)}</p>
                <p>{changedLine(changed)}</p>
                {look.in_submodules > 0 && <p>{IN_SUBMODULES}</p>}
                {inTheWay > 0 && (
                  <>
                    <p>{inTheWayLine(inTheWay, id)}</p>
                    <p className="text-xs text-fg-muted">{visibleText(inTheWayNames(look.in_the_way_names, inTheWay))}</p>
                  </>
                )}
              </>
            }
          </div>
          {look !== null &&
            (nothingLost ?
              <p>{NOTHING_LOST}</p>
            : <fieldset className="flex flex-col gap-2">
                <legend className="mb-1 text-xs text-fg-muted">{GROUP}</legend>
                {choiceRow(
                  "Keep",
                  KEEP,
                  blockedSave ?? (leaves ? null : nothingToKeep(branch)),
                  keepId,
                  <>
                    <label htmlFor={fieldId} className="flex items-center gap-2 text-fg">
                      <span className="shrink-0 text-fg-muted">New branch:</span>
                      <input
                        id={fieldId}
                        value={newName}
                        spellCheck={false}
                        autoCapitalize="off"
                        autoCorrect="off"
                        disabled={choice !== "Keep"}
                        aria-invalid={fieldSaid !== null ? true : undefined}
                        onChange={(e) => setNewName(e.target.value)}
                        className="min-w-0 flex-1 rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent disabled:opacity-60"
                      />
                    </label>
                    {fieldSaid !== null && (
                      <span role="alert" className="select-text break-words text-danger">
                        {visibleText(fieldSaid)}
                      </span>
                    )}
                    <p>{`${oneLine(trimmed === "" ? "The new branch" : trimmed)} stays where ${oneLine(branch)} is now.`}</p>
                    {changed > 0 && <p>{STASH_LINE}</p>}
                    {inTheWay > 0 && <p>{inTheWayBack()}</p>}
                  </>,
                )}
                {choiceRow(
                  "Stash",
                  STASH,
                  blockedSave ?? (changed > 0 ? null : NO_CHANGES),
                  stashId,
                  <>
                    <p>{STASH_LINE}</p>
                    {leaves && <p>{strandedLine(look.leaves, look.leaves_more, branch)}</p>}
                    {inTheWay > 0 && <p>{inTheWayBack()}</p>}
                  </>,
                )}
                {choiceRow(
                  "Discard",
                  DISCARD,
                  null,
                  discardId,
                  <>
                    {undo === null ?
                      <p>Checking whether this can be undone…</p>
                    : undo.kind === "undoable" ?
                      <p>You can undo this with {keyLabel("Z")}.</p>
                    : <p className="font-semibold text-danger">
                        <span aria-hidden="true">⚠ </span>
                        {undo.reason === null ? "This cannot be undone." : `This cannot be undone: ${undo.reason}.`}
                      </p>
                    }
                    <p>{visibleText(hardResetLoss(branch, id, undo?.kind === "undoable"))}</p>
                  </>,
                )}
              </fieldset>)}
          {busy && reason(`${factsId}-busy`, `${busy}.`)}
          <div className="flex justify-end gap-2">
            <button ref={cancel} type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={onClose}>
              Cancel
            </button>
            {danger ?
              <button
                type="button"
                disabled={blocked}
                aria-describedby={discardId}
                className="rounded border border-danger bg-danger px-3 py-1 font-semibold text-bg hover:opacity-90 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-danger disabled:opacity-50"
                onClick={() => send(armed())}
              >
                Reset hard
              </button>
            : <button
                type="submit"
                disabled={blocked}
                className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
              >
                Reset
              </button>
            }
          </div>
        </form>
      )}
    </Modal>
  );
}

/**
 * Why keeping and stashing cannot work now, as the look found it, else null: an operation
 * stopped or files in conflict (the core's sentence), a `git add -N` entry, too many untracked
 * files where the target has files to check, or ignored files in the way that undo could not
 * keep a copy of. `id`: the target's short id.
 */
function saveBlocked(look: ResetLook, id: string): string | null {
  if (look.stopped) return look.stopped;
  if (look.intent_to_add) return INTENT_TO_ADD;
  if (look.in_the_way_more) return IN_THE_WAY_UNCOUNTED;
  if (!look.in_the_way_kept) return inTheWayUnkept(id);
  return null;
}

/** The notice once the reset ran: where the branch is, and where the work went, from what the core says it did. */
export function doneLine(branch: string, id: string, done: ResetDone): string {
  const b = oneLine(branch);
  const parts = [`${b} was reset to ${id}.`];
  if (done.kept) parts.push(`Its commits are on ${oneLine(done.kept)}.`);
  if (done.stashed) parts.push(`Your changes are in the stash “Before resetting ${b} to ${id}”.`);
  return parts.join(" ");
}

/** Whether `message` is the core's refusal of the new branch's name. */
function refusalOfName(message: string): boolean {
  return NAME_REFUSALS.includes(message);
}
