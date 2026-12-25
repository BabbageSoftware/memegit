/**
 * What can be done with a run of commits (two or more along one line of first parents),
 * as the run menu, a run dropped on a branch and the palette offer it. The run is captured
 * by its commit ids, newest first, never by row numbers; the entries act on the commits it
 * holds, whether or not the 200-commit limit cut it.
 *
 * The entries are disabled only for what the interface knows; anything else is refused by
 * the core or by the interactive rebase dialog. Why, first that applies: a write is
 * running; for cherry-pick, the run holds a merge, then there is no commit on the current
 * branch yet; for squash, drop and rebase, no commit yet, HEAD detached, the run holds a
 * merge, and for drop, the run's newest commit is the current branch's tip.
 */
import { cherryPickRun, headName, type DialogRequest, type Workbench } from "../refs/actions";
import { DETACHED, detached, HOLDS_MERGE } from "../rebase/open";
import { holdsMerge, idsOf, oldest, type Run } from "../graph/run";
import { copyText } from "../clipboard/copy";
import { oneLine } from "../oplog/text";
import { isUnborn } from "../status/head";
import type { RebasePreset } from "../rebase/plan";
import { NO_HEAD } from "./commitActions";
import type { Action, Entry } from "./types";

/** An entry before `item` adds its kind and its disabled reason. */
type Item = Omit<Action, "kind" | "disabled">;

/** Why a run holding a merge cannot be cherry-picked. */
export const RUN_HOLDS_MERGE = "These commits include a merge.";
/** Why the newest commits of the current branch are not dropped. */
export const newestOfBranch = (branch: string) => `These are the newest commits of ${branch}. Reset ${branch} to the commit below them instead.`;

/**
 * The run menu's entries for `run`, in its order, separators included; the palette lists them
 * while a run is selected, and the drop menu takes the cherry-pick. Cherry-pick writes
 * through the write gate; squash, drop and the rebase open the interactive rebase dialog,
 * which writes when confirmed there; copy puts the ids on the clipboard. Labels hold no repository text; tips put the branch's
 * name through `oneLine`.
 */
export function runMenuEntries(bench: Workbench, run: Run, busy: string | null): Entry[] {
  const refs = bench.refs();
  const head = refs?.head;
  const branch = headName(head);
  // In titles and sentences, shown as repository text.
  const shown = oneLine(branch);
  const n = run.commits.length;
  const unborn = isUnborn(head);
  const noHead = unborn ? NO_HEAD : null;
  const merge = holdsMerge(run);
  const ids = idsOf(run);
  const tip = head !== undefined && "Branch" in head && head.Branch !== undefined ? (refs?.locals.find((l) => l.name === head.Branch)?.oid ?? null) : null;
  const rebaseWhy = noHead ?? (detached(head) ? DETACHED : null) ?? (merge ? HOLDS_MERGE : null);
  const item = (i: Item, why: string | null = null): Action => ({ kind: "run", disabled: busy ?? why, ...i });
  const rebase = (preset?: RebasePreset) => {
    const request: DialogRequest = { kind: "RebaseInteractive", from: { Commit: oldest(run).oid }, ontoName: null };
    bench.openDialog(preset ? { ...request, preset } : request);
  };
  return [
    item(
      {
        id: "run.cherryPick",
        label: `Cherry-pick ${n} commits`,
        title: `Applies these ${n} commits on top of ${shown}, oldest first`,
        preview: "CherryPickRun",
        run: () => cherryPickRun(bench, run),
      },
      (merge ? RUN_HOLDS_MERGE : null) ?? noHead,
    ),
    "separator",
    item(
      {
        id: "run.squash",
        label: `Squash ${n} commits…`,
        title: `Joins these ${n} commits into one. Opens the interactive rebase to edit the message.`,
        preview: "RebaseInteractive",
        run: () => rebase({ action: "Squash", ids: ids.slice(0, -1) }),
      },
      rebaseWhy,
    ),
    item(
      {
        id: "run.drop",
        label: `Drop ${n} commits…`,
        title: `Removes these ${n} commits from ${shown}. Opens the interactive rebase to confirm.`,
        preview: "RebaseInteractive",
        run: () => rebase({ action: "Drop", ids }),
      },
      rebaseWhy ?? (tip !== null && tip === ids[0] ? newestOfBranch(shown) : null),
    ),
    item(
      {
        id: "run.rebaseInteractive",
        label: "Rebase interactively from here…",
        title: `Reorders, rewords, squashes or drops the oldest of these commits and every later one of ${shown}`,
        preview: "RebaseInteractive",
        run: () => rebase(),
      },
      rebaseWhy,
    ),
    "separator",
    // Copying writes nothing to the repository: never disabled, not even while a write runs.
    { kind: "run", id: "run.copyIds", label: `Copy ${n} commit ids`, disabled: null, preview: null, run: () => void copyText(ids.join("\n")) },
  ];
}
