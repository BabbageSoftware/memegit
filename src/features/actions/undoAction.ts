/**
 * The palette's Undo: what Cmd+Z would do in the repository, from the steps held for it
 * (`stepsOf`), so opening the palette asks the core for nothing. Running it opens the
 * undo dialog, which reads the plan; the row shows the first command the undo runs.
 */
import type { RepoId } from "../../ipc/bindings";
import { requestUndo, type StepList } from "../steps/store";
import { blockedText, targetLabel } from "../steps/words";
import type { Action } from "./types";

export function undoAction(repoId: RepoId, list: StepList | null, busy: string | null): Action {
  const target = list?.target ?? null;
  const label = target ? targetLabel(target) : null;
  const step = target && "Step" in target ? target.Step : undefined;
  return {
    kind: "run",
    id: "undo.newest",
    label: label ? `${label}…` : "Undo…",
    disabled: busy ?? (target ? blockedText(target, list) : null),
    preview: null,
    command: step?.first_command ?? null,
    run: () => requestUndo(repoId),
  };
}
