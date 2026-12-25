/**
 * A local branch's upstream as push and pull follow it, read from the references the
 * interface already holds: a branch on a remote, a branch of this repository, or none.
 * Nothing here asks the core.
 *
 * The core sends each branch's validated upstream (`upstream_kind`); a references read built
 * by hand may leave it out, and then the configured remote and branch stand for it (`.` is
 * this repository; any other remote counts only when it is configured). The branch HEAD is
 * on before its first commit is not in `locals`: its upstream is `unborn_upstream`, read the
 * same way.
 */
import type { BranchInfo_Serialize as BranchInfo, Refs_Serialize } from "../../ipc/bindings";
import { unbornBranch } from "../status/head";

/** An upstream: a branch on a configured remote, a branch of this repository (`.`), or none (null). */
export type UpstreamOf = { kind: "Remote"; remote: string; branch: string } | { kind: "Local"; branch: string } | null;

/** The upstream from a configured remote and branch, as the core validates them. */
function fromConfig(refs: Refs_Serialize, remote: string | null | undefined, branch: string | null | undefined): UpstreamOf {
  if (!remote || !branch) return null;
  if (remote === ".") return { kind: "Local", branch };
  return refs.remote_names.includes(remote) ? { kind: "Remote", remote, branch } : null;
}

/** The upstream of `info`. */
export function upstreamOfBranch(refs: Refs_Serialize, info: BranchInfo): UpstreamOf {
  const kind = info.upstream_kind;
  if (kind === undefined) return fromConfig(refs, info.upstream_remote, info.upstream_branch);
  if (kind === null) return null;
  if ("Remote" in kind && kind.Remote !== undefined) return { kind: "Remote", remote: kind.Remote.remote, branch: kind.Remote.branch };
  if ("Local" in kind && kind.Local !== undefined) return { kind: "Local", branch: kind.Local.branch };
  return null;
}

/** A local branch as push and pull see it: its name, its upstream, and whether it has commits yet. */
export type Tracked = { name: string; upstream: UpstreamOf; info: BranchInfo | null };

/**
 * Local branch `branch` (null: the branch HEAD is on) and its upstream; null before the
 * references are read, with HEAD detached, or for a branch that is not listed.
 */
export function tracked(refs: Refs_Serialize | null | undefined, branch: string | null = null): Tracked | null {
  if (!refs) return null;
  const head = refs.head;
  const unborn = unbornBranch(head);
  if (unborn !== null && (branch === null || branch === unborn)) {
    const up = refs.unborn_upstream;
    return { name: unborn, upstream: up ? fromConfig(refs, up.remote, up.branch) : null, info: null };
  }
  const name = branch ?? ("Branch" in head && head.Branch !== undefined ? head.Branch : null);
  if (name === null) return null;
  const info = refs.locals.find((b) => b.name === name);
  if (!info) return null;
  return { name, upstream: upstreamOfBranch(refs, info), info };
}

/** The remote a branch with upstream `up` pushes to: its upstream's remote, else the active remote. */
export function homeRemote(refs: Refs_Serialize, up: UpstreamOf): string | null {
  return up?.kind === "Remote" ? up.remote : refs.active_remote;
}

/**
 * The remote pull requests belong to: the current branch's (`homeRemote` of its validated
 * upstream). The one rule the create entry, the panel and the chips follow; the core's
 * `home_remote` is the authority. Null with none.
 */
export function pullsRemote(refs: Refs_Serialize): string | null {
  return homeRemote(refs, tracked(refs)?.upstream ?? null);
}
