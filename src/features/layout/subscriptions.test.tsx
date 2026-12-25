/**
 * B254: `useRunningWrite` and `usePreviews` subscribe once while mounted, not again at
 * every render. Counted by the listener sets they add to: a subscribe adds a function, an
 * unsubscribe deletes it.
 */
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { usePreviews } from "../palette/previews";
import { useRunningWrite } from "./writeGate";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

/** Counts functions added to and deleted from any Set while `run` runs. */
function counted(run: () => void): { added: number; deleted: number } {
  const n = { added: 0, deleted: 0 };
  const add = Set.prototype.add;
  const del = Set.prototype.delete;
  vi.spyOn(Set.prototype, "add").mockImplementation(function (this: Set<unknown>, v: unknown) {
    if (typeof v === "function") n.added++;
    return add.call(this, v);
  });
  vi.spyOn(Set.prototype, "delete").mockImplementation(function (this: Set<unknown>, v: unknown) {
    if (typeof v === "function") n.deleted++;
    return del.call(this, v);
  });
  try {
    run();
  } finally {
    vi.restoreAllMocks();
  }
  return n;
}

function Gate({ repoId, n }: { repoId: number; n: number }) {
  useRunningWrite(repoId);
  return <span>{n}</span>;
}

function Previews({ n }: { n: number }) {
  usePreviews();
  return <span>{n}</span>;
}

test("useRunningWrite subscribes once across renders, and again only for another repository", () => {
  const { rerender } = render(<Gate repoId={1} n={0} />);
  const same = counted(() => {
    for (let i = 1; i <= 10; i++) rerender(<Gate repoId={1} n={i} />);
  });
  expect(same).toEqual({ added: 0, deleted: 0 });
  const other = counted(() => rerender(<Gate repoId={2} n={11} />));
  expect(other).toEqual({ added: 1, deleted: 1 });
});

test("usePreviews subscribes once across renders", () => {
  const { rerender } = render(<Previews n={0} />);
  const same = counted(() => {
    for (let i = 1; i <= 10; i++) rerender(<Previews n={i} />);
  });
  expect(same).toEqual({ added: 0, deleted: 0 });
});
