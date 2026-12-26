/**
 * Types for the exports of `scripts/third-party-notices.mjs`, so its TypeScript tests
 * type-check against it. Each declaration describes the function of the same name there.
 */

/** The generated file, under the repository root. */
export const OUTPUT: string;

/** The build tools whose own code lands in the interface bundle, with the reason for each. */
export const BUILD_TOOLS: Record<string, string>;

/** A licence or notice file of a package, decoded. */
export type NoticeFile = { name: string; text: string; lossy: boolean };

/** A package as `render` takes it. */
export type NoticePackage = {
  ecosystem: string;
  name: string;
  version: string;
  licence: string | null;
  sources: string[];
  notes: string[];
  files: NoticeFile[];
};

/** Whether a name at a package's root is a licence or notice file. */
export function isLicenceFileName(name: string): boolean;

/** Compares two versions, runs of digits as numbers. */
export function compareVersions(a: string, b: string): number;

/** Compares two packages: by name, then version, then ecosystem. */
export function comparePackages(a: NoticePackage, b: NoticePackage): number;

/** The Rust packages that ship, from one `cargo metadata` output per target. */
export function rustPackages(metas: unknown[], roots?: string[]): { name: string; id: string }[];

/** The lockfile paths of the npm packages that ship. */
export function npmPackages(lock: unknown): string[];

/** A licence text as compared and written. */
export function normalise(text: string): string;

/** The SPDX identifiers an expression names. */
export function licenceIds(expression: string): string[];

/** The file's text, the number of distinct texts, and the packages left with no text. */
export function render(list: NoticePackage[]): { text: string; texts: number; missing: string[] };

/** What `--check` says of the committed bytes against the text that would be written. */
export function checkResult(committed: Buffer | null, generated: string): { code: number; line: string };
