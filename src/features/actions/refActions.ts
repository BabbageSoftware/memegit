/**
 * What can be done with one reference (a local branch, a remote branch, a tag, a stash
 * entry) or a remote's own line, as the reference menu offers it, and the palette's
 * pickers that choose the reference (or the remote) first and then run the menu's own
 * item for it.
 *
 * The reference is captured when the entries are built (its name, its commit, its
 * stash index and commit); revisions go to the core as full reference names, so a
 * branch and a tag of the same name are never confused.
 *
 * Read by the reference menu, the palette (its pickers, and a reference row's own entries),
 * the drop menu (merge and rebase, `pairActions.ts`) and a double-click on a reference
 * (`switchOnDoubleClick`). Among the entries that write through the write gate: switches,
 * merges, rebases, checkouts, stash entries, fetches, pulls, pushes, making a remote the
 * active one and removing an upstream (`refs/actions.ts`, `remotes/ops.ts`); dropping a stash
 * asks a confirmation first, and deleting a branch asks one only when Git refuses it as not
 * merged (a branch checked out in a linked worktree opens that worktree's removal dialog
 * instead). Among the entries that open a dialog: renames, the remote's address and removal,
 * deleting a remote branch, new branches, new worktrees, removing a worktree, the interactive
 * rebase, `Reset BRANCH to NAME…` (the reset dialog), Set upstream…, Fork on GitHub…, Create pull request…, a git flow finish and
 * Priority branches…; Open in a tab and Open its worktree open a tab. The
 * priority entries change the app's setting, not the repository.
 *
 * Labels hold reference names as they are, except a remote's own line's and `Delete
 * REMOTE/NAME…`, which put them through `oneLine` here; the menu and the palette show every
 * label through `oneLine`.
 */
import {
  checkout,
  deleteBranch,
  headName,
  headOid,
  mergeInto,
  openReset,
  rebaseOnto,
  setActiveRemote,
  stashApply,
  stashDrop,
  stashPop,
  switchTo,
  write,
  type Workbench,
} from "../refs/actions";
import { commands } from "../../ipc/bindings";
import { notifyBusy } from "../layout/gatedWrite";
import { writeInFlight } from "../layout/writeGate";
import { fullName, type RefTarget } from "../refs/target";
import { checkedOutAt, goneText, HERE, lockedText, mainBranchText, openWorktree, SHOWN_HERE, worktreeAt, type WorktreeTarget } from "../worktrees/worktrees";
import { oneLine } from "../oplog/text";
import { isUnborn } from "../status/head";
import { MAX_PRIORITY, NO_PLACE, isPattern, placedOf, priorityOf, setPriority } from "../priority/priority";
import { mergePreview } from "../settings/fastForward";
import { finishAction } from "../flow/flowActions";
import { flowOf, kindOf, ready } from "../flow/flow";
import { fetchRemoteRepo, pushTagRepo } from "../remotes/ops";
import { remoteOf } from "../refs/remoteOf";
import { pullEntry } from "../pulls/entry";
import type { WorkspaceContext } from "./context";
import { DETACHED, detached } from "../rebase/open";
import { NOT_ON_BRANCH } from "./commitActions";
import { branchRemoteActions, remoteDisabled, upstreamActions } from "./repoActions";
import { localBranchOpen, remoteBranchOpen, remoteGithubEntries } from "../github/githubActions";
import type { Action, Entry, RefPicker } from "./types";
import type { CoreError } from "../../ipc/bindings";
import { accessMarkOf, openAccessPage, openAppAccess } from "../github/access";
import { GRANT_ACCESS, accessButton } from "../github/sentences";
import { notifyError } from "../oplog/Notice";

/**
 * The access finding's items on remote `name`'s menu (`Grant access on GitHub…`, or the
 * finding's own button; for a read-only finding `Grant access on GitHub…` too), while the
 * core holds one for it: each opens a page the core builds. Not writes: never disabled by
 * one running.
 */
function accessEntries(bench: Workbench, name: string): Action[] {
  const mark = accessMarkOf(bench.repoId, name);
  if (mark === null) return [];
  const onError = (e: CoreError) => notifyError(e);
  const entries: Action[] = [
    {
      kind: "run",
      id: "remote.githubAccess",
      label: `${accessButton(mark.finding)}…`,
      disabled: null,
      preview: null,
      run: () => openAccessPage(mark, onError),
    },
  ];
  if (mark.finding === "ReadOnly") {
    entries.push({
      kind: "run",
      id: "remote.githubGrantAccess",
      label: `${GRANT_ACCESS}…`,
      disabled: null,
      preview: null,
      run: () => openAppAccess(onError),
    });
  }
  return entries;
}

/** An entry before `w` adds its kind and its disabled reason. */
type Item = Omit<Action, "kind" | "disabled">;

/** The reference menu's entries for `target`, in its order; `busy` disables each. */
export function refMenuEntries(bench: Workbench, target: RefTarget, busy: string | null): Entry[] {
  const refs = bench.refs();
  const head = refs?.head;
  const current = headName(head);
  const unborn = isUnborn(head);
  const w = (item: Item): Action => ({ kind: "run", disabled: busy, ...item });

  if (target.kind === "RemoteRepo") {
    const { name } = target;
    return [
      {
        kind: "run",
        id: "remote.setActive",
        label: `Make ${oneLine(name)} the active remote`,
        disabled: busy ?? (refs?.active_remote === name ? `${oneLine(name)} is the active remote` : null),
        preview: "RemoteSetActive",
        run: () => setActiveRemote(bench, name),
      },
      w({ id: "remote.fetchOne", label: `Fetch ${oneLine(name)}`, preview: "Fetch", run: () => void fetchRemoteRepo(bench.repoId, name) }),
      w({ id: "remote.rename", label: `Rename ${oneLine(name)}…`, preview: "RemoteRename", run: () => bench.openDialog({ kind: "RenameRemote", name }) }),
      w({ id: "remote.setAddress", label: "Change address…", preview: "RemoteSetAddress", run: () => bench.openDialog({ kind: "RemoteAddress", name }) }),
      w({ id: "remote.remove", label: `Remove ${oneLine(name)}…`, danger: true, preview: "RemoteRemove", run: () => bench.openDialog({ kind: "RemoveRemote", name }) }),
      // Open on GitHub and Fork on GitHub…, on a remote whose address is on github.com; and
      // the access finding's button, on a remote GitPerseus's sign-in cannot reach.
      ...withSeparator([...accessEntries(bench, name), ...remoteGithubEntries(bench, name, busy)]),
    ];
  }

  if (target.kind === "Worktree") return worktreeEntries(bench, target, busy);

  if (target.kind === "Stash") {
    const { index, oid, message } = target;
    return [
      w({
        id: "stash.apply",
        label: `Apply stash ${index}`,
        title: "Restores its changes and keeps the stash",
        preview: "StashApply",
        run: () => stashApply(bench, index, oid),
      }),
      w({
        id: "stash.pop",
        label: `Pop stash ${index}`,
        title: "Restores its changes and drops the stash, unless they conflict",
        preview: "StashPop",
        run: () => stashPop(bench, index, oid),
      }),
      "separator",
      w({ id: "stash.drop", label: `Drop stash ${index}…`, danger: true, preview: "StashDrop", run: () => stashDrop(bench, index, oid, message) }),
    ];
  }

  const { name, oid } = target;
  const full = fullName(target)!;
  const newBranch = w({
    id: "ref.branch",
    label: `New branch from ${name}…`,
    preview: "BranchCreateSwitchNoTrack",
    run: () => bench.openDialog({ kind: "CreateBranch", start: full, startLabel: name }),
  });
  const bringIn: Action[] = unborn
    ? []
    : [
        w({
          id: "ref.merge",
          label: `Merge ${name} into ${current}`,
          preview: mergePreview(),
          run: () => mergeInto(bench, full, name),
          ghost: { kind: "Merge", rev: full, name, branch: current },
        }),
        w({
          id: "ref.rebase",
          label: `Rebase ${current} onto ${name}`,
          preview: "Rebase",
          run: () => rebaseOnto(bench, full, name),
          ghost: { kind: "Rebase", rev: full, name, branch: current },
        }),
        {
          kind: "run",
          id: "ref.rebaseInteractive",
          label: `Rebase interactively onto ${name}…`,
          disabled: busy ?? (detached(head) ? DETACHED : null),
          preview: "RebaseInteractive",
          run: () => bench.openDialog({ kind: "RebaseInteractive", from: { Onto: full }, ontoName: name }),
        },
        ...resetToEntry(bench, name, oid, busy),
      ];
  const rename = () =>
    w({ id: "ref.rename", label: `Rename ${name}…`, preview: "BranchRename", run: () => bench.openDialog({ kind: "RenameBranch", name, oid }) });

  // Create pull request…, after the pushes: on the current branch, and on a branch of the
  // remote pull requests belong to (`pullsRemote`: the current branch's upstream's remote,
  // else the active remote), or a local one with a counterpart there, as the target.
  const pr = pullEntry(bench, target, busy);
  const pullRequest: Action[] = pr ? [pr] : [];
  // Open on GitHub, after it: a remote branch of a GitHub remote, a local branch whose
  // upstream is on one.
  const onGithub = target.kind === "Local" ? localBranchOpen(bench, name) : target.kind === "Remote" ? remoteBranchOpen(bench, name) : null;
  if (onGithub) pullRequest.push(onGithub);

  if (target.kind === "Local") {
    // Pull NAME and Push NAME, on the current branch too; then Set upstream… (and Remove upstream).
    const remote = branchRemoteActions(bench, name, busy);
    const upstream = upstreamActions(bench, name, busy);
    // Finish feature NAME… on a flow branch, before the priority entries, in each shape.
    const finish = finishAction(bench, name, busy);
    const priority: Entry[] = [...(finish ? ["separator" as const, finish] : []), ...priorityEntries(bench, name)];
    if (target.isHead) return [...remote, ...upstream, ...pullRequest, "separator", newBranch, rename(), ...priority];
    // Checked out in another worktree, as the references read says: known before Git runs.
    const elsewhere = refs?.locals.find((b) => b.name === name)?.worktree ?? null;
    const there = elsewhere === null ? null : worktreeAt(refs, elsewhere);
    if (elsewhere !== null) {
      // In a linked worktree: deleting it removes that worktree too, in its dialog. In the
      // main one (seen from a linked worktree's tab): refused, as the core would.
      const deleteEntry: Action =
        there?.is_main ?
          { ...w({ id: "ref.delete", label: `Delete ${name}`, danger: true, preview: "BranchDelete", run: () => {} }), disabled: busy ?? mainBranchText(name, elsewhere) }
        : w({
            id: "ref.delete",
            label: `Delete ${name}`,
            danger: true,
            preview: "WorktreeRemove",
            run: () => bench.openDialog({ kind: "RemoveWorktree", path: elsewhere, from: "Branch", branch: name }),
          });
      // Pull NAME would move the branch under that worktree's files: pulled there instead.
      const [pull, push] = remote;
      return [
        { ...w({ id: "ref.switch", label: `Switch to ${name}`, preview: "SwitchLocal", run: () => {} }), disabled: checkedOutAt(elsewhere) },
        {
          ...w({ id: "ref.openWorktree", label: "Open its worktree", preview: null, run: () => openWorktree(bench.repoId, elsewhere) }),
          // As the worktree's own Open in a tab: not for a folder that is gone.
          disabled: there?.missing ? goneText(elsewhere) : null,
        },
        ...bringIn,
        "separator",
        { ...pull, disabled: checkedOutAt(elsewhere) },
        push,
        ...upstream,
        ...pullRequest,
        "separator",
        newBranch,
        rename(),
        deleteEntry,
        ...priority,
      ];
    }
    return [
      w({ id: "ref.switch", label: `Switch to ${name}`, preview: "SwitchLocal", run: () => switchTo(bench, name) }),
      ...bringIn,
      "separator",
      ...remote,
      ...upstream,
      ...pullRequest,
      "separator",
      newBranch,
      w({
        id: "ref.newWorktree",
        label: `Open ${name} in a new worktree…`,
        preview: "WorktreeAdd",
        run: () => bench.openDialog({ kind: "NewWorktree", branch: name }),
      }),
      rename(),
      w({ id: "ref.delete", label: `Delete ${name}`, danger: true, preview: "BranchDelete", run: () => deleteBranch(bench, name, oid) }),
      ...priority,
    ];
  }
  if (target.kind === "Remote") {
    // The core switches to the local branch of that name (the part after the remote's
    // name) when there is one, and creates one that tracks it otherwise.
    const local = localNameFor(name, refs?.remote_names ?? []);
    const hasLocal = refs?.locals.some((b) => b.name === local) ?? false;
    return [
      w({
        id: "ref.switch",
        label: `Switch to ${name}`,
        title: "Switches to the local branch for it, creating one that tracks it if there is none",
        preview: hasLocal ? "SwitchLocal" : "SwitchTrack",
        // As a remote branch: a local branch literally named `name` is never taken for it.
        run: () => write(bench, `Switching to ${name}`, (opId) => commands.remoteBranchSwitch(bench.repoId, name, opId)),
      }),
      ...bringIn,
      "separator",
      newBranch,
      ...pullRequest,
      ...deleteRemoteEntry(bench, name, oid, busy),
    ];
  }
  return [
    ...bringIn,
    "separator",
    newBranch,
    w({
      id: "ref.checkout",
      label: `Check out ${name}`,
      title: "Detaches HEAD at the tag's commit",
      preview: "CheckoutDetached",
      run: () => checkout(bench, oid, name),
    }),
    "separator",
    {
      kind: "run",
      id: "tag.push",
      label: `Push tag ${name}`,
      disabled: remoteDisabled(refs, busy),
      preview: "PushTag",
      run: () => void pushTagRepo(bench.repoId, name),
    },
  ];
}

/**
 * `Reset BRANCH to NAME…` (BRANCH the current branch) for the branch or tag `name` at commit
 * `oid`, as the menu captured it: opens the reset dialog for that commit. None while HEAD is on
 * no branch with a commit, nor for a reference with no commit read; disabled while both are
 * the same commit.
 */
function resetToEntry(bench: Workbench, name: string, oid: string, busy: string | null): Action[] {
  const refs = bench.refs();
  const head = refs?.head;
  const at = headOid(refs);
  if (!head || !("Branch" in head) || head.Branch === undefined || at === null || oid === "") return [];
  const current = head.Branch;
  return [
    {
      kind: "run",
      id: "ref.resetTo",
      label: `Reset ${current} to ${name}…`,
      title: "Moves the branch; asks what happens to your work",
      disabled: busy ?? (oid === at ? `${oneLine(current)} is already at ${oneLine(name)}` : null),
      preview: "ResetHard",
      run: () => openReset(bench, oid, name),
      ghost: { kind: "Reset", rev: oid, name, branch: current },
    },
  ];
}

/** `entries` after a separator; nothing when there are none. */
function withSeparator(entries: Action[]): Entry[] {
  return entries.length > 0 ? ["separator", ...entries] : [];
}

/**
 * `Delete REMOTE/NAME…` for remote branch `full` (`origin/x`) at `oid`, after a separator:
 * none for a remote's `HEAD`, nor for a branch of no configured remote.
 */
function deleteRemoteEntry(bench: Workbench, full: string, oid: string, busy: string | null): Entry[] {
  const remote = remoteOf(full, bench.refs()?.remote_names ?? []);
  if (remote === null) return [];
  const name = full.slice(remote.length + 1);
  if (name === "HEAD") return [];
  return [
    "separator",
    {
      kind: "run",
      id: "ref.deleteRemote",
      label: `Delete ${oneLine(full)}…`,
      danger: true,
      disabled: busy,
      preview: "DeleteRemoteBranch",
      run: () => bench.openDialog({ kind: "DeleteRemoteBranch", remote, name, oid }),
    },
  ];
}

/**
 * The end of a local branch's menu: `Make NAME a priority branch` (at the end of the list;
 * refused when the list is full) or `Remove NAME from the priority branches`, then
 * `Priority branches…`. A branch on the list only through a pattern says so instead, in a
 * disabled entry: it cannot be taken off alone, only with its pattern in the dialog. When
 * the list already stands for 16 branches, `Make NAME…` is disabled: the name would get no
 * place. The
 * list is the app's setting, not a write: no running write disables them. Each reads the
 * list as it is when chosen.
 */
function priorityEntries(bench: Workbench, name: string): Entry[] {
  const { repoId } = bench;
  const list = priorityOf(repoId);
  // Patterns are matched only when the list has one and the branch is not named on it;
  // without a pattern every existing name has a place, so the list is never expanded.
  const placed = !list.includes(name) && list.some(isPattern) ? placedOf(list, bench.refs()?.locals ?? NO_LOCALS) : null;
  const by = placed?.find((p) => p.name === name)?.pattern;
  const toggle: Action = by
    ? {
        kind: "run",
        id: "branch.priority.pattern",
        label: `${name} is a priority branch by the pattern ${by}`,
        disabled: "Change or remove the pattern under Priority branches…",
        preview: null,
        run: () => {},
      }
    : list.includes(name)
    ? {
        kind: "run",
        id: "branch.priority.remove",
        label: `Remove ${name} from the priority branches`,
        disabled: null,
        preview: null,
        run: () => void setPriority(repoId, priorityOf(repoId).filter((n) => n !== name)),
      }
    : {
        kind: "run",
        id: "branch.priority.add",
        label: `Make ${name} a priority branch`,
        // An entry that could get no place is never added.
        disabled: list.length >= MAX_PRIORITY ? `The priority list is full (${MAX_PRIORITY} branches).` : placed && placed.length >= MAX_PRIORITY ? NO_PLACE : null,
        preview: null,
        run: () => void setPriority(repoId, [...priorityOf(repoId).filter((n) => n !== name), name]),
      };
  return ["separator", toggle, priorityDialogAction(bench)];
}

/** No local branches read yet: one array, so the expansion memo is not missed for it. */
const NO_LOCALS: readonly { name: string }[] = Object.freeze([]);

/** Priority branches…: opens the dialog that chooses and orders them. Not a write: never disabled. */
export function priorityDialogAction(bench: Workbench): Action {
  return {
    kind: "run",
    id: "branch.priority",
    label: "Priority branches…",
    disabled: null,
    preview: null,
    run: () => bench.openDialog({ kind: "PriorityBranches" }),
  };
}

/**
 * A worktree's menu (its line under WORKTREES, its pill in the graph): `Open in a tab` and
 * `Remove worktree…`. The main worktree cannot be removed, from any tab: its menu is only
 * `Open in a tab` (disabled in its own tab). A linked one this tab shows is removed from
 * another tab; a locked one is refused in the words the core would use.
 */
function worktreeEntries(bench: Workbench, target: WorktreeTarget, busy: string | null): Entry[] {
  const remove: Action = {
    kind: "run",
    id: "worktree.remove",
    label: "Remove worktree…",
    danger: true,
    disabled: target.isCurrent ? HERE : (busy ?? (target.locked ? lockedText(target.name) : null)),
    preview: "WorktreeRemove",
    run: () => bench.openDialog({ kind: "RemoveWorktree", path: target.path, from: "Worktree" }),
  };
  if (target.isCurrent && !target.isMain) return [remove];
  const open: Action = {
    kind: "run",
    id: "worktree.open",
    label: "Open in a tab",
    disabled: target.isCurrent ? SHOWN_HERE : target.missing ? goneText(target.path) : null,
    preview: null,
    run: () => openWorktree(bench.repoId, target.path),
  };
  return target.isMain ? [open] : [open, "separator", remove];
}

/**
 * The local branch a switch to remote branch `name` uses, as the core takes it
 * (`local_name_for_remote`): the part after the longest of `remotes` it starts with,
 * followed by `/` and more; else the part after its first `/`.
 */
function localNameFor(name: string, remotes: readonly string[]): string {
  let owner: string | null = null;
  for (const r of remotes) if (name.length > r.length + 1 && name.startsWith(`${r}/`) && (owner === null || r.length > owner.length)) owner = r;
  return owner !== null ? name.slice(owner.length + 1) : name.slice(name.indexOf("/") + 1);
}

/**
 * A double-click on a remote's own line runs its menu's `remote.setActive`: nothing on the
 * active remote, whose entry is disabled.
 *
 * A double-click on a branch (its line in the left panel, its pill in the graph or the
 * hover card): runs the reference menu's own `ref.switch` for it; nothing where the menu
 * has none (the current branch, a tag, a stash), and nothing on the remote branch of the
 * current one (`origin/main` while on `main`: the switch would land where it is, and
 * record a step that does nothing; the menu keeps its entry). While a write of the
 * repository runs it runs nothing, asks no confirmation, and says which write to wait for,
 * once, as information (`notifyBusy`). True when something ran or that was said (the
 * graph's hover card hides only then).
 */
export function switchOnDoubleClick(bench: Workbench, target: RefTarget): boolean {
  // A worktree opens in a tab (the one it is open in, if any); this tab's own does nothing.
  if (target.kind === "Worktree") {
    if (target.isCurrent || target.missing) return false;
    openWorktree(bench.repoId, target.path);
    return true;
  }
  // A branch checked out in another worktree: its worktree's tab, in place of a checkout.
  if (target.kind === "Local" && !target.isHead) {
    const refs = bench.refs();
    const elsewhere = refs?.locals.find((b) => b.name === target.name)?.worktree ?? null;
    if (elsewhere !== null) {
      // As its menu's Open its worktree: not for a folder that is gone.
      if (worktreeAt(refs, elsewhere)?.missing) return false;
      openWorktree(bench.repoId, elsewhere);
      return true;
    }
  }
  // The local branch a remote branch switches to is the part after the remote's name; on
  // an unborn branch the switch is not a no-op (it makes the branch), so only a branch counts.
  const head = bench.refs()?.head;
  const current = head && "Branch" in head && head.Branch !== undefined ? head.Branch : null;
  if (target.kind === "Remote" && localNameFor(target.name, bench.refs()?.remote_names ?? []) === current) return false;
  const id = target.kind === "RemoteRepo" ? "remote.setActive" : "ref.switch";
  const item = refMenuEntries(bench, target, null).find((e): e is Action => e !== "separator" && e.id === id);
  if (!item || item.disabled) return false;
  // A write runs: the double click has no control to disable, so it does nothing (asks no
  // confirmation, sends nothing, queues nothing) and says why once.
  if (writeInFlight(bench.repoId) !== null) {
    notifyBusy(bench.repoId);
    return true;
  }
  item.run();
  return true;
}

/**
 * The palette's reference actions: each names what it accepts, and for a chosen
 * reference runs the reference menu's own item (`id`) for it.
 */
export function refPickers(ws: WorkspaceContext, busy: string | null): RefPicker[] {
  const bench = ws.bench;
  const head = bench.refs()?.head;
  const current = headName(head);
  const unborn = isUnborn(head);
  const isCurrent = (t: RefTarget) => t.kind === "Local" && (t.isHead || t.name === current);
  const branchLike = (t: RefTarget) => (t.kind === "Local" && !isCurrent(t)) || t.kind === "Remote" || t.kind === "Tag";

  const picker = (
    id: string,
    label: string,
    stepTitle: string,
    preview: RefPicker["preview"],
    accepts: (t: RefTarget) => boolean,
    danger?: boolean,
  ): RefPicker => ({
    kind: "pick",
    id,
    label,
    stepTitle,
    disabled: busy,
    danger,
    preview,
    accepts,
    forTarget: (target) => {
      const item = refMenuEntries(bench, target, busy).find((e): e is Action => e !== "separator" && e.id === id);
      if (!item) throw new Error(`${label} does not act on ${target.kind}`);
      return item;
    },
  });

  // Lists the configured remotes; with none, there is nothing to choose, as Fetch says.
  const overRemotes = (p: RefPicker): RefPicker => ({ ...p, disabled: remoteDisabled(bench.refs(), busy), over: "remotes" });
  const isRemote = (t: RefTarget) => t.kind === "RemoteRepo";
  const flowReady = ready(flowOf(bench.refs()));

  return [
    overRemotes(picker("remote.setActive", "Set the active remote…", "Set the active remote: choose a remote", "RemoteSetActive", isRemote)),
    overRemotes(picker("remote.rename", "Rename a remote…", "Rename a remote: choose a remote", "RemoteRename", isRemote)),
    overRemotes(picker("remote.setAddress", "Change a remote's address…", "Change a remote's address: choose a remote", "RemoteSetAddress", isRemote)),
    overRemotes(picker("remote.remove", "Remove a remote…", "Remove a remote: choose a remote", "RemoteRemove", isRemote, true)),
    picker("ref.switch", "Switch to…", "Switch to: choose a branch", "SwitchLocal", (t) => (t.kind === "Local" && !isCurrent(t)) || t.kind === "Remote"),
    ...(unborn
      ? []
      : [
          picker("ref.merge", `Merge into ${current}…`, `Merge into ${current}: choose a branch`, mergePreview(), branchLike),
          picker("ref.rebase", `Rebase ${current} onto…`, `Rebase ${current} onto: choose a branch`, "Rebase", branchLike),
          {
            ...picker(
              "ref.rebaseInteractive",
              `Rebase ${current} interactively onto…`,
              `Rebase ${current} interactively onto: choose a branch`,
              "RebaseInteractive",
              branchLike,
            ),
            disabled: busy ?? (detached(head) ? DETACHED : null),
          },
          {
            ...picker("ref.resetTo", `Reset ${current} to…`, `Reset ${current} to: choose a branch or tag`, "ResetHard", (t) => branchLike(t) && "oid" in t && t.oid !== ""),
            disabled: busy ?? (detached(head) ? NOT_ON_BRANCH : null),
          },
        ]),
    {
      ...picker("ref.pull", "Pull a branch…", "Pull: choose a branch", "PullBranchFetch", (t) => t.kind === "Local"),
      disabled: remoteDisabled(bench.refs(), busy),
    },
    {
      ...picker("ref.push", "Push a branch…", "Push: choose a branch", "Push", (t) => t.kind === "Local"),
      disabled: remoteDisabled(bench.refs(), busy),
    },
    picker("ref.branch", "New branch from…", "New branch from: choose a reference", "BranchCreateSwitchNoTrack", (t) => t.kind !== "Stash" && t.kind !== "RemoteRepo" && t.kind !== "Worktree"),
    picker("ref.rename", "Rename a branch…", "Rename: choose a branch", "BranchRename", (t) => t.kind === "Local"),
    picker("ref.delete", "Delete a branch…", "Delete: choose a branch", "BranchDelete", (t) => t.kind === "Local" && !isCurrent(t), true),
    ...(flowReady
      ? [picker("flow.finish", "Git flow: finish a branch…", "Finish: choose a branch", null, (t) => t.kind === "Local" && kindOf(flowOf(bench.refs()), t.name) !== null)]
      : []),
    picker("ref.checkout", "Check out a tag…", "Check out: choose a tag", "CheckoutDetached", (t) => t.kind === "Tag"),
    { ...picker("tag.push", "Push a tag…", "Push: choose a tag", "PushTag", (t) => t.kind === "Tag"), disabled: remoteDisabled(bench.refs(), busy) },
    picker("stash.apply", "Apply a stash…", "Apply: choose a stash", "StashApply", (t) => t.kind === "Stash"),
    picker("stash.pop", "Pop a stash…", "Pop: choose a stash", "StashPop", (t) => t.kind === "Stash"),
    picker("stash.drop", "Drop a stash…", "Drop: choose a stash", "StashDrop", (t) => t.kind === "Stash", true),
  ];
}
