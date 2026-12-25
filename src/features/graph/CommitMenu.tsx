/**
 * The menu of one commit in the graph. The commit is captured when the menu opens, by
 * its id (never a row number), so the graph being replaced while the menu is open
 * never changes which commit it acts on.
 *
 * The item with the focus shows its ghost (cherry-pick, revert, reset); closing the menu
 * clears it.
 *
 * The menu of the commit HEAD points at, as the references were last read, starts with
 * `Amend last commit…`: the palette's `changes.amend` (same words, same preview), which
 * opens the working changes with Amend on. It is added here, not to `commitMenuEntries`,
 * so the palette, which lists the selected commit's entries too, never has it twice.
 */
import { amendAction } from "../actions/repoActions";
import { commitMenuEntries } from "../actions/commitActions";
import { toMenuItem, type Entry } from "../actions/types";
import { headOid, short, type CommitTarget, type Workbench } from "../refs/actions";
import { useBusyTitle } from "../actions/busyTitle";
import { useGhostOfFocus } from "../refs/RefMenu";
import { Menu } from "../menu/Menu";

type Props = {
  bench: Workbench;
  commit: CommitTarget;
  x: number;
  y: number;
  onClose: () => void;
  /** Turns Amend on in the commit box and shows the working changes; offered on HEAD's commit only. */
  onAmend?: () => void;
};

export function CommitMenu({ bench, commit, x, y, onClose, onAmend }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const own = commitMenuEntries(bench, commit, busy);
  const entries: Entry[] = onAmend && headOid(bench.refs()) === commit.oid ? [amendAction(onAmend), "separator", ...own] : own;
  const items = entries.map((e) => (e === "separator" ? e : toMenuItem(e)));
  const onItemFocus = useGhostOfFocus(bench.repoId, entries);
  return <Menu label={`Commit ${short(commit.oid)}`} x={x} y={y} items={items} onClose={onClose} onItemFocus={onItemFocus} />;
}
