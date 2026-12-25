/** A merge whose step could not be recorded is notified at once, under its repository. */
import { afterEach, expect, test, vi } from "vitest";

type Listener = (e: { payload: unknown }) => void;
const listeners = vi.hoisted(() => ({ list: [] as Listener[] }));
vi.mock("../../ipc/bindings", () => ({
  events: {
    mergeNotRecorded: {
      listen: (cb: Listener) => {
        listeners.list.push(cb);
        return Promise.resolve(() => {});
      },
    },
  },
}));

import { clearAll, notifications } from "../notify/store";
import { startMergeNotRecorded } from "./mergeNotRecorded";

afterEach(() => clearAll());

const message = (n: number) =>
  `Pull request #${n} was merged, but the step could not be recorded, so this merge cannot be undone from here.`;

test("each MergeNotRecorded raises an error notification under its repository, in the core's words", () => {
  startMergeNotRecorded(() => {});
  const emit = (payload: unknown) => listeners.list.forEach((l) => l({ payload }));
  emit({ id: 3, message: message(12) });
  emit({ id: 5, message: message(13) });
  const shown = notifications();
  expect(shown.map((n) => [n.kind, n.repoId, n.message])).toEqual([
    ["error", 5, message(13)],
    ["error", 3, message(12)],
  ]);
});
