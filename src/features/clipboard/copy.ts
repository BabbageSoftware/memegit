/**
 * Copying text to the clipboard from an action (among them the run menu's `Copy N commit
 * ids`, a pull request row's copy of its number and the terminal's copy key), and reading
 * it for the terminal's paste key. When the clipboard refuses, one error notice says so.
 */
import { keyLabel } from "../../platform";
import { notifyError } from "../oplog/Notice";

/** What is said on macOS when the clipboard refuses a copy; `notCopied` gives the sentence for the system the app runs on. */
export const NOT_COPIED = "Could not copy. Select the text and press ⌘C.";

/** What is said when the clipboard refuses a copy, with the copy key of the system the app runs on. */
export function notCopied(): string {
  return `Could not copy. Select the text and press ${keyLabel("C")}.`;
}

/** What is said when the clipboard cannot be read for a paste. */
export const NOT_PASTED = "Could not paste: the clipboard could not be read.";

/** Writes `text` to the clipboard; false, with a notice, when the clipboard refuses. */
export function copyText(text: string): Promise<boolean> {
  return Promise.resolve()
    .then(() => navigator.clipboard.writeText(text))
    .then(
      () => true,
      () => {
        notifyError({ kind: "Internal", message: notCopied(), detail: null });
        return false;
      },
    );
}

/** The clipboard's text; null, with a notice, when it cannot be read. */
export function readClipboard(): Promise<string | null> {
  return Promise.resolve()
    .then(() => navigator.clipboard.readText())
    .catch(() => {
      notifyError({ kind: "Internal", message: NOT_PASTED, detail: null });
      return null;
    });
}
