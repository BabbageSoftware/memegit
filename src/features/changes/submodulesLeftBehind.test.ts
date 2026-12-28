/** A step that left submodules behind is told once, as information under its repository. */
import { afterEach, expect, test, vi } from "vitest";

type Listener = (e: { payload: unknown }) => void;
const listeners = vi.hoisted(() => ({ list: [] as Listener[] }));
vi.mock("../../ipc/bindings", () => ({
  events: {
    submodulesLeftBehind: {
      listen: (cb: Listener) => {
        listeners.list.push(cb);
        return Promise.resolve(() => {});
      },
    },
  },
}));

import { clearAll, notifications } from "../notify/store";
import { leftBehindMessage, startSubmodulesLeftBehind } from "./submodulesLeftBehind";

afterEach(() => clearAll());

const ADVICE = 'GitPerseus does not update submodules: run "git submodule update" in the terminal.';

test("one submodule is named; several are counted", () => {
  expect(leftBehindMessage(["libs/sm"])).toBe(`Submodule libs/sm is not at the commit this branch records. ${ADVICE}`);
  expect(leftBehindMessage(["a", "b", "c"])).toBe(`3 submodules are not at the commits this branch records. ${ADVICE}`);
});

test("a path's line break or hidden character cannot add a line", () => {
  expect(leftBehindMessage(["a\nb\u200b"])).toBe(`Submodule a[U+000A]b[U+200B] is not at the commit this branch records. ${ADVICE}`);
});

test("each event raises one information notice under its repository", () => {
  startSubmodulesLeftBehind(() => {});
  const emit = (payload: unknown) => listeners.list.forEach((l) => l({ payload }));
  emit({ id: 3, paths: ["sm"] });
  emit({ id: 5, paths: [] });
  emit({ id: 5, paths: ["x", "y"] });
  expect(notifications().map((n) => [n.kind, n.repoId, n.message])).toEqual([
    ["info", 5, `2 submodules are not at the commits this branch records. ${ADVICE}`],
    ["info", 3, `Submodule sm is not at the commit this branch records. ${ADVICE}`],
  ]);
});
