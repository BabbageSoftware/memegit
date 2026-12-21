/**
 * The menu of one commit in the graph. The commit is captured when the menu opens, by
 * its id (never a row number), so the graph being replaced while the menu is open
 * never changes which commit it acts on.
 */
import { checkout, cherryPick, headName, reset, revert, short, type CommitTarget, type Workbench } from "../refs/actions";
import { useBusyTitle } from "../refs/RefMenu";
import { Menu, type MenuItem } from "../menu/Menu";

type Props = {
  bench: Workbench;
  commit: CommitTarget;
  x: number;
  y: number;
  onClose: () => void;
};

export function CommitMenu({ bench, commit, x, y, onClose }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const refs = bench.refs();
  const branch = headName(refs?.head);
  const unborn = refs !== null && "Unborn" in refs.head && refs.head.Unborn !== undefined;
  const id = short(commit.oid);
  const merge = commit.isMerge ? "memegit cannot do this with a merge commit: it needs a choice of parent" : undefined;
  const item = (i: Exclude<MenuItem, "separator">, why?: string): MenuItem =>
    busy ? { ...i, disabled: true, title: busy } : why ? { ...i, disabled: true, title: why } : i;
  const noHead = unborn ? "There is no commit on the current branch yet" : undefined;
  const items: MenuItem[] = [
    item({ label: `Cherry-pick ${id}`, title: `Applies ${id}'s changes on top of ${branch}`, onSelect: () => cherryPick(bench, commit) }, merge ?? noHead),
    item({ label: `Revert ${id}`, title: `Commits the opposite of ${id}'s changes on ${branch}`, onSelect: () => revert(bench, commit) }, merge ?? noHead),
    "separator",
    item({ label: `Reset ${branch} here: soft`, title: "Moves the branch; your changes stay, staged", onSelect: () => reset(bench, commit, "Soft") }, noHead),
    item({ label: `Reset ${branch} here: mixed`, title: "Moves the branch; your changes stay, unstaged", onSelect: () => reset(bench, commit, "Mixed") }, noHead),
    item({ label: `Reset ${branch} here: hard…`, danger: true, title: "Moves the branch and discards uncommitted changes", onSelect: () => reset(bench, commit, "Hard") }, noHead),
    "separator",
    item({ label: "New branch here…", onSelect: () => bench.openDialog({ kind: "CreateBranch", start: commit.oid, startLabel: id }) }),
    item({ label: `Check out ${id}`, title: "Detaches HEAD at this commit", onSelect: () => checkout(bench, commit.oid) }),
  ];
  return <Menu label={`Commit ${id}`} x={x} y={y} items={items} onClose={onClose} />;
}
