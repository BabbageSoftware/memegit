/**
 * What can be done with something dragged onto a branch.
 *
 * Onto the working row or the current branch's name: the reference menu's, the commit
 * menu's and the run menu's own actions for it, picked by id, so their labels, disabled reasons,
 * confirmations and undo are the menus' own.
 *
 * Onto another local branch B: two steps, each an existing write with its own receipt and
 * undo, and the entry's words say both. The switch to B (the reference menu's own), then,
 * only if it succeeded, the write the working row's entry makes (merge, rebase,
 * cherry-pick, revert, cherry-pick of a run), given revisions captured when the entries were built, never HEAD,
 * so nothing between the two steps reads stale state. No reset is offered behind a switch.
 * A branch or tag dropped on B also offers merging the current branch C into B, by C's full
 * name as it was when the entries were built.
 *
 * A local branch dropped on a remote branch: pushed there (`dropEntries`).
 *
 * When the switch succeeded and the second write did not (it failed, was cancelled or was
 * refused), one information notice says that the switch ran: the second write's own failure
 * notice, if any, says only what failed. A conflict is a result (`ok`, `Conflicts`), and the
 * conflict banner reports it, so it adds nothing.
 */
import { MERGE_COMMIT, commitMenuEntries } from "./commitActions";
import { refMenuEntries } from "./refActions";
import { RUN_HOLDS_MERGE, runMenuEntries } from "./runActions";
import { holdsMerge } from "../graph/run";
import type { Action, Entry } from "./types";
import { cherryPick, cherryPickRun, headName, mergeInto, rebaseOnto, revert, short, switchTo, writeLabels, type Workbench } from "../refs/actions";
import { fullName } from "../refs/target";
import type { DragSource, DropAt } from "../drag/drag";
import { remoteOf } from "../refs/remoteOf";
import { pushWithForceOffer } from "../remotes/push";
import { oneLine } from "../oplog/text";
import { notifyInfo } from "../oplog/Notice";
import { keyLabel } from "../../platform";
import type { WriteResult } from "../layout/writeGate";

/** The drop menu's actions, in its order. */
const REF_PAIR = ["ref.merge", "ref.rebase"];
/** The commit menu's entries a commit dropped on the working row or the current branch offers, in the drop menu's order. */
const COMMIT_PAIR = ["commit.cherryPick", "commit.revert", "commit.reset.soft", "commit.reset.mixed", "commit.reset.hard"];
/** The run menu's entry a run dropped there offers. */
const RUN_PAIR = ["run.cherryPick"];

/** The title of every entry that switches first. */
const TWO_STEPS = "Two steps: the switch and the action. Each can be undone on its own.";

/**
 * The actions for `source` and `target` (the current branch when not given), in the drop
 * menu's order; disabled ones included.
 */
export function pairEntries(bench: Workbench, source: DragSource, busy: string | null, target?: { name: string }): Action[] {
  if (target !== undefined && target.name !== headName(bench.refs()?.head)) return switchFirst(bench, source, busy, target.name);
  const entries: Entry[] =
    source.kind === "Ref"
      ? refMenuEntries(bench, source.target, busy)
      : source.kind === "Commit"
        ? commitMenuEntries(bench, source.commit, busy)
        : runMenuEntries(bench, source.run, busy);
  const order = source.kind === "Ref" ? REF_PAIR : source.kind === "Commit" ? COMMIT_PAIR : RUN_PAIR;
  const actions: Action[] = [];
  for (const id of order) {
    const action = entries.find((e): e is Action => e !== "separator" && e.id === id);
    if (action) actions.push(action);
  }
  return actions;
}

/**
 * The drop menu's actions for `source` dropped on `at`, in its order: the pair's
 * (`pairEntries`) on the working row or a local branch; on a remote branch, a local branch
 * pushed there (`Push LOCAL to REMOTE/NAME`), its upstream left as it is. None for anything
 * else on a remote branch, nor on a remote's `HEAD`.
 */
export function dropEntries(bench: Workbench, source: DragSource, busy: string | null, at: DropAt): Action[] {
  if (at.kind === "Working") return pairEntries(bench, source, busy);
  if (at.kind === "Branch") return pairEntries(bench, source, busy, { name: at.name });
  if (source.kind !== "Ref" || source.target.kind !== "Local") return [];
  const remote = remoteOf(at.name, bench.refs()?.remote_names ?? []);
  const name = remote === null ? "" : at.name.slice(remote.length + 1);
  if (remote === null || name === "HEAD") return [];
  const local = source.target.name;
  return [
    {
      kind: "run",
      id: "pair.pushTo",
      label: `Push ${oneLine(local)} to ${oneLine(at.name)}`,
      title: "Its upstream stays as it is",
      disabled: busy,
      preview: "Push",
      run: () => void pushWithForceOffer(bench, local, local, { remote, name, set_upstream: false }),
    },
  ];
}

/**
 * Whether a failed write's message says its operation stays in progress: the core's own
 * words for that (`still_in_progress` in `write/history_ops.rs`, `STOPPED` and the run's
 * failure in `write/rebase_interactive.rs`), never Git's.
 */
const stillInProgress = (message: string) => message.endsWith("still in progress: continue or abort it.");

/**
 * The entries for `source` onto local branch `b`, which is not the current one; none when
 * `b` is not among the local branches read. Labels hold branch names as they are: the drop
 * menu shows them through `oneLine`. The notices put the branch name and the write label
 * through `oneLine`, so neither can add lines to the card.
 */
function switchFirst(bench: Workbench, source: DragSource, busy: string | null, b: string): Action[] {
  if (!(bench.refs()?.locals.some((l) => l.name === b) ?? false)) return [];
  /** `second` runs under `secondLabel`, the label its write carries. */
  const entry = (id: string, label: string, why: string | null, secondLabel: string, second: () => Promise<WriteResult<unknown> | null>): Action => ({
    kind: "run",
    id,
    label,
    title: TWO_STEPS,
    disabled: busy ?? why,
    preview: null,
    run: () =>
      switchTo(bench, b).then((r) => {
        if (!r?.ok) return undefined;
        return second().then((s) => {
          if (s?.ok) return;
          // Undo is held while an operation is in progress: it cannot switch back until then.
          if (s && stillInProgress(s.error.message)) {
            notifyInfo(`You are on ${oneLine(b)} now: the switch ran, “${oneLine(secondLabel)}” stopped and is still in progress. Abort it, then Undo (${keyLabel("Z")}) switches back.`);
          } else notifyInfo(`You are on ${oneLine(b)} now: the switch ran, “${oneLine(secondLabel)}” did not. Undo (${keyLabel("Z")}) switches back.`);
        });
      }),
  });
  if (source.kind === "Commit") {
    const commit = source.commit;
    const id = short(commit.oid);
    const why = commit.isMerge ? MERGE_COMMIT : null;
    return [
      entry("pair.switch.cherryPick", `Switch to ${b}, then cherry-pick ${id}`, why, writeLabels.cherryPick(commit), () => cherryPick(bench, commit)),
      entry("pair.switch.revert", `Switch to ${b}, then revert ${id}`, why, writeLabels.revert(commit), () => revert(bench, commit)),
    ];
  }
  if (source.kind === "Run") {
    // Disabled as the run menu's cherry-pick, except for no commit yet: the switch may lead to one.
    const run = source.run;
    const why = holdsMerge(run) ? RUN_HOLDS_MERGE : null;
    const n = run.commits.length;
    return [entry("pair.switch.cherryPickRun", `Switch to ${b}, then cherry-pick ${n} commits`, why, writeLabels.cherryPickRun(run), () => cherryPickRun(bench, run))];
  }
  const a = source.target;
  if (a.kind === "Stash" || a.kind === "RemoteRepo" || (a.kind === "Local" && a.name === b)) return [];
  const full = fullName(a)!;
  // A tag named like a local branch says so, or the first entry and the third (merging
  // that branch) would read the same.
  const shown = a.kind === "Tag" && (bench.refs()?.locals.some((l) => l.name === a.name) ?? false) ? `tag ${a.name}` : a.name;
  const entries = [
    entry("pair.switch.merge", `Switch to ${b}, then merge ${shown} into it`, null, writeLabels.merge(a.name), () => mergeInto(bench, full, a.name)),
    entry("pair.switch.rebase", `Switch to ${b}, then rebase it onto ${shown}`, null, writeLabels.rebase(a.name), () => rebaseOnto(bench, full, a.name)),
  ];
  // The current branch C merged into B, whatever was dragged: absent with no current branch
  // (detached or unborn), and when the dragged thing is C (the first entry already says it).
  const head = bench.refs()?.head;
  const c = head && "Branch" in head && head.Branch !== undefined ? head.Branch : null;
  if (c !== null && !(a.kind === "Local" && a.name === c)) {
    const current = `refs/heads/${c}`;
    entries.push(entry("pair.switch.mergeCurrent", `Switch to ${b}, then merge ${c} into it`, null, writeLabels.merge(c), () => mergeInto(bench, current, c)));
  }
  return entries;
}
