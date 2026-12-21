import type { CoreError } from "./bindings";

/**
 * Every command in `bindings.ts` rejects on failure. A rejection from a Rust command
 * carries a `CoreError`; anything else (an IPC failure, a thrown Error) is wrapped as
 * `Internal`. Pattern for every call: `commands.x().then(use, (e) => report(toCoreError(e)))`.
 */
export function toCoreError(e: unknown): CoreError {
  if (typeof e === "object" && e !== null && "kind" in e && "message" in e) {
    const { kind, message, detail } = e as CoreError;
    return { kind, message, detail: detail ?? null };
  }
  const message = e instanceof Error ? e.message : String(e);
  return { kind: "Internal", message, detail: null };
}
