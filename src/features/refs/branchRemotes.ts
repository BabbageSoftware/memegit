/**
 * Each local branch's counterparts, as the last references read saw them: on each
 * configured remote, at most one of its branches is the local branch's counterpart there:
 * the branch's upstream when it is on that remote, otherwise the branch of the same name on
 * that remote. It says nothing about being up to date; each counterpart carries its commit
 * id so that the graph can tell. Worked out once per references read, never while drawing.
 */
import type { Refs_Serialize } from "../../ipc/bindings";
import { hostOf, type Host } from "../remotes/host";
import { upstreamOfBranch, type UpstreamOf } from "../remotes/upstream";
import { remoteOf } from "./remoteOf";

/** A remote's server. */
export type Server = Host;

/** A remote, and that remote's server. */
export type RemotePlace = { remote: string; server: Server };

/** Per local branch: its counterpart on each configured remote: the `remote`, the `branch` there (its upstream when on that remote, else the same name), that branch's commit id `oid` (null when it has none), and the remote's `server`. */
export type Counterpart = { remote: string; branch: string; oid: string | null; server: Server };

/** Each configured remote's server, by its name. */
export function serversOf(refs: Refs_Serialize): Map<string, Server> {
  const out = new Map<string, Server>();
  for (const name of refs.remote_names) out.set(name, hostOf(refs.remote_addresses?.find((a) => a.name === name)?.address));
  return out;
}

/**
 * Local branch `name`'s counterpart on `remote` (its full name, `origin/main`), where `up`
 * is its validated upstream (`upstreamOfBranch`) and `has` says which remote branches the
 * repository has: its upstream when that is on `remote` and fetched, else the branch of the
 * same name there; null when neither. The one rule the graph and the pull request entry
 * follow.
 */
export function counterpartOn(refs: Refs_Serialize, name: string, up: UpstreamOf, remote: string, has: (full: string) => boolean): string | null {
  if (up?.kind === "Remote" && up.remote === remote) {
    const full = `${remote}/${up.branch}`;
    if (has(full)) return full;
  }
  const same = `${remote}/${name}`;
  // A remote whose name is the start of another's does not own the other's branches.
  return has(same) && remoteOf(same, refs.remote_names) === remote ? same : null;
}

/**
 * For each local branch with at least one counterpart, its counterparts, one per remote:
 * the active remote first, then in the left panel's order (`remote_names`). A branch with
 * none is not in the map. Only branches the references read has are counterparts.
 * `servers`: `serversOf(refs)` when the caller has worked it out already.
 */
export function counterparts(refs: Refs_Serialize | null, servers?: ReadonlyMap<string, Server>): ReadonlyMap<string, readonly Counterpart[]> {
  const out = new Map<string, readonly Counterpart[]>();
  if (refs === null) return out;
  const names = refs.remote_names;
  const active = refs.active_remote ?? null;
  const order = active !== null && names.includes(active) ? [active, ...names.filter((n) => n !== active)] : names;
  const serverOf = servers ?? serversOf(refs);
  const fetched = new Map<string, string | null>();
  for (const r of refs.remotes) fetched.set(r.name, r.oid);
  const has = (full: string) => fetched.has(full);
  for (const b of refs.locals) {
    // The upstream push and pull follow; a local one (`.`) is no remote's branch.
    const up = upstreamOfBranch(refs, b);
    const found: Counterpart[] = [];
    for (const name of order) {
      const branch = counterpartOn(refs, b.name, up, name, has);
      if (branch !== null) found.push({ remote: name, branch, oid: fetched.get(branch) ?? null, server: serverOf.get(name)! });
    }
    if (found.length > 0) out.set(b.name, found);
  }
  return out;
}
