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

/** What the workspace hands the menu when a commit's menu is asked for. */
type Props = {
  /** The tab's workbench: its actions go through its write gate. */
  bench: Workbench;
  /** The commit the menu acts on, as captured when it opened. */
  commit: CommitTarget;
  /** Where the menu opens, in window coordinates. */
  x: number;
  y: number;
  /** The menu closed (`Menu` says what closes it): the owner unmounts it. */
  onClose: () => void;
  /** Turns Amend on in the commit box and shows the working changes; offered on HEAD's commit only. */
  onAmend?: () => void;
};

/** The commit's menu at (`x`, `y`): its entries, with `Amend last commit…` first on HEAD's commit when `onAmend` is given. */
export function CommitMenu({ bench, commit, x, y, onClose, onAmend }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const own = commitMenuEntries(bench, commit, busy);
  const entries: Entry[] = onAmend && headOid(bench.refs()) === commit.oid ? [amendAction(onAmend), "separator", ...own] : own;
  const items = entries.map((e) => (e === "separator" ? e : toMenuItem(e)));
  const onItemFocus = useGhostOfFocus(bench.repoId, entries);
  return <Menu label={`Commit ${short(commit.oid)}`} x={x} y={y} items={items} onClose={onClose} onItemFocus={onItemFocus} />;
}
