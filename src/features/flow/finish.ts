/**
 * Finishing a feature, release or hotfix: the words of its steps, why it cannot start, and
 * the chain that runs the steps the finish dialog listed (the core's plan), each as the
 * write it is anywhere else: its own operation id, receipt, timeline entry and undo.
 *
 * The chain holds the repository's write gate from its first step to its last: no other
 * write from the app starts between two of its steps. It stops at the first step that
 * fails, is cancelled or is a merge that ends in conflicts; the step's own failure is its
 * usual notice, and one more notice, staying until dismissed, says where it stopped with a
 * button that opens the finish dialog again (Finish again carries on: the plan leaves out
 * what is done). Asked while another write runs, it does not start: the usual notice says
 * which write runs. It never pushes and never fetches.
 *
 * The button may be pressed in another tab, or after the repository's workspace went: the
 * request is kept here, one per repository, shown when that workspace takes it
 * (`onFinishRequest`), and dropped when the tab closes (`forgetFinish`).
 */
import { commands, type FinishPlan, type FinishStep, type Refs_Serialize, type RepoId, type Status } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { appContext } from "../actions/context";
import { OP_NAME } from "../conflicts/labels";
import { gatedWrite, notifyBusy } from "../layout/gatedWrite";
import { holdWrites } from "../layout/writeGate";
import { notifyError, notifyInfo, type NoticeAction } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import type { Workbench } from "../refs/actions";
import { KIND_WORD, flowOf, missingBranch } from "./flow";

/** The prefix of a local branch's full reference name. */
const HEADS = "refs/heads/";
/** A local branch's name without `refs/heads/`; any other name as it is. */
const shortName = (full: string) => (full.startsWith(HEADS) ? full.slice(HEADS.length) : full);

/**
 * What a step does, as the finish dialog lists it: `Merge release/1.4.0 into main`; names
 * through `oneLine`.
 */
export function stepLabel(step: FinishStep): string {
  if ("Switch" in step && step.Switch) return `Switch to ${oneLine(step.Switch.branch)}`;
  if ("Merge" in step && step.Merge) return `Merge ${oneLine(shortName(step.Merge.rev))} into ${oneLine(step.Merge.into)}`;
  if ("Tag" in step && step.Tag) return `Tag ${oneLine(step.Tag.branch)} as ${oneLine(step.Tag.name)}`;
  return `Delete ${oneLine(step.Delete!.branch)}`;
}

/** What a step is called while it runs, as the write in flight: `Merging release/1.4.0`. */
function runLabel(step: FinishStep): string {
  if ("Switch" in step && step.Switch) return `Switching to ${step.Switch.branch}`;
  if ("Merge" in step && step.Merge) return `Merging ${shortName(step.Merge.rev)}`;
  if ("Tag" in step && step.Tag) return `Tagging ${step.Tag.branch} as ${step.Tag.name}`;
  return `Deleting ${step.Delete!.branch}`;
}

/** The step's command, with the plan's names unchanged. */
function send(repoId: RepoId, step: FinishStep, message: string, opId: string): Promise<unknown> {
  if ("Switch" in step && step.Switch) return commands.branchSwitch(repoId, step.Switch.branch, opId);
  if ("Merge" in step && step.Merge) return commands.flowMerge(repoId, step.Merge.rev, step.Merge.into, opId);
  if ("Tag" in step && step.Tag) return commands.tagCreate(repoId, step.Tag.name, step.Tag.target, message, opId);
  return commands.flowBranchDelete(repoId, step.Delete!.branch, opId);
}

/**
 * Why no finish can start now, as the interface knows it before asking the core, in the
 * core's words: the settings name a branch that does not exist; an operation is stopped;
 * files have unresolved conflicts with no operation (as after a stash pop); tracked files
 * have changes. Untracked files go along. Null when none of these, or not known yet.
 * The missing branch's name is put in through `oneLine`: the finish dialog shows the sentence
 * through `visibleText`; a menu or the palette shows it as a disabled entry's reason.
 */
export function finishBlocked(refs: Refs_Serialize | null, status: Status | null): string | null {
  const missing = missingBranch(flowOf(refs));
  if (missing !== null) return `Git flow names a branch that does not exist: ${oneLine(missing)}`;
  if (status === null) return null;
  if (status.in_progress != null) return `A ${OP_NAME[status.in_progress]} is in progress. Continue or abort it first.`;
  if (status.conflicted.length > 0) return "Some files have unresolved conflicts. Resolve them first.";
  if (status.staged.length > 0 || status.unstaged.some((c) => c.kind !== "Untracked")) return "Commit or stash your changes first.";
  return null;
}

/** `release 1.4.0`, `feature login`; the name through `oneLine`. */
const finishing = (plan: FinishPlan) => `${KIND_WORD[plan.kind]} ${oneLine(plan.name)}`;

/** What a finish leaves for the person to push. */
function notPushed(plan: FinishPlan): string {
  if (plan.kind === "Feature") return oneLine(plan.development);
  return [plan.production, plan.development, ...(plan.tag ? [`tag ${plan.tag}`] : [])].map(oneLine).join(", ");
}

/** Chains running per repository: a closed tab's take no further step. */
const chains = new Map<RepoId, Set<{ abandoned: boolean }>>();

/**
 * Runs `plan`'s steps in order under one hold of `bench`'s repository's write gate, the tag
 * step with `message`; resolves when the chain has ended. Says how it ended.
 */
export async function runFinish(bench: Workbench, plan: FinishPlan, message: string): Promise<void> {
  const { repoId } = bench;
  const steps = plan.steps;
  if (steps.length === 0) return;
  const hold = holdWrites(repoId, runLabel(steps[0]));
  if (hold === null) {
    notifyBusy(repoId);
    return;
  }
  const chain = { abandoned: false };
  let running = chains.get(repoId);
  if (!running) chains.set(repoId, (running = new Set()));
  running.add(chain);
  let stopped: number | null = null;
  // The step running now, kept outside the loop so a throw names it.
  let at = 0;
  try {
    for (; at < steps.length; at++) {
      if (chain.abandoned) return;
      const step = steps[at];
      const r = await gatedWrite(repoId, runLabel(step), (opId) => send(repoId, step, message, opId), { hold });
      if (r === null || !r.ok || r.value === "Conflicts") {
        stopped = at;
        break;
      }
    }
  } catch (e) {
    // Not a step's failure (that is a result): the chain stops all the same, and says so.
    notifyError(toCoreError(e));
    stopped = at;
  } finally {
    hold.release();
    running.delete(chain);
    if (running.size === 0 && chains.get(repoId) === running) chains.delete(repoId);
  }
  if (chain.abandoned) return;
  if (stopped === null) {
    notifyInfo(`Finished ${finishing(plan)}. Not pushed: ${notPushed(plan)}.`);
    return;
  }
  const again: NoticeAction = {
    label: `Finish ${finishing(plan)}…`,
    repoId,
    run: (dismiss) => {
      dismiss();
      askFinish(repoId, plan.branch);
    },
  };
  notifyInfo(
    `Finishing ${finishing(plan)} stopped at step ${stopped + 1} of ${steps.length}: ${stepLabel(steps[stopped])}. ` +
      "When that is sorted out, finish it again: it carries on from there.",
    again,
  );
}

/** Whether a finish's chain holds `repoId`'s write gate now. */
export function finishRunning(repoId: RepoId): boolean {
  return (chains.get(repoId)?.size ?? 0) > 0;
}

/** Per repository, the branch whose finish dialog was asked for and not yet opened. */
const pending = new Map<RepoId, string>();
/** Per repository, the workspace's taker of finish requests while it is shown (`onFinishRequest`). */
const takers = new Map<RepoId, (branch: string) => void>();

/**
 * Opens the finish dialog for `branch` in `repoId`'s workspace, showing its tab: at once
 * when that workspace is shown, else when it next is.
 */
export function askFinish(repoId: RepoId, branch: string): void {
  const take = takers.get(repoId);
  if (take) {
    take(branch);
    return;
  }
  pending.set(repoId, branch);
  const app = appContext();
  if (app && app.activeId !== repoId) app.activateTab(repoId);
}

/**
 * `repoId`'s workspace takes finish requests, the one kept first; returns the function that
 * stops it taking them.
 */
export function onFinishRequest(repoId: RepoId, take: (branch: string) => void): () => void {
  takers.set(repoId, take);
  const waiting = pending.get(repoId);
  if (waiting !== undefined) {
    pending.delete(repoId);
    take(waiting);
  }
  return () => {
    if (takers.get(repoId) === take) takers.delete(repoId);
  };
}

/**
 * `repoId`'s tab has closed: its kept request goes, and a finish running there takes no
 * further step. That chain ends after the step in flight, with no notice of its own: the tab
 * it would speak of is gone (the step's own failure, if any, is still its usual notice).
 */
export function forgetFinish(repoId: RepoId): void {
  pending.delete(repoId);
  for (const chain of chains.get(repoId) ?? []) chain.abandoned = true;
}
