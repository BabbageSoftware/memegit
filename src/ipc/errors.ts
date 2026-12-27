/**
 * Turns whatever a core command rejected with into a `CoreError`, the one error shape the
 * interface reports. A `CoreError`'s `message` and `detail` come from the core and may hold
 * Git's own text; this file passes them on unchanged and shows nothing itself.
 */
import type { CoreError } from "./bindings";

/**
 * Every command in `bindings.ts` rejects on failure. A rejection from a Rust command
 * carries a `CoreError`; anything else (an IPC failure, a thrown Error) is wrapped as
 * `Internal`. Pattern for every call: `commands.x().then(use, (e) => report(toCoreError(e)))`.
 */
export function toCoreError(e: unknown): CoreError {
  if (typeof e === "object" && e !== null && "kind" in e && "message" in e) {
    const { kind, message, detail, log_entry, access } = e as CoreError;
    // The operation log entry of the Git command that failed, when one ran.
    const err: CoreError = typeof log_entry === "number" ? { kind, message, detail: detail ?? null, log_entry } : { kind, message, detail: detail ?? null };
    // The access finding of a run that failed on a GitHub remote, when the core made one.
    return access ? { ...err, access } : err;
  }
  const message = e instanceof Error ? e.message : String(e);
  return { kind: "Internal", message, detail: null };
}
