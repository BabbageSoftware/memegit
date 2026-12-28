/**
 * Types for the exports of `scripts/check-windows-exe.mjs`, so its TypeScript tests
 * type-check against it. Each declaration describes the export of the same name there.
 */

/** The smallest stack reserve accepted: the 8 MiB `src-tauri/build.rs` asks for. */
export const MIN_STACK_RESERVE: number;

/** The largest stack frame accepted. */
export const MAX_FRAME: number;

/** The first bytes of MSVC's x64 `__chkstk`, by which the stack probe is found. */
export const MSVC_CHKSTK: Uint8Array;

/** A PE file's stack reserve, whether it is 64-bit, and its sections; throws when the bytes are not a PE file or are cut short. */
export function readPe(buf: Buffer): {
  is64: boolean;
  machine: number;
  stackReserve: number;
  sections: { name: string; virtualAddress: number; rawSize: number; rawOffset: number }[];
};

/** The frames the code asks the stack probe for, largest first; `probe` is `null` when the probe was not found. */
export function probeFrames(buf: Buffer): { probe: number | null; frames: { size: number; rva: number }[] };

/** Both checks: the lines to print and whether every check passed; throws when the bytes are refused. A missing probe in an x64 file fails unless `allowMissingProbe`. */
export function checkExe(buf: Buffer, options?: { allowMissingProbe?: boolean }): { ok: boolean; lines: string[] };
