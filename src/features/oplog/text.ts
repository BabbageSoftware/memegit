/**
 * The interface's rules for showing text it did not write: `visibleText` for text from
 * Git, a remote or a hook shown as a block (line breaks kept), `oneLine` for a name put in
 * a sentence or a single line, and `showsAsIs` to tell whether a name shows as it is, for
 * the places that offer or prefill only such names (the git flow form, the upstream
 * dialog, the GitHub tab's suggested remote name). Not every field checks it: among the
 * exceptions, the new worktree dialog's branch values and suggested folder, the finish
 * dialog's tag message and the rebase dialog's message fields hold repository text as it
 * is. Also the small formats of the operation log (a clock time, an entry's status, a
 * command shortened for one line).
 */
import type { OpLogEntry } from "../../ipc/bindings";

/**
 * Text from Git, a remote or a hook, made safe to show as plain text: control
 * characters (except line breaks and tabs), every bidirectional mark, embedding,
 * override and isolate, zero-width and invisible format characters, and the Unicode
 * line and paragraph separators become a visible `[U+XXXX]`, so they cannot reorder,
 * hide or imitate what is around them. A carriage return (Git's progress lines) is a line break.
 */
// Built from code points, so this file holds none of the characters it matches.
const INVISIBLE = new RegExp(
  "[" +
    [
      "\\u0000-\\u0008",
      "\\u000b-\\u001f",
      "\\u007f-\\u009f",
      "\\u061c",
      "\\u200b-\\u200f",
      "\\u2028\\u2029",
      "\\u202a-\\u202e",
      "\\u2060-\\u2064",
      "\\u2066-\\u2069",
      "\\ufeff",
    ].join("") +
    "]",
  "gu",
);

/** The visible stand-in for one hidden character: `[U+XXXX]`, at least four hex digits. */
const mark = (c: string) => `[U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}]`;

/**
 * Text from Git, a remote or a hook as plain text (see the comment above `INVISIBLE`):
 * hidden characters become `[U+XXXX]`; line breaks and tabs stay, and a carriage return
 * becomes a line break.
 */
export function visibleText(text: string): string {
  return text.replace(/\r\n?/g, "\n").replace(INVISIBLE, mark);
}

/**
 * A name from the repository (a branch, a path, a stash message, a remote) to put in a
 * sentence: as `visibleText`, and its line breaks and tabs are shown as code points too,
 * so a name can never add lines to what is around it.
 */
export function oneLine(name: string): string {
  return name.replace(INVISIBLE, mark).replace(/[\n\r\t]/g, mark);
}

/**
 * Whether `name` shows as it is (`oneLine` leaves it alone); the git flow form, the upstream
 * dialog and the GitHub tab offer or prefill only such names.
 */
export function showsAsIs(name: string): boolean {
  return oneLine(name) === name;
}

/** `at` (milliseconds) as the interface writes a time of day: hours and minutes, 24-hour (`16:26`). */
export function clockTime(at: number): string {
  const d = new Date(at);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** An operation log entry's status: its time, its exit code, or that it did not finish. */
export function entryStatus(e: Pick<OpLogEntry, "exit_code" | "duration_ms">): string {
  if (e.exit_code === null || e.exit_code === undefined) return "did not finish";
  return e.exit_code === 0 ? `${e.duration_ms} ms` : `exit ${e.exit_code}`;
}

// One word of a logged command: plain characters, a backslash escape, or a single-quoted
// run (the core quotes an argument with anything else in it, `'\''` for a quote).
const WORD = String.raw`(?:[^\s'\\]|\\.|'[^']*')+`;
/** `git` followed by one or more `-c` options, at the start of a logged command. */
const LEADING_CONFIG = new RegExp(String.raw`^git(?: -c ${WORD})+(?= |$)`);

/** A command for one line: every `-c <pair>` option directly after `git` becomes one `-c …`. */
export function shortCommand(command: string): string {
  return command.replace(LEADING_CONFIG, "git -c …");
}
