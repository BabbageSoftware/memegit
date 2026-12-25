/**
 * Removing a linked worktree, and its branch: asked from the worktree's side (`Remove
 * worktree…`, with `Delete the branch too`, ticked by default) or from its branch's (`Delete
 * NAME`, no tick box: the branch is what was asked to go). Mounted while open only.
 *
 * It says what goes and what would be lost, from a look at the worktree the core takes when
 * the dialog opens (`worktree_look`): the files in it with changes that are not committed
 * (the removal is then forced, and the button names the count), and the commits only its
 * branch has (said only while the branch is to go). Those numbers are what is confirmed: the
 * core refuses, deleting nothing, when the worktree changed since. A locked worktree is
 * refused in words, with nothing to press. Cancel has the focus when it opens; the danger
 * button is never the default (Enter presses it only when it has the focus), and it has no
 * arming delay. Once the removal succeeds, a tab that shows the worktree is closed. Paths
 * and names are shown as text only.
 */
import { useEffect, useId, useRef, useState } from "react";
import { commands, type WorktreeLook_Serialize as WorktreeLook } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { closeTabOf, lockedText, worktreeAt } from "./worktrees";

/** The removal dialog's props. */
type Props = {
  /** The repository. */
  bench: Workbench;
  /** The worktree's path, as the core listed it. */
  path: string;
  /** Which side it was asked from: the worktree's `Remove worktree…` or the branch's `Delete NAME`. */
  from: "Worktree" | "Branch";
  /** From the branch's side: the branch `Delete NAME` was chosen on, the only one it may delete. */
  branch?: string;
  /** Closes the dialog: on Cancel or Escape, after the removal ran, or when the worktree is no longer listed or cannot be looked at. */
  onClose: () => void;
};

/** `3 files in it have changes that are not committed. They are lost.` */
export function filesLine(n: number): string {
  return n === 1 ? "1 file in it has changes that are not committed. It is lost." : `${n} files in it have changes that are not committed. They are lost.`;
}

/** `2 commits on NAME are on no other branch. They will no longer be on any branch.` */
export function commitsLine(n: number, more: boolean, branch: string): string {
  const name = oneLine(branch);
  if (more) return `More than ${n} commits on ${name} are on no other branch. They will no longer be on any branch.`;
  return n === 1 ?
      `1 commit on ${name} is on no other branch. It will no longer be on any branch.`
    : `${n} commits on ${name} are on no other branch. They will no longer be on any branch.`;
}

/** `2 commits in it are on no branch. They will no longer be reachable.` (a worktree with no branch) */
export function detachedLine(n: number, more: boolean): string {
  if (more) return `More than ${n} commits in it are on no branch. They will no longer be reachable.`;
  return n === 1 ? "1 commit in it is on no branch. It will no longer be reachable." : `${n} commits in it are on no branch. They will no longer be reachable.`;
}

/** `2 submodules checked out in it are deleted with it.` */
export function submodulesLine(n: number): string {
  return n === 1 ? "1 submodule checked out in it is deleted with it." : `${n} submodules checked out in it are deleted with it.`;
}

/** `1 file` or `N files`. */
const files = (n: number) => (n === 1 ? "1 file" : `${n} files`);

/** The danger button's words. */
export function removeButton(from: "Worktree" | "Branch", changed: number, deleteBranch: boolean): string {
  if (from === "Branch") return changed > 0 ? `Delete and discard ${files(changed)}` : "Delete branch and worktree";
  if (changed > 0) return `Remove and discard ${files(changed)}`;
  return deleteBranch ? "Remove worktree and branch" : "Remove worktree";
}

/**
 * The removal dialog for the worktree at `path`. It reads `worktree_look` once and sends
 * one write, `worktree_remove`, through the write gate (`write`), with the look it showed,
 * so the core can refuse when the worktree changed since. Paths and names go through
 * `oneLine`.
 */
export function RemoveWorktreeDialog({ bench, path, from, branch: asked, onClose }: Props) {
  // The worktree as listed when the dialog opened: what it is about.
  const [worktree] = useState(() => worktreeAt(bench.refs(), path));
  const [look, setLook] = useState<WorktreeLook | null>(null);
  const [tick, setTick] = useState(true);
  const [sending, setSending] = useState(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const linesId = useId();
  const busy = busyText(useWriteInFlight(bench.repoId));
  const close = useRef(onClose);
  close.current = onClose;

  const locked = worktree?.locked ?? false;
  useEffect(() => {
    if (worktree === null || locked) return;
    let live = true;
    commands.worktreeLook(bench.repoId, path).then(
      (seen) => {
        if (live) setLook(seen);
      },
      (e) => {
        notifyError(toCoreError(e));
        if (live) close.current();
      },
    );
    return () => {
      live = false;
    };
  }, [bench.repoId, path, worktree, locked]);

  useEffect(() => {
    if (worktree === null) close.current();
  }, [worktree]);
  if (worktree === null) return null;

  const name = oneLine(worktree.name);
  const shownPath = oneLine(worktree.path);
  // From the branch's side, the branch asked about, or nothing: when the look finds another
  // branch or none there, the dialog says so and deletes nothing. From the worktree's side,
  // the branch the look saw once it has come: the only one the removal may delete.
  const byBranch = from === "Branch" ? (asked ?? worktree.branch) : null;
  const gone = byBranch !== null && look !== null && look.branch !== byBranch;
  const branch = byBranch ?? (look !== null ? look.branch : worktree.branch);
  const deleteBranch = branch !== null && (from === "Branch" || tick);
  const changed = look?.changed ?? 0;
  // Everything in the folder goes, ignored files included (`git worktree remove --force`).
  const folderLine = worktree.missing ? `The folder ${shownPath} is gone already; nothing is deleted from disk.` : `The folder ${shownPath} is deleted, with everything in it.`;

  function remove() {
    if (look === null || sending || gone) return;
    setSending(true);
    write(bench, from === "Branch" ? `Deleting ${branch}` : `Removing worktree ${worktree!.name}`, (opId) =>
      commands.worktreeRemove(bench.repoId, path, deleteBranch, byBranch === null ? look : { ...look, branch: byBranch }, opId),
    ).then((r) => {
      setSending(false);
      if (r?.ok) closeTabOf(path);
      close.current();
    });
  }

  const losses: string[] = [];
  if (look !== null && look.changed > 0) losses.push(filesLine(look.changed));
  if (look !== null && deleteBranch && branch !== null && look.commits > 0) losses.push(commitsLine(look.commits, look.commits_more, branch));
  if (look !== null && branch === null && look.commits > 0) losses.push(detachedLine(look.commits, look.commits_more));
  if (look !== null && look.submodules > 0) losses.push(submodulesLine(look.submodules));

  return (
    <Modal rank="dialog" initialFocus={() => cancel.current} onEscape={onClose}>
      {() => (
        <div
          role="alertdialog"
          aria-modal="true"
          aria-labelledby={titleId}
          aria-describedby={linesId}
          className="flex max-h-full w-full max-w-lg flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold break-words">
            {gone ?
              `${oneLine(byBranch)} is no longer checked out in that worktree.`
            : from === "Branch" && branch !== null ?
              `Delete the branch ${oneLine(branch)}?`
            : `Remove the worktree ${name}?`}
          </h2>
          <div id={linesId} className="flex select-text flex-col gap-2 break-words">
            {locked ?
              <p>{lockedText(worktree.name)}</p>
            : gone ? null
            : <>
                {from === "Branch" && branch !== null ?
                  <>
                    <p>{`${oneLine(branch)} is checked out in the worktree at ${shownPath}. That worktree is removed too.`}</p>
                    <p>{folderLine}</p>
                  </>
                : <>
                    <p>{folderLine}</p>
                    {branch !== null && (
                      <div className="flex items-center justify-between gap-3">
                        <p>{tick ? `The branch ${oneLine(branch)} is deleted.` : `The branch ${oneLine(branch)} is kept.`}</p>
                        <label className="flex shrink-0 items-center gap-1.5 text-xs">
                          <input type="checkbox" checked={tick} onChange={(e) => setTick(e.target.checked)} className="accent-accent" />
                          Delete the branch too
                        </label>
                      </div>
                    )}
                  </>
                }
                {look === null ?
                  <p className="text-fg-muted">Looking at the worktree…</p>
                : losses.length > 0 && (
                    <ul aria-label="What is lost" className="flex flex-col gap-1">
                      {losses.map((l) => (
                        <li key={l}>{l}</li>
                      ))}
                    </ul>
                  )
                }
              </>
            }
          </div>
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
          <div className="flex justify-end gap-2">
            <button ref={cancel} type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={onClose}>
              {gone ? "Close" : "Cancel"}
            </button>
            {!locked && !gone && (
              <button
                type="button"
                disabled={look === null || busy !== null || sending}
                className="rounded border border-danger px-3 py-1 font-medium text-danger hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
                onClick={remove}
              >
                {removeButton(from, changed, deleteBranch)}
              </button>
            )}
          </div>
        </div>
      )}
    </Modal>
  );
}
