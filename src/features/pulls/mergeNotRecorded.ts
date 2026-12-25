/**
 * A merge GitHub made whose step the core could not record: the core says so at once
 * (`MergeNotRecorded`, once per record), and this raises the notification under that
 * repository, in the core's words, kept out of the status bar's receipt.
 */
import { events } from "../../ipc/bindings";
import { addNotification } from "../notify/store";

/** Listens for the core's `MergeNotRecorded`. Once per run; `onError` hears a failure to listen. */
export function startMergeNotRecorded(onError: (e: unknown) => void): void {
  events.mergeNotRecorded
    .listen(({ payload }) => {
      addNotification({ kind: "error", message: payload.message, detail: null, repoId: payload.id, inStatusBar: false });
    })
    .catch(onError);
}
