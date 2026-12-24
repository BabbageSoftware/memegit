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
import { commands, type OpKind, type RepoId, type Status } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { confirm } from "../confirm/confirm";
import { currentStatus } from "../changes/statusStore";
import { gatedWrite } from "../layout/gatedWrite";
import { notifyError, notifyInfo } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { discardAll, draftPaths } from "./drafts";
import { OP_NAME } from "./labels";

/** The operations Git can skip a commit of. */
export const SKIPPABLE: ReadonlySet<OpKind> = new Set(["Rebase", "CherryPick", "Revert"]);

export const conflictedFiles = (n: number) => (n === 1 ? "1 conflicted file" : `${n} conflicted files`);

/** A Skip or Abort confirmation that is open: the operation it asked about. */
type Pending = { op: OpKind; withdraw: AbortController };

/** One mount of a repository's banner; its answers count only while it is the one mounted. */
type Attachment = { pending: Set<Pending> };

const attached = new Map<RepoId, Attachment>();
const afterAbort = new Map<RepoId, string>();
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

export function setAfterAbort(repoId: RepoId, text: string | null): void {
  if ((afterAbort.get(repoId) ?? null) === text) return;
  if (text === null) afterAbort.delete(repoId);
  else afterAbort.set(repoId, text);
  for (const l of [...listeners]) l();
}

function ask(repoId: RepoId, op: OpKind, options: { title: string; body: string; action: string }): Promise<boolean> {
  const mount = attached.get(repoId);
  const p: Pending = { op, withdraw: new AbortController() };
  if (mount) mount.pending.add(p);
  else p.withdraw.abort();
  return confirm({ ...options, danger: true, signal: p.withdraw.signal }).then((yes) => {
    mount?.pending.delete(p);
    return yes && mount !== undefined && attached.get(repoId) === mount && !p.withdraw.signal.aborted;
  });
}

/**
 * Runs `call`; when it succeeds, the stop has ended: its editor edits go (they were
 * named in the confirmation, or none can exist after a Continue) and a new stop begins.
 */
function run<T>(repoId: RepoId, label: string, call: (opId: string) => Promise<T>) {
  return gatedWrite(repoId, label, call).then((r) => {
    if (r?.ok) discardAll(repoId);
    return r;
  });
}

/** Why Continue of a rebase runs nothing: tracked files have changes that are not staged. */
export const UNSTAGED = "Stage your changes or discard them, then continue.";

export function cont(repoId: RepoId, op: OpKind): void {
  setAfterAbort(repoId, null);
  const go = (): void => {
    run(repoId, `Continuing the ${OP_NAME[op]}`, (opId) => commands.opContinue(repoId, opId));
  };
  // Nothing staged at a commit others are squashed into: Git makes no commit, and the core
  // drops them with it, as a Skip would.
  const status = currentStatus(repoId);
  // Git refuses to continue a rebase over changes to tracked files it was not given.
  if (op === "Rebase" && status?.unstaged.some((f) => f.kind !== "Untracked")) {
    notifyInfo(UNSTAGED);
    return;
  }
  if (!(status?.rebase_step?.drops_joined && status.staged.length === 0 && status.conflicted.length === 0)) return go();
  ask(repoId, op, {
    title: `Continue the ${OP_NAME[op]}?`,
    body: "Nothing is left of this commit. Continuing drops it and the commits squashed into it.",
    action: "Continue",
  }).then((yes) => {
    if (yes) go();
  });
}

export function skip(repoId: RepoId, op: OpKind): void {
  const name = OP_NAME[op];
  ask(repoId, op, {
    title: `Skip this commit of the ${name}?`,
    body:
      `The commit the ${name} stopped at is left out, with everything done to resolve it: its conflicted ` +
      `files return to how they were before it. The ${name} then goes on with the next commit.` +
      (currentStatus(repoId)?.rebase_step?.drops_joined ? " Skipping this commit also drops the commits squashed into it." : "") +
      unsavedNote(repoId),
    action: "Skip commit",
  }).then((yes) => {
    if (!yes) return;
    run(repoId, `Skipping a commit of the ${name}`, (opId) => commands.opSkip(repoId, opId));
  });
}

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
      return `The ${name} was aborted. HEAD is on ${head.Branch}${oid ? ` at ${oid.slice(0, 7)}` : ""}.`;
    }
    if ("Detached" in head && head.Detached !== undefined) {
      return `The ${name} was aborted. HEAD is detached at ${head.Detached.slice(0, 7)}.`;
    }
    return `The ${name} was aborted. HEAD is on ${head.Unborn}, which has no commits yet.`;
  });
}
