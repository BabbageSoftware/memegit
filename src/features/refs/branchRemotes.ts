/**
 * Which remotes each local branch is on, as the last references read saw them: a branch is
 * on a remote when its upstream is a branch of that remote, or the remote has a branch of
 * the same name. It says nothing about being up to date. Worked out once per references
 * read, never while drawing.
 */
import type { Refs_Serialize } from "../../ipc/bindings";
import { hostOf, type Host } from "../remotes/host";
import { remoteOf } from "./remoteOf";

/** A remote a branch is on, and that remote's server. */
export type RemotePlace = { remote: string; server: Host };

/**
 * For each local branch on at least one remote, the remotes it is on, each once: the active
 * remote first, then in the left panel's order (`remote_names`). A branch on none is not in
 * the map.
 */
export function branchRemotes(refs: Refs_Serialize | null): Map<string, readonly RemotePlace[]> {
  const out = new Map<string, readonly RemotePlace[]>();
  if (refs === null) return out;
  const names = refs.remote_names;
  const active = refs.active_remote ?? null;
  const order = active !== null && names.includes(active) ? [active, ...names.filter((n) => n !== active)] : names;
  const servers = new Map<string, Host>();
  for (const name of order) servers.set(name, hostOf(refs.remote_addresses?.find((a) => a.name === name)?.address));
  const fetched = new Set(refs.remotes.map((r) => r.name));
  for (const b of refs.locals) {
    // A local upstream (`.`) is no remote's branch.
    const up = b.upstream && b.upstream_remote !== "." ? remoteOf(b.upstream, names) : null;
    const places: RemotePlace[] = [];
    for (const name of order) {
      if (name === up || (fetched.has(`${name}/${b.name}`) && remoteOf(`${name}/${b.name}`, names) === name)) {
        places.push({ remote: name, server: servers.get(name)! });
      }
    }
    if (places.length > 0) out.set(b.name, places);
  }
  return out;
}
