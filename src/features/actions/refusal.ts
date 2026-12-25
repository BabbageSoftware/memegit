import type { CoreError } from "../../ipc/bindings";

/**
 * Whether a failure is the core's refusal (of a name, an address, a folder): made before any
 * Git command whose failure is logged, it is `GitFailed` with no log entry.
 */
export function isRefusal(e: CoreError): boolean {
  return e.kind === "GitFailed" && e.log_entry == null;
}
