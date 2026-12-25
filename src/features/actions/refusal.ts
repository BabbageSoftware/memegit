/**
 * Tells a refusal of the core apart from a Git failure, for callers that treat the two
 * differently (among them the remote, upstream, new worktree and git flow dialogs and the
 * GitHub tab). It reads only the error's kind and log entry; whether and how the message is
 * shown is the caller's.
 */
import type { CoreError } from "../../ipc/bindings";

/**
 * Whether a failure is the core's refusal (of a name, an address, a folder): made before any
 * Git command whose failure is logged, it is `GitFailed` with no log entry.
 */
export function isRefusal(e: CoreError): boolean {
  return e.kind === "GitFailed" && e.log_entry == null;
}
