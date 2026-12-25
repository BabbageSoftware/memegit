/**
 * The reference a menu, a drag or a palette row acts on, and its full name. A module of its
 * own, so the menu (`RefMenu.tsx`) and the actions it lists (`actions/refActions.ts`) both
 * import it and not each other.
 */

/**
 * What a menu, a drag or a palette row acts on, captured when it opened or started: by name
 * and commit id, never by row.
 */
export type RefTarget =
  /** A local branch at commit `oid`; `isHead`: it is the branch checked out. */
  | { kind: "Local"; name: string; oid: string; isHead: boolean }
  /** A remote branch, by its full name (`origin/main`), at commit `oid`. */
  | { kind: "Remote"; name: string; oid: string }
  /** A configured remote itself (its line under REMOTE), not one of its branches. */
  | { kind: "RemoteRepo"; name: string }
  /** A tag, at the commit `oid` it points to. */
  | { kind: "Tag"; name: string; oid: string }
  /** A stash: its place in the stash list, its commit and its message. */
  | { kind: "Stash"; index: number; oid: string; message: string }
  /** A worktree of the repository (its line under WORKTREES, its pill in the graph): `name` is its folder's name. */
  | {
      /** The variant's tag: this target is a worktree. */
      kind: "Worktree";
      /** The worktree's folder. */
      path: string;
      /** Its folder's name, as the core listed it. */
      name: string;
      /** The branch checked out there; null when detached. */
      branch: string | null;
      /** The repository's main worktree. */
      isMain: boolean;
      /** The worktree this tab is open in. */
      isCurrent: boolean;
      /** Git holds it locked (`git worktree lock`). */
      locked: boolean;
      /** Its folder is gone. */
      missing: boolean;
    };

/** The full name of a branch or tag. */
export function fullName(target: RefTarget): string | null {
  switch (target.kind) {
    case "Local":
      return `refs/heads/${target.name}`;
    case "Remote":
      return `refs/remotes/${target.name}`;
    case "Tag":
      return `refs/tags/${target.name}`;
    default:
      return null;
  }
}
