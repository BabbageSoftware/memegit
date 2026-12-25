/**
 * The menu of one reference in the sidebar: what can be done with a local branch, a
 * remote branch, a tag or a stash entry; and of a remote's own line. The reference is captured when the menu opens
 * (its name, its commit, its stash index and commit); a references refresh while the
 * menu is open never changes what it acts on. Revisions go to the core as full
 * reference names (`refs/heads/…`, `refs/remotes/…`, `refs/tags/…`), so a branch and a
 * tag of the same name are never confused; commands that take a branch name (switch,
 * rename, delete) get the branch's name as the list gives it.
 *
 * The item with the focus shows its ghost (merge, rebase); closing the menu clears it.
 */
import { useEffect, useRef } from "react";
import type { RepoId } from "../../ipc/bindings";
import { refMenuEntries } from "../actions/refActions";
import { busyText, toMenuItem, type Entry, type GhostAsk } from "../actions/types";
import { showGhost } from "../ghost/ghostStore";
import { useWriteInFlight } from "../layout/writeGate";
import { Menu } from "../menu/Menu";
import type { Workbench } from "./actions";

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

type Props = {
  bench: Workbench;
  target: RefTarget;
  x: number;
  y: number;
  onClose: () => void;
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

export function RefMenu({ bench, target, x, y, onClose }: Props) {
  const busy = useBusyTitle(bench.repoId);
  const label = target.kind === "Stash" ? `Stash ${target.index}` : target.name;
  const entries = refMenuEntries(bench, target, busy);
  const items = entries.map((e) => (e === "separator" ? e : toMenuItem(e)));
  const onItemFocus = useGhostOfFocus(bench.repoId, entries);
  return <Menu label={label} x={x} y={y} items={items} onClose={onClose} onItemFocus={onItemFocus} />;
}

/**
 * For a menu built from `entries`: the `onItemFocus` that shows the focused entry's ghost
 * (none for an entry without one, or a disabled one), and the ghost cleared on unmount.
 */
export function useGhostOfFocus(repoId: RepoId, entries: Entry[]): (index: number) => void {
  useEffect(() => () => showGhost(repoId, null), [repoId]);
  // The focused entry and the ask shown for it: entries built again with another ask for it
  // (an outside `git switch` renames B) show the ghost again with the new one.
  const shown = useRef<{ index: number; key: string } | null>(null);
  const keyOf = (a: GhostAsk | undefined) => (a ? `${a.kind}\u0000${a.rev}\u0000${a.name}\u0000${a.branch}` : "");
  useEffect(() => {
    const entry = shown.current === null ? undefined : entries[shown.current.index];
    if (entry === undefined || entry === "separator" || entry.disabled || keyOf(entry.ghost) === shown.current!.key) return;
    shown.current = { index: shown.current!.index, key: keyOf(entry.ghost) };
    showGhost(repoId, entry.ghost ?? null);
  });
  return (index) => {
    const entry = entries[index];
    if (entry === undefined || entry === "separator" || entry.disabled) return;
    shown.current = { index, key: keyOf(entry.ghost) };
    showGhost(repoId, entry.ghost ?? null);
  };
}

/** The reason writes are disabled now, or null. */
export function useBusyTitle(repoId: RepoId): string | null {
  return busyText(useWriteInFlight(repoId));
}
