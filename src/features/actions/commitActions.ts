/**
 * What can be done with one commit, as the commit menu offers it; the palette lists the
 * same entries for the selected commit, and the drop menu picks its cherry-pick, revert and
 * resets by id (`pairActions.ts`). The commit is captured by its id (never a row number).
 * Why an item is disabled, in order: a write is running, the commit is a merge (cherry-pick
 * and revert), there is no commit on the current branch yet; `Reset BRANCH here…` and the
 * interactive rebase also when HEAD is detached, and the rebase then when the commit is a
 * merge. `Open on GitHub` comes last, only while the active remote is on GitHub.
 *
 * Cherry-pick, revert, the soft and mixed resets and the checkout write through the write gate
 * (`refs/actions.ts`). `Reset BRANCH here…` opens the reset dialog, which asks what happens to
 * the work the reset would lose; `New branch here…` and the interactive rebase open theirs;
 * `Open on GitHub` asks the core to open the page.
 */
import { checkout, cherryPick, headName, openReset, reset, revert, short, type CommitTarget, type Workbench } from "../refs/actions";
import { DETACHED, detached, HOLDS_MERGE } from "../rebase/open";
import { oneLine } from "../oplog/text";
import { isUnborn } from "../status/head";
import type { ForecastKind } from "../../ipc/bindings";
import { commitOpen } from "../github/githubActions";
import type { Action, CommitPicker, Entry, GhostAsk } from "./types";

/** An entry before `item` adds its kind and its disabled reason. */
type Item = Omit<Action, "kind" | "disabled">;

/** Why nothing can be done to the current branch's history yet. */
export const NO_HEAD = "There is no commit on the current branch yet";

/** Why `Reset BRANCH here…` is disabled on a detached HEAD: the core's own refusal (`NOT_ON_BRANCH`). */
export const NOT_ON_BRANCH = "HEAD is not on a branch. Switch to a branch to reset it.";

/** Why cherry-pick and revert are disabled for a merge commit. */
export const MERGE_COMMIT = "GitPerseus cannot do this with a merge commit: it needs a choice of parent";

/**
 * The commit menu's entries for `commit`, in its order, separators included; `busy` (the
 * write gate's reason, or null) disables every entry but `Open on GitHub`. Labels hold the
 * current branch's name as it is (the menu and the palette show them through `oneLine`);
 * the tips put it through `oneLine` here.
 */
export function commitMenuEntries(bench: Workbench, commit: CommitTarget, busy: string | null): Entry[] {
  const refs = bench.refs();
  // In titles, shown as repository text.
  const branch = headName(refs?.head);
  const shown = oneLine(branch);
  const unborn = isUnborn(refs?.head);
  const id = short(commit.oid);
  const merge = commit.isMerge ? MERGE_COMMIT : null;
  const noHead = unborn ? NO_HEAD : null;
  const item = (i: Item, why: string | null = null): Action => ({ kind: "run", disabled: busy ?? why, ...i });
  const ask = (kind: ForecastKind): GhostAsk => ({ kind, rev: commit.oid, name: id, branch });
  // Open on GitHub, last: only when the active remote is a GitHub one.
  const onGithub = commitOpen(bench, commit.oid);
  return [
    item(
      {
        id: "commit.cherryPick",
        label: `Cherry-pick ${id}`,
        title: `Applies ${id}'s changes on top of ${shown}`,
        preview: "CherryPick",
        run: () => cherryPick(bench, commit),
        ghost: ask("CherryPick"),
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
        ghost: ask("Revert"),
      },
      merge ?? noHead,
    ),
    "separator",
    item(
      {
        id: "commit.reset.ask",
        label: `Reset ${branch} here…`,
        title: "Moves the branch; asks what happens to your work",
        preview: "ResetHard",
        run: () => openReset(bench, commit.oid, id),
        ghost: ask("Reset"),
      },
      noHead ?? (detached(refs?.head) ? NOT_ON_BRANCH : null),
    ),
    item(
      {
        id: "commit.reset.soft",
        label: `Reset ${branch} here: soft`,
        title: "Moves the branch; your changes stay, staged",
        preview: "ResetSoft",
        run: () => reset(bench, commit, "Soft"),
        ghost: ask("Reset"),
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
        ghost: ask("Reset"),
      },
      noHead,
    ),
    item(
      {
        id: "commit.rebaseInteractive",
        label: "Rebase interactively from here…",
        title: `Reorders, rewords, squashes or drops this commit and every later one of ${shown}`,
        preview: "RebaseInteractive",
        run: () => bench.openDialog({ kind: "RebaseInteractive", from: { Commit: commit.oid }, ontoName: null }),
      },
      noHead ?? (detached(refs?.head) ? DETACHED : null) ?? (commit.isMerge ? HOLDS_MERGE : null),
    ),
    "separator",
    item({
      id: "commit.branch",
      label: "New branch here…",
      preview: "BranchCreateSwitchNoTrack",
      run: () => bench.openDialog({ kind: "CreateBranch", start: commit.oid, startLabel: id }),
    }),
    item({
      id: "commit.checkout",
      label: `Check out ${id}`,
      title: "Detaches HEAD at this commit",
      preview: "CheckoutDetached",
      run: () => checkout(bench, commit.oid),
    }),
    ...(onGithub ? (["separator", onGithub] as Entry[]) : []),
  ];
}

/**
 * The palette's `rebase.interactive`: choose a commit of the current branch, then open the
 * interactive rebase dialog from it, as the commit menu's `Rebase interactively from here…`.
 */
export function commitPickers(bench: Workbench, busy: string | null): CommitPicker[] {
  const refs = bench.refs();
  const head = refs?.head;
  const unborn = isUnborn(head);
  if (unborn) return [];
  const branch = headName(head);
  return [
    {
      kind: "pickCommit",
      id: "rebase.interactive",
      label: `Rebase ${branch} interactively from…`,
      stepTitle: `Rebase ${branch} interactively from: choose a commit`,
      disabled: busy ?? (detached(head) ? DETACHED : null),
      preview: "RebaseInteractive",
      forCommit: (c) => ({
        kind: "run",
        id: "rebase.interactive",
        label: `${short(c.id)} ${c.subject}`,
        disabled: busy,
        preview: "RebaseInteractive",
        run: () => bench.openDialog({ kind: "RebaseInteractive", from: { Commit: c.id }, ontoName: null }),
      }),
    },
  ];
}
