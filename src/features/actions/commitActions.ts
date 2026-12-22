/**
 * What can be done with one commit, as the commit menu offers it. The commit is
 * captured by its id (never a row number). Why an item is disabled, in order: a write
 * is running, the commit is a merge (cherry-pick and revert), there is no commit on the
 * current branch yet.
 */
import { checkout, cherryPick, headName, reset, revert, short, type CommitTarget, type Workbench } from "../refs/actions";
import { oneLine } from "../oplog/text";
import type { Action, Entry } from "./types";

type Item = Omit<Action, "kind" | "disabled">;

export function commitMenuEntries(bench: Workbench, commit: CommitTarget, busy: string | null): Entry[] {
  const refs = bench.refs();
  // In titles, shown as repository text.
  const branch = headName(refs?.head);
  const shown = oneLine(branch);
  const unborn = refs !== null && "Unborn" in refs.head && refs.head.Unborn !== undefined;
  const id = short(commit.oid);
  const merge = commit.isMerge ? "memegit cannot do this with a merge commit: it needs a choice of parent" : null;
  const noHead = unborn ? "There is no commit on the current branch yet" : null;
  const item = (i: Item, why: string | null = null): Action => ({ kind: "run", disabled: busy ?? why, ...i });
  return [
    item(
      {
        id: "commit.cherryPick",
        label: `Cherry-pick ${id}`,
        title: `Applies ${id}'s changes on top of ${shown}`,
        preview: "CherryPick",
        run: () => cherryPick(bench, commit),
      },
      merge ?? noHead,
    ),
    item(
      {
        id: "commit.revert",
        label: `Revert ${id}`,
        title: `Commits the opposite of ${id}'s changes on ${shown}`,
        preview: "Revert",
        run: () => revert(bench, commit),
      },
      merge ?? noHead,
    ),
    "separator",
    item(
      {
        id: "commit.reset.soft",
        label: `Reset ${branch} here: soft`,
        title: "Moves the branch; your changes stay, staged",
        preview: "ResetSoft",
        run: () => reset(bench, commit, "Soft"),
      },
      noHead,
    ),
    item(
      {
        id: "commit.reset.mixed",
        label: `Reset ${branch} here: mixed`,
        title: "Moves the branch; your changes stay, unstaged",
        preview: "ResetMixed",
        run: () => reset(bench, commit, "Mixed"),
      },
      noHead,
    ),
    item(
      {
        id: "commit.reset.hard",
        label: `Reset ${branch} here: hard…`,
        danger: true,
        title: "Moves the branch and discards uncommitted changes",
        preview: "ResetHard",
        run: () => reset(bench, commit, "Hard"),
      },
      noHead,
    ),
    "separator",
    item({
      id: "commit.branch",
      label: "New branch here…",
      preview: "BranchCreateSwitch",
      run: () => bench.openDialog({ kind: "CreateBranch", start: commit.oid, startLabel: id }),
    }),
    item({
      id: "commit.checkout",
      label: `Check out ${id}`,
      title: "Detaches HEAD at this commit",
      preview: "CheckoutDetached",
      run: () => checkout(bench, commit.oid),
    }),
  ];
}
