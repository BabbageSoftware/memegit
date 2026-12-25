/**
 * What the interface says about steps: why one cannot be undone, why it waits, what a
 * timeline row says, what Cmd+Z would do or why it cannot act, and a confirmation's
 * reason. Titles come from the repository and go through `oneLine`. The refusals of
 * `undo_plan` and `undo_run` are the core's sentences, shown as given: none is composed here.
 */
import { OP_NAME } from "../conflicts/labels";
import { oneLine } from "../oplog/text";
import type { CannotUndo, StepInfo, UndoTarget, Wait } from "./store";

/** Why a step cannot be undone, as a phrase. */
export function cannotText(reason: CannotUndo): string {
  if (typeof reason === "string") {
    switch (reason) {
      case "LeftThisMachine":
        return "left this machine";
      case "NothingToUndo":
        return "nothing to undo";
      case "UndoOfUndo":
        return "an undo cannot be undone";
      case "UncommittedChanges":
        return "there were uncommitted changes";
      case "DataGone":
        return "the data is gone (Git removed it)";
      case "NotSupported":
        return "not supported here";
      case "NoCopy":
        return "memegit could not keep a copy";
      case "AddressHeldPassword":
        // The design's sentence, verbatim.
        return "The old address held a password. It was not kept.";
      case "ChangedInSettings":
        // Set up git flow: the core's refusal is the whole sentence; here a phrase.
        return "change it in Git flow settings";
      case "NameOutsideRule":
        return "the remote's name is outside memegit's name rule, so memegit kept nothing to undo it by";
      case "SettingNotText":
        return "a setting of the remote is not text, so memegit could not keep it as it is";
      case "UpstreamNotKept":
        return "the earlier upstream was not one memegit can put back";
      case "OnGithub":
        return "it was done on GitHub";
      case "Dropped":
        return "its undo stopped half-way and the step was dropped";
      case "FetchedPullRequest":
        return "it fetched the pull request into a branch of its own; delete that branch if you no longer want it";
    }
  }
  const { PartOfFinished, Aborted, EndedBy, MadeDuringOperation, NotStartedHere, TooManyFiles, TooLarge } = reason;
  if (PartOfFinished) return `part of the finished ${OP_NAME[PartOfFinished]}`;
  if (Aborted) return "aborted: nothing to undo";
  if (EndedBy) return `ended by ${oneLine(EndedBy.title)}`;
  if (MadeDuringOperation) return `made while a ${OP_NAME[MadeDuringOperation]} was in progress`;
  if (NotStartedHere) return `the ${OP_NAME[NotStartedHere]} was not started here`;
  if (TooManyFiles) return `too many files to keep a copy (${TooManyFiles.files} files)`;
  return `too large to keep a copy (${TooLarge?.megabytes} MB)`;
}

/** Why a step that can be undone is not what Cmd+Z means now. */
export function waitText(wait: Wait): string {
  if (wait === "StepAbove") return "undo the step above first";
  if (wait === "Push") return "everything before the push is published; undo stops here";
  return `finish or abort the ${OP_NAME[wait.Operation]} first`;
}

/** What a timeline row says about its step; "" for the step Cmd+Z means. */
export function stateText(step: StepInfo): string {
  const undo = step.undo;
  if (undo === "Undone") return "undone";
  if (undo === "PartlyUndone") return "partly undone";
  if (undo === "CanBeUndone") return step.waiting ? waitText(step.waiting) : "";
  if ("InProgress" in undo) return "in progress";
  const reason = undo.Cannot;
  if (reason === "NothingToUndo") return "nothing to undo";
  if (typeof reason === "object" && reason.Aborted) return "aborted: nothing to undo";
  if (typeof reason === "object" && reason.EndedBy) return `ended by ${oneLine(reason.EndedBy.title)}: cannot be undone`;
  return `cannot be undone: ${cannotText(reason)}`;
}

/** The word a timeline row shows for a step that failed (not colour alone); null when it ran. */
export function failedText(step: StepInfo): string | null {
  return step.ok ? null : "Failed";
}

/** What Cmd+Z would do: `Undo: <title>` or `Finish undo: <title>`; null when it cannot act. */
export function targetLabel(target: UndoTarget): string | null {
  if (!("Step" in target) || !target.Step) return null;
  const title = oneLine(target.Step.title);
  return target.Step.finish ? `Finish undo: ${title}` : `Undo: ${title}`;
}

/** Why Cmd+Z cannot act, in the core's words; null when it can. */
export function blockedText(target: UndoTarget): string | null {
  if ("Nothing" in target && target.Nothing) {
    return target.Nothing.older
      ? "Nothing to undo in this repository: older steps are not kept (only the newest 30)."
      : "Nothing to undo in this repository.";
  }
  if ("Blocked" in target && target.Blocked) {
    const block = target.Blocked.block;
    if (block === "Push") return "Everything before the push is published; undo stops here.";
    return `A ${OP_NAME[block.Operation]} is in progress. Abort it to go back to where it started, or finish it.`;
  }
  return null;
}

/** A confirmation's reason that the write it asks about cannot be undone. */
export function coverText(reason: CannotUndo): string {
  if (reason === "NotSupported") return "undo is not supported in a repository with a sparse checkout or a split index";
  if (typeof reason === "object" && reason.TooLarge) return `the changes are too large to keep a copy (${reason.TooLarge.megabytes} MB)`;
  if (typeof reason === "object" && reason.TooManyFiles) return `the changes are too many files to keep a copy (${reason.TooManyFiles.files} files)`;
  if (typeof reason === "object" && reason.MadeDuringOperation) return `a ${OP_NAME[reason.MadeDuringOperation]} is in progress`;
  return cannotText(reason);
}
