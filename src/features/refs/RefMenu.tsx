/**
 * The menu of one reference in the sidebar: what can be done with a local branch, a
 * remote branch, a tag or a stash entry. The reference is captured when the menu opens
 * (its name, its commit, its stash index and commit); a references refresh while the
 * menu is open never changes what it acts on. Revisions go to the core as full
 * reference names (`refs/heads/…`, `refs/remotes/…`, `refs/tags/…`), so a branch and a
 * tag of the same name are never confused; commands that take a branch name (switch,
 * rename, delete) get the branch's name as the list gives it.
 */
import type { RepoId } from "../../ipc/bindings";
import { refMenuEntries } from "../actions/refActions";
import { busyText, toMenuItem } from "../actions/types";
import { useWriteInFlight } from "../layout/writeGate";
import { Menu } from "../menu/Menu";
import type { Workbench } from "./actions";

export type RefTarget =
  | { kind: "Local"; name: string; oid: string; isHead: boolean }
  | { kind: "Remote"; name: string; oid: string }
  | { kind: "Tag"; name: string; oid: string }
  | { kind: "Stash"; index: number; oid: string; message: string };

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
  const items = refMenuEntries(bench, target, busy).map((e) => (e === "separator" ? e : toMenuItem(e)));
  return <Menu label={label} x={x} y={y} items={items} onClose={onClose} />;
}

/** The reason writes are disabled now, or null. */
export function useBusyTitle(repoId: RepoId): string | null {
  return busyText(useWriteInFlight(repoId));
}
