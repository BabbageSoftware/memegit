/**
 * The system the interface is built for, read once by `vite.config.ts` and compiled in as
 * `__MG_OS__` (`platform.ts` reads it). Tauri sets `TAURI_ENV_PLATFORM` for
 * `beforeDevCommand` and `beforeBuildCommand` (the target triple's system: `darwin`,
 * `windows`, `linux`); a plain `vite build` or `vite` has none, so the building machine's
 * `process.platform` names it. Any other value fails the build. Under Vitest it is macOS:
 * tests inject the other systems (`setOsForTests`), so the suite is the same on every
 * machine. Imported by the config: nothing here may touch the DOM.
 */

/** The systems the interface knows; `platform.ts` exports it as `Os`, its one definition. */
export type BuildOs = "macos" | "linux" | "windows";

/** `TAURI_ENV_PLATFORM`'s values: the target triple's system. */
const FROM_TAURI: Record<string, BuildOs> = { darwin: "macos", windows: "windows", linux: "linux" };
/** `process.platform`'s values on the machines that build. */
const FROM_NODE: Record<string, BuildOs> = { darwin: "macos", win32: "windows", linux: "linux" };

/** The system to build for, from `env` (the build's environment) and `platform` (`process.platform`); throws on any other value. */
export function buildOs(env: Record<string, string | undefined>, platform: string): BuildOs {
  if (env.VITEST) return "macos";
  const tauri = env.TAURI_ENV_PLATFORM;
  if (tauri) {
    const os = FROM_TAURI[tauri];
    if (!os) throw new Error(`GitPerseus builds for macOS, Windows or Linux; TAURI_ENV_PLATFORM is "${tauri}"`);
    return os;
  }
  const os = FROM_NODE[platform];
  if (!os) throw new Error(`GitPerseus builds for macOS, Windows or Linux; process.platform is "${platform}" and TAURI_ENV_PLATFORM is not set`);
  return os;
}
