/**
 * Git flow's actions, defined once: the toolbar's `Git flow` menu and the palette build
 * from the same entries, under their own labels (`Start a feature…` in the menu,
 * `Git flow: start a feature…` in the palette). Each opens a dialog, so none has a
 * preview; each waits while a write of the repository runs, as the toolbar's buttons do.
 */
import type { FlowKind } from "../../ipc/bindings";
import type { Action, Entry } from "../actions/types";
import type { Workbench } from "../refs/actions";
import { FIRST_COMMIT, KIND_WORD, KINDS, flowOf, missingBranch, ready } from "./flow";

/** Set up, or the settings once set up (`flow.setup` both times); waits for a first commit. */
function setupAction(bench: Workbench, busy: string | null, label: string): Action {
  const head = bench.refs()?.head;
  const unborn = head !== undefined && "Unborn" in head && head.Unborn !== undefined;
  return {
    kind: "run",
    id: "flow.setup",
    label,
    disabled: busy ?? (unborn ? FIRST_COMMIT : null),
    preview: null,
    run: () => bench.openDialog({ kind: "FlowSetup" }),
  };
}

function startAction(bench: Workbench, busy: string | null, kind: FlowKind, label: string): Action {
  return {
    kind: "run",
    id: `flow.start.${KIND_WORD[kind]}`,
    label,
    disabled: busy,
    preview: null,
    run: () => bench.openDialog({ kind: "FlowStart", flow: kind }),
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
  return [
    ...KINDS.map((k) => startAction(bench, busy, k, `Start a ${KIND_WORD[k]}…`)),
    "separator",
    // Task 6: Finish feature NAME… goes here, when the current branch is a flow branch.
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
