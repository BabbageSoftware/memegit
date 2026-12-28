/**
 * What the interface says about steps: why one cannot be undone, why it waits, what a
 * timeline row says, what Cmd+Z would do or why it cannot act, and a confirmation's
 * reason. Titles come from the repository and go through `oneLine`. The refusals of
 * `undo_plan` and `undo_run` are the core's sentences, shown as given (`refusalText`), but for
 * the push refusal above a step that only changed a setting, which has words of its own.
 */
import { OP_NAME } from "../conflicts/labels";
import { oneLine } from "../oplog/text";
import type { CannotUndo, StepInfo, StepKind, StepList, UndoTarget, Wait } from "./store";

/** The core's refusal under a push (`PUBLISHED`, `steps/engine.rs`). */
const PUBLISHED = "Everything before the push is published; undo stops here.";
/** The same, for a step that only changed a setting: a setting is not published. */
const AFTER_SETTING = "A push came after this setting; undo stops at the push.";

/** Steps that change only this repository's settings: a push publishes nothing of them. */
const SETTINGS: ReadonlySet<StepKind> = new Set<StepKind>([
  "SetUpstream",
  "UnsetUpstream",
  "MatchUpstreams",
  "RemoteAdd",
  "RemoteSetActive",
  "RemoteRename",
  "RemoteSetAddress",
  "RemoteRemove",
  "FlowSetup",
]);

/** The kind of step `number` in `list`, when held. */
const kindOf = (list: StepList | null | undefined, number: number) => list?.steps.find((s) => s.number === number)?.kind ?? null;

/** Whether the push block is above a step that only changed a setting. */
const settingUnderPush = (kind: StepKind | null) => kind !== null && SETTINGS.has(kind);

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
        return "GitPerseus could not keep a copy";
      case "AddressHeldPassword":
        // Neutral, as the core's reason: the secret may be in the address or in any other
        // setting of the remote (a proxy, an upload-pack command, a branch setting).
        return "a setting of the remote held a password, so GitPerseus did not keep it";
      case "ChangedInSettings":
        // Set up git flow: the core's refusal is the whole sentence; here a phrase.
        return "change it in Git flow settings";
      case "NameOutsideRule":
        return "the remote's name is outside GitPerseus's name rule, so GitPerseus kept nothing to undo it by";
      case "SettingNotText":
        return "a setting of the remote is not text, so GitPerseus could not keep it as it is";
      case "UpstreamNotKept":
        return "the earlier upstream was not one GitPerseus can put back";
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
export function waitText(wait: Wait, kind: StepKind | null = null): string {
  if (wait === "StepAbove") return "undo the step above first";
  if (wait === "Push") return settingUnderPush(kind) ? "a push came after this setting; undo stops at the push" : "everything before the push is published; undo stops here";
  return `finish or abort the ${OP_NAME[wait.Operation]} first`;
}

/** What a timeline row says about its step; "" for the step Cmd+Z means. */
export function stateText(step: StepInfo): string {
  const undo = step.undo;
  if (undo === "Undone") return "undone";
  if (undo === "PartlyUndone") return "partly undone";
  if (undo === "CanBeUndone") return step.waiting ? waitText(step.waiting, step.kind) : "";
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

/** Why Cmd+Z cannot act, in the core's words; null when it can. `list` names the blocked step's kind. */
export function blockedText(target: UndoTarget, list: StepList | null = null): string | null {
  if ("Nothing" in target && target.Nothing) {
    return target.Nothing.older
      ? "Nothing to undo in this repository: older steps are not kept (only the newest 30)."
      : "Nothing to undo in this repository.";
  }
  if ("Blocked" in target && target.Blocked) {
    const block = target.Blocked.block;
    if (block === "Push") return settingUnderPush(kindOf(list, target.Blocked.number)) ? AFTER_SETTING : PUBLISHED;
    return `A ${OP_NAME[block.Operation]} is in progress. Abort it to go back to where it started, or finish it.`;
  }
  return null;
}

/**
 * The undo dialog's refusal: the core's sentence as given, except its push refusal above a
 * step that only changed a setting (the held target names it), which is not published.
 */
export function refusalText(refusal: string, list: StepList | null): string {
  if (refusal !== PUBLISHED) return refusal;
  const target = list?.target;
  const blocked = target && "Blocked" in target && target.Blocked && target.Blocked.block === "Push" ? target.Blocked.number : null;
  return blocked !== null && settingUnderPush(kindOf(list, blocked)) ? AFTER_SETTING : refusal;
}

/** A confirmation's reason that the write it asks about cannot be undone. */
export function coverText(reason: CannotUndo): string {
  if (reason === "NotSupported") return "undo is not supported in a repository with a sparse checkout or a split index";
  if (typeof reason === "object" && reason.TooLarge) return `the changes are too large to keep a copy (${reason.TooLarge.megabytes} MB)`;
  if (typeof reason === "object" && reason.TooManyFiles) return `the changes are too many files to keep a copy (${reason.TooManyFiles.files} files)`;
  if (typeof reason === "object" && reason.MadeDuringOperation) return `a ${OP_NAME[reason.MadeDuringOperation]} is in progress`;
  return cannotText(reason);
}
