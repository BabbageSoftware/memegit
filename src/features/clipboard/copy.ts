/**
 * Copying text to the clipboard from an action (among them the run menu's `Copy N commit
 * ids` and a pull request row's copy of its number).
 * When the clipboard refuses, one error notice says what to do instead.
 */
import { notifyError } from "../oplog/Notice";

/** What is said when the clipboard refuses. */
export const NOT_COPIED = "Could not copy. Select the text and press ⌘C.";

/** Writes `text` to the clipboard; false, with a notice, when the clipboard refuses. */
export function copyText(text: string): Promise<boolean> {
  return Promise.resolve()
    .then(() => navigator.clipboard.writeText(text))
    .then(
      () => true,
      () => {
        notifyError({ kind: "Internal", message: NOT_COPIED, detail: null });
        return false;
      },
    );
}
