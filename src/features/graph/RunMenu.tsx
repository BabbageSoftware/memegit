/**
 * The menu of a run of commits in the graph, named `N commits`. The run is captured when
 * the menu opens, by its commit ids (never row numbers), so the graph being replaced
 * while the menu is open never changes which commits it acts on. No entry has a ghost.
 */
import { runMenuEntries } from "../actions/runActions";
import { toMenuItem } from "../actions/types";
import type { Workbench } from "../refs/actions";
import { useBusyTitle } from "../actions/busyTitle";
import { Menu } from "../menu/Menu";
import type { Run } from "./run";

/** What the workspace hands the menu when a run's menu is asked for. */
type Props = {
  /** The tab's workbench: its actions go through its write gate. */
  bench: Workbench;
  /** The run the menu acts on, as captured when it opened. */
  run: Run;
  /** Where the menu opens, in window coordinates. */
  x: number;
  y: number;
  /** The menu closed (`Menu` says what closes it): the owner unmounts it. */
  onClose: () => void;
};

/** The run's menu at (`x`, `y`), named by its number of commits. */
export function RunMenu({ bench, run, x, y, onClose }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const items = runMenuEntries(bench, run, busy).map((e) => (e === "separator" ? e : toMenuItem(e)));
  return <Menu label={`${run.commits.length} commits`} x={x} y={y} items={items} onClose={onClose} />;
}
