/**
 * The repository's worktrees as the interface uses them: the reference target of one, the
 * words said about a branch checked out in another worktree, opening one in a tab, the
 * folder `New worktree…` suggests, and the tab closed when its worktree is removed.
 *
 * Every path here is as the core listed it (`Refs.worktrees`), byte for byte: the core acts
 * on a path only when it is one it has just listed.
 */
import { commands, type Refs_Serialize, type RepoId, type WorktreeInfo_Serialize as WorktreeInfo } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { appContext } from "../actions/context";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import type { RefTarget } from "../refs/target";

/** A worktree as a reference target: what the sidebar's worktree rows and their menus act on. */
export type WorktreeTarget = Extract<RefTarget, { kind: "Worktree" }>;

/** The reference target of worktree `w`. */
export function worktreeTarget(w: WorktreeInfo): WorktreeTarget {
  return {
    kind: "Worktree",
    path: w.path,
    name: w.name,
    branch: w.branch,
    isMain: w.is_main,
    isCurrent: w.is_current,
    locked: w.locked,
    missing: w.missing,
  };
}

/** The worktree listed at `path`, byte for byte; null when there is none now. */
export function worktreeAt(refs: Refs_Serialize | null, path: string): WorktreeInfo | null {
  return refs?.worktrees.find((w) => w.path === path) ?? null;
}

/** The tip of a branch checked out in the worktree at `path`, and why it cannot be switched to. */
export const checkedOutAt = (path: string) => `Checked out in the worktree at ${oneLine(path)}`;

/** Why a worktree whose folder is gone does not open in a tab. */
export const goneText = (path: string) => `The folder ${oneLine(path)} is gone`;

/** Why the `here` line's removal is disabled. */
export const HERE = "This tab shows this worktree. Remove it from another tab.";

/** Why `Open in a tab` is disabled on the main worktree in its own tab. */
export const SHOWN_HERE = "This tab shows this worktree.";

/** Why a locked worktree is not removed. */
export const lockedText = (name: string) => `${oneLine(name)} is locked. Unlock it with git worktree unlock, then remove it.`;

/** Why the main worktree's branch is not deleted (seen from a linked worktree's tab). */
export const mainBranchText = (branch: string, path: string) =>
  `${oneLine(branch)} is checked out in the main worktree at ${oneLine(path)}. Switch that worktree to another branch first.`;

/**
 * Opens the worktree at `path` of `repoId`'s repository in a tab, or goes to the tab it is
 * already open in.
 */
export function openWorktree(repoId: RepoId, path: string): void {
  commands.worktreeOpen(repoId, path).then(
    (info) => appContext()?.activateTab(info.id),
    (e) => notifyError(toCoreError(e)),
  );
}

/** Closes the tab that shows the worktree at `path`, if one does. */
export function closeTabOf(path: string): void {
  const app = appContext();
  const tab = app?.tabs.find((t) => t.path === path);
  if (app && tab) app.closeTab(tab.id);
}

/** The folder holding `path` and the last part of it, by its last `/`. */
function split(path: string): { parent: string; name: string } {
  const at = path.lastIndexOf("/");
  return at <= 0 ? { parent: "", name: path.slice(at + 1) } : { parent: path.slice(0, at), name: path.slice(at + 1) };
}

/**
 * The folder `New worktree…` suggests for `branch`: beside the repository's folder (the main
 * worktree's), named `<repository folder>-<branch, with / written as ->`.
 */
export function suggestedFolder(refs: Refs_Serialize | null, branch: string): string {
  const main = refs?.worktrees.find((w) => w.is_main) ?? refs?.worktrees.find((w) => w.is_current);
  if (!main) return "";
  const { parent, name } = split(main.path);
  const suffix = branch.trim().replaceAll("/", "-");
  return `${parent}/${name}${suffix ? `-${suffix}` : ""}`;
}

/** `path` without `.` and `..` parts and trailing slashes, by its text, as the core decides on it. */
function normalised(path: string): string {
  const parts: string[] = [];
  for (const part of path.split("/")) {
    if (part === "" || part === ".") continue;
    if (part === "..") parts.pop();
    else parts.push(part);
  }
  return `/${parts.join("/")}`;
}

/**
 * Whether `folder` is one of the worktrees' folders or inside one: a new worktree's folder
 * must be outside the repository. By text: the core checks the folder as it resolves too.
 */
export function insideRepository(refs: Refs_Serialize | null, folder: string): boolean {
  const f = normalised(folder);
  return (refs?.worktrees ?? []).some((w) => f === w.path || f.startsWith(`${w.path}/`));
}
