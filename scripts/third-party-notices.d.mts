/**
 * Types for the exports of `scripts/third-party-notices.mjs`, so its TypeScript tests
 * type-check against it. Each declaration describes the export of the same name there.
 */

/** The generated file, under the repository root. */
export const OUTPUT: string;

/** The largest licence file read, in bytes; a larger one stops the run. */
export const MAX_FILE_BYTES: number;

/** The build tools whose own code lands in the interface bundle: where node finds each from, and why it is listed. */
export const BUILD_TOOLS: Record<string, { via: string[]; why: string }>;

/** Folder names not walked for licence files. */
export const SKIPPED_FOLDERS: Set<string>;

/** A licence or notice file of a package, decoded. */
export type NoticeFile = { name: string; text: string; lossy: boolean };

/** A package as `render` takes it. */
export type NoticePackage = {
  ecosystem: string;
  name: string;
  version: string;
  licence: string | null;
  authors: string[];
  repository: string | null;
  sources: string[];
  notes: string[];
  files: NoticeFile[];
};

/** Thrown when the list cannot be made. */
export class CannotGenerate extends Error {}

/** Whether a file name is a licence or notice file. */
export function isLicenceFileName(name: string): boolean;

/** Whether a folder name is a folder of licence texts. */
export function isLicenceFolderName(name: string): boolean;

/** The text with control characters and line breaks made visible. */
export function visible(text: string): string;

/** Compares two versions, runs of digits as numbers. */
export function compareVersions(a: string, b: string): number;

/** Compares two packages: by name, then version, then ecosystem. */
export function comparePackages(a: NoticePackage, b: NoticePackage): number;

/** The Rust packages that ship, from one `cargo metadata` output per target. */
export function rustPackages(metas: unknown[], roots?: string[]): { name: string; id: string }[];

/** The lockfile paths of the npm packages that ship. */
export function npmPackages(lock: unknown): string[];

/** The lockfile paths of the build tools. */
export function buildToolPaths(lock: unknown): string[];

/** A licence text as compared and written. */
export function normalise(text: string): string;

/** The SPDX identifiers an expression names. */
export function licenceIds(expression: string): string[];

/** A licence text with its holder lines taken out, and those lines. */
export function stripHolderLines(text: string): { text: string; removed: string[] };

/** The file's text, the number of distinct texts, and the packages left with no text. */
export function render(list: NoticePackage[]): { text: string; texts: number; missing: string[] };

/** What `--check` says of the committed bytes against the text that would be written. */
export function checkResult(committed: Buffer | null, generated: string): { code: number; line: string };

/** The licence and notice files under a package folder, and the entries skipped. */
export function licenceFiles(dir: string, maxBytes?: number): { files: NoticeFile[]; skipped: string[] };

/** The file a crate's `license-file` names, or a note saying why it was not read. */
export function licenceFileNamed(dir: string, rel: string, maxBytes?: number): { file?: NoticeFile; note?: string };

/** The npm package that owns a bundled module id, or null. */
export function ownerOfModule(id: string): string | null;

/** The tools a stylesheet's banners name. */
export function bannerOwners(css: string): string[];

/** Runs the script; returns its exit status. */
export function main(
  argv: string[],
  io?: { root?: string; cargo?: (root: string, target: string) => unknown; out?: (line: string) => void; err?: (line: string) => void },
): number | Promise<number>;
