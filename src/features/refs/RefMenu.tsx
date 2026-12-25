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
import { toMenuItem, type Entry, type GhostAsk } from "../actions/types";
import { useBusyTitle } from "../actions/busyTitle";
import { showGhost } from "../ghost/ghostStore";
import { Menu } from "../menu/Menu";
import type { Workbench } from "./actions";
import type { RefTarget } from "./target";

export type { RefTarget } from "./target";
export { fullName } from "./target";
export { useBusyTitle } from "../actions/busyTitle";

/** What the workspace hands a reference's menu. */
type Props = {
  /** The tab's workbench: its actions go through its write gate. */
  bench: Workbench;
  /** The reference the menu acts on, as captured when it opened. */
  target: RefTarget;
  /** Where the menu opens, in window coordinates. */
  x: number;
  y: number;
  /** The menu closed (`Menu` says what closes it): the owner unmounts it. */
  onClose: () => void;
};

/** The menu of `target` at (`x`, `y`), named by the reference (`Stash N` for a stash entry). */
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

