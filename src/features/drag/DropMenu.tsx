/**
 * The menu a drop opens, at the pointer: named `X and B`, X being what was dragged (a run
 * of N commits is `N commits`) and B the branch dropped on (the current one for the working
 * row), it holds the actions of the pair. On the working row and the current branch's name
 * they are the reference, commit and run menus' own (labels,
 * disabled reasons, confirmations, undo); on another branch, each switches to it first
 * (`pairActions.ts`); on a remote branch, a local branch is pushed there. The item with the focus shows its ghost, when it has one; closing
 * the menu clears it. What was dropped, and where, is held as it was when dropped.
 */
import { dropEntries } from "../actions/pairActions";
import { toMenuItem } from "../actions/types";
import { Menu } from "../menu/Menu";
import { oneLine } from "../oplog/text";
import { headName, type Workbench } from "../refs/actions";
import { useBusyTitle, useGhostOfFocus } from "../refs/RefMenu";
import { dragName, type DragSource, type DropAt } from "./drag";

type Props = {
  bench: Workbench;
  source: DragSource;
  at: DropAt;
  x: number;
  y: number;
  onClose: () => void;
};

export function DropMenu({ bench, source, at, x, y, onClose }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const target = at.kind === "Working" ? undefined : { name: at.name };
  const entries = dropEntries(bench, source, busy, at);
  const onItemFocus = useGhostOfFocus(bench.repoId, entries);
  const label = `${oneLine(dragName(source))} and ${oneLine(target?.name ?? headName(bench.refs()?.head))}`;
  return <Menu label={label} x={x} y={y} items={entries.map(toMenuItem)} onClose={onClose} onItemFocus={onItemFocus} />;
}
