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
import { useWriteInFlight } from "../layout/writeGate";
import { Menu, type MenuItem } from "../menu/Menu";
import {
  checkout,
  deleteBranch,
  headName,
  mergeInto,
  rebaseOnto,
  stashApply,
  stashDrop,
  stashPop,
  switchTo,
  type Workbench,
} from "./actions";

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
  const head = bench.refs()?.head;
  const current = headName(head);
  const unborn = head !== undefined && "Unborn" in head && head.Unborn !== undefined;
  const w = (item: Exclude<MenuItem, "separator">): MenuItem => (busy ? { ...item, disabled: true, title: busy } : item);
  let items: MenuItem[];
  let label: string;

  if (target.kind === "Stash") {
    const { index, oid, message } = target;
    label = `Stash ${index}`;
    items = [
      w({ label: `Apply stash ${index}`, title: "Restores its changes and keeps the stash", onSelect: () => stashApply(bench, index, oid) }),
      w({ label: `Pop stash ${index}`, title: "Restores its changes and drops the stash, unless they conflict", onSelect: () => stashPop(bench, index, oid) }),
      "separator",
      w({ label: `Drop stash ${index}…`, danger: true, onSelect: () => stashDrop(bench, index, oid, message) }),
    ];
  } else {
    const { name, oid } = target;
    const full = fullName(target)!;
    label = name;
    const newBranch = w({
      label: `New branch from ${name}…`,
      onSelect: () => bench.openDialog({ kind: "CreateBranch", start: full, startLabel: name }),
    });
    const bringIn = unborn
      ? []
      : [
          w({ label: `Merge ${name} into ${current}`, onSelect: () => mergeInto(bench, full, name) }),
          w({ label: `Rebase ${current} onto ${name}`, onSelect: () => rebaseOnto(bench, full, name) }),
        ];
    if (target.kind === "Local") {
      items = target.isHead
        ? [newBranch, w({ label: `Rename ${name}…`, onSelect: () => bench.openDialog({ kind: "RenameBranch", name, oid }) })]
        : [
            w({ label: `Switch to ${name}`, onSelect: () => switchTo(bench, name) }),
            ...bringIn,
            "separator",
            newBranch,
            w({ label: `Rename ${name}…`, onSelect: () => bench.openDialog({ kind: "RenameBranch", name, oid }) }),
            w({ label: `Delete ${name}`, danger: true, onSelect: () => deleteBranch(bench, name, oid) }),
          ];
    } else if (target.kind === "Remote") {
      items = [
        w({
          label: `Switch to ${name}`,
          title: "Switches to the local branch for it, creating one that tracks it if there is none",
          onSelect: () => switchTo(bench, name),
        }),
        ...bringIn,
        "separator",
        newBranch,
      ];
    } else {
      items = [
        ...bringIn,
        "separator",
        newBranch,
        w({ label: `Check out ${name}`, title: "Detaches HEAD at the tag's commit", onSelect: () => checkout(bench, oid, name) }),
      ];
    }
  }

  return <Menu label={label} x={x} y={y} items={items} onClose={onClose} />;
}

/** The reason writes are disabled now, or null. */
export function useBusyTitle(repoId: RepoId): string | null {
  const running = useWriteInFlight(repoId);
  return running ? `Wait for “${running}” to finish` : null;
}
