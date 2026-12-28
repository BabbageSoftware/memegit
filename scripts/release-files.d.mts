/**
 * Types for the exports of `scripts/release-files.mjs`, so its TypeScript tests type-check
 * against it. Each declaration describes the export of the same name there.
 */

/** A YAML scalar that reads back as `value` whatever it holds: a JSON string. */
export function yamlString(value: string): string;

/** The winget manifest set for `version`, by file name; `description` replaces the package's short description. */
export function winget(version: string, setup: { name: string; sha256: string }, description?: string): Record<string, string>;

/** The repository's address that every release file names. */
export const REPO: string;
