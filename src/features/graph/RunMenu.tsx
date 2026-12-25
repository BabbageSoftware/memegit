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

type Props = {
  bench: Workbench;
  run: Run;
  x: number;
  y: number;
  onClose: () => void;
};

export function RunMenu({ bench, run, x, y, onClose }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const items = runMenuEntries(bench, run, busy).map((e) => (e === "separator" ? e : toMenuItem(e)));
  return <Menu label={`${run.commits.length} commits`} x={x} y={y} items={items} onClose={onClose} />;
}
