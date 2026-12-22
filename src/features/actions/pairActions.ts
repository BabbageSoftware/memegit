/**
 * What can be done with something dragged onto the working row and the current branch:
 * the reference menu's and the commit menu's own actions for it, picked by id, so their
 * labels, disabled reasons, confirmations and undo are the menus' own.
 */
import { commitMenuEntries } from "./commitActions";
import { refMenuEntries } from "./refActions";
import type { Action, Entry } from "./types";
import type { Workbench } from "../refs/actions";
import type { DragSource } from "../drag/drag";

/** The drop menu's actions, in its order. */
const REF_PAIR = ["ref.merge", "ref.rebase"];
const COMMIT_PAIR = ["commit.cherryPick", "commit.revert", "commit.reset.soft", "commit.reset.mixed", "commit.reset.hard"];

/** The actions for `source` and the current branch, in the drop menu's order; disabled ones included. */
export function pairEntries(bench: Workbench, source: DragSource, busy: string | null): Action[] {
  const entries: Entry[] =
    source.kind === "Ref" ? refMenuEntries(bench, source.target, busy) : commitMenuEntries(bench, source.commit, busy);
  const order = source.kind === "Ref" ? REF_PAIR : COMMIT_PAIR;
  const actions: Action[] = [];
  for (const id of order) {
    const action = entries.find((e): e is Action => e !== "separator" && e.id === id);
    if (action) actions.push(action);
  }
  return actions;
}
