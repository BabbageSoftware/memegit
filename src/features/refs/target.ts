/**
 * The reference a menu, a drag or a palette row acts on, and its full name. A module of its
 * own, so the menu (`RefMenu.tsx`) and the actions it lists (`actions/refActions.ts`) both
 * import it and not each other.
 */

export type RefTarget =
  | { kind: "Local"; name: string; oid: string; isHead: boolean }
  | { kind: "Remote"; name: string; oid: string }
  /** A configured remote itself (its line under REMOTE), not one of its branches. */
  | { kind: "RemoteRepo"; name: string }
  | { kind: "Tag"; name: string; oid: string }
  | { kind: "Stash"; index: number; oid: string; message: string }
  /** A worktree of the repository (its line under WORKTREES, its pill in the graph): `name` is its folder's name. */
  | {
      kind: "Worktree";
      path: string;
      name: string;
      branch: string | null;
      isMain: boolean;
      isCurrent: boolean;
      locked: boolean;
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
