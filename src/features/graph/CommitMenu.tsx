/**
 * The menu of one commit in the graph. The commit is captured when the menu opens, by
 * its id (never a row number), so the graph being replaced while the menu is open
 * never changes which commit it acts on.
 *
 * The item with the focus shows its ghost (cherry-pick, revert, reset); closing the menu
 * clears it.
 */
import { commitMenuEntries } from "../actions/commitActions";
import { toMenuItem } from "../actions/types";
import { short, type CommitTarget, type Workbench } from "../refs/actions";
import { useBusyTitle, useGhostOfFocus } from "../refs/RefMenu";
import { Menu } from "../menu/Menu";

type Props = {
  bench: Workbench;
  commit: CommitTarget;
  x: number;
  y: number;
  onClose: () => void;
};

export function CommitMenu({ bench, commit, x, y, onClose }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const entries = commitMenuEntries(bench, commit, busy);
  const items = entries.map((e) => (e === "separator" ? e : toMenuItem(e)));
  const onItemFocus = useGhostOfFocus(bench.repoId, entries);
  return <Menu label={`Commit ${short(commit.oid)}`} x={x} y={y} items={items} onClose={onClose} onItemFocus={onItemFocus} />;
}
