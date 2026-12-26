/**
 * Continue, Skip and Abort of a stopped merge, rebase, cherry-pick or revert, for the
 * conflict banner and the palette alike.
 *
 * Skip and Abort throw work away, so each is confirmed; the confirmation is withdrawn
 * when the operation ends or changes meanwhile (`followOp`, from the banner's status),
 * or the workspace goes (`attachFinish`'s cleanup, when the banner unmounts). After an
 * abort the references are read again and the banner says where HEAD is now
 * (`useAfterAbort`), since Git's abort does not always return to where the person
 * expects.
 */
import { useSyncExternalStore } from "react";
import { commands, type CoreError, type OpKind, type RepoId, type Status } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { confirm } from "../confirm/confirm";
import { currentStatus } from "../changes/statusStore";
import { gatedWrite } from "../layout/gatedWrite";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { discardAll, draftPaths, operationSeen } from "./drafts";
import { OP_NAME } from "./labels";

/** The operations Git can skip a commit of. */
export const SKIPPABLE: ReadonlySet<OpKind> = new Set(["Rebase", "CherryPick", "Revert"]);

/** "1 conflicted file" or "N conflicted files", for the banner and Continue's disabled reason. */
export const conflictedFiles = (n: number) => (n === 1 ? "1 conflicted file" : `${n} conflicted files`);

/** A Skip or Abort confirmation that is open: the operation it asked about. */
type Pending = { op: OpKind; withdraw: AbortController };

/** One mount of a repository's banner; its answers count only while it is the one mounted. */
type Attachment = { pending: Set<Pending> };

/** The banner mounted now for each repository; a repository with none mounted has no entry. */
const attached = new Map<RepoId, Attachment>();
/** The line saying where HEAD is after an abort, per repository, until dismissed or cleared. */
const afterAbort = new Map<RepoId, string>();
/** The components following the after-abort lines (`useAfterAbort`). */
const listeners = new Set<() => void>();

/**
 * The banner of `repoId` is mounted: confirmations and the after-abort line belong to
 * this mount. The returned cleanup withdraws its open confirmations and drops the line.
 */
export function attachFinish(repoId: RepoId): () => void {
  const mine: Attachment = { pending: new Set() };
  attached.set(repoId, mine);
  return () => {
    if (attached.get(repoId) === mine) attached.delete(repoId);
    for (const p of mine.pending) p.withdraw.abort();
    mine.pending.clear();
    setAfterAbort(repoId, null);
  };
}

/** A confirmation about an operation that has ended or changed is withdrawn. */
export function followOp(repoId: RepoId, status: Status | null): void {
  // An operation that ended outside the app takes its saved edits with it (`drafts.ts`).
  if (status) operationSeen(repoId, status.in_progress ?? null);
  const pending = attached.get(repoId)?.pending;
  if (!pending) return;
  for (const p of pending) {
    if (status?.in_progress === p.op) continue;
    p.withdraw.abort();
    pending.delete(p);
  }
}

/** The line saying where HEAD is after an abort; null when none. */
export function useAfterAbort(repoId: RepoId): string | null {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => afterAbort.get(repoId) ?? null,
  );
}

/** Sets or clears (`null`) `repoId`'s after-abort line, telling the followers when it changes. */
export function setAfterAbort(repoId: RepoId, text: string | null): void {
  if ((afterAbort.get(repoId) ?? null) === text) return;
  if (text === null) afterAbort.delete(repoId);
  else afterAbort.set(repoId, text);
  for (const l of [...listeners]) l();
}

/**
 * Asks a danger confirmation about `op`, bound to the banner mounted now: it is withdrawn
 * when that banner goes or the operation ends or changes (`followOp`), and with no banner
 * mounted it is withdrawn at once. True only when the person chose the action and the
 * same banner is still mounted.
 */
function ask(repoId: RepoId, op: OpKind, options: { title: string; body: string; action: string }): Promise<boolean> {
  const mount = attached.get(repoId);
  const p: Pending = { op, withdraw: new AbortController() };
  if (mount) mount.pending.add(p);
  else p.withdraw.abort();
  return confirm({ ...options, danger: true, signal: p.withdraw.signal, repoId }).then((yes) => {
    mount?.pending.delete(p);
    return yes && mount !== undefined && attached.get(repoId) === mount && !p.withdraw.signal.aborted;
  });
}

/**
 * Runs `call` through the write gate as the write `label`; when it succeeds, the stop has
 * ended: its editor edits go (a Skip or Abort named them in its confirmation; a Continue
 * is enabled only once no file is conflicted) and a new stop begins.
 */
function run<T>(repoId: RepoId, label: string, call: (opId: string) => Promise<T>, handled?: (e: CoreError) => boolean) {
  return gatedWrite(repoId, label, call, { handled }).then((r) => {
    if (r?.ok) discardAll(repoId);
    return r;
  });
}

/**
 * Runs `call` with `drop` (whether the person agreed that the commits squashed into the
 * stopped commit go with it). When the core's own look finds that they would go and the
 * call did not carry the agreement, it runs nothing and answers `ConfirmDrop`: then the
 * question is asked, and on yes the call is sent again with the agreement.
 */
function runAgreeing(
  repoId: RepoId,
  op: OpKind,
  label: string,
  call: (drop: boolean, opId: string) => Promise<unknown>,
  drop: boolean,
  question: { title: string; body: string; action: string },
): void {
  run(repoId, label, (opId) => call(drop, opId), (e) => {
    if (e.kind !== "ConfirmDrop") return false;
    ask(repoId, op, question).then((yes) => {
      if (yes) run(repoId, label, (opId) => call(true, opId));
    });
    return true;
  });
}

/**
 * Continue: clears the after-abort line and sends `op_continue`, with no question unless
 * the core answers `ConfirmDrop`: then `Continue the …?` is asked, and on yes it is sent again.
 */
export function cont(repoId: RepoId, op: OpKind): void {
  setAfterAbort(repoId, null);
  // Git decides what it continues over; the core asks first, through `ConfirmDrop`, when
  // the commits squashed into a commit Git will not make would go with it.
  runAgreeing(repoId, op, `Continuing the ${OP_NAME[op]}`, (drop, opId) => commands.opContinue(repoId, drop, opId), false, {
    title: `Continue the ${OP_NAME[op]}?`,
    body: "Nothing is left of this commit. Continuing drops it and the commits squashed into it.",
    action: "Continue",
  });
}

/**
 * Skip: asks first (the sentence depends on the rebase step the status last showed: a
 * message refused by a hook or signing, or commits squashed into the stopped one), naming
 * any unsaved editor edits, then sends `op_skip`.
 */
export function skip(repoId: RepoId, op: OpKind): void {
  const name = OP_NAME[op];
  const step = currentStatus(repoId)?.rebase_step;
  const drops = step?.drops_joined ?? false;
  const body = step?.message_refused
    ? `Git made this commit with its old message, and Skip keeps it so: the message you typed is not used, and commits squashed into it still join it. ` +
      `Git's skip also resets the files to this commit: changes you have not committed to tracked files are lost. The ${name} then goes on with the next commit.`
    : `The commit the ${name} stopped at is left out, with everything done to resolve it: its conflicted ` +
      `files return to how they were before it. The ${name} then goes on with the next commit.` +
      (drops ? ` ${SKIP_DROPS}` : "");
  ask(repoId, op, {
    title: `Skip this commit of the ${name}?`,
    body: body + unsavedNote(repoId),
    action: "Skip commit",
  }).then((yes) => {
    if (!yes) return;
    // The agreement is what the confirmation named; the core asks again if it finds otherwise.
    runAgreeing(repoId, op, `Skipping a commit of the ${name}`, (drop, opId) => commands.opSkip(repoId, drop, opId), drops, {
      title: `Skip this commit of the ${name}?`,
      body: SKIP_DROPS,
      action: "Skip commit",
    });
  });
}

/** The sentence added when skipping also drops the commits squashed into the stopped commit. */
const SKIP_DROPS = "Skipping this commit also drops the commits squashed into it.";

/**
 * Abort: asks first, naming any unsaved editor edits, then sends `op_abort`; once it
 * succeeds, reads the references (`refs_list`) and, if the same banner is still mounted,
 * shows where HEAD is now, the branch name in that line through `oneLine`.
 */
export function abort(repoId: RepoId, op: OpKind): void {
  const name = OP_NAME[op];
  ask(repoId, op, {
    title: `Abort the ${name}?`,
    body:
      `Git's abort ends the ${name} and returns HEAD and the branch to where they were before it started. ` +
      `The files it changed return to that state: conflicts you resolved and edits you saved are lost. ` +
      `Changes you had before it started, in files it did not touch, and untracked files are kept.` +
      unsavedNote(repoId),
    action: `Abort the ${name}`,
  }).then((yes) => {
    if (!yes) return;
    const mount = attached.get(repoId);
    run(repoId, `Aborting the ${name}`, (opId) => commands.opAbort(repoId, opId)).then((r) => {
      if (!r?.ok) return;
      whereIsHead(repoId, name).then(
        (text) => mount !== undefined && attached.get(repoId) === mount && setAfterAbort(repoId, text),
        (e) => notifyError(toCoreError(e)),
      );
    });
  });
}

/** A sentence about unsaved conflict-editor edits that the action would drop. */
function unsavedNote(repoId: RepoId): string {
  const paths = draftPaths(repoId);
  if (paths.length === 0) return "";
  return `\n\nUnsaved edits in the conflict editor are discarded too: ${paths.map(oneLine).join(", ")}.`;
}

/** Where HEAD is after an abort, read afresh. */
function whereIsHead(repoId: RepoId, name: string): Promise<string> {
  return commands.refsList(repoId).then((refs) => {
    const head = refs.head;
    if ("Branch" in head && head.Branch !== undefined) {
      const oid = refs.locals.find((b) => b.name === head.Branch)?.oid;
      return `The ${name} was aborted. HEAD is on ${oneLine(head.Branch)}${oid ? ` at ${oid.slice(0, 7)}` : ""}.`;
    }
    if ("Detached" in head && head.Detached !== undefined) {
      return `The ${name} was aborted. HEAD is detached at ${head.Detached.slice(0, 7)}.`;
    }
    return `The ${name} was aborted. HEAD is on ${oneLine(head.Unborn)}, which has no commits yet.`;
  });
}
