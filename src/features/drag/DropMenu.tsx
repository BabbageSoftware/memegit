/**
 * The menu a drop on the working row opens, at the pointer: named `X and B`, it holds the
 * actions of the pair, the reference and commit menus' own (labels, disabled reasons,
 * confirmations, undo). The item with the focus shows its ghost; closing the menu clears
 * it. What was dropped is held as it was when dropped.
 */
import { pairEntries } from "../actions/pairActions";
import { toMenuItem } from "../actions/types";
import { Menu } from "../menu/Menu";
import { oneLine } from "../oplog/text";
import { headName, type Workbench } from "../refs/actions";
import { useBusyTitle, useGhostOfFocus } from "../refs/RefMenu";
import { dragName, type DragSource } from "./drag";

type Props = {
  bench: Workbench;
  source: DragSource;
  x: number;
  y: number;
  onClose: () => void;
};

export function DropMenu({ bench, source, x, y, onClose }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const entries = pairEntries(bench, source, busy);
  const onItemFocus = useGhostOfFocus(bench.repoId, entries);
  const label = `${oneLine(dragName(source))} and ${oneLine(headName(bench.refs()?.head))}`;
  return <Menu label={label} x={x} y={y} items={entries.map(toMenuItem)} onClose={onClose} onItemFocus={onItemFocus} />;
}
