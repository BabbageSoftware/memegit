/**
 * Git flow's actions, defined once: the toolbar's `Git flow` menu and the palette build
 * from the same entries, under their own labels (`Start a feature…` in the menu,
 * `Git flow: start a feature…` in the palette). Each opens a dialog and has the preview of
 * the write that dialog runs, as `remote.add` has `RemoteAdd`: set up and its settings
 * `FlowConfig`, a start `BranchCreateSwitchNoTrack`. A finish is several writes, each shown as its
 * own step, so it has none. Each waits while a write of the repository runs, as the
 * toolbar's buttons do. `Finish feature NAME…` is the same entry in a flow branch's menu
 * and in the toolbar's.
 */
import type { FlowKind } from "../../ipc/bindings";
import type { Action, Entry } from "../actions/types";
import { currentStatus } from "../changes/statusStore";
import { headName, type Workbench } from "../refs/actions";
import { isUnborn } from "../status/head";
import { checkedOutAt } from "../worktrees/worktrees";
import { finishBlocked } from "./finish";
import { FIRST_COMMIT, KIND_WORD, KINDS, flowOf, kindOf, missingBranch, ready } from "./flow";

/** Set up, or the settings once set up (`flow.setup` both times); waits for a first commit. */
function setupAction(bench: Workbench, busy: string | null, label: string): Action {
  const head = bench.refs()?.head;
  const unborn = isUnborn(head);
  return {
    kind: "run",
    id: "flow.setup",
    label,
    disabled: busy ?? (unborn ? FIRST_COMMIT : null),
    preview: "FlowConfig",
    run: () => bench.openDialog({ kind: "FlowSetup" }),
  };
}

/** `Start a feature…` (release, hotfix) under `label`: opens the start dialog of `kind`; waits while a write runs. */
function startAction(bench: Workbench, busy: string | null, kind: FlowKind, label: string): Action {
  return {
    kind: "run",
    id: `flow.start.${KIND_WORD[kind]}`,
    label,
    disabled: busy,
    // The start dialog's write: `Create branch and switch`.
    preview: "BranchCreateSwitchNoTrack",
    run: () => bench.openDialog({ kind: "FlowStart", flow: kind }),
  };
}

/**
 * `Finish feature NAME…` (release, hotfix) for local branch `branch`, or null when it is not
 * a flow branch. Waits while a write runs; refused, with the reason, when the branch is
 * checked out in another worktree or `finishBlocked` says so. Opens the finish dialog.
 */
export function finishAction(bench: Workbench, branch: string, busy: string | null): Action | null {
  const refs = bench.refs();
  const kind = kindOf(flowOf(refs), branch);
  if (kind === null) return null;
  const elsewhere = refs?.locals.find((b) => b.name === branch)?.worktree ?? null;
  return {
    kind: "run",
    id: "flow.finish",
    label: `Finish ${KIND_WORD[kind.kind]} ${kind.name}…`,
    disabled: busy ?? (elsewhere !== null ? checkedOutAt(elsewhere) : finishBlocked(refs, currentStatus(bench.repoId))),
    preview: null,
    run: () => bench.openDialog({ kind: "FlowFinish", branch }),
  };
}

/** The toolbar's `Git flow` menu: set up; or the missing branch and the settings; or the starts and the settings. */
export function flowMenuEntries(bench: Workbench, busy: string | null): Entry[] {
  const flow = flowOf(bench.refs());
  const missing = missingBranch(flow);
  if (missing !== null) {
    const label = `Git flow names a branch that does not exist: ${missing}`;
    return [{ kind: "run", id: "flow.missing", label, disabled: busy ?? label, preview: null, run: () => {} }, setupAction(bench, busy, "Git flow settings…")];
  }
  if (!ready(flow)) return [setupAction(bench, busy, "Set up git flow…")];
  const head = bench.refs()?.head;
  const onBranch = head !== undefined && "Branch" in head && head.Branch !== undefined;
  const finish = onBranch ? finishAction(bench, headName(head), busy) : null;
  return [
    ...KINDS.map((k) => startAction(bench, busy, k, `Start a ${KIND_WORD[k]}…`)),
    "separator",
    ...(finish ? [finish] : []),
    setupAction(bench, busy, "Git flow settings…"),
  ];
}

/** The palette's: `flow.setup` always, the three starts once git flow is ready. */
export function flowPalette(bench: Workbench, busy: string | null): Action[] {
  const flow = flowOf(bench.refs());
  const setUp = ready(flow) || missingBranch(flow) !== null;
  return [
    setupAction(bench, busy, setUp ? "Git flow: settings…" : "Git flow: set up…"),
    ...(ready(flow) ? KINDS.map((k) => startAction(bench, busy, k, `Git flow: start a ${KIND_WORD[k]}…`)) : []),
  ];
}
