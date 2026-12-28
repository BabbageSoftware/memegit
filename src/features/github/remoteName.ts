/**
 * The rule for a new remote's name and the check for `origin`, as the create dialog, the fork
 * dialog and Add a remote apply them. A module of its own, so a surface that checks a name
 * does not load the create dialog (and the connect dialog it holds) for it.
 */
import { oneLine } from "../oplog/text";

/** No name typed. */
export const REMOTE_EMPTY = "Give the remote a name.";
/** A name outside the rule `remoteNameProblem` keeps. */
export const REMOTE_INVALID = 'That is not a valid remote name: use letters, digits, ".", "_" and "-".';
/** A name already taken, letter case aside; `name` is the remote's name as configured, on one line. */
export const remoteTaken = (name: string) => `A remote named ${oneLine(name)} already exists.`;

/**
 * What is wrong with `name` as a new remote's name, given the remotes `taken`: the names
 * GitPerseus adds (letters, digits, `.`, `_`, `-`; not starting with `.` or `-`; not ending
 * with `.` or `.lock`; no `..`; not `HEAD`), and none taken, letter case aside.
 */
export function remoteNameProblem(name: string, taken: readonly string[]): string | null {
  if (name === "") return REMOTE_EMPTY;
  const shaped =
    name.length <= 255 &&
    /^[A-Za-z0-9._-]+$/.test(name) &&
    !/^[.-]/.test(name) &&
    !name.endsWith(".") &&
    !name.endsWith(".lock") &&
    !name.includes("..") &&
    name.toUpperCase() !== "HEAD";
  if (!shaped) return REMOTE_INVALID;
  const clash = taken.find((t) => t.toLowerCase() === name.toLowerCase());
  return clash === undefined ? null : remoteTaken(clash);
}

/** Whether `origin` is taken among `remotes`, letter case aside, as the core decides. */
export function originTaken(remotes: readonly string[]): boolean {
  return remotes.some((r) => r.toLowerCase() === "origin");
}
