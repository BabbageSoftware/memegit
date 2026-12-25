/**
 * Where the pull requests' section of the panel lives, as the references say. Kept apart from
 * `pulls/PullsSection.tsx` so the panel can decide whether the section shows (and so whether
 * to load its code, `pullsChunk.ts`) without that code in the launch bundle.
 */
import type { Refs_Serialize } from "../../ipc/bindings";
import { hostOf } from "../remotes/host";
import { pullsRemote } from "../remotes/upstream";

/**
 * The remote pull requests belong to, as the references say: the current branch's
 * upstream's remote (when it is a listed remote), else the active remote; as `NAME\nADDRESS`
 * when that address is on GitHub, else null. A change of it is a change of the list's home.
 */
export function pullsHome(refs: Refs_Serialize | null): string | null {
  if (refs === null) return null;
  // The same rule as the chips' (`pullsKey`) and the create entry's.
  const remote = pullsRemote(refs);
  if (remote === null) return null;
  const address = refs.remote_addresses?.find((a) => a.name === remote)?.address;
  return hostOf(address).kind === "github" ? `${remote}\n${address}` : null;
}
