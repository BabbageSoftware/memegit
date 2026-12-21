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
 * Nothing is rendered while nothing is stopped.
 */
import { useEffect, useRef, useState, type ReactNode } from "react";
import { commands, type OpKind, type RepoId, type Status } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { useStatus } from "../changes/statusStore";
import { confirm } from "../confirm/confirm";
import { gatedWrite } from "../layout/gatedWrite";
import { useWriteInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { discardAll, draftPaths } from "./drafts";
import { conflictLabels, OP_NAME } from "./labels";

type Props = { repoId: RepoId };

/** A Skip or Abort confirmation that is open: the operation it asked about. */
type Pending = { op: OpKind; withdraw: AbortController };

const SKIPPABLE: ReadonlySet<OpKind> = new Set(["Rebase", "CherryPick", "Revert"]);

export function ConflictBanner({ repoId }: Props) {
  const status = useStatus(repoId);
  const running = useWriteInFlight(repoId);
  const [afterAbort, setAfterAbort] = useState<string | null>(null);
  const pending = useRef(new Set<Pending>());
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    const open = pending.current;
    return () => {
      alive.current = false;
      for (const p of open) p.withdraw.abort();
      open.clear();
    };
  }, [repoId]);

  // A confirmation about an operation that has ended or changed is withdrawn.
  useEffect(() => {
    for (const p of pending.current) {
      if (status?.in_progress === p.op) continue;
      p.withdraw.abort();
      pending.current.delete(p);
    }
  }, [status]);

  function ask(op: OpKind, options: { title: string; body: string; action: string }): Promise<boolean> {
    const p: Pending = { op, withdraw: new AbortController() };
    pending.current.add(p);
    return confirm({ ...options, danger: true, signal: p.withdraw.signal }).then((yes) => {
      pending.current.delete(p);
      return yes && alive.current && !p.withdraw.signal.aborted;
    });
  }

  /**
   * Runs `call`; when it succeeds, the stop has ended: its editor edits go (they were
   * named in the confirmation, or none can exist after a Continue) and a new stop begins.
   */
  function run<T>(label: string, call: (opId: string) => Promise<T>) {
    return gatedWrite(repoId, label, call).then((r) => {
      if (r?.ok) discardAll(repoId);
      return r;
    });
  }

  function cont(op: OpKind) {
    setAfterAbort(null);
    run(`Continuing the ${OP_NAME[op]}`, (opId) => commands.opContinue(repoId, opId));
  }

  function skip(op: OpKind) {
    const name = OP_NAME[op];
    ask(op, {
      title: `Skip this commit of the ${name}?`,
      body:
        `The commit the ${name} stopped at is left out, with everything done to resolve it: its conflicted ` +
        `files return to how they were before it. The ${name} then goes on with the next commit.` +
        unsavedNote(repoId),
      action: "Skip commit",
    }).then((yes) => {
      if (!yes) return;
      run(`Skipping a commit of the ${name}`, (opId) => commands.opSkip(repoId, opId));
    });
  }

  function abort(op: OpKind) {
    const name = OP_NAME[op];
    ask(op, {
      title: `Abort the ${name}?`,
      body:
        `Git's abort ends the ${name} and returns HEAD and the branch to where they were before it started. ` +
        `The files it changed return to that state: conflicts you resolved and edits you saved are lost. ` +
        `Changes you had before it started, in files it did not touch, and untracked files are kept.` +
        unsavedNote(repoId),
      action: `Abort the ${name}`,
    }).then((yes) => {
      if (!yes) return;
      run(`Aborting the ${name}`, (opId) => commands.opAbort(repoId, opId)).then((r) => {
        if (!r?.ok) return;
        whereIsHead(repoId, name).then(
          (text) => alive.current && setAfterAbort(text),
          (e) => notifyError(toCoreError(e)),
        );
      });
    });
  }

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
      <div className="flex shrink-0 items-center gap-2 border-b border-border bg-surface px-3 py-1 text-sm">
        <span className="min-w-0 flex-1">{afterAbort}</span>
        <button aria-label="Dismiss" className="rounded px-1.5 hover:bg-bg" onClick={() => setAfterAbort(null)}>
          ×
        </button>
      </div>,
    );
  }

  const labels = conflictLabels(op);
  const disabledTitle = running ? `Wait for “${running}” to finish` : undefined;
  const button =
    "rounded border px-2.5 py-0.5 text-xs font-medium disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent";

  return live(
    <section
      aria-label="Operation in progress"
      className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-border bg-surface px-3 py-1.5 text-sm"
    >
      <span aria-hidden="true" className="text-accent">
        ⏸
      </span>
      <p className="min-w-0 flex-1">
        <span className="font-semibold">{op ? `The ${OP_NAME[op]} stopped.` : "Applying a stash left conflicts."}</span>{" "}
        {describe(status, op)}{" "}
        {conflicted > 0 && (
          <span className="text-fg-muted">
            Sides: “{labels.ours}” and “{labels.theirs}”.
          </span>
        )}
      </p>
      {op && (
        <div className="flex shrink-0 gap-1.5">
          <button
            className={`${button} border-accent text-accent hover:bg-bg`}
            disabled={running !== null || conflicted > 0}
            title={disabledTitle ?? (conflicted > 0 ? `Resolve ${files(conflicted)} first` : undefined)}
            onClick={() => cont(op)}
          >
            Continue
          </button>
          {SKIPPABLE.has(op) && (
            <button className={`${button} border-border hover:bg-bg`} disabled={running !== null} title={disabledTitle} onClick={() => skip(op)}>
              Skip
            </button>
          )}
          <button className={`${button} border-danger text-danger hover:bg-bg`} disabled={running !== null} title={disabledTitle} onClick={() => abort(op)}>
            Abort
          </button>
        </div>
      )}
    </section>,
  );
}

const files = (n: number) => (n === 1 ? "1 conflicted file" : `${n} conflicted files`);

function describe(status: Status, op: OpKind | null): string {
  const n = status.conflicted.length;
  if (!op) return `Resolve ${n === 1 ? "the conflicted file" : `each of the ${n} conflicted files`} in the working changes; the stash was kept.`;
  const name = OP_NAME[op];
  if (n > 0) return `${files(n)} left: resolve each one in the working changes, then continue.`;
  const skip = SKIPPABLE.has(op) ? ", Skip to leave out the commit it stopped at," : "";
  return `Nothing is conflicted. Git may have stopped because the commit became empty or a hook failed: Continue to commit what is staged${skip} or Abort to end the ${name}.`;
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
